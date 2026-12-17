//! The private playhead has its own generation. Discard stale frames before
//! publication, including late completions from an earlier seek or document.
use super::*;
use render::Target;
use rune::native_surface::{ByteFrame, ColorInfo, Format, Matrix, Transfer};
use std::{io::Read, process::Stdio, sync::Mutex};

#[path = "decoder.rs"]
pub(super) mod decoder;
#[path = "direct.rs"]
pub(super) mod direct;
#[path = "hd.rs"]
mod hd;
#[path = "intra.rs"]
mod intra;
#[path = "linear.rs"]
mod linear;
#[path = "quality.rs"]
mod quality;
#[path = "reader.rs"]
mod reader;
#[cfg(windows)]
#[path = "source_scrub.rs"]
mod source_scrub;

type Intra = std::collections::BTreeSet<String>;

type Update = (Option<u64>, bool, Option<String>);
static SERIAL: AtomicU64 = AtomicU64::new(1);

// Only the brief, serialized pair of surface pushes is a batch. Native
// surfaces can also wake independently (clear, rebind, one-view readers).
// Never call Rune while holding the notification lock.
pub(super) struct PictureWake {
    wake: rune::Waker,
    pending: Mutex<Option<bool>>,
}

impl PictureWake {
    pub(super) fn new(wake: rune::Waker) -> Self {
        Self { wake, pending: Mutex::new(None) }
    }

    pub(super) fn waker(self: &Arc<Self>) -> rune::Waker {
        let this = self.clone();
        Arc::new(move || {
            if let Some(dirty) = this.pending.lock().unwrap().as_mut() {
                *dirty = true;
                return;
            }
            (this.wake)();
        })
    }

    // The player generation gate serializes all publication scopes.
    fn pair(&self) -> Publishing<'_> {
        *self.pending.lock().unwrap() = Some(false);
        Publishing(self)
    }
}

struct Publishing<'a>(&'a PictureWake);
impl Drop for Publishing<'_> {
    fn drop(&mut self) {
        let dirty = self.0.pending.lock().unwrap().take();
        if dirty == Some(true) {
            (self.0.wake)();
        }
    }
}

#[test]
fn pairs_wake_once_and_independent_pictures_still_wake() {
    let calls = Arc::new(AtomicU64::new(0));
    let copy = calls.clone();
    let display = Arc::new(PictureWake::new(Arc::new(move || {
        copy.fetch_add(1, Ordering::Relaxed);
    })));
    let signal = display.waker();
    signal();
    {
        let _pair = display.pair();
        signal();
        signal();
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }
    assert_eq!(calls.load(Ordering::Relaxed), 2);
    drop(display.pair());
    signal();
    assert_eq!(calls.load(Ordering::Relaxed), 3);
}

#[derive(Default)]
pub(super) struct Player {
    pub(super) display: Option<Arc<PictureWake>>,
    pub(in crate::nle) direct:Arc<direct::Pool>,
    use_direct:bool,
    token: Arc<AtomicU64>,
    updates: Option<mpsc::Receiver<Update>>,
    gate: Arc<Mutex<()>>,
    skim_paths: Option<Arc<Paths>>,
    intra: Arc<Intra>,
    stills: Option<Mailbox>,
    pub(super) cache_root: PathBuf,
    pub(super) original: bool,
    pub(super) proxies: Paths,
    pub(super) proxies_hd: Paths,
    quality: quality::Quality,
    hd: hd::Cache,
    active_hd: Option<Arc<hd::Prepared>>,
    exact_scrub: bool,
    full_motion: bool,
    video: Option<Arc<Paths>>,
    meter: Arc<listen::Meter>,
    pub(super) monitor_audio: Paths,
    pub(super) stats: Arc<Stats>,
}

#[derive(Default)]
pub(super) struct Stats {
    pub(super) telemetry: telemetry::Telemetry,
    #[cfg(debug_assertions)]
    pub(super) direct_surfaces: AtomicU64,
    #[cfg(debug_assertions)]
    pub(super) packed_surfaces: AtomicU64,
    #[cfg(windows)]
    source_skims: AtomicU64,
    pub(super) held_proxy: AtomicU64,
    pub(super) render_ms: AtomicU64,
    pub(super) startup_ms: AtomicU64,
    pub(super) skipped: AtomicU64,
    pub(super) presented: AtomicU64,
    pub(super) view_frames: [AtomicU64; 2],
    pub(super) view_edges: [AtomicU64; 2],
    pub(super) cache_hits: AtomicU64,
    pub(super) prefetch_hits: AtomicU64,
    pub(super) audio_clock: std::sync::atomic::AtomicBool,
    pub(super) late_frames: AtomicU64,
}

struct Mailbox {
    pending: Arc<Mutex<Option<Adjustment>>>,
    wake: mpsc::SyncSender<()>,
}
struct Adjustment {
    #[cfg(windows)]
    piece: Option<Arc<hd::ranges::Piece>>,
    indexed_hold: bool,
    #[cfg(windows)]
    scrub: Option<quality::Quality>,
    display: Option<Arc<PictureWake>>,
    direct:Option<Arc<direct::Pool>>,
    token: u64,
    at: u64,
    doc: Document,
    prepared: Option<Arc<hd::Prepared>>,
    intra: Arc<Intra>,
    full: bool,
    hold: bool,
    grading: bool,
    view: CanvasView,
    surfaces: [NativeSurface; 2],
    update: Option<mpsc::Sender<Update>>,
    requested: Instant,
}

struct Cached {
    edit: Arc<Edit>,
    paths: Arc<Paths>,
    at: u64,
    portrait: bool,
    full: bool,
    data: Arc<[u8]>,
    prepared: bool,
}
type Cache = VecDeque<Cached>;
const FRAME_BUDGET: usize = 48 * 1024 * 1024;

// Supersede expensive work only when we can afford to miss the current
// sample. If inputs arrive faster than decoding, at least one request runs
// to completion every display interval. This also prevents starvation on
// cold clips. A generation change (release, stop, switch) always wins.
fn can_replace(last: Option<Instant>, now: Instant) -> bool {
    last.is_some_and(|t| now.saturating_duration_since(t) < Duration::from_millis(16))
}

fn still(
    job: &Adjustment,
    portrait: bool,
    held: &Paths,
    cache: &mut grade_frame::Cache,
    active: &(impl Fn() -> bool + Sync),
) -> Result<Arc<[u8]>> {
    if job.grading {
        if let Some(stage) = cache.prepare(held, &job.doc.0, portrait) {
            let log = (!stage.ready()).then(tempfile::tempfile).transpose();
            if let Ok(log) = log {
                let target = Target::Grading(portrait, held, stage);
                if let Ok(frame) = render_still(job, portrait, target, log.as_ref(), active) {
                    if let Some(file) = log {
                        let _ = stage.finish(file);
                    }
                    return Ok(frame);
                }
            }
            *cache = grade_frame::Cache::default();
            anyhow::ensure!(active(), "Grade canceled");
        }
    }
    let target = if job.hold {
        Target::Held(portrait, held)
    } else if job.full {
        Target::FullPicture(portrait)
    } else {
        Target::Picture(portrait)
    };
    render_still(job, portrait, target, None, active)
}

fn render_still(
    job: &Adjustment,
    portrait: bool,
    target: Target<'_>,
    log: Option<&std::fs::File>,
    active: &(impl Fn() -> bool + Sync),
) -> Result<Arc<[u8]>> {
    let (w, h) = render::size(portrait, job.full);
    let mut data = vec![0; w * h * 3 / 2];
    let mut cmd = if let Some(hd) = &job.prepared {
        if let Some(d)=hd.decoder(usize::from(portrait)){
            let (y,uv)=data.split_at_mut(w*h);
            if d.read(job.at,y,uv) {return Ok(data.into());}
        }
        hd.command(usize::from(portrait), job.at, 1)
    } else {
        render::command(&job.doc.0, &job.doc.1, job.at, 1, target)?
    };
    let started = Instant::now();
    stream(
        &mut cmd,
        log,
        &|| active() && started.elapsed() < Duration::from_secs(12),
        |pipe| {
            pipe.read_exact(&mut data)?;
            Ok(())
        },
    )?;
    Ok(data.into())
}

// Keep the secondary Metal context on one thread across a gesture. In
// particular, the world renderer keeps geometry in thread-local storage.
// The caller receives every answer before sending the next job, so no old
// gesture can pile up in this channel. Release the thread when idle.
type DrawJob = (Arc<direct::Pool>, Arc<Edit>, u64, bool, bool);

