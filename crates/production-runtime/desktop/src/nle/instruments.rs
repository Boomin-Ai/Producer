//! A score and its immutable audio are one catalog entry. Replacing a
//! performance swaps just the selected clip, preserving splits and undo.
use super::*;
use crate::music::{Part, RATE};
use anyhow::{ensure, Context};
use sha2::{Digest, Sha256};
use std::io::Write;

pub(super) type Scores = BTreeMap<String, Arc<Part>>;
struct Request {
    tab: String,
    revision: u64,
    at: u64,
    fps: u32,
    replace: Option<(String, String)>,
    part: Arc<Part>,
    due: Instant,
}
struct Render {
    asset: Asset,
    path: PathBuf,
}
#[derive(Default)]
pub(crate) struct Music {
    pub(super) scores: Scores,
    pending: Option<Request>,
    running: Option<(Request, mpsc::Receiver<Result<Render>>)>,
}
impl Music {
    pub(super) fn catalog(&self, edit: &Edit) -> Scores {
        self.scores
            .iter()
            .filter(|(k, _)| edit.assets.contains_key(*k))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }
    pub(crate) fn part(&self, id: &str) -> Option<&Part> {
        self.pending
            .iter()
            .chain(self.running.iter().map(|(r, _)| r))
            .find(|r| r.replace.as_ref().is_some_and(|(_, a)| a == id))
            .map(|r| r.part.as_ref())
            .or_else(|| self.scores.get(id).map(AsRef::as_ref))
    }
}
fn render(root: &Path, p: &Part, fps: u32) -> Result<Render> {
    let wav = p.render()?;
    let hash = format!("{:x}", Sha256::digest(&wav));
    let recipe = format!("{:x}", Sha256::digest(serde_json::to_vec(p)?));
    let dir = root.join("Editorial/Instruments");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{hash}.wav"));
    if !path.exists() {
        let mut f = tempfile::NamedTempFile::new_in(&dir)?;
        f.write_all(&wav)?;
        f.persist_noclobber(&path)?;
    } else {
        ensure!(
            path.symlink_metadata()?.is_file()
                && path.metadata()?.len() == wav.len() as u64
                && std::fs::read(&path)? == wav,
            "Instrument audio changed on disk"
        );
    }
    let frames = (p.sample(p.beats) as u64 * fps as u64).div_ceil(RATE as u64);
    let asset = Asset {
        id: format!("inst-{}-{}", &recipe[..24], &hash[..20]),
        hash,
        name: format!("{} · {}", p.name, p.instrument.replace('_', " ")),
        frames,
        audio: true,
        ..Default::default()
    };
    Ok(Render { asset, path })
}
impl Session {
    pub(crate) fn add_instrument(&mut self, name: &str, bpm: f32) {
        if let Some(sound) = crate::music::presets::get(name) {
            match sound.part(bpm, 0) {
                Ok(part) => self.schedule_part(None, part),
                Err(e) => self.status = e.to_string(),
            }
        } else {
            self.schedule_part(None, Part::starter(name, bpm))
        }
    }
    pub(crate) fn edit_music(&mut self, id: &str, p: Part) {
        let Some(c) = self.edit.clips.iter().find(|c| c.id == id) else {
            return;
        };
        if self.edit.lane(c.lane).locked || !self.music.scores.contains_key(&c.asset) {
            return;
        }
        self.schedule_part(Some((id.to_owned(), c.asset.clone())), p)
    }
    fn schedule_part(&mut self, replace: Option<(String, String)>, part: Part) {
        if self.read_only
            || self.review.is_some()
            || self.source_preview()
            || self.root.as_os_str().is_empty()
        {
            return;
        }
        if let Err(e) = part.validate() {
            self.status = e.to_string();
            return;
        }
        if self
            .music
            .pending
            .iter()
            .chain(self.music.running.iter().map(|(r, _)| r))
            .any(|r| replace.is_none() || r.replace != replace)
        {
            self.status = "Finishing the previous instrument edit".into();
            return;
        }
        self.music.pending = Some(Request {
            tab: self.timeline_id().to_owned(),
            revision: self.edit.revision,
            at: self.position,
            fps: self.edit.fps,
            part: Arc::new(part),
            replace,
            due: Instant::now() + Duration::from_millis(75),
        });
        self.status = "Rendering instrument…".into();
    }
    pub(super) fn poll_music(&mut self) -> bool {
        if let Some((_, rx)) = &self.music.running {
            let result = match rx.try_recv() {
                Ok(r) => r,
                Err(mpsc::TryRecvError::Empty) => return true,
                Err(_) => Err(anyhow::anyhow!("Instrument worker stopped")),
            };
            let (request, _) = self.music.running.take().unwrap();
            if self.music.pending.is_none() {
                if let Err(e) = result.and_then(|out| self.place_music(request, out)) {
                    self.status = e.to_string();
                }
                return true;
            }
        }
        if self.music.pending.is_none() {
            return false;
        }
        if self.music.pending.as_ref().unwrap().due <= Instant::now() {
            let req = self.music.pending.take().unwrap();
            let root = self.root.clone();
            let part = req.part.clone();
            let fps = req.fps;
            let (tx, rx) = mpsc::channel();
            thread::spawn(move || {
                let _ = tx.send(render(&root, &part, fps));
            });
            self.music.running = Some((req, rx));
        }
        true
    }
    fn place_music(&mut self, r: Request, out: Render) -> Result<()> {
        ensure!(
            self.timeline_id() == r.tab
                && self.edit.revision == r.revision
                && self.edit.fps == r.fps
                && !self.read_only
                && self.review.is_none()
                && !self.source_preview(),
            "Timeline changed · instrument edit cancelled"
        );
        let Render { asset, path } = out;
        let mut next = (*self.edit).clone();
        next.assets.insert(asset.id.clone(), asset.clone());
        let adding = r.replace.is_none();
        let id = if let Some((id, old)) = r.replace {
            let i = next
                .clips
                .iter()
                .position(|c| c.id == id && c.asset == old)
                .context("Clip changed")?;
            ensure!(!next.lane(next.clips[i].lane).locked, "Locked instrument");
            next.clips[i].asset = asset.id.clone();
            next.revision += 1;
            next.validate().map_err(anyhow::Error::msg)?;
            id
        } else {
            let lane = (-8..=-1)
                .rev()
                .chain((2..=8).rev())
                .find(|&l| {
                    !next.lane(l).locked
                        && !next.lane(l).muted
                        && !next.clips.iter().any(|c| {
                            c.lane == l
                                && (next.assets[&c.asset].video
                                    || (c.start < r.at + asset.frames && c.end() > r.at))
                        })
                })
                .context("No free instrument lane")?;
            let id = format!("part-{}", uuid::Uuid::new_v4().simple());
            next = next
                .apply(
                    next.revision,
                    &[Op::Insert {
                        id: id.clone(),
                        asset: asset.id.clone(),
                        start: r.at,
                        source_in: 0,
                        lane,
                        duration: asset.frames,
                    }],
                )
                .map_err(anyhow::Error::msg)?;
            if lane < 0 {
                self.ui.audio_tracks = self.ui.audio_tracks.max(-lane)
            } else {
                self.ui.video_tracks = self.ui.video_tracks.max(lane)
            }
            id
        };
        self.remember();
        self.music.scores.insert(asset.id.clone(), r.part);
        Arc::make_mut(&mut self.paths).insert(asset.id.clone(), path.clone());
        self.edit = Arc::new(next);
        // A render may finish after the operator selects another part.
        if adding {
            self.ui.clear_titles();
            self.selected = Some(id);
        }
        self.changed();
        self.status = format!("{} · edit in Inspector", asset.name);
        self.job(Job::Analyze(
            self.epoch.load(Ordering::Acquire),
            path,
            asset,
            r.fps,
        ));
        Ok(())
    }
    // The score follows the visible region, including split and trimmed clips.
    pub(crate) fn music_hits(&self) -> Vec<u64> {
        let Some(c) = self
            .edit
            .clips
            .iter()
            .find(|c| Some(&c.id) == self.selected.as_ref())
        else {
            return vec![];
        };
        let Some(p) = self.music.scores.get(&c.asset) else {
            return vec![];
        };
        let mut hits: Vec<_> = p
            .notes
            .iter()
            .filter(|n| n.velocity > 0.)
            .filter_map(|n| {
                let local = p.frame(n.beat, self.edit.fps).checked_sub(c.source_in)?;
                (local < c.duration).then_some(c.start + local)
            })
            .collect();
        hits.sort_unstable();
        hits.dedup();
        hits
    }
    pub(crate) fn sync_motion_hits(&mut self) {
        if self.read_only || self.review.is_some() || self.source_preview() {
            return;
        }
        let hits = self.music_hits();
        let Some(clip) = self
            .edit
            .clips
            .iter()
            .find(|c| Some(&c.id) == self.selected.as_ref())
        else {
            return;
        };
        let Some(part) = self.music.scores.get(&clip.asset) else {
            return;
        };
        let prefix = format!("hit-{}-", part.instrument);
        let mut ops = Vec::new();
        for t in
            self.edit.titles.iter().filter(|t| {
                t.style.motion.is_some() && t.start < clip.end() && t.end() > clip.start
            })
        {
            let mut value = t.clone();
            let mut bound = false;
            if let Some(comp) = value
                .style
                .motion
                .as_mut()
                .and_then(|m| m.composition.as_mut())
            {
                for layer in &mut comp.layers {
                    if !layer.id.starts_with(&prefix) {
                        continue;
                    }
                    bound = true;
                    if let Err(e) = pulse(layer, t.start, t.duration, clip, part, self.edit.fps) {
                        self.status = e.to_string();
                        return;
                    }
                }
            }
            if !bound {
                if let Some(&start) = hits.iter().min_by_key(|&&h| h.abs_diff(t.start)) {
                    if start.abs_diff(t.start) * 1000 <= self.edit.fps as u64 * 150 {
                        value.start = start;
                    }
                }
            }
            if &value != t {
                ops.push(Op::Title { value });
            }
        }
        if ops.is_empty() {
            self.status = "No Motion changes · use a linked layer or a start within 150 ms".into();
            return;
        }
        let count = ops.len();
        self.arrange(&ops, None);
        if self.status.is_empty() {
            self.status = format!("Synced {count} Motion cues · Undo to revert")
        }
    }
}

