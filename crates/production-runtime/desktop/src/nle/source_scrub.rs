//! One local decoder for both Windows monitors. Never used for delivery.
//! The child retains its demuxer, decoded GOP tail and scaling contexts across
//! pointer events. Stop, cancellation and a stuck decoder all close its pipes.
use super::*;
use std::{io::Write, process::Command};

type Packet = Vec<(usize, Arc<[u8]>)>;
struct Request {
    line: Vec<u8>,
    views: Vec<(usize, usize)>,
    reply: mpsc::SyncSender<Option<Packet>>,
}

struct Worker {
    tx: mpsc::SyncSender<Request>,
    _child: decoder::Process,
}

impl Worker {
    fn start() -> Option<Self> {
        let exe = ffmpeg().parent()?.join("rtc/producer-rtc.exe");
        let mut cmd = Command::new(exe);
        cmd.arg("--timeline-reader")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = decoder::Process::spawn(&mut cmd, &|| true).ok()?;
        let mut input = child.take_stdin()?;
        let mut output = child.take_stdout()?;
        let (tx, rx) = mpsc::sync_channel::<Request>(1);
        thread::Builder::new()
            .name("Timeline picture pipe".into())
            .spawn(move || {
                let mut magic = [0; 4];
                if output.read_exact(&mut magic).is_err() || magic != *b"PSR1" {
                    return;
                }
                for request in rx {
                    let mut status = [0];
                    if input.write_all(&request.line).is_err()
                        || output.read_exact(&mut status).is_err()
                    {
                        return;
                    }
                    if status[0] == 0 {
                        let _ = request.reply.send(None);
                        continue;
                    }
                    if status[0] != 1 {
                        return;
                    }
                    let mut packet = Vec::new();
                    for (i, bytes) in request.views {
                        let mut data = vec![0; bytes];
                        if output.read_exact(&mut data).is_err() {
                            return;
                        }
                        packet.push((i, Arc::from(data)));
                    }
                    let _ = request.reply.send(Some(packet));
                }
            })
            .ok()?;
        Some(Self { tx, _child: child })
    }
}

#[derive(Default)]
pub(super) struct Reader {
    worker: Option<Worker>,
    retry: Option<Instant>,
}

fn shot(edit: &Edit, at: u64) -> Option<(&str, u64)> {
    if edit.titles.iter().any(|t| t.start <= at && at < t.end()) {
        return None;
    }
    let mut visible = edit.clips.iter().filter(|c| {
        edit.visible(c) && c.picture_start() <= at && at < c.end() + render::tail(edit, c)
    });
    let c = visible.next()?;
    if visible.next().is_some()
        || at < c.start + c.video_in
        || at >= c.end().saturating_sub(c.video_out)
        || c.transition
            .as_ref()
            .is_some_and(|t| at < c.start + t.frames)
        || c.crop != Default::default()
        || c.portrait.is_some()
        || c.grade != Default::default()
        || !linear::plain_transform(c)
    {
        return None;
    }
    Some((&c.asset, c.picture_source(at)))
}

// Hint only upcoming camera cuts. Reuse the same plain-shot eligibility as
// foreground requests. A hint never selects the frame sent to a monitor.
fn upcoming<'a>(edit: &Edit, paths: &'a Paths, at: u64, current: &str) -> Vec<(&'a PathBuf, u64)> {
    let horizon = at.saturating_add(30 * u64::from(edit.fps));
    let mut starts = edit
        .clips
        .iter()
        .filter(|c| c.start > at && c.start <= horizon && c.asset != current && edit.visible(c))
        .map(|c| c.start)
        .collect::<Vec<_>>();
    starts.sort_unstable();
    starts.dedup();
    let mut hints = Vec::new();
    for start in starts.into_iter().take(4) {
        let Some((id, tick)) = shot(edit, start) else {
            continue;
        };
        let Some(a) = edit.assets.get(id) else {
            continue;
        };
        if !a.video || u64::from(a.width) * u64::from(a.height) < 3_000_000 {
            continue;
        }
        let Some(file) = paths.get(id) else { continue };
        if id != current && eligible(file) && !hints.iter().any(|&(other, _)| other == file) {
            hints.push((file, tick));
            if hints.len() == 2 {
                break;
            }
        }
    }
    hints
}

