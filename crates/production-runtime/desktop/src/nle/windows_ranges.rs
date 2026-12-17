//! Bounded Windows HD lookahead. Jobs render on the timeline's absolute
//! frame clock. Only complete pairs become eligible for the private player.
use super::*;
use sha2::{Digest, Sha256};

const PIECES: usize = 5;
const MAX_BYTES: u64 = 96 * MIB;
const SECONDS: u64 = 3;

fn order(duration: u64, fps: u32, at: u64) -> Vec<(u64, u64)> {
    let step = SECONDS * u64::from(fps.max(1));
    let center = at.min(duration.saturating_sub(1)) / step;
    let mut spans = Vec::new();
    for delta in [0, 1, -1, 2, 3, -2, 4, -3, -4] {
        let Some(n) = center.checked_add_signed(delta) else {
            continue;
        };
        let start = n * step;
        if start < duration {
            spans.push((start, (start + step).min(duration)));
        }
        if spans.len() == PIECES {
            break;
        }
    }
    spans
}

pub(in crate::nle::playback) struct Piece {
    start: u64,
    end: u64,
    media: Option<Media>,
    gpu: bool,
    restored: bool,
}

impl Piece {
    pub(in crate::nle::playback) fn read(
        &self,
        i: usize,
        at: u64,
        y: &mut [u8],
        uv: &mut [u8],
    ) -> bool {
        (self.start..self.end).contains(&at)
            && self.media.as_ref().unwrap().0[i].read(at - self.start, y, uv)
    }
}

// A decoder joins its Media Foundation worker on drop. Release its
// file links only after both readers have stopped, away from the UI.
type Media = ([intra::Decoder; 2], tempfile::TempDir);
impl Drop for Piece {
    fn drop(&mut self) {
        static REAPER: std::sync::OnceLock<mpsc::SyncSender<Media>> = std::sync::OnceLock::new();
        let tx = REAPER.get_or_init(|| {
            let (tx, rx) = mpsc::sync_channel::<Media>(PIECES * 2);
            let _ = thread::Builder::new()
                .name("HD cleanup".into())
                .spawn(move || {
                    for media in rx {
                        drop(media);
                    }
                });
            tx
        });
        if let Some(media) = self.media.take() {
            let _ = tx.try_send(media);
        }
    }
}