// Decoder workers may push Metal commands for several pictures in a row.
// Keep the small, deadline-bound presentation and audio refill jobs ahead
// of those workers. This only applies to the private player's own threads.
fn monitor_priority(clock: bool) {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn pthread_set_qos_class_self_np(class: u32, relative: i32) -> i32;
        }
        const USER_INTERACTIVE: u32 = 0x21;
        const USER_INITIATED: u32 = 0x19;
        let class = if clock { USER_INTERACTIVE } else { USER_INITIATED };
        // SAFETY: this only sets the QoS of the calling thread. The default
        // priority is still usable on systems that reject the request.
        unsafe { pthread_set_qos_class_self_np(class, 0); }
    }
    #[cfg(windows)]
    if clock {
        use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL};
        // SAFETY: pseudo-handle for this short-lived transport thread only.
        // Leave the decoder pool and the Studio process at normal priority.
        unsafe { let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL); }
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = clock;
}

struct Companion {
    jobs: mpsc::SyncSender<DrawJob>,
    done: mpsc::Receiver<Option<direct::Draw>>,
}
impl Companion {
    fn start() -> Option<Self> {
        let (jobs, work) = mpsc::sync_channel::<DrawJob>(1);
        let (reply, done) = mpsc::sync_channel(1);
        thread::Builder::new().name("Monitor second view".into()).spawn(move || {
            monitor_priority(false);
            while let Ok((pool, edit, at, full, defer)) = work.recv() {
                if reply.send(pool.submit(&edit, at, false, full, defer)).is_err() {
                    break;
                }
            }
        }).ok()?;
        Some(Self { jobs, done })
    }

    // The two views must sample the same timeline instant even under GPU
    // pressure. Send exactly one task and join it before advancing the cursor.
    fn pair(
        worker: &mut Option<Self>,
        pool: &Arc<direct::Pool>,
        edit: &Arc<Edit>,
        at: u64,
        full: bool,
        defer: bool,
    ) -> [Option<direct::Draw>; 2] {
        if worker.is_none() {
            *worker = Self::start();
        }
        let task = (pool.clone(), edit.clone(), at, full, defer);
        let sent = worker.as_ref().is_some_and(|c| c.jobs.send(task).is_ok());
        let portrait = pool.submit(edit, at, true, full, defer);
        let landscape = if sent {
            worker.as_ref().and_then(|c| c.done.recv().ok()).flatten()
        } else {
            *worker = None;
            pool.submit(edit, at, false, full, defer)
        };
        [landscape, portrait]
    }
}

