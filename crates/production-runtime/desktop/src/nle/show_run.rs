//! A show is an ordinary persisted editorial tab. It references the studio's
//! authored set and snapshots, while each occurrence owns its duration and cues.
use super::*;
use crate::model::RoomProject;
use producer_production_contract::editorial::{ShowBlock, ShowRun};

pub(crate) fn mounted(p: &RoomProject) -> Option<(&str, &str)> {
    let set = p.mounted_set.as_deref()?;
    let id = p
        .playing_segment
        .as_ref()
        .map(|s| s.0.as_str())
        .or_else(|| p.room_scenes.get(&p.active_scene)?.mounted_show.as_deref())
        .filter(|id| p.production.shows.get(*id).is_some_and(|s| s.set == set))
        .or_else(|| p.entry_show_for_set(set).map(|e| e.0))
        .or_else(|| {
            p.production
                .shows
                .iter()
                .find(|(_, s)| s.set == set)
                .map(|(k, _)| k.as_str())
        })?;
    Some((set, id))
}

// A studio can stage a different world in each scene. Keep every staged
// timeline accessible privately without taking that scene onto Program.
pub(crate) fn staged(p: &RoomProject, run: &ShowRun) -> bool {
    let (set, show) = (run.set.as_str(), run.show.as_str());
    mounted(p) == Some((set, show))
        || (p.production.shows.get(show).is_some_and(|s| s.set == set)
            && p.room_scenes.values().any(|scene| {
                scene.mounted_set.as_deref() == Some(set)
                    && scene.mounted_show.as_deref() == Some(show)
            }))
}

pub(crate) fn block(
    p: &RoomProject,
    show: &str,
    segment: &str,
    fps: u32,
    seconds: Option<u64>,
) -> Option<ShowBlock> {
    let source = p
        .production
        .shows
        .get(show)?
        .segments
        .iter()
        .find(|s| s.id == segment)?;
    let duration = (seconds
        .map(|s| s as f64)
        .or_else(|| p.segment_duration(show, source))
        .unwrap_or(30.)
        * f64::from(fps))
    .round()
    .max(1.) as u64;
    let cues = crate::engine::show_lane::lane(p, show, segment)
        .into_iter()
        .flat_map(|l| l.keys())
        .filter_map(|&ms| {
            let frame = (ms.saturating_mul(u64::from(fps)).saturating_add(500)) / 1000;
            (frame < duration).then_some((frame, ms))
        })
        .collect();
    Some(ShowBlock {
        occurrence: format!("block-{}", uuid::Uuid::new_v4()),
        segment: segment.into(),
        duration,
        cues,
    })
}

impl Session {
    pub(crate) fn reviewing_run(&self) -> bool {
        self.read_only || self.review.is_some() || self.source_preview()
    }

    pub(crate) fn edit_run(&mut self, change: impl FnOnce(&mut ShowRun)) {
        if self.reviewing_run() {
            return;
        }
        let Some(mut run) = self.edit.show_run.clone() else { return };
        run.identify();
        change(&mut run);
        // Local tools may clone a complete run. Preserve the first instance
        // and issue new persistent identities for every inserted copy.
        let mut seen = std::collections::BTreeSet::new();
        for b in &mut run.segments {
            if !seen.insert(b.occurrence.clone()) {
                b.occurrence = format!("block-{}", uuid::Uuid::new_v4());
            }
        }
        if self.edit.show_run.as_ref() != Some(&run) {
            self.commit_edit(self.edit.arrange_show(run));
        }
    }

    pub(crate) fn new_run(&mut self, p: &RoomProject, full: bool) {
        let Some((set, id)) = mounted(p) else { return };
        let Some(show) = p.production.shows.get(id) else {
            return;
        };
        let segments: Vec<_> = show
            .segments
            .iter()
            .take(if full { usize::MAX } else { 1 })
            .filter_map(|part| block(p, id, &part.id, self.edit.fps, (!full).then_some(30)))
            .collect();
        if segments.is_empty() || self.read_only || self.review.is_some() {
            return;
        }
        let old = self.timeline_id().to_owned();
        self.add_tab(false);
        if self.timeline_id() == old {
            return;
        }
        let mut edit = (*self.edit).clone();
        let title = id
            .split('-')
            .filter_map(|s| {
                let mut chars = s.chars();
                Some(format!(
                    "{}{}",
                    chars.next()?.to_uppercase(),
                    chars.as_str()
                ))
            })
            .collect::<Vec<_>>()
            .join(" ");
        edit.name = if full {
            title
        } else {
            format!("{title} · New run")
        };
        edit.show_run = Some(ShowRun {
            set: set.into(),
            show: id.into(),
            segments,
        });
        edit.revision += 1;
        if let Err(e) = edit.validate() {
            self.status = e;
            return;
        }
        self.edit = Arc::new(edit);
        self.changed();
    }