struct Work {
    start: u64,
    stop: Arc<AtomicBool>,
    rx: mpsc::Receiver<Result<Arc<Piece>>>,
}
impl Drop for Work {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

#[derive(Default)]
pub(in crate::nle::playback) struct Window {
    scope: Option<Scope>,
    pieces: Vec<Arc<Piece>>,
    work: Option<Work>,
    focus: Option<(u64, Instant)>,
    failed: Vec<u64>,
}

// The same normalization as full HD, scoped to this span. Preserve the
// incoming clip during the outgoing transition, including across boundaries.
fn location(root: &Path, scope: &Scope, start: u64, end: u64) -> Option<PathBuf> {
    let edit = &scope.doc.0;
    let mut subset = (**edit).clone();
    subset
        .clips
        .retain(|c| c.picture_start() < end && c.end() + render::tail(edit, c) > start);
    subset.titles.retain(|t| t.start < end && t.end() > start);
    let mut clipped = scope.clone();
    clipped.doc.0 = Arc::new(subset);
    let key = store::location(root, &clipped)?;
    let mut hash = Sha256::new();
    hash.update(b"windows-private-span-1");
    hash.update(key.file_name()?.as_encoded_bytes());
    hash.update(start.to_le_bytes());
    hash.update(end.to_le_bytes());
    Some(root.join(format!("motion-hd-v1-{:x}", hash.finalize())))
}

fn build_piece(
    root: &Path,
    scope: &Scope,
    proxies: &Paths,
    start: u64,
    end: u64,
    stop: &AtomicBool,
) -> Result<Arc<Piece>> {
    use std::os::windows::process::CommandExt;
    let (edit, paths) = &scope.doc;
    let frames = end - start;
    let active = || !stop.load(Ordering::Acquire);
    ensure!(
        active() && root.is_absolute() && root.symlink_metadata()?.is_dir(),
        "Invalid cache"
    );
    let lock = fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .open(root.join("private-motion.lock"))?;
    let requested = Instant::now();
    while let Err(err) = lock.try_lock() {
        if !active() || requested.elapsed() >= Duration::from_secs(2) {
            return Err(err.into());
        }
        thread::sleep(Duration::from_millis(40));
    }
    let dir = tempfile::Builder::new().prefix(PREFIX).tempdir_in(root)?;
    let key = location(root, scope, start, end).context("Offline media")?;
    let restored = store::restore(&key, dir.path(), scope.view);
    let mut gpu = false;
    let mut video = paths.clone();
    if !restored {
        for c in edit
            .clips
            .iter()
            .filter(|c| c.picture_start() < end && c.end() + render::tail(edit, c) > start)
        {
            if let Some(proxy) = proxies.get(&c.asset).filter(|path| path.is_file()) {
                Arc::make_mut(&mut video).insert(c.asset.clone(), proxy.clone());
            }
        }
        let size = || {
            FILES
                .iter()
                .filter_map(|f| dir.path().join(f).metadata().ok())
                .map(|m| m.len())
                .sum::<u64>()
        };
        let limit = available(root)?.min(MAX_BYTES);
        let live = || {
            active()
                && size() <= limit
                && analysis::proxy_cache::free(root).is_some_and(|n| n > RESERVE)
        };
        ensure!(limit >= 8 * MIB && live(), "Insufficient working space");
        for (i, name) in FILES.iter().enumerate() {
            if !enabled(scope.view, i) {
                continue;
            }
            let dst = dir.path().join(name);
            // Hardware-only MF returns failure on systems without an encoder.
            // Retry into a separate private file, never publish a partial MP4.
            let mut ok = false;
            for hardware in [true, false] {
                ensure!(live(), "Preview canceled");
                let file = if hardware {
                    dir.path().join(format!("gpu-{name}"))
                } else {
                    dst.clone()
                };
                let mut cmd = render::command(
                    edit,
                    &video,
                    start,
                    frames,
                    Target::PreviewCache(i == 1, &file, hardware),
                )?;
                cmd.creation_flags(0x08004000);
                if render::execute(cmd, &live).is_ok()
                    && live()
                    && analysis::proxy_cache::complete(&file).is_some()
                {
                    if hardware {
                        fs::rename(&file, &dst)?;
                        gpu = true;
                    }
                    ok = true;
                    break;
                }
                if hardware {
                    let _ = fs::remove_file(file);
                }
            }
            ensure!(ok, "Windows HD preview segment failed");
        }
        ensure!(
            live() && location(root, scope, start, end).as_ref() == Some(&key),
            "Stale preview"
        );
        let _ = store::publish(&key, dir.path(), scope.view, size());
    }
    let readers: [intra::Decoder; 2] = Default::default();
    for i in 0..2 {
        if enabled(scope.view, i) {
            ensure!(active(), "Preview canceled");
            ensure!(
                readers[i].source(
                    &dir.path().join(FILES[i]),
                    render::size(i == 1, true),
                    frames,
                    edit.fps
                ),
                "HD reader unavailable"
            );
        }
    }
    Ok(Arc::new(Piece {
        start,
        end,
        media: Some((readers, dir)),
        gpu,
        restored,
    }))
}

impl Window {
    pub(in crate::nle::playback) fn snapshot(
        &self,
        edit: &Arc<Edit>,
        paths: &Arc<Paths>,
        view: CanvasView,
    ) -> Vec<Arc<Piece>> {
        if self
            .scope
            .as_ref()
            .is_some_and(|s| s.matches(edit, paths, view))
        {
            self.pieces.clone()
        } else {
            vec![]
        }
    }
    pub(in crate::nle::playback) fn at(
        &self,
        e: &Arc<Edit>,
        view: CanvasView,
        at: u64,
    ) -> Option<Arc<Piece>> {
        let s = self.scope.as_ref()?;
        if !Arc::ptr_eq(&s.doc.0, e) || s.view != view {
            return None;
        }
        self.pieces
            .iter()
            .find(|p| (p.start..p.end).contains(&at))
            .cloned()
    }
}

impl Session {
    pub(in crate::nle) fn windows_lookahead(&mut self, idle: bool) -> bool {
        let usable = self.preview_quality() == "1080p"
            && !self.player.exact_scrub
            && self.player.hd.ready.is_none()
            && !self.root.as_os_str().is_empty()
            && self.edit.duration() > 0;
        if !usable
            || self
                .player
                .hd
                .window
                .scope
                .as_ref()
                .is_some_and(|s| !s.matches(&self.edit, &self.paths, self.view))
        {
            self.player.hd.window = Window::default();
        }
        if !usable {
            return false;
        }
        if self.player.hd.window.scope.is_none() {
            self.player.hd.window.scope = Some(Scope::capture(self));
        }
        let pending = self.player.hd.pending.is_some();
        let w = &mut self.player.hd.window;
        if !idle
            || pending
            || self.player.direct.output_busy.load(Ordering::Acquire)
            || scheduler::pressure() >= 2
        {
            w.work = None;
            w.focus = None;
            return false;
        }
        let plan = order(self.edit.duration(), self.edit.fps, self.position);
        let now = Instant::now();
        if w.focus.is_none_or(|(n, _)| n != plan[0].0) {
            w.focus = Some((plan[0].0, now));
            w.failed.clear();
            w.pieces.retain(|p| plan.iter().any(|r| r.0 == p.start));
            if w.work.as_ref().is_some_and(|job| job.start != plan[0].0) {
                w.work = None;
            }
        }
        if let Some(job) = &w.work {
            let start = job.start;
            match job.rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return false,
                Ok(Ok(piece)) => {
                    if start == plan[0].0 {
                        self.status = if piece.restored {
                            "1080p nearby · Cached"
                        } else if piece.gpu {
                            "1080p nearby · Hardware encode"
                        } else {
                            "1080p nearby · Software encode"
                        }
                        .into();
                    }
                    w.pieces.push(piece);
                }
                result => {
                    #[cfg(debug_assertions)]
                    if let Ok(Err(e)) = &result {
                        eprintln!("HD segment {start}: {e:#}");
                    }
                    let _ = result;
                    w.failed.push(start)
                }
            }
            w.work = None;
            return true;
        }
        if now.duration_since(w.focus.unwrap().1) < Duration::from_millis(350) {
            return false;
        }
        let Some((start, end)) = plan.into_iter().find(|(start, _)| {
            !w.failed.contains(start) && !w.pieces.iter().any(|p| p.start == *start)
        }) else {
            return false;
        };
        let scope = w.scope.clone().unwrap();
        let root = self.player.cache_root.clone();
        let proxies = self.player.proxies_hd.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        thread::spawn(move || {
            let _ = tx.send(build_piece(&root, &scope, &proxies, start, end, &flag));
        });
        w.work = Some(Work { start, stop, rx });
        false
    }
}