// Only explicitly linked layers give the instrument ownership of size.
// Keep every other channel and never publish a truncated automation curve.
fn pulse(
    layer: &mut producer_production_contract::editorial::MotionLayer,
    start: u64,
    duration: u64,
    clip: &producer_production_contract::editorial::Clip,
    part: &Part,
    fps: u32,
) -> Result<()> {
    use producer_production_contract::editorial::Keyframe;
    let base = layer.size;
    let left = clip.start.max(start) - start;
    let right = clip.end().min(start + duration) - start - 1;
    let mut points = BTreeMap::from([(left, base), (right, base)]);
    let mut peaks = BTreeMap::new();
    for n in &part.notes {
        let Some(local) = part.frame(n.beat, fps).checked_sub(clip.source_in) else {
            continue;
        };
        let Some(at) = (clip.start + local).checked_sub(start) else {
            continue;
        };
        if !(left..=right).contains(&at) || n.velocity <= 0. {
            continue;
        }
        points.insert(at.saturating_sub((fps as u64 / 12).max(1)).max(left), base);
        points.insert((at + (fps as u64 / 5).max(1)).min(right), base);
        let peak = peaks.entry(at).or_insert(0.0_f64);
        *peak = peak.max((base * (1. + n.velocity as f64 * 1.35)).min(4.));
    }
    points.extend(peaks);
    layer
        .keys
        .retain(|k| k.property != "size" || !(left..=right).contains(&k.at));
    ensure!(
        layer.keys.len() + points.len() <= 64,
        "Split this Motion cue to fit all the hits · no changes made"
    );
    layer
        .keys
        .extend(points.into_iter().map(|(at, value)| Keyframe {
            property: "size".into(),
            at,
            value,
            easing: "ease".into(),
        }));
    layer.keys.sort_by_key(|k| k.at);
    Ok(())
}

