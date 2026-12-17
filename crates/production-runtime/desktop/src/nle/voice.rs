// Private timeline capture. Never route the program bus or music into this input.
use super::*;
use producer_production_contract::editorial::put_key;
use std::{
    io::{Read, Write},
    process::{Child, Command, Stdio},
    sync::atomic::AtomicUsize,
};

#[derive(Default)]
pub(crate) struct Recorder {
    take: Option<Take>,
    pub(crate) dry: bool,
    pub(crate) transcribe: bool,
}
struct Take {
    child: Child,
    tab: String,
    at: u64,
    fps: u32,
    path: PathBuf,
    bytes: Arc<AtomicUsize>,
    peaks: Arc<std::sync::Mutex<Vec<u16>>>,
    lane: i32,
    ready: Option<Instant>,
    stop: bool,
    done: mpsc::Receiver<anyhow::Result<Asset>>,
}
impl Drop for Take {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Recorder {
    pub(super) fn configured() -> Self {
        Self {
            transcribe: std::env::var_os("PRODUCER_VOICE_ADAPTER").is_some()
                && std::env::var("PRODUCER_VOICE_AUTO").as_deref() == Ok("1"),
            ..Self::default()
        }
    }
    pub(crate) fn active(&self) -> bool {
        self.take.is_some()
    }
    pub(crate) fn label(&self) -> String {
        match &self.take {
            None => "Record voice".into(),
            Some(t) if t.stop => "Saving…".into(),
            Some(t) if t.ready.is_none() => "Cancel mic…".into(),
            Some(t) => {
                let level = t
                    .peaks
                    .try_lock()
                    .ok()
                    .and_then(|p| p.iter().rev().take(6).max().copied())
                    .unwrap_or(0);
                let db = if level == 0 {
                    "−∞".into()
                } else {
                    format!("{:.0}", 20. * (level as f32 / 32768.).log10())
                };
                format!(
                    "Stop · {:.1}s · {db} dB",
                    t.bytes.load(Ordering::Relaxed) as f64 / 96000.
                )
            }
        }
    }
    pub(crate) fn recording(&self) -> Option<(i32, u64, u64)> {
        let t = self.take.as_ref()?;
        Some((
            t.lane,
            t.at,
            t.at + t.bytes.load(Ordering::Relaxed) as u64 * t.fps as u64 / 96000,
        ))
    }
    pub(crate) fn waveform(&self, bars: usize) -> Vec<f32> {
        let Some(t) = &self.take else { return vec![] };
        let Ok(p) = t.peaks.try_lock() else {
            return vec![];
        };
        if p.is_empty() {
            return vec![];
        }
        (0..bars)
            .map(|i| {
                let lo = i * p.len() / bars;
                let hi = ((i + 1) * p.len() / bars).max(lo + 1);
                (*p[lo..hi].iter().max().unwrap() as f32 / 32768.).sqrt()
            })
            .collect()
    }
}
fn start(root: &Path, tab: String, at: u64, fps: u32) -> anyhow::Result<Take> {
    let dir = root.join("Editorial/Voice");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("Voice-{}.wav", uuid::Uuid::new_v4()));
    let temp = tempfile::NamedTempFile::new_in(&dir)?;
    let mut cmd = Command::new(ffmpeg());
    cmd.args(["-nostdin", "-v", "error"]);
    #[cfg(test)]
    if let Some(input) = std::env::var_os("PRODUCER_TEST_TAKE") {
        cmd.args(["-re", "-i"]).arg(input);
    } else {
        cmd.args(["-f", "avfoundation", "-i", ":default"]);
    }
    #[cfg(not(test))]
    cmd.args(["-f", "avfoundation", "-i", ":default"]);
    let mut child = cmd
        .args([
            "-vn", "-ac", "1", "-ar", "48000", "-t", "600", "-f", "s16le", "pipe:1",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut pipe = child.stdout.take().unwrap();
    let (tx, done) = mpsc::channel();
    let bytes = Arc::new(AtomicUsize::new(0));
    let count = bytes.clone();
    let peak = Arc::new(std::sync::Mutex::new(Vec::<u16>::new()));
    let meter = peak.clone();
    let output = path.clone();
    thread::spawn(move || {
        let result = (|| -> anyhow::Result<Asset> {
            let mut file = temp;
            let mut buf = [0u8; 4096];
            loop {
                let n = pipe.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                file.write_all(&buf[..n])?;
                let peak = buf[..n]
                    .chunks_exact(2)
                    .map(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs())
                    .max()
                    .unwrap_or(0);
                if let Ok(mut p) = meter.lock() {
                    p.push(peak);
                }
                count.fetch_add(n, Ordering::Relaxed);
            }
            anyhow::ensure!(
                count.load(Ordering::Relaxed) > 9600,
                "No voice captured · check default input and microphone permission"
            );
            let ok = Command::new(ffmpeg())
                .args([
                    "-nostdin", "-v", "error", "-f", "s16le", "-ar", "48000", "-ac", "1", "-i",
                ])
                .arg(file.path())
                .args(["-c:a", "pcm_s16le", "-n"])
                .arg(&output)
                .status()?;
            anyhow::ensure!(ok.success(), "Could not save voice WAV");
            storage::probe(&ffmpeg(), &output, fps)
        })();
        let _ = tx.send(result);
    });
    Ok(Take {
        child,
        tab,
        at,
        fps,
        path,
        bytes,
        peaks: peak,
        lane: -2,
        ready: None,
        stop: false,
        done,
    })
}
// Voice activity in 50ms blocks. Bridge breath gaps, leave space for the beat.
fn spans(path: &Path, fps: u32) -> Vec<(u64, u64)> {
    let Ok(data) = std::fs::read(path) else {
        return vec![];
    };
    let Some(i) = data.windows(4).position(|v| v == b"data") else {
        return vec![];
    };
    let mut spans: Vec<(u64, u64)> = vec![];
    for (n, chunk) in data[(i + 8).min(data.len())..].chunks(4800).enumerate() {
        let energy = chunk
            .chunks_exact(2)
            .map(|p| f64::from(i16::from_le_bytes([p[0], p[1]])).powi(2))
            .sum::<f64>();
        if energy < 2400. * 320. * 320. {
            continue;
        }
        let f = fps as u64;
        let a = n as u64 * f / 20;
        let b = ((n + 1) as u64 * f).div_ceil(20);
        if let Some(last) = spans.last_mut().filter(|s| a <= s.1 + f / 2) {
            last.1 = b
        } else {
            spans.push((a, b))
        }
    }
    while spans.len() > 14 {
        let j = spans
            .windows(2)
            .enumerate()
            .min_by_key(|(_, w)| w[1].0 - w[0].1)
            .unwrap()
            .0;
        spans[j].1 = spans.remove(j + 1).1;
    }
    spans
}
fn place(
    doc: &Edit,
    asset: &Asset,
    at: u64,
    voice: &[(u64, u64)],
) -> std::result::Result<(Edit, String, i32), String> {
    let lane = (-8..=-2)
        .rev()
        .find(|&l| {
            !doc.lane(l).locked
                && !doc.lane(l).muted
                && !doc
                    .clips
                    .iter()
                    .any(|c| c.lane == l && c.start < at + asset.frames && c.end() > at)
        })
        .ok_or("No free voice lane")?;
    let mut edit = doc.clone();
    edit.assets.insert(asset.id.clone(), asset.clone());
    let id = format!("vo-{}", uuid::Uuid::new_v4().simple());
    let mut ops = vec![Op::Insert {
        asset: asset.id.clone(),
        id: id.clone(),
        start: at,
        source_in: 0,
        duration: asset.frames,
        lane,
    }];
    for c in doc
        .clips
        .iter()
        .filter(|c| c.lane == -1 && !c.muted && !doc.lane(-1).locked)
    {
        let mut tr = c.transform.clone();
        if tr.keys.iter().any(|k| k.property == "gainDb") || tr.keys.len() + voice.len() * 4 > 64 {
            continue;
        }
        for &(a, b) in voice {
            let lo = (at + a).max(c.start);
            let hi = (at + b).min(c.end());
            if hi <= lo {
                continue;
            }
            let mut point =
                |t: u64, g: f64| put_key(&mut tr.keys, "gainDb", c.source_in + t - c.start, g);
            let gain = c.gain_db;
            let down = (gain - 14.).max(-96.);
            if lo > c.start {
                point(
                    lo.saturating_sub((doc.fps as u64 / 10).max(1)).max(c.start),
                    gain,
                )
            }
            point(lo, down);
            point(hi - 1, down);
            if hi < c.end() {
                point((hi + doc.fps as u64 / 3).min(c.end() - 1), gain)
            }
        }
        if tr != c.transform {
            ops.push(Op::Transform {
                id: c.id.clone(),
                value: tr,
            });
        }
    }
    Ok((edit.apply(edit.revision, &ops)?, id, lane))
}
impl Session {
    pub(crate) fn voice_button(&mut self) {
        if let Some(t) = self.voice.take.as_mut() {
            t.stop = true;
            let _ = t.child.kill();
            self.refresh();
            return;
        }
        if self.read_only || self.review.is_some() || self.source_preview() {
            self.status = "Open an editable timeline".into();
            return;
        }
        self.refresh();
        self.focus_timeline();
        match start(
            &self.root,
            self.timeline_id().into(),
            self.position,
            self.edit.fps,
        ) {
            Ok(mut t) => {
                t.lane = (-8..=-2)
                    .rev()
                    .find(|&l| {
                        !self.edit.lane(l).locked
                            && !self.edit.lane(l).muted
                            && !self
                                .edit
                                .clips
                                .iter()
                                .any(|c| c.lane == l && c.end() > t.at)
                    })
                    .unwrap_or(-2);
                self.voice.take = Some(t);
                self.status = "Opening default microphone · use headphones".into()
            }
            Err(e) => self.status = e.to_string(),
        }
    }
    pub(super) fn poll_voice(&mut self) -> bool {
        let tab = self.timeline_id();
        if self.voice.take.as_ref().is_some_and(|t| {
            !t.stop && (t.tab != tab || self.review.is_some() || self.source_preview())
        }) {
            self.voice_button();
        }
        let Some(t) = self.voice.take.as_mut() else {
            return false;
        };
        let mut play = false;
        if !t.stop && t.ready.is_none() && t.bytes.load(Ordering::Relaxed) > 0 {
            t.ready = Some(Instant::now());
            self.status = "Recording voice · default microphone".into();
            play = t.at < self.edit.duration();
        }
        let result = t.done.try_recv();
        if play {
            self.position = t.at;
            self.toggle_play();
        }
        let result = match result {
            Ok(v) => v,
            Err(mpsc::TryRecvError::Empty) => return true,
            _ => Err(anyhow::anyhow!("Voice recorder stopped")),
        };
        let take = self.voice.take.take().unwrap();
        self.refresh();
        let asset = match result {
            Ok(a) => a,
            Err(e) => {
                self.status = e.to_string();
                return true;
            }
        };
        if self.timeline_id() != take.tab
            || self.edit.fps != take.fps
            || self.read_only
            || self.review.is_some()
        {
            self.status = format!("Timeline changed · take saved in {}", take.path.display());
            return true;
        }
        let voice = if self.voice.dry {
            vec![]
        } else {
            spans(&take.path, take.fps)
        };
        let (next, id, lane) = match place(&self.edit, &asset, take.at, &voice) {
            Ok(v) => v,
            Err(e) => {
                self.status = format!("{e} · saved in {}", take.path.display());
                return true;
            }
        };
        self.remember();
        Arc::make_mut(&mut self.paths).insert(asset.id.clone(), take.path.clone());
        self.edit = Arc::new(next);
        self.selected = Some(id);
        self.position = take.at;
        self.ui.audio_tracks = self.ui.audio_tracks.max(-lane);
        self.changed();
        let epoch = self.epoch.load(Ordering::Acquire);
        self.job(Job::Analyze(
            epoch,
            take.path.clone(),
            asset.clone(),
            take.fps,
        ));
        self.status = format!("Voice on A{} · Undo to retake", -lane);
        if self.voice.transcribe {
            if let Some(adapter) = std::env::var_os("PRODUCER_VOICE_ADAPTER") {
                self.status = "Voice saved · transcribing…".into();
                let tx = self.tx.clone();
                let state = Arc::downgrade(&self.epoch);
                let path = take.path.clone();
                let fps = take.fps;
                let dir = self
                    .root
                    .join("Editorial/Cache")
                    .join(format!("{}-{fps}", asset.hash));
                thread::spawn(move || {
                    let _ = std::fs::create_dir_all(&dir);
                    let active = || {
                        state
                            .upgrade()
                            .is_some_and(|v| v.load(Ordering::Acquire) == epoch)
                    };
                    let data = match analysis::transcript(
                        &ffmpeg(),
                        &path,
                        &dir,
                        asset.frames,
                        fps,
                        Some(Path::new(&adapter)),
                        &active,
                    ) {
                        Ok(Some(w)) if !w.is_empty() => analysis::Analysis::Words(w),
                        _ => analysis::Analysis::Notice(
                            "Voice saved · transcription unavailable".into(),
                        ),
                    };
                    if active() {
                        let _ = tx.send(Message::Data(epoch, asset.id, data));
                    }
                });
            }
        }
        true
    }
}

#[cfg(test)]
#[test]
#[ignore = "requires a private fixture and a synthetic test take"]
fn voice_round_trip() -> anyhow::Result<()> {
    let root = PathBuf::from(std::env::var_os("VOICE_FIXTURE").unwrap());
    assert!(std::env::var_os("PRODUCER_TEST_TAKE").is_some());
    let (edit, paths, meta) = storage::load_project(&root)?.unwrap();
    let mut session = Session::default();
    session.root = root.clone();
    session.edit = Arc::new(edit.clone());
    session.paths = Arc::new(paths);
    session.position = 24;
    session.voice.transcribe = true;
    session.voice_button();
    let deadline = Instant::now() + Duration::from_secs(55);
    let mut saw_signal = false;
    while session.voice.active() && Instant::now() < deadline {
        if let Some((lane, start, end)) = session.voice.recording() {
            assert_eq!((lane, start), (-2, 24));
            saw_signal |= end > start && session.voice.waveform(64).iter().any(|v| *v > 0.);
        }
        thread::sleep(Duration::from_millis(25));
        session.poll_voice();
    }
    assert!(saw_signal, "missing waveform");
    assert_eq!(
        session.edit.clips.len(),
        edit.clips.len() + 1,
        "{}",
        session.status
    );
    while Instant::now() < deadline {
        session.pump_import();
        if session.status == "Transcript ready" {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    let c = session.edit.clips.iter().find(|c| c.lane == -2).unwrap();
    assert_eq!(c.start, 24);
    let words = &session.edit.assets[&c.asset].words;
    assert!(!words.is_empty(), "{}", session.status);
    let music = session.edit.clips.iter().find(|c| c.lane == -1).unwrap();
    assert!(music
        .transform
        .keys
        .iter()
        .any(|k| k.property == "gainDb" && k.value == -14.));
    println!(
        "Voice {} frames, {} words, music {:?}",
        c.duration,
        words.len(),
        music.transform.keys
    );
    storage::save_project(&root, &session.edit, &session.paths, meta)?;
    let mix = render::command(
        &session.edit,
        &session.paths,
        0,
        session.edit.duration(),
        render::Target::Audio,
    )?
    .output()?;
    anyhow::ensure!(mix.status.success() && !mix.stdout.is_empty(), "mix failed");
    std::fs::write(root.join("mix.pcm"), mix.stdout)?;
    session.undo();
    assert_eq!(session.edit.clips, edit.clips);
    Ok(())
}