pub(in crate::nle::playback) fn prefix(pieces: &[Arc<Piece>], start: u64) -> u64 {
    let mut at = start;
    while let Some(p) = pieces.iter().find(|p| p.start <= at && at < p.end) {
        at = p.end;
    }
    at - start
}

// Each orientation decodes independently, then the presenter consumes the
// same frame number from both queues before advancing the clock. A stalled
// portrait decoder must never let landscape advance to the next caption.
type Frames = mpsc::Receiver<std::io::Result<ByteFrame>>;
struct Feed {
    cached: Frames,
    live: Frames,
}
impl Feed {
    fn next(&self, cached: bool) -> std::io::Result<DisplayFrame> {
        let queue = if cached { &self.cached } else { &self.live };
        Ok(DisplayFrame::Bytes(
            queue.recv().map_err(std::io::Error::other)??,
        ))
    }
}

// Spend at most one second (192 MiB total at 1080p30 in both views) on
// read-ahead across the cached/live boundary. No extra queue for a hit
// covering the whole transport. All queues close on seek or cancellation.
fn lookahead(fps: u32, views: usize, head: u64, remaining: u64) -> usize {
    let budget = 192 * MIB as usize / views / (1920 * 1080 * 3 / 2);
    budget.min(fps as usize).min(head.min(remaining) as usize)
}