// Only the newest input waits behind an in-flight frame. A seek, release
// or document swap also invalidates the in-flight generation.
fn worker(
    mail: Arc<Mutex<Option<Adjustment>>>,
    rx: mpsc::Receiver<()>,
    token: Arc<AtomicU64>,
    gate: Arc<Mutex<()>>,
    stats: Arc<Stats>,
    cache_root: PathBuf,
) {
    monitor_priority(false);
    let mut companion = None::<Companion>;
    let mut renderer = interactive::Renderer::default();
    let mut stages = [grade_frame::Cache::default(), grade_frame::Cache::default()];
    let mut cache = Cache::new();
    let mut readers = reader::Readers::default();
    #[cfg(windows)]
    let mut camera = source_scrub::Reader::default();
    let mut last_pair = None;
    loop {
        match rx.recv_timeout(Duration::from_millis(300)) {
            Ok(()) => (),
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                readers.release();
                // Preserve the second context across a pause to inspect
                // details. Release readers immediately, GPU resources later.
                match rx.recv_timeout(Duration::from_secs(2)) {
                    Ok(()) => (),
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        companion = None;
                        #[cfg(windows)]
                        {
                            // Let an editor pause briefly between jumps without
                            // losing an entire decoded group of pictures.
                            if camera.running() {
                                match rx.recv_timeout(Duration::from_secs(10)) {
                                    Ok(()) => (),
                                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                                    Err(mpsc::RecvTimeoutError::Timeout) => {
                                        camera = source_scrub::Reader::default();
                                        if rx.recv().is_err() { break; }
                                    }
                                }
                            } else if rx.recv().is_err() { break; }
                        }
                        #[cfg(not(windows))]
                        if rx.recv().is_err() {
                            break;
                        }
                    }
                }
            }
        }
        let Some(mut job) = mail.lock().unwrap().take() else {
            continue;
        };
        // An expensive hold may still be resolving offline media when an
        // edit arrives. A pointer release or a new document is fenced by
        // the generation. Coalesce same-gesture work only before dispatch.
        let generation = job.token;
        let coalesce = job.update.is_none();
        let active = || token.load(Ordering::Acquire) == generation;
        let obsolete = || coalesce
            && can_replace(last_pair, Instant::now())
            && mail.lock().unwrap().is_some();
        if !active() || obsolete() {
            continue;
        }
        // Resolve before the still/grade caches so reconnecting the original
        // cannot reuse an offline proxy frame at the same playhead.
        let tier = if job.hold && job.prepared.is_none() {
            // Resolve only visible sources on the worker. Never stat a library
            // of media on the UI thread or mutate export/grade paths.
            let mut tier = quality::resolve_hold(&mut job.doc, job.at, &cache_root);
            if job.indexed_hold && cache_root.is_absolute() {
                let (edit, paths) = &mut job.doc;
                for c in edit.clips.iter().filter(|c| edit.visible(c)
                    && c.picture_start() <= job.at && job.at < c.end() + render::tail(edit, c)) {
                    let Some(asset) = edit.assets.get(&c.asset) else { continue };
                    if asset.hash.len() != 64 || !asset.hash.bytes().all(|x| x.is_ascii_hexdigit())
                        || job.intra.contains(&c.asset) { continue; }
                    let Some(source) = paths.get(&c.asset) else { continue };
                    let dir = cache_root.join(format!("{}-{}", asset.hash, edit.fps));
                    if let Some(copy) = super::analysis::proxy_cache::cached_video(
                        source, &dir, asset, edit.fps, true
                    ) {
                        Arc::make_mut(paths).insert(c.asset.clone(), copy);
                        Arc::make_mut(&mut job.intra).insert(c.asset.clone());
                        if tier == 0 { tier = 1080; }
                    }
                }
            }
            tier
        } else {
            0
        };
        #[cfg(windows)]
        let tier = if !job.hold && job.prepared.is_none() && job.piece.is_none() {
            quality::resolve_scrub(&mut job, &cache_root)
        } else { tier };
        // Retain a prepared frame between successive controls at the same
        // playhead. A scrub releases both files before the next position.
        if !job.hold {
            stages = Default::default();
        } else {
            readers.release();
        }
        let views = (0..2).filter(|&i| enabled(job.view, i)).collect::<Vec<_>>();
        let mut frames = Vec::new();
        let mut results = Vec::new();
        let mut missing = Vec::new();
        for i in views {
            if let Some(hit) = cache.iter().rev().find(|h| {
                h.at == job.at
                    && h.portrait == (i == 1)
                    && h.full == job.full
                    && h.prepared == job.prepared.is_some()
                    && (Arc::ptr_eq(&h.edit, &job.doc.0)
                        || (job.hold && job.update.is_some() && h.edit == job.doc.0))
                    && (Arc::ptr_eq(&h.paths, &job.doc.1) || h.paths == job.doc.1)
            }) {
                stats.cache_hits.fetch_add(1, Ordering::Relaxed);
                results.push((i, Ok(hit.data.clone())));
            } else {
                missing.push(i);
            }
        }
        let mut source_path = missing.is_empty().then_some("Frame cache");
        #[cfg(windows)]
        if let Some(piece)=&job.piece {
            missing.retain(|&i|{
                let (w,h)=render::size(i==1,true);
                let mut bytes=vec![0;w*h*3/2];
                let (y,uv)=bytes.split_at_mut(w*h);
                if !piece.read(i,job.at,y,uv){return true;}
                results.push((i,Ok(Arc::from(bytes))));
                source_path=Some("HD segment");
                false
            });
        }
        if !active() || obsolete() {
            continue;
        }
        if let Some(pool)=job.direct.as_ref().filter(|_|job.prepared.is_none() && tier==0) {
            let draw=|i:usize|pool.render(&job.doc.0,job.at,i==1,job.full);
            let pictures=match missing.as_slice() {
                [a, b] => {
                    let [first, other] = Companion::pair(&mut companion, pool, &job.doc.0, job.at, job.full, false)
                        .map(|draw| draw.and_then(|d| pool.resolve(d)));
                    vec![(*a, first), (*b, other)]
                }
                [a]=>vec![(*a,draw(*a))],
                _=>vec![],
            };
            // A fallback for one orientation must not discard the other
            // finished view and make us rerender it through FFmpeg.
            missing.clear();
            for (i, picture) in pictures {
                match picture {
                    Some(p) => frames.push((i,p.display(i==1,job.full))),
                    None => missing.push(i),
                }
            }
            if missing.is_empty() && source_path.is_none() {
                source_path = Some("Source cache");
            }
        }
        if !active() || (!missing.is_empty() && obsolete()) {
            continue;
        }
        // Decode independent keyframes in parallel, including reverse seeks.
        // Keep the existing streaming reader for a software-only machine.
        #[cfg(windows)]
        if !missing.is_empty() && results.is_empty() && frames.is_empty() {
            if let Some(packet) = camera.frame(&job, &active) {
                stats.source_skims.fetch_add(1, Ordering::Relaxed);
                source_path = Some(match tier {
                    540 => "540p proxy",
                    1080 => "1080p proxy",
                    _ => "Original",
                });
                results.extend(packet.into_iter().map(|(i, data)| (i, Ok(data))));
                missing.clear();
            }
        }
        if job.prepared.as_ref().is_some_and(|hd|hd.hardware()) {
            readers.release();
        } else if !missing.is_empty() && results.is_empty() && frames.is_empty() {
            if let Some(packet) = readers.frame(&job, &token, &stats) {
                results.extend(packet.into_iter().map(|(i, data)| (i, Ok(data))));
                missing.clear();
            }
        }
        if !missing.is_empty() {
            let held = if job.hold && job.prepared.is_none() {
                renderer.prepare(&job.doc.0, &job.doc.1, job.at, &active)
            } else {
                Paths::new()
            };
            if !active() || obsolete() {
                continue;
            }
            let render =
                |i, stage: &mut grade_frame::Cache| still(&job, i == 1, &held, stage, &active);
            thread::scope(|scope| {
                let [landscape, portrait] = &mut stages;
                let i = missing[0];
                if missing.len() == 2 {
                    let other = scope.spawn(|| render(1, portrait));
                    results.push((0, render(0, landscape)));
                    results.push((1, other.join().unwrap()));
                } else {
                    results.push((i, render(i, if i == 0 { landscape } else { portrait })));
                }
            });
        }
        if !active() {
            continue;
        }
        let mut error = None;
        for (i, result) in results {
            match result {
                Ok(data) => {
                    frames.push((i, DisplayFrame::Bytes(nv12(&data, i == 1, job.full))));
                    if !cache.iter().any(|h| Arc::ptr_eq(&h.data, &data)) {
                        let mut used = cache.iter().map(|h| h.data.len()).sum::<usize>();
                        let budget = if cfg!(windows) {
                            match super::scheduler::pressure() {
                                0 => FRAME_BUDGET*3,
                                1 => FRAME_BUDGET,
                                _ => FRAME_BUDGET/2,
                            }
                        } else {FRAME_BUDGET};
                        while used + data.len() > budget {
                            let Some(old) = cache.pop_front() else { break };
                            used -= old.data.len();
                        }
                        cache.push_back(Cached {
                            edit: job.doc.0.clone(),
                            paths: job.doc.1.clone(),
                            at: job.at,
                            portrait: i == 1,
                            full: job.full,
                            prepared: job.prepared.is_some(),
                            data,
                        });
                    }
                }
                Err(e) => error = Some(format!("Preview unavailable · {e}")),
            }
        }
        let _guard = gate.lock().unwrap();
        if !active() {
            continue;
        }
        stats
            .held_proxy
            .store(if error.is_none() { tier } else { 0 }, Ordering::Relaxed);
        let pair = job.display.as_deref()
            .filter(|_| matches!(job.view, CanvasView::Both))
            .map(PictureWake::pair);
        if error.is_none() {
            let mode = telemetry::Mode::still(job.hold, job.update.is_some());
            for (i, frame) in frames {
                push(
                    &job.surfaces[i], frame, &stats, i,
                    telemetry::Sample::Still(mode, job.requested, source_path),
                );
            }
            last_pair = Some(Instant::now());
        } else if job.hold {
            for (_, surface) in job
                .surfaces
                .iter()
                .enumerate()
                .filter(|(i, _)| enabled(job.view, *i))
            {
                surface.clear();
            }
        }
        drop(pair);
        stats.render_ms.store(
            job.requested.elapsed().as_millis() as u64,
            Ordering::Relaxed,
        );
        if let Some(tx) = job.update {
            let _ = tx.send((None, false, error));
        }
    }
}
fn enabled(view: CanvasView, i: usize) -> bool {
    matches!(view, CanvasView::Both) || matches!(view, CanvasView::Vertical) == (i == 1)
}
#[derive(Clone)]
pub(in crate::nle) enum Mixed {
    Bytes(Arc<[u8]>),
    #[cfg(target_os="macos")]
    Surface(Arc<crate::platform::Frame>),
}
impl Mixed {
    fn display(self, portrait:bool, full:bool)->DisplayFrame {
        match self {
            Self::Bytes(data)=>DisplayFrame::Bytes(nv12(&data,portrait,full)),
            #[cfg(target_os="macos")]
            Self::Surface(frame)=>DisplayFrame::Surface(frame),
        }
    }
    #[cfg(all(target_os="macos",any(debug_assertions,test)))]
    pub(in crate::nle) fn readback(&self)->Option<Vec<u8>>{
        match self {
            Self::Bytes(b)=>Some(b.to_vec()),
            Self::Surface(f)=>{
                let [mut y,uv]=read_planes(f)?.planes;
                y.extend(uv);
                Some(y)
            }
        }
    }
}
enum DisplayFrame {
    Bytes(ByteFrame),
    #[cfg(target_os="macos")]
    Surface(Arc<crate::platform::Frame>),
}
#[cfg(target_os="macos")]
fn read_planes(frame:&crate::platform::Frame)->Option<ByteFrame>{
    extern "C" {fn nr_monitor_planes(p:*mut std::ffi::c_void,w:usize,h:usize,y:*mut u8,uv:*mut u8)->i32;}
    let (w,h)=(frame.width,frame.height);
    // SAFETY: the frame owns a completed, retained, video-range NV12 pixel
    // of exactly these dimensions. decode_planes provides tight storage.
    decode_planes(w,h,|y,uv|{
        if unsafe { nr_monitor_planes(frame.ptr.as_ptr(),w,h,y.as_mut_ptr(),uv.as_mut_ptr()) }==0 {Ok(())}
        else {Err(std::io::Error::other("NV12 readback"))}
    }).ok()
}
fn push(surface: &NativeSurface, frame: DisplayFrame, stats: &Stats, i: usize, sample: telemetry::Sample) {
    let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
    let packed=match frame {
        DisplayFrame::Bytes(p)=>p,
        #[cfg(target_os="macos")]
        DisplayFrame::Surface(f)=>{
            stats.telemetry.publish(i,serial,sample,f.width.min(f.height) as _);
            // SAFETY: the GPU finished before ownership crossed the FFI boundary.
            // PixelBuffer retains that immutable surface until the last GPU user.
            let pixel=unsafe {rune::native_surface::macos::PixelBuffer::from_raw(f.ptr.as_ptr())};
            if surface.last_error().is_none() && pixel.and_then(|p|surface.push(p,serial)).is_ok(){
                #[cfg(debug_assertions)]
                stats.direct_surfaces.fetch_add(1,Ordering::Relaxed);
                return;
            }
            #[cfg(debug_assertions)]
            stats.packed_surfaces.fetch_add(1,Ordering::Relaxed);
            if let Some(bytes)=read_planes(&f){let _=surface.push_bytes(bytes,serial);}
            return;
        }
    };
    #[cfg(debug_assertions)]
    stats.packed_surfaces.fetch_add(1,Ordering::Relaxed);
    stats.telemetry.publish(i, serial, sample, packed.width.min(packed.height));
    let _ = surface.push_bytes(packed, serial);
}
fn nv12(data: &[u8], portrait: bool, full: bool) -> ByteFrame {
    let (w, h) = render::size(portrait, full);
    let (y, uv) = data.split_at(w * h);
    from_planes(w, h, [y.to_vec(), uv.to_vec()])
}