fn eligible(path: &std::path::Path) -> bool {
    path.is_absolute()
        && !render::program_fragment(path)
        && matches!(
            path.extension()
                .and_then(|x| x.to_str())
                .map(str::to_ascii_lowercase)
                .as_deref(),
            Some("mp4" | "mov" | "m4v")
        )
        && path.symlink_metadata().is_ok_and(|m| m.is_file())
}

impl Reader {
    pub(super) fn running(&self) -> bool {
        self.worker.is_some()
    }

    pub(super) fn frame(&mut self, job: &Adjustment, active: &impl Fn() -> bool) -> Option<Packet> {
        if job.grading
            || (job.hold && job.update.is_none())
            || job.prepared.is_some()
            || self.retry.is_some_and(|t| Instant::now() < t)
        {
            return None;
        }
        let (edit, paths) = &job.doc;
        let (id, at) = shot(edit, job.at)?;
        let path = paths.get(id)?;
        if !eligible(path) {
            return None;
        }
        let views: Vec<_> = (0..2)
            .filter(|&i| enabled(job.view, i))
            .map(|i| {
                let (w, h) = render::size(i == 1, job.full);
                (i, w * h * 3 / 2)
            })
            .collect();
        let mask = views.iter().fold(0, |m, (i, _)| m | (1 << i));
        let hints = if job.scrub.is_none() && job.full {
            upcoming(edit, paths, job.at, id)
        } else {
            Vec::new()
        };
        let mut line = serde_json::to_vec(&(path, at, edit.fps, mask, job.full, hints)).ok()?;
        line.push(b'\n');
        if self.worker.is_none() {
            self.worker = Worker::start();
            if self.worker.is_none() {
                self.retry = Some(Instant::now() + Duration::from_secs(10));
                return None;
            }
        }
        let (reply, rx) = mpsc::sync_channel(1);
        let deadline = Instant::now() + Duration::from_secs(2);
        match self
            .worker
            .as_ref()?
            .tx
            .try_send(Request { line, views, reply })
        {
            Err(mpsc::TrySendError::Full(_)) => return None,
            Err(mpsc::TrySendError::Disconnected(_)) => (),
            Ok(()) => {
                while Instant::now() < deadline {
                    match rx.recv_timeout(Duration::from_millis(12)) {
                        Ok(packet) => return packet,
                        Err(mpsc::RecvTimeoutError::Timeout) if active() => continue,
                        Err(mpsc::RecvTimeoutError::Timeout) => return None,
                        _ => break,
                    }
                }
            }
        }
        self.worker = None;
        self.retry = Some(Instant::now() + Duration::from_secs(4));
        None
    }
}