    pub(crate) fn follow_show(&mut self, p: &RoomProject, visible: bool) -> bool {
        if !visible
            || self.read_only
            || self.review.is_some()
            || self.source_preview()
            || self.capture.running
            || self.voice.active()
        {
            return false;
        }
        let target = mounted(p);
        let key = target.map(|(s, id)| (s.to_owned(), id.to_owned()));
        if self.followed_show.as_ref() == Some(&key) {
            return false;
        }
        let opening = self.followed_show.is_none();
        self.followed_show = Some(key);
        // Honor the saved source tab when opening a linked studio. Subsequent
        // explicit show changes continue to focus their native run as usual.
        if opening && p.motion_link.as_ref().is_some_and(|l| l.project==self.project_id()
            && l.tab==self.timeline_id() && p.mounted_set.as_ref()==Some(&l.set)) {
            return false;
        }
        if opening && p.playing_segment.is_none()
            && self.edit.show_run.as_ref().is_some_and(|run| staged(p, run))
        {
            return false;
        }
        if self
            .edit
            .show_run
            .as_ref()
            .is_some_and(|r| Some((r.set.as_str(), r.show.as_str())) == target)
        {
            return false;
        }
        if let Some((set, id)) = target {
            let existing = self
                .tabs()
                .into_iter()
                .find(|(k, _, _)| {
                    self.run_for_tab(k)
                        .is_some_and(|r| r.set == set && r.show == id)
                })
                .map(|t| t.0.to_owned());
            if let Some(k) = existing {
                self.switch_tab(&k)
            } else {
                self.new_run(p, true)
            }
            return true;
        }
        if self.edit.show_run.is_some() {
            let normal = self
                .tabs()
                .into_iter()
                .find(|(k, _, _)| self.run_for_tab(k).is_none())
                .map(|t| t.0.to_owned());
            if let Some(k) = normal {
                self.switch_tab(&k)
            } else {
                self.add_tab(false)
            }
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn secondary_show_is_available_privately_without_taking_it_live() -> Result<()> {
        let mut p = RoomProject::demo();
        p.enter_segment("native-show", "teaching")?;
        let mut n = Session::default();
        assert!(n.follow_show(&p, true));
        let a = n.timeline_id().to_owned();
        let second = p.production.shows["native-show"].clone();
        p.production.shows.insert("evening".into(), second);
        let mut scene = p.room_scenes[&p.active_scene].clone();
        scene.mounted_show = Some("evening".into());
        p.room_scenes.insert("second".into(), scene);
        p.select_scene("second")?;
        assert!(n.follow_show(&p, true));
        assert_ne!(n.timeline_id(), a);
        assert!(staged(&p, n.run_for_tab(&a).unwrap()));
        n.switch_tab(&a);
        assert!(!n.follow_show(&p, true));
        assert_eq!(n.timeline_id(), a);
        assert_eq!(mounted(&p), Some(("studio", "evening")));
        Ok(())
    }

    #[test]
    fn native_run_boundaries_undo_and_tab_switch() -> Result<()> {
        let mut p = RoomProject::demo();
        p.enter_segment("native-show", "teaching")?;
        let mut n = Session::default();
        let first = n.timeline_id().to_owned();
        assert!(n.follow_show(&p, true));
        assert!(n.edit.show_run.is_some(), "{}", n.status);
        let run = n.timeline_id().to_owned();
        let old = n.edit.clone();
        n.edit_run(|r| {
            r.segments[0].duration = 900;
            r.segments[0].cues.clear();
            let mut repeat = r.segments[0].clone();
            repeat.occurrence.clear();
            r.segments.push(repeat);
        });
        let edit = n.edit.clone();
        assert_eq!(edit.show_run.as_ref().unwrap().at(899), Some((0, 899)));
        assert_eq!(edit.show_run.as_ref().unwrap().at(900), Some((1, 0)));
        n.undo();
        assert_eq!(n.edit.show_run, old.show_run);
        n.redo();
        n.switch_tab(&first);
        assert!(!n.follow_show(&p, true));
        assert!(n.edit.show_run.is_none());
        n.switch_tab(&run);
        let mut empty = p.clone();
        empty.mounted_set = None;
        assert!(n.follow_show(&empty, true));
        assert_eq!(n.timeline_id(), first);
        assert!(n.follow_show(&p, true));
        assert_eq!(n.timeline_id(), run);
        assert_eq!(n.edit.show_run, edit.show_run);
        Ok(())
    }

    // Optional studio integration fixture. All files are written to the capture folder.
    #[test]
    fn native_run_media_insert_reopen() -> Result<()> {
        let Some(dir) = std::env::var_os("PRODUCER_SHOW_LANE_CAPTURE").map(PathBuf::from) else {
            return Ok(());
        };
        let root = dir.join("../Studio").canonicalize()?;
        let p: RoomProject = serde_json::from_slice(&std::fs::read(root.join("room.json"))?)?;
        let mut n = Session::default();
        n.follow_show(&p, true);
        assert_eq!(n.edit.show_run.as_ref().unwrap().segments.len(), 5);
        n.new_run(&p, false);
        let fps = n.edit.fps;
        let id = n.edit.show_run.as_ref().unwrap().show.clone();
        let second = block(&p, &id, "q-and-a", fps, Some(30)).unwrap();
        let third = block(&p, &id, "the-attention-report", fps, Some(30)).unwrap();
        n.edit_run(|r| {
            r.segments[0].duration = 8 * u64::from(fps);
            r.segments[0].cues.retain(|&f, _| f < 8 * u64::from(fps));
            r.segments.push(second);
            r.segments.push(third);
            r.segments[2].duration = 7 * u64::from(fps);
        });
        let path = root.join("Host.mov");
        let asset = storage::probe(&ffmpeg(), &path, fps)?;
        let length = asset.frames.min(3 * u64::from(fps));
        let id = asset.id.clone();
        Arc::make_mut(&mut n.paths).insert(id.clone(), path);
        Arc::make_mut(&mut n.edit).assets.insert(id.clone(), asset);
        n.apply(vec![
            Op::Rename {
                name: "Show · 30s Q&A".into(),
            },
            Op::Insert {
                asset: id,
                id: "cutaway".into(),
                start: 14 * u64::from(fps),
                duration: length,
                source_in: 0,
                lane: 1,
            },
        ]);
        assert_eq!(n.edit.clips.len(), 1, "{}", n.status);
        assert_eq!(n.edit.duration(), 45 * u64::from(fps));
        storage::save_project(&dir, &n.edit, &n.paths, Some(n.metadata()))?;
        let (saved, _, meta) = storage::load_project(&dir)?.unwrap();
        assert!(meta.is_some());
        assert_eq!(&saved, n.edit.as_ref());
        Ok(())
    }
}

// The room loader already verified the PCM bytes. Admission stays entirely
// in memory, including when the Rune controls evaluate it every frame.
#[cfg(debug_assertions)]
fn matches_backing(
    edit: &Edit,
    run: &ShowRun,
    hash: &str,
    samples: usize,
    offsets: &BTreeMap<String, u32>,
) -> bool {
    use producer_production_contract::editorial::Clip;
    let [clip] = edit.clips.as_slice() else { return false };
    let Some(asset) = edit.assets.get(&clip.asset) else { return false };
    let frames = run.duration();
    if edit.fps != 30 || frames.checked_mul(1600) != Some(samples as u64)
        || asset.hash != hash || asset.frames != frames || asset.video || !edit.audible(clip)
        || run.segments.len() != offsets.len()
    {
        return false;
    }
    let mut start = 0;
    for block in &run.segments {
        if offsets.get(&block.segment).copied().map(u64::from) != Some(start) {
            return false;
        }
        start += block.duration;
    }
    *clip == Clip {
        id: "show-backing".into(),
        asset: clip.asset.clone(),
        lane: -1,
        duration: frames,
        ..Clip::default()
    }
}

// IPC rehearsals use the persisted tab and the same eligibility check as
// Set Controls. Loading without attach avoids jobs, indexing and autosaves.
#[cfg(debug_assertions)]
pub(crate) fn saved_program_command(
    root: &Path,
    snapshot: &Snapshot,
    show: &str,
) -> Result<crate::engine::RoomCommand> {
    use anyhow::Context;
    let (edit, paths, meta) = storage::load_project(root)?.context("Missing show timeline")?;
    let mut n = Session::default();
    n.visible = true;
    n.edit = Arc::new(edit);
    n.paths = Arc::new(paths);
    n.set_project(Some(meta.context("Missing show project")?));
    let run = n.program_candidate(snapshot, show)
        .context("The saved timeline is incompatible with the mounted show or its backing")?;
    Ok(run.command(0, false, true))
}

impl Session {
    pub(crate) fn program_candidate(
        &self,
        s: &Snapshot,
        show: &str,
    ) -> Option<crate::engine::program_run::ProgramRun> {
        if !self.visible
            || self.source_preview()
            || self.review.is_some()
            || !self.edit.titles.is_empty()
        {
            return None;
        }
        let run = self
            .edit
            .show_run
            .as_ref()
            .filter(|r| r.show == show && Some(&r.set) == s.project.mounted_set.as_ref())?;
        #[cfg(debug_assertions)]
        let playable = match s.show_music.as_deref().filter(|b| b.show == run.show && b.set == run.set) {
            Some(b) => matches_backing(&self.edit, run, &b.hash, b.samples, &b.offsets),
            None => self.edit.clips.is_empty(),
        };
        #[cfg(not(debug_assertions))]
        let playable = self.edit.clips.is_empty();
        if !playable {
            return None;
        }
        let link = crate::engine::program_run::ProgramRun {
            tab: self.timeline_id().to_owned(),
            run: Arc::new(run.clone()),
            fps: self.edit.fps,
            index: 0,
            schedules: None,
        };
        link.compatible(&s.project).then_some(link)
    }

    fn program_frame(&mut self, s: &Snapshot) -> Option<u64> {
        let run = self.edit.show_run.as_ref()?;
        let (show, segment) = s
            .program_segment
            .as_ref()
            .or(s.project.playing_segment.as_ref())?;
        if s.program_kind != "show"
            || show != &run.show
            || s.project.mounted_set.as_ref() != Some(&run.set)
        {
            return None;
        }
        let index = if let Some(link) = &s.program_run {
            if link.tab != self.timeline_id()
                || self.edit.fps != link.fps
                || link.run.as_ref() != run
            {
                return None;
            }
            link.index
        } else {
            // A traditional rundown has no occurrence IDs. Only follow an
            // unambiguous original, never guess which repeat is on air.
            let parts = &s.project.production.shows.get(show)?.segments;
            if parts.len() != run.segments.len()
                || !parts
                    .iter()
                    .zip(&run.segments)
                    .all(|(part, b)| part.id == b.segment)
            {
                return None;
            }
            parts.iter().position(|p| &p.id == segment)?
        };
        let block = run.segments.get(index).filter(|b| &b.segment == segment)?;
        let graph = self.show_picture.graph(&self.edit);
        let start = graph.start(index)?;
        let local = graph.frame_from_seconds(s.program_position);
        let end = if index + 1 == run.segments.len() {
            block.duration
        } else {
            block.duration - 1
        };
        Some(start + local.min(end))
    }

    pub(crate) fn follow_program(&mut self, s: &Snapshot, visible: bool) -> bool {
        let was = self.program_follow;
        self.program_follow = false;
        let Some(frame) = self.program_frame(s).filter(|_| {
            visible
                && self.review.is_none()
                && !self.source_preview()
                && !self.voice.active()
                && !self.capture.running
        }) else {
            self.program_seen = None;
            return was;
        };
        let old = self
            .program_seen
            .replace((s.program_revision, s.program_playing));
        // Starting or taking a show brings Program into view. An explicit
        // private seek stays private, including through automatic cuts.
        let started = s.program_playing && old.is_none_or(|(_, playing)| !playing);
        if self.private() && !started {
            return was;
        }
        if !was && !started && !s.program_playing && old.is_none() {
            return false;
        }
        if started || self.playing {
            self.refresh();
            self.timeline = false;
        }
        self.program_follow = true;
        let changed = self.position != frame || !was || started;
        self.position = frame;
        changed
    }
}

// Opt-in offline check run only from the isolated Dev panel harness.
#[cfg(all(debug_assertions, target_os = "macos"))]
pub(crate) fn verify_follow(h: &Arc<Handle>) -> anyhow::Result<Vec<u64>> {
    let mut n = Session::default();
    n.attach(&h.root);
    let s = h.snapshot();
    anyhow::ensure!(
        s.project.room == "aic-follow-probe" && !s.recording && !s.take.busy(),
        "Expected isolated probe"
    );
    n.visible = true;
    n.monitor(true);
    n.seek(3591);
    let link = n
        .program_candidate(&s, "attention-is-currency")
        .ok_or_else(|| anyhow::anyhow!("Missing demo"))?;
    let send = |command| -> anyhow::Result<()> {
        let answer = h.request(command)?;
        anyhow::ensure!(answer["ok"] == true, "Command failed: {}", answer["error"]);
        Ok(())
    };
    let mut trace = Vec::new();
    let mut read = |n: &mut Session, index, playing, min: u64| -> anyhow::Result<u64> {
        let deadline = Instant::now() + Duration::from_secs(36);
        loop {
            let snap = h.snapshot();
            n.tick(h.clone(), &snap);
            if snap.program_run.as_ref().is_some_and(|r| r.index == index)
                && snap.program_playing == playing
                && n.program_follow
                && !n.private()
                && n.position >= min
            {
                trace.push(n.position);
                return Ok(n.position);
            }
            anyhow::ensure!(
                Instant::now() < deadline,
                "Expected {index} playing={playing}, actual {:?} frame {} {:?}",
                snap.program_segment,
                n.position,
                snap.error
            );
            std::thread::sleep(Duration::from_millis(33));
        }
    };
    let toggle = |playing| crate::engine::RoomCommand::ShowPlayback {
        show: link.run.show.clone(),
        segment: link.run.segments[0].segment.clone(),
        playing,
    };
    send(link.command(0, false, true))?;
    let first = read(&mut n, 0, true, 5)?;
    anyhow::ensure!(first < 900, "Wrong starting block");
    send(toggle(false))?;
    std::thread::sleep(Duration::from_millis(350));
    let held = read(&mut n, 0, false, 0)?;
    std::thread::sleep(Duration::from_millis(450));
    anyhow::ensure!(held == read(&mut n, 0, false, 0)?, "Pause drift");
    send(toggle(true))?;
    read(&mut n, 0, true, held + 6)?;
    read(&mut n, 1, true, 901)?;
    send(link.command(5, false, false))?;
    read(&mut n, 5, true, 4501)?;
    send(link.command(0, false, true))?;
    anyhow::ensure!(read(&mut n, 0, true, 1)? < 900, "Restart failed");
    send(toggle(false))?;
    Ok(trace)
}

#[cfg(all(debug_assertions, test))]
#[test]
fn program_backing_requires_exact_timing_and_unmodified_audio() {
    use producer_production_contract::editorial::Clip;
    let hash = "a".repeat(64);
    let mut edit = Edit::default();
    let id = "media-track".to_string();
    edit.assets.insert(id.clone(), Asset {
        id: id.clone(),
        hash: hash.clone(),
        frames: 711,
        audio: true,
        name: "Backing".into(),
        ..Default::default()
    });
    edit.clips.push(Clip {
        id: "show-backing".into(),
        asset: id,
        lane: -1,
        duration: 711,
        ..Default::default()
    });
    let mut run = ShowRun {
        show: "demo".into(),
        set: "stage".into(),
        segments: [("start", 90), ("finish", 621)].into_iter().map(|(name, duration)| ShowBlock {
            segment: name.into(),
            occurrence: name.into(),
            duration,
            cues: BTreeMap::new(),
        }).collect(),
    };
    let offsets = BTreeMap::from([("start".into(), 0), ("finish".into(), 90)]);
    let check = |e: &Edit, r: &ShowRun| matches_backing(e, r, &hash, 711 * 1600, &offsets);
    assert!(check(&edit, &run));
    assert!(!matches_backing(&edit, &run, &hash, 711 * 1600 - 1, &offsets));
    assert!(!matches_backing(&edit, &run, &"b".repeat(64), 711 * 1600, &offsets));
    run.segments[0].duration += 1;
    run.segments[1].duration -= 1;
    assert!(!check(&edit, &run));
    run.segments[0].duration -= 1;
    run.segments[1].duration += 1;
    edit.lanes.entry(-1).or_default().muted = true;
    assert!(!check(&edit, &run));
    edit.lanes.clear();
    edit.clips[0].gain_db = -6.;
    assert!(!check(&edit, &run));
    edit.clips[0].gain_db = 0.;
    edit.clips[0].source_in = 2;
    assert!(!check(&edit, &run));
    edit.clips[0].source_in = 0;
    edit.clips.push(edit.clips[0].clone());
    assert!(!check(&edit, &run));
    edit.clips.clear();
    assert!(!check(&edit, &run));
}