fn from_planes(w: usize, h: usize, planes: [Vec<u8>; 2]) -> ByteFrame {
    ByteFrame {
        width: w as _,
        height: h as _,
        format: Format::Nv12Video,
        color: ColorInfo {
            matrix: Matrix::Bt601,
            transfer: Transfer::Bt709,
        },
        planes,
    }
}
// Allow a decoder to work while its previous picture waits on the audio
// clock. Share a 30 MiB queue budget across active orientations and
// read directly into the surface planes. Never move the transport clock at
// decode time, or audio would follow queued instead of presented pictures.
// Private direct playback produces a matched pair. Other backends can keep
// their independent linear readers, including on machines without Metal.
type Pictures = (DisplayFrame, Option<DisplayFrame>);
type Packet = (u64, Pictures);
type Decoded = std::io::Result<Packet>;

// When direct rendering cannot sustain the project rate, target the frame
// that will be due when the GPU completes the pair. Do not include time
// blocked on a full queue, startup cost or audio device preroll. A single
// slow seek cannot cause a large jump over the rest of a shot.
#[derive(Default)]
struct RenderCost {
    milli_frames: u64,
}
impl RenderCost {
    fn sample(&mut self, elapsed: Duration, fps: u32) {
        let cost = (elapsed.as_millis() * u128::from(fps)).min(4000) as u64;
        self.milli_frames = (self.milli_frames * 3 + cost) / 4;
    }
    fn target(&self, index: u64, frames: u64, audio: Option<u64>) -> u64 {
        let next = catch_up(index, frames, audio);
        let Some(now) = audio else { return next };
        if index == 0 || self.milli_frames < 1200 {
            return next;
        }
        let lead = (self.milli_frames / 1000).min(3);
        next.max(now.saturating_add(lead)).min(frames.saturating_sub(1))
    }
}

// A device can report several milliseconds of samples in one update. Keep
// a regular presentation cadence inside that jitter window. The transport
// remains authoritative: never present early, never wait on a late packet,
// and discard this local anchor on every seek or audio discontinuity.
#[derive(Default)]
struct PictureCadence(Option<(u64, Instant)>);

impl PictureCadence {
    // Shift away from a refresh boundary by a quarter of a 60 Hz
    // refresh. The ordinary readiness gate still enforces the device
    // clock, the eight millisecond hold limit and catch-up on a stall.
    fn shift_phase(&mut self) {
        if let Some((_, anchor)) = &mut self.0 {
            *anchor += Duration::from_micros(4_167);
        }
    }

    fn ready(&mut self, frame: u64, audio: u64, fps: u32, now: Instant) -> bool {
        if audio < frame {
            return false;
        }
        let (first, anchor) = *self.0.get_or_insert((frame, now));
        if audio > frame || frame < first || fps == 0 {
            self.0 = None;
            return true;
        }
        if now < anchor {
            return false;
        }
        let period = 1_000_000_000u128;
        let target = (frame - first) as u128 * period / u128::from(fps);
        let elapsed = now.saturating_duration_since(anchor).as_nanos();
        let tolerance = 8_000_000u128.min(period / u128::from(fps) / 4);
        let half_frame = period / u128::from(fps) / 2;
        if target.abs_diff(elapsed) > half_frame {
            self.0 = Some((frame, now));
            return true;
        }
        // One late device callback must not shift every following deadline
        // by a packet. Slew toward a sustained phase error slowly. Never
        // delay an already due frame or hold a burst longer than the cap.
        if elapsed > target + 2_000_000 {
            let step = ((elapsed - target) / 8).min(250_000) as u64;
            self.0 = Some((first, anchor + Duration::from_nanos(step)));
        } else if target > elapsed + tolerance {
            self.0 = Some((frame, now + Duration::from_nanos(tolerance as u64)));
        }
        elapsed >= target
    }
}

#[test]
fn cadence_smooths_device_bursts_without_advancing_past_audio() {
    let mut cadence = PictureCadence::default();
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    assert!(cadence.ready(0, 0, 30, start));
    assert!(cadence.ready(1, 1, 30, at(39)));
    assert!(!cadence.ready(2, 2, 30, at(63)));
    assert!(cadence.ready(2, 2, 30, at(67)));
    assert!(!cadence.ready(3, 2, 30, at(110)));
    assert!(cadence.ready(3, 3, 30, at(125)));
    assert!(cadence.ready(4, 6, 30, at(150)));
    assert!(cadence.ready(7, 7, 30, at(155)));
}

#[test]
fn one_late_callback_does_not_trigger_a_second_short_frame() {
    let mut cadence = PictureCadence::default();
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    assert!(cadence.ready(0, 0, 30, start));
    assert!(cadence.ready(1, 1, 30, at(44)));
    assert!(!cadence.ready(2, 2, 30, at(64)));
    assert!(cadence.ready(2, 2, 30, at(68)));
    assert!(!cadence.ready(3, 3, 30, at(90)));
    assert!(!cadence.ready(3, 3, 30, at(91)));
    assert!(cadence.ready(3, 3, 30, at(99)));
    assert!(cadence.ready(4, 4, 30, at(179)));
    assert!(!cadence.ready(5, 4, 30, at(220)));
}

#[test]
fn refresh_correction_is_bounded_and_still_follows_audio() {
    let start = Instant::now();
    let mut cadence = PictureCadence::default();
    let at = |ms| start + Duration::from_millis(ms);
    assert!(cadence.ready(0, 0, 30, start));
    cadence.shift_phase();
    assert!(!cadence.ready(1, 1, 30, at(34)));
    assert!(cadence.ready(1, 1, 30, at(38)));
    cadence.shift_phase();
    cadence.shift_phase();
    assert!(!cadence.ready(2, 2, 30, at(67)));
    assert!(cadence.ready(2, 2, 30, at(75)));
    assert!(!cadence.ready(3, 2, 30, at(121)));
    assert!(cadence.ready(3, 4, 30, at(142)));
}

// After a presenter stall, consume the backlog as pairs. A future pair must
// wait for its own deadline. Never wait on an unfinished decode to replace a
// late picture, or a continuously overloaded GPU could starve the display.
fn newest_due(
    mut current: Packet,
    due: u64,
    inbox: &mpsc::Receiver<Decoded>,
    ready: &mut Option<Packet>,
) -> Decoded {
    while current.0 != 0 && current.0 < due {
        let Ok(next) = inbox.try_recv() else { break };
        let next = next?;
        if next.0 > due {
            *ready = Some(next);
            break;
        }
        current = next;
    }
    Ok(current)
}

fn catch_up(index: u64, frames: u64, audio: Option<u64>) -> u64 {
    // Always show the opening and closing pictures. A direct renderer can
    // skip expired frames, but an index equal to the current audio frame
    // is still due and may already be available in the source cache.
    if index == 0 {
        return 0;
    }
    audio.filter(|&f| f > index)
        .map_or(index, |f| f.saturating_add(1))
        .min(frames.saturating_sub(1))
}
fn queue_depth(w: usize, h: usize, views: usize) -> usize {
    (30 * 1024 * 1024 / (w * h * 3 / 2) / views).clamp(1, 10)
}

// Each worker can hold one pair. The rendezvous lets the next frame encode
// while the GPU finishes the previous one, with no backlog of pending draws.
// Only completed pairs reach the audio clock, cache and presentation queue.
fn buffered_direct<T: Send>(
    transport: (&clock::Transport, u32),
    mut submit: impl FnMut(u64) -> T + Send,
    resolve: impl Fn(u64, T) -> std::io::Result<Pictures> + Send,
    frames: u64,
    w: usize,
    h: usize,
    views: usize,
    active: &(impl Fn() -> bool + Sync),
    present: impl FnOnce(mpsc::Receiver<Decoded>) -> Result<()>,
) -> Result<()> {
    let finish_ms = AtomicU64::new(0);
    thread::scope(|scope| {
        let (clock, fps) = transport;
        let (pending, work) = mpsc::sync_channel::<(u64, T)>(0);
        let (out, inbox) = mpsc::sync_channel(queue_depth(w, h, views).saturating_sub(1));
        let latency = &finish_ms;
        scope.spawn(move || {
            monitor_priority(false);
            let mut index = 0;
            let mut cost = RenderCost::default();
            while index < frames && active() {
                let now = clock.frame(fps);
                index = cost.target(index, frames, now);
                let started = Instant::now();
                let draw = submit(index);
                if now.is_some() {
                    // Sample the slower pipeline stage, excluding time spent
                    // waiting on a full presentation queue or an audio device.
                    let finish = Duration::from_millis(latency.load(Ordering::Relaxed));
                    cost.sample(started.elapsed().max(finish), fps);
                }
                if !active() || pending.send((index, draw)).is_err() { break; }
                index += 1;
            }
        });
        scope.spawn(move || {
            monitor_priority(false);
            while let Ok((index, draw)) = work.recv() {
                if !active() { break; }
                let started = Instant::now();
                let packet = resolve(index, draw).map(|pictures| (index, pictures));
                latency.store(started.elapsed().as_millis() as u64, Ordering::Relaxed);
                let failed = packet.is_err();
                if !active() || out.send(packet).is_err() || failed { break; }
            }
        });
        present(inbox)
    })
}