pub(in crate::nle::playback) fn play(
    pieces: &[Arc<Piece>],
    edit: &Edit,
    paths: &Paths,
    start: u64,
    i: usize,
    views: usize,
    active: &(impl Fn() -> bool + Sync),
    present: impl FnOnce(mpsc::Receiver<Decoded>) -> Result<()>,
) -> Result<()> {
    let frames = edit.duration() - start;
    let head = prefix(pieces, start);
    let depth = lookahead(edit.fps, views, head, frames - head);
    thread::scope(|scope| {
        let feed = |view: usize| {
            let (w, h) = render::size(view == 1, true);
            let (send, cached) = mpsc::sync_channel(1);
            scope.spawn(move || {
                monitor_priority(false);
                for at in start..start + head {
                    if !active() {
                        break;
                    }
                    let Some(piece) = pieces.iter().find(|p| p.start <= at && at < p.end) else {
                        break;
                    };
                    let frame = decode_planes(w, h, |y, uv| {
                        if piece.read(view, at, y, uv) {
                            return Ok(());
                        }
                        let mut cmd =
                            render::command(edit, paths, at, 1, Target::FullPicture(view == 1))
                                .map_err(std::io::Error::other)?;
                        stream(&mut cmd, None, active, |pipe| {
                            pipe.read_exact(y)?;
                            pipe.read_exact(uv)?;
                            Ok(())
                        })
                        .map_err(std::io::Error::other)
                    });
                    if send.send(frame).is_err() {
                        break;
                    }
                }
            });
            let (send, live) = mpsc::sync_channel(depth);
            if head < frames {
                scope.spawn(move || {
                    monitor_priority(false);
                    let result = (|| -> Result<()> {
                        let mut cmd = render::command(
                            edit,
                            paths,
                            start + head,
                            frames - head,
                            Target::FullPicture(view == 1),
                        )?;
                        stream(&mut cmd, None, active, |pipe| {
                            for _ in head..frames {
                                if !active() {
                                    break;
                                }
                                let frame = decode_planes(w, h, |y, uv| {
                                    pipe.read_exact(y).and_then(|_| pipe.read_exact(uv))
                                })?;
                                if send.send(Ok(frame)).is_err() {
                                    break;
                                }
                            }
                            Ok(())
                        })
                    })();
                    if let Err(err) = result {
                        let _ = send.send(Err(std::io::Error::other(err)));
                    }
                });
            }
            Feed { cached, live }
        };
        let first = feed(i);
        let second = (views == 2).then(|| feed(1));
        let (w, h) = render::size(i == 1, true);
        buffered(
            move |offset| {
                let cached = offset < head;
                let primary = first.next(cached)?;
                let other = second.as_ref().map(|s| s.next(cached)).transpose()?;
                Ok((primary, other))
            },
            frames,
            w,
            h,
            views,
            active,
            present,
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn focus_first_and_bounded() {
        assert_eq!(lookahead(30, 2, 90, 360), 30);
        assert_eq!(lookahead(30, 2, 1, 360), 1);
        assert_eq!(lookahead(30, 2, 360, 0), 0);
        assert!(lookahead(120, 2, 360, 360) <= 32);
        assert_eq!(
            order(451, 30, 450),
            [(450, 451), (360, 450), (270, 360), (180, 270), (90, 180)]
        );
        assert_eq!(order(0, 30, 0), []);
        assert_eq!(
            order(5000, 30, 188),
            [(180, 270), (270, 360), (90, 180), (360, 450), (450, 540)]
        );
    }

    #[test]
    #[ignore = "Requires a detached 1080p Motion timeline"]
    fn windows_incremental_motion() -> Result<()> {
        let root =
            PathBuf::from(std::env::var_os("PRODUCER_WINDOWS_TIMELINE_LAB").context("Choose lab")?);
        ensure!(root.join("benchmark-only").is_file());
        let (edit, paths, _) = storage::load_project(&root)?.unwrap();
        let frames = edit.duration();
        ensure!(frames >= 180 && frames <= SECONDS * PIECES as u64 * u64::from(edit.fps));
        let mut s = Session::default();
        s.edit = Arc::new(edit);
        s.paths = Arc::new(paths);
        s.root = root.clone();
        s.position = frames / 2;
        s.view = CanvasView::Both;
        s.player.cache_root = root.join("Editorial/Cache");
        s.player.select_quality("1080p");
        for (id, a) in &s.edit.assets {
            let dir = s
                .player
                .cache_root
                .join(format!("{}-{}", a.hash, s.edit.fps));
            if let Some(path) =
                analysis::proxy_cache::cached_video(&s.paths[id], &dir, a, s.edit.fps, true)
            {
                s.player.proxies_hd.insert(id.clone(), path);
            }
        }
        let plan = order(frames, s.edit.fps, s.position);
        let before = Instant::now();
        let mut count = 0;
        loop {
            s.windows_lookahead(true);
            let w = &s.player.hd.window;
            ensure!(w.failed.is_empty(), "failed segment {:?}", w.failed);
            ensure!(
                before.elapsed() < Duration::from_secs(180),
                "preparation timed out"
            );
            if w.pieces.len() != count {
                let p = w.pieces.last().unwrap();
                ensure!(plan[count] == (p.start, p.end));
                count += 1;
                eprintln!(
                    "range {}..{} ready {:?} GPU={} reused={}",
                    p.start,
                    p.end,
                    before.elapsed(),
                    p.gpu,
                    p.restored
                );
            }
            if count == plan.len() {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        // Change a single caption and verify unrelated keys survive.
        let scope = s.player.hd.window.scope.as_ref().unwrap();
        let mut changed = scope.clone();
        let t = Arc::make_mut(&mut changed.doc.0)
            .titles
            .iter_mut()
            .find(|t| t.kind == "caption")
            .context("caption")?;
        t.text.push('!');
        let (first, last) = (t.start, t.end());
        for &(a, b) in &plan {
            let old = location(&root, scope, a, b).context("key")?;
            ensure!((Some(old) != location(&root, &changed, a, b)) == (first < b && last > a));
        }
        ensure!(prefix(&s.player.hd.window.pieces, 0) == frames);
        let surfaces = [NativeSurface::new(), NativeSurface::new()];
        for at in [frames / 2, 0, frames - 1, 91, 89, 90] {
            let now = Instant::now();
            s.player.start(
                s.edit.clone(),
                s.paths.clone(),
                at,
                false,
                s.view,
                surfaces.clone(),
            );
            loop {
                if let Some((_, _, err)) = s.player.poll() {
                    ensure!(err.is_none(), "{err:?}");
                    break;
                }
                ensure!(now.elapsed() < Duration::from_secs(5), "seek timeout");
                thread::sleep(Duration::from_millis(1));
            }
            eprintln!("seek {at} {}ms", now.elapsed().as_millis());
        }
        for partial in [false, true] {
            if partial {
                s.player.hd.window.pieces.retain(|p| p.start == 0);
            }
            let now = Instant::now();
            s.player.start(
                s.edit.clone(),
                s.paths.clone(),
                0,
                true,
                s.view,
                surfaces.clone(),
            );
            loop {
                if let Some((_, done, err)) = s.player.poll() {
                    ensure!(err.is_none(), "{err:?}");
                    if done {
                        break;
                    }
                }
                ensure!(now.elapsed() < Duration::from_secs(60), "play timeout");
                thread::sleep(Duration::from_millis(2));
            }
            let stats = &s.player.stats;
            let views = stats
                .view_frames
                .each_ref()
                .map(|v| v.load(Ordering::Relaxed));
            eprintln!(
                "partial={partial} play {:?} startup_ms={} views={views:?} skipped={} late={}",
                now.elapsed(),
                stats.startup_ms.load(Ordering::Relaxed),
                stats.skipped.load(Ordering::Relaxed),
                stats.late_frames.load(Ordering::Relaxed)
            );
            ensure!(s.player.full_motion && s.player.active_hd.is_none());
            ensure!(views == [frames; 2], "dropped frames");
        }
        Ok(())
    }
}