#[cfg(debug_assertions)]
pub(crate) fn presets(args: &[String]) -> Result<()> {
    use crate::music::presets::{get, BANK};
    let json = match args {
        [] => serde_json::to_string_pretty(BANK)?,
        [op] if op == "list" => serde_json::to_string_pretty(BANK)?,
        [id, options @ ..] if options.len() <= 2 => {
            let sound = get(id).context("Unknown sound. Run music-presets list for IDs")?;
            let bpm = options.first().map(|v| v.parse()).transpose()
                .context("Expected a tempo in BPM")?.unwrap_or(120.);
            let shift = options.get(1).map(|v| v.parse()).transpose()
                .context("Expected a whole number of semitones")?.unwrap_or(0);
            serde_json::to_string_pretty(&sound.part(bpm, shift)?)?
        }
        _ => anyhow::bail!("music-presets list | music-presets SOUND_ID [BPM [TRANSPOSE]]"),
    };
    writeln!(std::io::stdout().lock(), "{json}")?;
    Ok(())
}

#[cfg(debug_assertions)]
pub(crate) fn create_project(args: &[String]) -> Result<()> {
    ensure!(
        args.len() >= 2 && args.len() <= 16,
        "music-project NEW_DIRECTORY PART.json [PART.json …]"
    );
    let root = PathBuf::from(&args[0]);
    ensure!(
        root.is_absolute() && !root.exists(),
        "Use a new absolute output directory"
    );
    let mut inputs = vec![];
    for file in &args[1..] {
        let meta = std::fs::metadata(file)?;
        ensure!(
            meta.is_file() && meta.len() <= 512 * 1024,
            "Invalid score file"
        );
        let part: Part = serde_json::from_slice(&std::fs::read(file)?)?;
        part.validate()?;
        inputs.push(Arc::new(part));
    }
    std::fs::create_dir(&root)?;
    let mut session = Session::default();
    session.root = root.clone();
    Arc::make_mut(&mut session.edit).name =
        root.file_name().unwrap().to_string_lossy().into_owned();
    for part in inputs {
        let fps = session.edit.fps;
        let out = render(&root, &part, fps)?;
        let request = Request {
            tab: session.timeline_id().to_owned(),
            revision: session.edit.revision,
            at: 0,
            fps,
            replace: None,
            part,
            due: Instant::now(),
        };
        session.place_music(request, out)?;
    }
    session.ui.instruments = true;
    session.selected = session.edit.clips.first().map(|c| c.id.clone());
    storage::save_project(
        &root,
        &session.edit,
        &session.paths,
        Some(session.metadata()),
    )?;
    let (e, _, m) = storage::load_project(&root)?.context("Missing score")?;
    ensure!(
        m.is_some() && e == *session.edit,
        "Score did not round trip"
    );
    println!(
        "{} parts, {} frames at {} fps",
        e.clips.len(),
        e.duration(),
        e.fps
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn insert(session: &mut Session, part: Part, at: u64) -> Result<()> {
        let out = render(&session.root, &part, session.edit.fps)?;
        session.place_music(
            Request {
                tab: session.timeline_id().into(),
                revision: session.edit.revision,
                at,
                fps: session.edit.fps,
                part: Arc::new(part),
                replace: None,
                due: Instant::now(),
            },
            out,
        )
    }
    #[test]
    fn music_timeline_score_survives_reopen_and_undo() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut s = Session::default();
        s.root = temp.path().to_owned();
        let p = Part::starter("kick", 120.);
        insert(&mut s, p.clone(), 45)?;
        assert_eq!(s.music_hits()[0], 45);
        let orig = s.edit.clips[0].clone();
        let mut change = p.clone();
        change.pitch = 7.;
        s.edit_music(&orig.id, change.clone());
        let req = s.music.pending.take().unwrap();
        let out = render(&s.root, &change, s.edit.fps)?;
        s.place_music(req, out)?;
        assert_ne!(s.edit.clips[0].asset, orig.asset);
        s.undo();
        assert_eq!(s.edit.clips[0], orig);
        s.redo();
        assert_eq!(s.music.part(&s.edit.clips[0].asset), Some(&change));
        storage::save_project(&s.root, &s.edit, &s.paths, Some(s.metadata()))?;
        let (doc, paths, meta) = storage::load_project(&s.root)?.unwrap();
        let mut re = Session::default();
        re.edit = Arc::new(doc);
        re.paths = Arc::new(paths);
        re.set_project(meta);
        assert_eq!(re.music.part(&re.edit.clips[0].asset), Some(&change));
        assert_eq!(re.music_hits(), s.music_hits());
        Ok(())
    }
    #[test]
    fn music_timeline_trim_maps_nearest_frame_and_rejects_stale_reply() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut s = Session::default();
        s.root = temp.path().to_owned();
        let p = Part::starter("kick", 120.);
        insert(&mut s, p.clone(), 60)?;
        let c = &mut Arc::make_mut(&mut s.edit).clips[0];
        c.duration = 30;
        c.source_in = 16;
        assert_eq!(s.music_hits(), vec![70, 82]);
        s.edit_music(&s.edit.clips[0].id.clone(), p.clone());
        let req = s.music.pending.take().unwrap();
        s.add_tab(false);
        let out = render(&s.root, &p, s.edit.fps)?;
        assert!(s.place_music(req, out).is_err());
        assert!(s.edit.clips.is_empty());
        Ok(())
    }

    #[test]
    fn music_timeline_motion_sync_is_an_undoable_edit() -> Result<()> {
        use producer_production_contract::editorial::Title;
        let dir = tempfile::tempdir()?;
        let mut s = Session::default();
        s.root = dir.path().into();
        insert(&mut s, Part::starter("kick", 120.), 30)?;
        let mut t = Title {
            id: "pulse".into(),
            kind: "title".into(),
            text: "Beat".into(),
            start: 30,
            duration: 75,
            ..Default::default()
        };
        t.style.motion = Some(serde_json::from_str(
            r##"{"design":"composition","composition":{"layers":[{"id":"hit-kick-a","kind":"disc","size":0.1}]}}"##,
        )?);
        let mut other = t.clone();
        other.id = "cue".into();
        other.start = 54;
        other
            .style
            .motion
            .as_mut()
            .unwrap()
            .composition
            .as_mut()
            .unwrap()
            .layers[0]
            .id = "disc".into();
        s.apply(vec![Op::Title { value: t }, Op::Title { value: other }]);
        let orig = s.edit.titles.clone();
        assert_eq!(orig.len(), 2, "{}",s.status);
        s.sync_motion_hits();
        let find = |id: &str| s.edit.titles.iter().find(|t| t.id == id).unwrap();
        assert_eq!(find("cue").start, 56);
        let layer = &find("pulse")
            .style
            .motion
            .as_ref()
            .unwrap()
            .composition
            .as_ref()
            .unwrap()
            .layers[0];
        assert!(layer.keys.iter().any(|k| k.at == 26 && k.value > 0.1));
        s.undo();
        assert_eq!(s.edit.titles, orig);
        Ok(())
    }
}