fn buffered(
    mut read: impl FnMut(u64) -> std::io::Result<Pictures> + Send,
    frames: u64,
    w: usize,
    h: usize,
    views: usize,
    active: &(impl Fn() -> bool + Sync),
    present: impl FnOnce(mpsc::Receiver<Decoded>) -> Result<()>,
) -> Result<()> {
    thread::scope(|scope| {
        let (out, inbox) = mpsc::sync_channel(queue_depth(w, h, views));
        scope.spawn(move || {
            monitor_priority(false);
            for index in 0..frames {
                if !active() { break; }
                let packet = read(index).map(|pictures| (index, pictures));
                let failed = packet.is_err();
                if !active() || out.send(packet).is_err() || failed { break; }
            }
        });
        present(inbox)
    })
}

fn decode_planes(
    w: usize,
    h: usize,
    read: impl FnOnce(&mut [u8], &mut [u8]) -> std::io::Result<()>,
) -> std::io::Result<ByteFrame> {
    let mut y = vec![0; w * h];
    let mut uv = vec![0; w * h / 2];
    read(&mut y, &mut uv)?;
    Ok(from_planes(w, h, [y, uv]))
}

impl Drop for Player {
    fn drop(&mut self) {
        // Standalone transports (including diagnostics) can disappear without
        // Session::drop. Never let a worker keep a dropped player alive.
        self.token.fetch_add(1, Ordering::AcqRel);
    }
}

#[cfg(all(debug_assertions, target_os = "macos"))]
impl Session {
    pub(crate) fn shutdown_bench_decoders(&mut self) {
        self.player.stop();
        decoder::shutdown();
    }
}

