//! One bounded reader per active scrub, shared by both orientations.
//! Only a single opaque shot with our own all-I copy qualifies. Layering,
//! fades, transitions, titles, held frames and camera originals use the
//! canonical compositor. We reuse its picture filters even here.
use super::*;
use std::{process::Command, sync::atomic::AtomicBool};

type Packet = Vec<(usize, Arc<[u8]>)>;

#[derive(Default)]
pub(super) struct Readers {
    previous: Option<(u64, u64)>,
    active: Option<Reader>,
}

struct Reader {
    generation: u64,
    document: Document,
    view: CanvasView,
    next: u64,
    stop: u64,
    cancel: Arc<AtomicBool>,
    inbox: mpsc::Receiver<Packet>,
    // Keep a small trailing window for reverse drags. Each packet is
    // 1.5 MiB (compact dual), or up to 6 MiB (full dual).
    trailing: VecDeque<(u64, Packet)>,
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

impl Readers {
    pub(super) fn release(&mut self) {
        *self = Self::default();
    }

    pub(super) fn frame(
        &mut self,
        job: &Adjustment,
        token: &Arc<AtomicU64>,
        stats: &Stats,
    ) -> Option<Packet> {
        // Windows permits a single shared decode of a held HD proxy. Original
        // footage, grading and layered shots retain the delivery compositor.
        if (job.hold && (!cfg!(windows) || job.prepared.is_some() || job.grading))
            || (job.prepared.is_none() && job.intra.is_empty()) {
            self.release();
            return None;
        }
        let last = self.previous.replace((job.token, job.at));
        let previous = last.filter(|(id, _)| *id == job.token).map(|(_, at)| at);
        if let Some(reader) = &mut self.active {
            if reader.generation == job.token
                && reader.view == job.view
                && Arc::ptr_eq(&reader.document.0, &job.doc.0)
                && (Arc::ptr_eq(&reader.document.1, &job.doc.1)
                    || (cfg!(windows) && reader.document.1 == job.doc.1))
            {
                if let Some(data) = reader.take(job.at, job.full, token) {
                    stats.prefetch_hits.fetch_add(1, Ordering::Relaxed);
                    return Some(data);
                }
            }
        }
        self.active = None;
        if token.load(Ordering::Acquire) != job.token {
            return None;
        }
        let (start, count) = if job.hold {(job.at,1)} else {window(job.at, previous, job.doc.0.fps, job.full)};
        // Isolated jumps can use separate filter workers for lower first-picture
        // latency. Steady drags retain a single shared decoder and packet queue.
        if !cfg!(windows) && count == 1 && matches!(job.view, CanvasView::Both) {
            let (left, _) = request(job, start, 1, CanvasView::Landscape)?;
            let (right, _) = request(job, start, 1, CanvasView::Vertical)?;
            let launched = Instant::now();
            let single = |mut cmd: Command, i| -> Option<_> {
                let active = || {
                    token.load(Ordering::Acquire) == job.token
                        && launched.elapsed() < Duration::from_secs(12)
                };
                let (w, h) = render::size(i == 1, job.full);
                let mut data = vec![0; w * h * 3 / 2];
                stream(&mut cmd, None, &active, |pipe| {
                    pipe.read_exact(&mut data)?;
                    Ok(())
                })
                .ok()?;
                Some((i, Arc::from(data)))
            };
            return thread::scope(|scope| {
                let other = scope.spawn(|| single(right, 1));
                Some(vec![single(left, 0)?, other.join().ok()??])
            });
        }
        let (cmd, (begin, end)) =
            request(job, start, count, job.view).or_else(|| request(job, job.at, 1, job.view))?;
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let generation = job.token;
        let current = token.clone();
        let view = job.view;
        let full = job.full;
        let (out, inbox) = mpsc::sync_channel(if full { 1 } else { 3 });
        thread::Builder::new()
            .name("timeline skim".into())
            .spawn(move || {
                let mut cmd = cmd;
                let launched = Instant::now();
                let active = || {
                    !flag.load(Ordering::Acquire)
                        && current.load(Ordering::Acquire) == generation
                        && launched.elapsed() < Duration::from_secs(12)
                };
                let _ = stream(&mut cmd, None, &active, |pipe| {
                    for _ in begin..end {
                        let mut packet = Vec::with_capacity(2);
                        // FFmpeg interleaves the two rawvideo streams by PTS,
                        // then by stream index. Both use the same rate and
                        // duration, with one output packet per mapped view.
                        for i in (0..2).filter(|&i| enabled(view, i)) {
                            let (w, h) = render::size(i == 1, full);
                            let mut data = vec![0; w * h * 3 / 2];
                            pipe.read_exact(&mut data)?;
                            packet.push((i, data.into()));
                        }
                        if !active() || out.send(packet).is_err() {
                            break;
                        }
                    }
                    Ok(())
                });
            })
            .ok()?;
        let mut reader = Reader {
            generation,
            document: job.doc.clone(),
            view,
            next: begin,
            stop: end,
            cancel,
            inbox,
            trailing: VecDeque::new(),
        };
        let result = reader.take(job.at, full, token)?;
        if end > begin + 1 {
            self.active = Some(reader);
        }
        Some(result)
    }
}

impl Reader {
    fn take(&mut self, at: u64, full: bool, token: &AtomicU64) -> Option<Packet> {
        if at < self.next {
            return self
                .trailing
                .iter()
                .find(|(pos, _)| *pos == at)
                .map(|(_, p)| p.clone());
        }
        // Never decode a long prefix to service a jump.
        if at >= self.stop || at - self.next > if full { 3 } else { 7 } {
            return None;
        }
        while token.load(Ordering::Acquire) == self.generation {
            let packet = match self.inbox.recv_timeout(Duration::from_millis(5)) {
                Ok(packet) => packet,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => return None,
            };
            let pos = self.next;
            self.next += 1;
            if pos == at {
                return Some(packet);
            }
            self.trailing.push_back((pos, packet));
            if self.trailing.len() > if full { 2 } else { 6 } {
                self.trailing.pop_front();
            }
        }
        None
    }
}

// Random jumps need just one frame. Once movement is established, keep
// decoding ahead on the same graph. For reverse input, decode a short GOP
// ending on the request and let the trailing window answer subsequent moves.
fn window(at: u64, previous: Option<u64>, fps: u32, full: bool) -> (u64, u64) {
    let limit = if full { 3 } else { 7 };
    match previous {
        Some(last) if at > last && at - last <= limit => (at, u64::from(fps)),
        Some(last) if at < last && last - at <= limit => {
            let start = at.saturating_sub(if full { 2 } else { 5 });
            (start, at - start + 1)
        }
        _ => (at, 1),
    }
}

fn request(
    job: &Adjustment,
    start: u64,
    count: u64,
    view: CanvasView,
) -> Option<(Command, (u64, u64))> {
    let (edit, paths) = &job.doc;
    if let Some(ready) = &job.prepared {
        let end = (start + count).min(edit.duration());
        if !job.full || job.at >= end {
            return None;
        }
        return Some((ready.scrub_command(view, start, end - start), (start, end)));
    }
    let mut visible = edit
        .clips
        .iter()
        .filter(|c| c.start <= start && c.end() > start && edit.visible(c));
    let projected = render::picture_clip(visible.next()?);
    let c = projected.as_ref();
    let local = start - c.start;
    if visible.next().is_some()
        || !job.intra.contains(&c.asset)
        || !linear::plain_transform(c)
        || c.transition.as_ref().is_some_and(|t| local < t.frames)
        || local < c.video_in
    {
        return None;
    }
    // Don't abandon persistent decoding for a whole clip simply because
    // its first or final few frames require the unrestricted compositor.
    let mut end = (start + count).min(c.end().saturating_sub(c.video_out));
    for other in edit
        .clips
        .iter()
        .filter(|other| other.id != c.id && edit.visible(other))
    {
        if other.picture_start() <= start && other.end() + render::tail(edit, other) > start {
            return None;
        }
        if other.picture_start() > start {
            end = end.min(other.picture_start());
        }
    }
    for t in &edit.titles {
        if t.start <= start && t.end() > start {
            return None;
        }
        if t.start > start {
            end = end.min(t.start);
        }
    }
    if job.at >= end {
        return None;
    }
    let file = paths.get(&c.asset)?;
    if !file.is_absolute()
        || !file.symlink_metadata().ok()?.is_file()
        || crate::nle::storage::still_codec(file).is_some()
    {
        return None;
    }
    let frames = end - start;
    let source = c.source_in + local;
    let fps = edit.fps;
    let seconds = |n| format!("{:.9}", n as f64 / fps as f64);
    let mut cmd = Command::new(ffmpeg());
    // CFR copies only. Every frame has a timestamp on the exact edit
    // timebase and is independently decodable. Original files always
    // retain the reference graph's preroll for variable-rate material.
    cmd.args([
        "-nostdin",
        "-v",
        "error",
        "-copyts",
        "-start_at_zero",
        "-filter_complex_threads",
        if job.full { "4" } else { "2" },
        "-protocol_whitelist",
        "file,pipe",
        "-threads",
        "1",
        "-ss",
        &seconds(source),
        "-t",
        &seconds(frames + 3),
        "-i",
    ])
    .arg(file);
    let both = matches!(view, CanvasView::Both);
    let mut graph = if both {
        "[0:V:0]split=2[s0][s1];".to_owned()
    } else {
        String::new()
    };
    for i in (0..2).filter(|&i| enabled(view, i)) {
        let (w, h) = render::size(i == 1, job.full);
        let source_label = if both {
            format!("s{i}")
        } else {
            "0:V:0".to_owned()
        };
        let filter = render::picture(
            c,
            i == 1,
            w,
            h,
            fps,
            local,
            0,
            frames,
            source,
            None,
            None,
            false,
        );
        graph.push_str(&format!("[{source_label}]{filter},format=nv12[out{i}];"));
    }
    graph.pop();
    cmd.arg("-filter_complex").arg(graph);
    for i in (0..2).filter(|&i| enabled(view, i)) {
        cmd.arg("-map").arg(format!("[out{i}]"));
    }
    cmd.args([
        "-an",
        "-threads",
        "1",
        "-t",
        &seconds(frames),
        "-pix_fmt",
        "nv12",
        "-f",
        "rawvideo",
        "pipe:1",
    ]);
    Some((cmd, (start, end)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrub_prediction_limits_cost_on_discontinuous_and_reverse_motion() {
        assert_eq!(window(32, None, 30, false), (32, 1));
        assert_eq!(window(42, Some(32), 30, false), (42, 1));
        assert_eq!(window(35, Some(32), 30, false), (35, 30));
        assert_eq!(window(30, Some(32), 30, false), (25, 6));
        assert_eq!(window(30, Some(32), 30, true), (28, 3));
        assert_eq!(window(1, Some(2), 30, true), (0, 2));
    }

    #[test]
    #[ignore = "requires packaged ffmpeg via LIVE_TEST_FFMPEG"]
    fn shared_reader_matches_both_compositor_views_after_reversals() -> Result<()> {
        use producer_production_contract::editorial::{Clip, Crop, Grade};
        let temp = tempfile::tempdir()?;
        let path = temp.path().join(analysis::proxy_cache::INTRA_FILE);
        let ok = Command::new(ffmpeg())
            .args([
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=960x540:rate=30:duration=1.5",
                "-c:v",
                "mpeg4",
                "-g",
                "1",
                "-bf",
                "0",
                "-q:v",
                "7",
                "-threads",
                "2",
            ])
            .arg(&path)
            .status()?;
        assert!(ok.success());
        let mut edit = Edit::default();
        edit.assets.insert(
            "asset".into(),
            Asset {
                id: "asset".into(),
                video: true,
                width: 960,
                height: 540,
                frames: 45,
                ..Default::default()
            },
        );
        edit.clips.push(Clip {
            id: "camera".into(),
            asset: "asset".into(),
            lane: 1,
            duration: 36,
            source_in: 7,
            portrait: Some(Crop {
                x: 0.3,
                w: 0.4,
                ..Default::default()
            }),
            grade: Grade {
                contrast: 0.05,
                saturation: 0.08,
                warmth: 0.025,
                shadows: [0.12, -0.046, -0.072],
                ..Default::default()
            },
            ..Default::default()
        });
        edit.clips[0].transform.pan = 0.25;
        let token = Arc::new(AtomicU64::new(42));
        let mut job = Adjustment {
            #[cfg(windows)] piece: None,
            indexed_hold: false,
            #[cfg(windows)]
            scrub: None,
            display: None,
            direct:None,
            token: 42,
            prepared: None,
            at: 0,
            doc: (
                Arc::new(edit),
                Arc::new(Paths::from([("asset".into(), path)])),
            ),
            intra: Arc::new(Intra::from(["asset".into()])),
            full: false,
            hold: false,
            grading: false,
            view: CanvasView::Both,
            surfaces: [NativeSurface::new(), NativeSurface::new()],
            update: None,
            requested: Instant::now(),
        };
        let mut readers = Readers::default();
        let stats = Stats::default();
        for at in [0, 1, 2, 5, 4, 3, 19, 18, 17, 35] {
            job.at = at;
            let packet = readers.frame(&job, &token, &stats).expect("shared probe");
            assert_eq!(packet.len(), 2);
            for (i, bytes) in packet {
                let reference =
                    render_still(&job, i == 1, Target::Picture(i == 1), None, &|| true)?;
                assert!(
                    bytes == reference,
                    "compositor difference at {at} for view {i}"
                );
            }
        }
        assert!(stats.prefetch_hits.load(Ordering::Relaxed) >= 4);
        job.at = 1;
        let edit = Arc::make_mut(&mut job.doc.0);
        edit.clips[0].video_out = 1;
        edit.clips[0].video_in = 2;
        assert!(request(&job, 0, 5, job.view).is_none());
        job.at = 3;
        let (_, range) = request(&job, 3, 35, job.view).expect("opaque interior");
        assert_eq!(range, (3, 35));
        job.at = 35;
        assert!(request(&job, 35, 1, job.view).is_none());
        let edit = Arc::make_mut(&mut job.doc.0);
        edit.clips[0].video_out = 0;
        edit.clips[0].video_in = 0;
        edit.clips[0].transform.opacity = 0.5;
        job.at = 1;
        assert!(request(&job, 0, 5, job.view).is_none());
        Ok(())
    }
}