// Keep this offline pass separate from live audio and the original editable score.
#[cfg(debug_assertions)]
pub(crate) fn master_project(args: &[String]) -> Result<()> {
    ensure!((2..=3).contains(&args.len()), "music-master ROOM NEW.wav [drive-dB]");
    let root = PathBuf::from(&args[0]);
    let destination = PathBuf::from(&args[1]);
    ensure!(destination.is_absolute() && !destination.exists(), "Choose a new absolute WAV path");
    let db: f32 = args.get(2).map_or("0", String::as_str).parse()?;
    let (edit, paths, _) = storage::load_project(&root)?.context("No timeline")?;
    edit.validate().map_err(anyhow::Error::msg)?;
    let count = edit.duration();
    ensure!(count > 0 && count <= u64::from(edit.fps)*120, "Master a timeline up to two minutes");
    let output = render::command(&edit, &paths, 0, count, render::Target::FloatMix)?.output()?;
    ensure!(output.status.success(), "Audio mix failed: {}", String::from_utf8_lossy(&output.stderr));
    let expected = (count*RATE as u64 + u64::from(edit.fps)/2)/u64::from(edit.fps);
    ensure!(output.stdout.len() == expected as usize * 8, "Incomplete audio mix");
    let mut frames:Vec<_> = output.stdout.chunks_exact(8).map(|pair| [
        f32::from_le_bytes(pair[..4].try_into().unwrap()),
        f32::from_le_bytes(pair[4..].try_into().unwrap()),
    ]).collect();
    drop(output);
    let reduction = crate::music::master(&mut frames, db)?;
    let mut file = tempfile::NamedTempFile::new_in(destination.parent().context("Output folder")?)?;
    {
        let mut w = std::io::BufWriter::new(&mut file);
        let size = frames.len() as u32*6;
        w.write_all(b"RIFF")?;
        w.write_all(&(36+size).to_le_bytes())?;
        w.write_all(b"WAVEfmt ")?;
        for v in [16,0x20001,RATE as u32,RATE as u32*6,0x180006] {w.write_all(&v.to_le_bytes())?;}
        w.write_all(b"data")?;
        w.write_all(&size.to_le_bytes())?;
        for s in frames.into_iter().flatten() {
            w.write_all(&((s*8388607.).round() as i32).to_le_bytes()[..3])?;
        }
        w.flush()?;
    }
    file.persist_noclobber(destination)?;
    println!("{expected} stereo frames at 48 kHz, 24 bit, peak limiting {reduction:.2} dB");
    Ok(())
}