impl Player {
    #[cfg(all(debug_assertions,target_os="macos"))]
    pub(super) fn bench_hardware(&self) -> bool { self.active_hd.as_ref().is_some_and(|hd|hd.hardware()) }
    #[cfg(all(debug_assertions,target_os="macos"))]
    pub(super) fn bench_reanchors(&self) -> u64 {self.meter.reanchors() as u64}
    pub(super) fn stop(&mut self) {
        let _guard = self.gate.lock().unwrap();
        self.token.fetch_add(1, Ordering::AcqRel);
        if let Some(mailbox) = &self.stills {
            mailbox.pending.lock().unwrap().take();
        }
        self.stats.held_proxy.store(0, Ordering::Relaxed);
        self.updates = None;
        self.skim_paths = None;
        self.video = None;
        self.active_hd = None;
    }
    pub(super) fn poll(&mut self) -> Option<Update> {
        let mut update = None;
        for (frame, end, error) in self.updates.as_ref()?.try_iter() {
            let item = update.get_or_insert((None, false, None));
            item.0 = frame.or(item.0);
            item.1 |= end;
            if error.is_some() {
                item.2 = error;
            }
        }
        update
    }
    // Generation changes on release, cancel, seek or document swap, never
    // between adjacent mouse moves. Repeated input must not starve decode.
    pub(super) fn adjust(
        &mut self,
        edit: Arc<Edit>,
        paths: Arc<Paths>,
        at: u64,
        view: CanvasView,
        surfaces: [NativeSurface; 2],
        grading: bool,
    ) {
        self.enqueue((edit, paths), at, view, surfaces, true, grading, None);
    }
    fn enqueue(
        &mut self,
        doc: Document,
        at: u64,
        view: CanvasView,
        surfaces: [NativeSurface; 2],
        hold: bool,
        grading: bool,
        update: Option<mpsc::Sender<Update>>,
    ) {
        let mode = telemetry::Mode::still(hold, update.is_some());
        let report_prepared = mode != telemetry::Mode::Edit && self.active_hd.is_some();
        let accelerated=if hold {
            !self.original && !self.exact_scrub && self.direct.playable(&doc.0,&doc.1,at)
        }else{self.use_direct};
        let job = Adjustment {
            #[cfg(windows)]
            piece: if self.active_hd.is_none() && self.quality == quality::Quality::Hd && !self.exact_scrub
                && !grading && (!hold || update.is_some()) {
                    self.hd.window.at(&doc.0,view,at)
                } else {None},
            display: self.display.clone(),
            direct:accelerated.then(||self.direct.clone()),
            token: self.token.load(Ordering::Acquire),
            at,
            doc,
            prepared: if hold && update.is_none() { None } else { self.active_hd.clone() },
            #[cfg(windows)]
            scrub: (!self.original && !self.exact_scrub).then_some(self.quality),
            indexed_hold: cfg!(windows) && hold && !grading && !self.original
                && !self.exact_scrub && !accelerated,
            intra: if cfg!(windows) && hold { Arc::default() } else { self.intra.clone() },
            view,
            surfaces,
            full: hold || self.full_motion,
            hold,
            grading,
            update,
            requested: self.stats.telemetry.still(mode, view, report_prepared),
        };
        let mailbox = self.stills.get_or_insert_with(|| {
            let (wake, rx) = mpsc::sync_channel(1);
            let mail = Arc::new(Mutex::new(None));
            let pending = mail.clone();
            let token = self.token.clone();
            let gate = self.gate.clone();
            let stats = self.stats.clone();
            let root = self.cache_root.clone();
            thread::spawn(move || worker(mail, rx, token, gate, stats, root));
            Mailbox { pending, wake }
        });
        *mailbox.pending.lock().unwrap() = Some(job);
        let _ = mailbox.wake.try_send(());
    }
    pub(super) fn skimming(&self) -> bool {
        self.skim_paths.is_some()
    }
    pub(super) fn skim(
        &mut self,
        e: &Arc<Edit>,
        pos: u64,
        view: CanvasView,
        surfaces: &[NativeSurface; 2],
        paths: &Arc<Paths>,
    ) {
        if self.skim_paths.is_none() {
            self.stop();
            if self.quality == quality::Quality::Hd && !self.exact_scrub {
                self.active_hd = self.hd.find(e, paths, view);
            }
            self.use_direct=!self.original && !self.exact_scrub && self.direct.playable(e,paths,pos);
            #[cfg(windows)]
            let video = {
                // Only resolve the visible sources, off the UI thread.
                self.full_motion = self.exact_scrub || self.quality != quality::Quality::Compact;
                self.intra = Arc::default();
                paths.clone()
            };
            #[cfg(not(windows))]
            let video = self.motion_paths(paths, view, true);
            self.skim_paths = Some(video);
        } else if !self.use_direct && !self.original && !self.exact_scrub
            && self.active_hd.is_none() && self.direct.playable(e, paths,pos)
        {
            // The source index may have finished during a long drag.
            // Promote the next requested frame without waiting for release.
            self.use_direct = true;
            self.skim_paths = Some(self.motion_paths(paths, view, true));
        }
        let at = pos.min(e.duration().saturating_sub(1));
        self.enqueue(
            (e.clone(), self.skim_paths.as_ref().unwrap().clone()),
            at,
            view,
            surfaces.clone(),
            false,
            false,
            None,
        );
        if self.use_direct && self.active_hd.is_none() {
            self.direct.predict(e.clone(), at, view, self.token.clone(), self.full_motion);
        }
    }
    pub(super) fn start(
        &mut self,
        edit: Arc<Edit>,
        paths: Arc<Paths>,
        pos: u64,
        playing: bool,
        view: CanvasView,
        surfaces: [NativeSurface; 2],
    ) {
        self.stop();
        let (tx, rx) = mpsc::channel();
        self.updates = Some(rx);
        let start = pos.min(edit.duration().saturating_sub(1));
        if self.quality == quality::Quality::Hd && (playing || !self.exact_scrub) {
            self.active_hd = self.hd.find(&edit, &paths, view);
        }
        if !playing {
            self.enqueue((edit, paths), start, view, surfaces, true, false, Some(tx));
            return;
        }
        let requested = Instant::now();
        self.stats.skipped.store(0, Ordering::Relaxed);
        self.stats.late_frames.store(0, Ordering::Relaxed);
        self.stats.audio_clock.store(false, Ordering::Relaxed);
        self.stats.presented.store(0, Ordering::Relaxed);
        for i in 0..2 {
            self.stats.view_frames[i].store(0, Ordering::Relaxed);
            self.stats.view_edges[i].store(0, Ordering::Relaxed);
        }
        self.stats.startup_ms.store(0, Ordering::Relaxed);
        self.meter = Default::default();

        self.use_direct=!self.original && self.direct.playable(&edit,&paths,start);
        let direct_play=self.use_direct && self.active_hd.is_none();
        let video = self.motion_paths(&paths, view, false);
        let full = self.full_motion;
        let frames = edit.duration().saturating_sub(start);
        let wanted = self.token.load(Ordering::Acquire);
        let sound = edit.clips.iter().any(|c| e_audio(&edit, c, start));
        let views = if matches!(view, CanvasView::Both) {
            2
        } else {
            1
        };
        let origin = Arc::new(clock::Transport::new(views, sound));
        #[cfg(windows)]
        let pieces=if self.active_hd.is_none() && self.quality==quality::Quality::Hd {
            self.hd.window.snapshot(&edit,&paths,view)
        } else {Vec::new()};
        #[cfg(windows)]
        let prefix=hd::ranges::prefix(&pieces,start);
        #[cfg(not(windows))]
        let prefix=0;
        let backend = if prefix>0 {"HD segments"} else if self.active_hd.is_some() {
            "Prepared HD"
        } else if direct_play {
            if self.direct.ready(&edit,&paths) { "Source cache" } else { "Source reader" }
        } else {
            "Decoder"
        };
        self.stats.telemetry.start(&origin, edit.fps, requested, backend);
        let paired = (direct_play || prefix > 0) && views == 2;
        let remaining = Arc::new(std::sync::atomic::AtomicUsize::new(if paired { 1 } else { views }));
        let companion_surface = paired.then(|| surfaces[1].clone());
        let mut first = true;
        for (i, surface) in surfaces.into_iter().enumerate() {
            if !enabled(view, i) || (paired && i == 1) {
                continue;
            }
            let other = companion_surface.clone();
            let display = self.display.clone();
            let portrait = i == 1;
            let clock = first;
            first = false;
            let token = self.token.clone();
            let stats = self.stats.clone();
            let gate = self.gate.clone();
            let tx = tx.clone();
            let origin = origin.clone();
            let remaining = remaining.clone();
            let edit = edit.clone();
            let paths = video.clone();
            #[cfg(windows)]
            let pieces=pieces.clone();
            let prepared = self.active_hd.clone();
            let intra = self.intra.clone();
            let pool=self.direct.clone();
            thread::spawn(move || {
                monitor_priority(true);
                let active = || token.load(Ordering::Acquire) == wanted;
                let work = || -> Result<()> {
                    if !active() {
                        return Ok(());
                    }
                    let (w, h) = render::size(portrait, full);
                    let mut offset = 0;
                    let present = |inbox:mpsc::Receiver<Decoded>| -> Result<()> {
                            let mut ready = None;
                            let mut cadence = PictureCadence::default();
                            while offset < frames && active() {
                                let packet = match ready.take() {
                                    Some(picture) => picture,
                                    None => inbox.recv()??,
                                };
                                let index = packet.0;
                                // Get one picture ahead before starting both clocks.
                                // A slow first seek must never wait on an extra
                                // decode or charge this wait to the edit.
                                if offset == 0 && frames > 1 {
                                    let budget = preroll_budget(full, requested.elapsed());
                                    if !budget.is_zero() {
                                        if let Ok(next) = inbox.recv_timeout(budget) {
                                            ready = Some(next?);
                                        }
                                    }
                                }
                                origin.picture(i, index);
                                if paired {
                                    origin.picture(1, index);
                                }
                                if paired && edit.fps == 30 && index >= 12 && index % 12 == 0
                                    && !origin.drained() && stats.telemetry.uneven_draws(&origin, index)
                                {
                                    cadence.shift_phase();
                                }
                                let mut due = index;
                                while active() {
                                    if let Some(now) =
                                        origin.frame(edit.fps).filter(|&audio| {
                                            if paired && !origin.drained() {
                                                cadence.ready(index, audio, edit.fps, Instant::now())
                                            } else {
                                                audio >= index
                                            }
                                        })
                                    {
                                        due = now;
                                        break;
                                    }
                                    thread::sleep(Duration::from_millis(1));
                                }
                                if !active() {
                                    break;
                                }
                                if offset == 0 && clock {
                                    stats.startup_ms.store(
                                        requested.elapsed().as_millis() as u64,
                                        Ordering::Relaxed,
                                    );
                                }
                                let (selected, (bytes, secondary)) =
                                    newest_due(packet, due, &inbox, &mut ready)?;
                                if selected > index {
                                    origin.picture(i, selected);
                                    if paired { origin.picture(1, selected); }
                                }
                                let frame = start + selected;
                                let late = due - selected;
                                let _guard = gate.lock().unwrap();
                                if !active() {
                                    break;
                                }
                                if selected > offset {
                                    stats.skipped.fetch_add(selected - offset, Ordering::Relaxed);
                                }
                                offset = selected + 1;
                                stats.late_frames.fetch_max(late, Ordering::Relaxed);
                                let edges =
                                    u64::from(offset == 1) | (u64::from(offset == frames) << 1);
                                let publish = |index: usize, out: &NativeSurface, pixels| {
                                    push(out, pixels, &stats, index, telemetry::Sample::Play(frame - start));
                                    stats.view_frames[index].fetch_add(1, Ordering::Relaxed);
                                    if edges != 0 {
                                        stats.view_edges[index].fetch_or(edges, Ordering::Relaxed);
                                    }
                                };
                                let pair = display.as_deref().filter(|_| paired).map(PictureWake::pair);
                                publish(i, &surface, bytes);
                                if let (Some(out), Some(pixels)) = (&other, secondary) {
                                    publish(1, out, pixels);
                                }
                                if clock {
                                    stats.presented.fetch_add(1, Ordering::Relaxed);
                                    let _ = tx.send((Some(frame), false, None));
                                }
                                // The paired wake may immediately poll the playhead.
                                drop(pair);
                            }
                            while active()
                                && (!origin.drained()
                                    || origin.frame(edit.fps).is_some_and(|f| f < frames))
                            {
                                thread::sleep(Duration::from_millis(1));
                            }
                            Ok(())
                    };
                    #[cfg(windows)]
                    if prefix>0 {
                        return hd::ranges::play(&pieces,&edit,&paths,start,i,views,&active,present);
                    }
                    if let Some((hd,d))=prepared.as_ref().and_then(|h|h.decoder(i).map(|d|(h,d))){
                        return buffered(|index| decode_planes(w, h, |y,uv| {
                            if d.read(start+index,y,uv){return Ok(())}
                            // A decoder can be evicted while the app is backgrounded.
                            // Preserve the current time and use the portable decoder.
                            stream(&mut hd.command(i,start+index,1),None,&active,|pipe|{
                                pipe.read_exact(y)?;
                                pipe.read_exact(uv)?;
                                Ok(())
                            }).map_err(std::io::Error::other)
                        }).map(|frame| (DisplayFrame::Bytes(frame), None)),frames,w,h,views,&active,present);
                    }
                    if direct_play {
                        let mut worker = None;
                        let submit = |index| {
                            let at = start + index;
                            if paired {
                                Companion::pair(&mut worker, &pool, &edit, at, full, true)
                            } else {
                                [pool.submit(&edit, at, portrait, full, true), None]
                            }
                        };
                        return buffered_direct((&origin,edit.fps),submit,|index, [a, b]| {
                            let at = start + index;
                            let decode = |side: usize, draw: Option<direct::Draw>| {
                                let vertical = side == 1;
                                if let Some(draw) = draw {
                                    // A failed Metal completion may still succeed
                                    // on the synchronous split or packed path.
                                    let picture = pool.resolve(draw).or_else(|| {
                                        if !active() { return None; }
                                        pool.render(&edit, at, vertical, full)
                                    });
                                    if let Some(data) = picture {
                                        return Ok(data.display(vertical,full));
                                    }
                                }
                                if !active() {
                                    return Err(std::io::ErrorKind::Interrupted.into());
                                }
                                stats.telemetry.fallback(side, &origin);
                                let target = if full { Target::FullPicture(vertical) } else { Target::Picture(vertical) };
                                let mut single = render::command(&edit, &paths, at, 1, target).map_err(std::io::Error::other)?;
                                let (w, h) = render::size(vertical, full);
                                decode_planes(w, h, |y, uv| stream(&mut single, None, &active, |pipe| {
                                    pipe.read_exact(y)?;
                                    pipe.read_exact(uv)?;
                                    Ok(())
                                }).map_err(std::io::Error::other)).map(DisplayFrame::Bytes)
                            };
                            if paired {
                                Ok((decode(0, a)?, Some(decode(1, b)?)))
                            } else {
                                Ok((decode(i, a)?, None))
                            }
                        },frames,w,h,views,&active,present);
                    }
                    let mut cmd = if let Some(hd) = &prepared {
                        hd.command(i, start, frames)
                    } else if let Some(direct) =
                        linear::command(&edit, &paths, start, &intra, portrait, full)
                    {
                        direct
                    } else {
                        render::command(
                            &edit,
                            &paths,
                            start,
                            frames,
                            if full {
                                Target::FullPicture(portrait)
                            } else {
                                Target::Picture(portrait)
                            },
                        )?
                    };
                    stream(&mut cmd,None,&active,|pipe|{
                        buffered(|_| {
                            decode_planes(w, h, |y, uv| pipe.read_exact(y).and_then(|_| pipe.read_exact(uv)))
                                .map(|frame| (DisplayFrame::Bytes(frame), None))
                        }, frames, w, h, views, &active, present)
                    })
                };
                let result = work();
                let _guard = gate.lock().unwrap();
                if active() {
                    match result {
                        Err(err) => {
                            let _ = token.compare_exchange(
                                wanted,
                                wanted.wrapping_add(1),
                                Ordering::AcqRel,
                                Ordering::Acquire,
                            );
                            surface.clear();
                            if let Some(out) = &other { out.clear(); }
                            let _ =
                                tx.send((None, true, Some(format!("Preview unavailable · {err}"))));
                        }
                        // A slower second view still owns the final frame.
                        // Advancing the generation early would discard it.
                        Ok(()) if remaining.fetch_sub(1, Ordering::AcqRel) == 1 => {
                            let _ = tx.send((Some(edit.duration()), true, None));
                        }
                        _ => (),
                    }
                }
            });
        }
        if sound {
            // Prepared HD and ordinary clips can still prime video and audio
            // concurrently. Uncached Motion must finish staging graphics first.
            let wait_for_motion = !direct_play && self.active_hd.is_none()
                && edit.titles.iter().any(|t| t.end() > start && t.style.motion.is_some());
            let stats = self.stats.clone();
            let token = self.token.clone();
            let meter = self.meter.clone();
            let mut audio = (*paths).clone();
            for (id, file) in &self.monitor_audio {
                if audio.contains_key(id) && file.is_file() {
                    audio.insert(id.clone(), file.clone());
                }
            }
            thread::spawn(move || {
                monitor_priority(true);
                let active = || token.load(Ordering::Acquire) == wanted;
                if wait_for_motion && !origin.wait_for_pictures(active, Duration::from_secs(120)) {
                    // A stale seek owns neither the new generation nor its UI.
                    if token.compare_exchange(
                        wanted,
                        wanted.wrapping_add(1),
                        Ordering::AcqRel,
                        Ordering::Acquire,
                    ).is_ok() {
                        let _ = tx.send((None, true, Some(
                            "Motion preview timed out. Choose Prepare HD in the Monitor.".into(),
                        )));
                    }
                    return;
                }
                let res = listen::play(
                    &edit, &audio, start, active,
                    // Bound audio lead on source-reader stalls too. Picture
                    // preroll only permits starting, not unlimited advancement.
                    |samples| origin.can_queue(samples, edit.fps),
                    |n| {
                        origin.audio(n);
                        if n > 0 && active() {
                            stats.audio_clock.store(true, Ordering::Relaxed);
                        }
                    },
                    &meter,
                );
                // Audio never starts before picture preroll. A missing device
                // should not freeze the viewer or count probe time as playback.
                if active() {
                    if let Err(e) = res {
                        stats.audio_clock.store(false, Ordering::Relaxed);
                        let _ = tx.send((None, false, Some(format!("Audio · {e}"))));
                    }
                    while active() && !origin.primed() {
                        thread::sleep(Duration::from_millis(2));
                    }
                    origin.detach_audio();
                }
            });
        }
    }
}
fn preroll_budget(full: bool, elapsed: Duration) -> Duration {
    Duration::from_millis(128)
        .saturating_sub(elapsed)
        .min(Duration::from_millis(if full { 22 } else { 8 }))
}