// Drive the same mailbox, cache, decoder and pair publication as the UI.
// A detached document is mandatory. Never write to the provided footage.
#[cfg(test)]
#[test]
#[ignore = "Requires a local Windows Motion lab and packaged timeline reader"]
fn original_and_auto_scrub() -> Result<()> {
    let root = PathBuf::from(std::env::var_os("PRODUCER_WINDOWS_TIMELINE_LAB").unwrap());
    anyhow::ensure!(root.join("benchmark-only").is_file());
    let (e, paths, _) = super::super::storage::load_project(&root)?.unwrap();
    let paths = Arc::new(paths);
    let mut p = Player::default();
    p.cache_root = root.join("Editorial/Cache");
    let surfaces = [NativeSurface::new(), NativeSurface::new()];
    for (id, asset) in &e.assets {
        if !asset.video || asset.frames < 300 {
            continue;
        }
        let mut doc = Edit {
            fps: e.fps,
            ..Default::default()
        };
        doc.assets.insert(id.clone(), asset.clone());
        doc.clips
            .push(producer_production_contract::editorial::Clip {
                id: "one".into(),
                asset: id.clone(),
                lane: 1,
                duration: asset.frames,
                ..Default::default()
            });
        let doc = Arc::new(doc);
        for quality in ["Original", "Auto"] {
            p.stop();
            assert!(p.select_quality(quality));
            let before = p.stats.source_skims.load(Ordering::Relaxed);
            for (name, positions) in [
                ("jump", vec![1, 67, 193, 102, 260, 142, 49, 99, 212, 125]),
                ("drag", (126..156).collect()),
                ("reverse", (95..125).rev().collect()),
            ] {
                let mut times = vec![];
                for at in positions {
                    let prev = surfaces.each_ref().map(|s| s.latest().map(|f| f.id));
                    let start = Instant::now();
                    p.skim(&doc, at, CanvasView::Both, &surfaces, &paths);
                    while surfaces
                        .iter()
                        .enumerate()
                        .any(|(i, s)| s.latest().map(|f| f.id) == prev[i])
                    {
                        anyhow::ensure!(
                            start.elapsed() < Duration::from_secs(8),
                            "stalled at {at}"
                        );
                        thread::sleep(Duration::from_millis(1));
                    }
                    times.push(start.elapsed().as_millis());
                    assert_eq!(surfaces[0].latest().unwrap().size, [1920, 1080]);
                    assert_eq!(surfaces[1].latest().unwrap().size, [1080, 1920]);
                    let tier = p.stats.held_proxy.load(Ordering::Relaxed);
                    assert_eq!(tier, if quality == "Original" { 0 } else { 1080 });
                }
                let first = times[0];
                times.sort();
                eprintln!(
                    "{}x{} {quality} {name} first={first}ms median={}ms p95={}ms max={}ms",
                    asset.width,
                    asset.height,
                    times[times.len() / 2],
                    times[(times.len() * 95).div_ceil(100) - 1],
                    times.last().unwrap()
                );
            }
            let handled = p.stats.source_skims.load(Ordering::Relaxed) - before;
            eprintln!("persistent reader served {handled} frames");
            anyhow::ensure!(handled >= 50, "unexpected fallback");
        }
    }
    Ok(())
}

#[test]
fn simple_reader_refuses_composites_and_maps_source_time() {
    use producer_production_contract::editorial::{Clip, Title};
    let mut e = Edit::default();
    e.assets.insert(
        "a".into(),
        Asset {
            id: "a".into(),
            video: true,
            frames: 120,
            ..Default::default()
        },
    );
    e.clips.push(Clip {
        id: "v".into(),
        asset: "a".into(),
        start: 10,
        source_in: 17,
        lane: 1,
        duration: 40,
        video_in: 3,
        video_out: 2,
        ..Default::default()
    });
    assert_eq!(shot(&e, 10), None);
    assert_eq!(shot(&e, 14), Some(("a", 21)));
    assert_eq!(shot(&e, 48), None);
    e.titles.push(Title {
        start: 14,
        duration: 1,
        ..Default::default()
    });
    assert!(shot(&e, 14).is_none());
    assert!(shot(&e, 15).is_some());
    e.clips[0].grade.exposure = 0.25;
    assert!(shot(&e, 15).is_none());
    e.clips[0].grade = Default::default();
    e.clips.push(Clip {
        lane: 2,
        id: "b".into(),
        ..e.clips[0].clone()
    });
    assert!(shot(&e, 15).is_none());
}

#[test]
fn lookahead_obeys_trim_visibility_and_horizon() {
    use producer_production_contract::editorial::Clip;
    let temp = tempfile::tempdir().unwrap();
    let mut paths = Paths::new();
    let mut edit = Edit {
        fps: 30,
        ..Default::default()
    };
    for (i, id) in ["a", "b", "c", "d"].into_iter().enumerate() {
        let file = temp.path().join(format!("{id}.mp4"));
        std::fs::write(&file, []).unwrap();
        paths.insert(id.into(), file);
        edit.assets.insert(
            id.into(),
            Asset {
                id: id.into(),
                frames: 100,
                video: true,
                width: 3840,
                height: 2160,
                ..Default::default()
            },
        );
        edit.clips.push(Clip {
            id: id.into(),
            asset: id.into(),
            lane: 1,
            start: i as u64 * 40,
            source_in: 17,
            duration: 40,
            ..Default::default()
        });
    }
    assert_eq!(
        upcoming(&edit, &paths, 0, "a"),
        vec![(&paths["b"], 17), (&paths["c"], 17)]
    );
    edit.clips[1].grade.exposure = 0.5;
    edit.clips[2].start = 1000;
    assert_eq!(upcoming(&edit, &paths, 0, "a"), vec![(&paths["d"], 17)]);
}