#[test]
fn preroll_budget_never_adds_a_full_frame_to_slow_decoder_startup() {
    let ms = Duration::from_millis;
    assert_eq!(preroll_budget(true, ms(60)), ms(22));
    assert_eq!(preroll_budget(false, ms(60)), ms(8));
    assert_eq!(preroll_budget(true, ms(125)), ms(3));
    assert!(preroll_budget(true, ms(130)).is_zero());
}

fn e_audio(e: &Edit, c: &producer_production_contract::editorial::Clip, start: u64) -> bool {
    e.audible(c) && (c.end() > start || c.end() + render::audio_tail(e, c) > start)
}
#[test]
fn seeking_after_the_cut_keeps_an_audible_outgoing_crossfade() {
    use producer_production_contract::editorial::{Clip, Transition};
    let mut edit = Edit::default();
    edit.assets.insert(
        "a".into(),
        Asset {
            video: true,
            audio: true,
            frames: 60,
            ..Default::default()
        },
    );
    let left = Clip {
        id: "l".into(),
        asset: "a".into(),
        lane: 1,
        duration: 15,
        ..Default::default()
    };
    let right = Clip {
        id: "r".into(),
        muted: true,
        start: 15,
        source_in: 15,
        transition: Some(Transition {
            kind: "dissolve".into(),
            frames: 5,
            audio_crossfade: true,
            ..Default::default()
        }),
        ..left.clone()
    };
    edit.clips = vec![left, right];
    let audible = |edit: &Edit, frame| edit.clips.iter().any(|clip| e_audio(edit, clip, frame));
    assert!(audible(&edit, 18));
    assert!(!audible(&edit, 20));
    edit.clips[1].transition.as_mut().unwrap().audio_crossfade = false;
    assert!(!audible(&edit, 18));
}

fn stream(
    cmd: &mut std::process::Command,
    log: Option<&std::fs::File>,
    active: &(impl Fn() -> bool + Sync),
    read: impl FnOnce(&mut std::process::ChildStdout) -> Result<()>,
) -> Result<()> {
    let stderr = match log {
        Some(file) => Stdio::from(file.try_clone()?),
        None => Stdio::null(),
    };
    let mut child = decoder::Process::spawn(cmd.stdout(Stdio::piped()).stderr(stderr), active)?;
    let mut pipe = child.take_stdout().unwrap();
    let done = std::sync::atomic::AtomicBool::new(false);
    thread::scope(|scope| {
        let finished = &done;
        let watch = thread::Builder::new().name("Timeline decoder".into()).spawn_scoped(scope, move || {
            while active() && !finished.load(Ordering::Acquire) {
                thread::park_timeout(Duration::from_millis(5));
            }
            drop(child);
        })?;
        // Release the watcher even when a reader unwinds. Otherwise scope
        // exit waits forever for a decoder blocked on its stdout pipe.
        struct Finish<'a>(&'a std::sync::atomic::AtomicBool, &'a thread::Thread);
        impl Drop for Finish<'_> {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Release);
                self.1.unpark();
            }
        }
        let _finish = Finish(&done, watch.thread());
        read(&mut pipe)
    })
}

#[cfg(all(test, unix))]
#[test]
fn stopping_a_player_interrupts_an_inflight_pipe_read() {
    let mut player = Player::default();
    let generation = player.token.load(Ordering::Acquire);
    let token = player.token.clone();
    let (entered, wait) = mpsc::channel();
    let reader = thread::spawn(move || {
        let mut cmd = std::process::Command::new("/bin/sleep");
        cmd.arg("10");
        stream(&mut cmd, None, &|| token.load(Ordering::Acquire) == generation, |pipe| {
            entered.send(())?;
            pipe.read_exact(&mut [0])?;
            Ok(())
        })
    });
    wait.recv_timeout(Duration::from_secs(5)).unwrap();
    player.stop();
    let started = Instant::now();
    assert!(reader.join().unwrap().is_err());
    assert!(started.elapsed() < Duration::from_secs(3));
}

#[test]
fn interactive_clock_preserves_endpoints_and_skips_only_expired_work() {
    assert_eq!(catch_up(0,433,Some(7)),0);
    assert_eq!(catch_up(1,433,None),1);
    assert_eq!(catch_up(20,433,Some(15)),20);
    assert_eq!(catch_up(20,433,Some(19)),20);
    assert_eq!(catch_up(20,433,Some(20)),20);
    assert_eq!(catch_up(20,433,Some(23)),24);
    assert_eq!(catch_up(425,433,Some(440)),432);
}

#[test]
fn direct_deadline_lead_is_bounded_and_recovers_on_a_lighter_shot() {
    let mut cost = RenderCost::default();
    let ms = Duration::from_millis;
    // An isolated stall is not a reason to skip the next on-time frame.
    cost.sample(ms(1100), 30);
    assert_eq!(cost.target(20, 100, Some(20)), 20);
    for _ in 0..12 {
        cost.sample(ms(80), 30);
    }
    assert_eq!(cost.target(20, 100, Some(20)), 22);
    assert_eq!(cost.target(31, 100, Some(20)), 31);
    assert_eq!(cost.target(0, 100, Some(42)), 0);
    assert_eq!(cost.target(99, 100, Some(104)), 99);
    for _ in 0..12 {
        cost.sample(ms(600), 30);
    }
    assert_eq!(cost.target(20, 100, Some(20)), 23);
    for _ in 0..6 {
        cost.sample(ms(5), 30);
    }
    assert_eq!(cost.target(20, 100, Some(20)), 20);
}

#[test]
fn late_presenter_uses_newest_complete_pair_and_keeps_future_frame() {
    let (out, rx) = mpsc::channel();
    let pair = |id: u64| {
        let pic = || DisplayFrame::Bytes(from_planes(2, 2, [vec![id as u8; 4], vec![128; 2]]));
        (id, (pic(), Some(pic())))
    };
    let mut next = None;
    for at in [2, 4, 7] {
        out.send(Ok(pair(at))).unwrap();
    }
    assert_eq!(newest_due(pair(0), 5, &rx, &mut next).unwrap().0, 0);
    let (at, (a, b)) = newest_due(pair(1), 5, &rx, &mut next).unwrap();
    assert_eq!(at, 4);
    let (DisplayFrame::Bytes(a), Some(DisplayFrame::Bytes(b))) = (a, b) else {
        panic!("missing paired picture");
    };
    assert_eq!(a.planes[0][0], 4);
    assert_eq!(a.planes, b.planes);
    assert_eq!(next.take().unwrap().0, 7);
    // An overloaded GPU cannot starve the presenter waiting for the next pair.
    assert_eq!(newest_due(pair(8), 13, &rx, &mut next).unwrap().0, 8);
    assert!(next.is_none());
}

#[test]
fn coalescing_window_expires_even_under_continuous_input() {
    let t = Instant::now();
    assert!(!can_replace(None, t));
    assert!(can_replace(Some(t), t + Duration::from_millis(15)));
    assert!(!can_replace(Some(t), t + Duration::from_millis(16)));
}

#[test]
fn dual_view_catchup_keeps_both_views_on_the_same_audio_frame() {
    let clock = clock::Transport::new(2, true);
    clock.picture(0, 0);
    assert_eq!(clock.frame(30), None);
    clock.picture(1, 0);
    clock.audio(3 * 1600);
    let pic = |id: u64| DisplayFrame::Bytes(from_planes(2, 2, [vec![id as u8; 4], vec![128; 2]]));
    buffered_direct(
        (&clock, 30),
        |at| at,
        |index, at| {
            assert_eq!(index, at);
            Ok((pic(at), Some(pic(at))))
        },
        7, 2, 2, 2,
        &|| true,
        |rx| {
            let mut positions = Vec::new();
            for packet in rx {
                let (at, (a, b)) = packet?;
                let b = b.expect("missing paired frame");
                let (DisplayFrame::Bytes(a),DisplayFrame::Bytes(b))=(a,b) else {panic!("expected byte pair")};
                assert_eq!(a.planes[0][0], at as u8);
                assert_eq!(a.planes[0], b.planes[0]);
                positions.push(at);
            }
            assert_eq!(positions, vec![0, 4, 5, 6]);
            Ok(())
        },
    ).unwrap();
}

#[test]
fn canceled_generation_does_not_queue_late_decode() {
    let token = AtomicU64::new(1);
    buffered(
        |_| {
            token.store(2, Ordering::Release);
            Ok((DisplayFrame::Bytes(from_planes(2, 2, [vec![0; 4], vec![128; 2]])), None))
        },
        3, 2, 2, 1,
        &|| token.load(Ordering::Acquire) == 1,
        |rx| {
            assert!(rx.recv().is_err());
            Ok(())
        },
    ).unwrap();
}

#[cfg(all(test,windows))]
#[test]
#[ignore="Requires detached Windows timeline with prepared private proxies and packaged FFmpeg"]
fn windows_timeline_seek_benchmark() -> anyhow::Result<()> {
    let root=std::path::PathBuf::from(std::env::var_os("PRODUCER_WINDOWS_TIMELINE_LAB").expect("Provide a detached edit"));
    anyhow::ensure!(root.join("benchmark-only").is_file());
    let (edit,paths,_)=super::storage::load_project(&root)?.unwrap();
    let (edit,paths)=(Arc::new(edit),Arc::new(paths));
    for stage in ["1080p", "prepared"] {
        eprintln!("Windows HD mode={stage}");
        let mut player=Player::default();
        player.cache_root=root.join("Editorial/Cache");
        player.select_quality("1080p");
        if stage=="prepared" {
            player.bench_hd(&root,(edit.clone(),paths.clone()),CanvasView::Both)?;
        }
        for (id,a) in &edit.assets {
            let dir=player.cache_root.join(format!("{}-{}",a.hash,edit.fps));
            for hd in [false,true] {
                if let Some(path)=super::analysis::proxy_cache::cached_video(&paths[id],&dir,a,edit.fps,hd) {
                    if hd {player.proxies_hd.insert(id.clone(),path);} else {player.proxies.insert(id.clone(),path);}
                }
            }
        }
        anyhow::ensure!(!player.proxies_hd.is_empty(),"No indexed HD copy");
        let surfaces=[NativeSurface::new(),NativeSurface::new()];
        let mut ms=vec![];
        for at in [0,37,98,151,214,277,310,345,122,24] {
            let at=at%edit.duration();
            let before=surfaces.each_ref().map(|s|s.latest().map(|v|v.id));
            let now=Instant::now();
            player.start(edit.clone(),paths.clone(),at,false,CanvasView::Both,surfaces.clone());
            loop {
                if let Some((_,_,err))=player.poll(){anyhow::ensure!(err.is_none(),"{err:?}");break;}
                anyhow::ensure!(now.elapsed()<Duration::from_secs(20),"seek timed out");
                thread::sleep(Duration::from_millis(1));
            }
            for (i,s) in surfaces.iter().enumerate(){assert_ne!(s.latest().map(|v|v.id),before[i]);}
            ms.push(now.elapsed().as_millis());
            for (i,s) in surfaces.iter().enumerate() {
                assert_eq!(s.latest().unwrap().size, if i==0 {[1920,1080]} else {[1080,1920]});
            }
        }
        eprintln!("mode={stage} dual 1080p seek ms {ms:?}");
        ms.sort_unstable();
        if edit.duration() <= 600 {
            let now = Instant::now();
            player.start(edit.clone(), paths.clone(), 0, true, CanvasView::Both, surfaces.clone());
            loop {
                if let Some((_, done, err)) = player.poll() {
                    anyhow::ensure!(err.is_none(), "{err:?}");
                    if done { break; }
                }
                anyhow::ensure!(now.elapsed() < Duration::from_secs(60), "play timeout");
                thread::sleep(Duration::from_millis(3));
            }
            let views = player.stats.view_frames.each_ref().map(|v| v.load(Ordering::Relaxed));
            eprintln!("play {:?} startup_ms={} frames={views:?} skipped={} max_late_frames={}",
                now.elapsed(), player.stats.startup_ms.load(Ordering::Relaxed),
                player.stats.skipped.load(Ordering::Relaxed), player.stats.late_frames.load(Ordering::Relaxed));
            anyhow::ensure!(views.iter().all(|&v| v > 0));
            if stage=="prepared" {
                anyhow::ensure!(player.active_hd.as_ref().is_some_and(|hd| hd.hardware()), "MF fallback");
                anyhow::ensure!(views == [edit.duration(); 2], "dropped prepared HD frames");
            }
            assert!(player.full_motion);
        }
        eprintln!("mode={stage} median={} max={}",(ms[4]+ms[5])/2,ms[9]);
    }
    Ok(())
}
