use super::*;
use crate::{
    engine::monitor_taps::{self, Feed},
    workspace::MonitorTarget,
};
use rune::native_surface::{ByteFrame, ColorInfo, Format, Matrix, Transfer};
use std::sync::{Mutex, Weak};

pub(super) fn sources(l: &Live) -> Vec<(String, String)> {
    let p = &l.snapshot.project;
    let mut result = Vec::new();
    for lane in &p.lanes {
        if monitor_taps::source_slot(p, &lane.source).is_some()
            && !result.iter().any(|(id, _)| id == &lane.source)
        {
            result.push((lane.source.clone(), lane.label.clone()));
        }
    }
    for (i, id) in crate::model::GUEST_SOURCES.iter().enumerate() {
        if l.snapshot.stage_guest_video_ready(id) && !result.iter().any(|(k, _)| k == id) {
            result.push((id.to_string(), format!("Guest {}", i + 1)));
        }
    }
    result
}
pub(super) fn surface(l: &Live, target: &MonitorTarget, i: usize) -> Option<NativeSurface> {
    let tap = l
        .handle
        .monitor_taps
        .surface(&Feed::for_target(target, i)?)?;
    tap.latest()?;
    Some(tap)
}

// Camera, guest and generated inputs have independent storage. Let Rune
// import their IOSurfaces directly when it supports the color attachments.
pub(super) fn publish(surface: &NativeSurface, frame: &Frame, seq: u64) -> bool {
    #[cfg(target_os = "macos")]
    {
        use rune::native_surface::macos::PixelBuffer;
        extern "C" {
            fn CVPixelBufferGetIOSurface(pixel: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
        }
        // SAFETY: Frame retains this completed native buffer. The new retain
        // transfers to the surface and is independent of the capture callback.
        unsafe {
            if !CVPixelBufferGetIOSurface(frame.ptr.as_ptr()).is_null()
                && surface.last_error().is_none()
                && PixelBuffer::from_raw(frame.ptr.as_ptr())
                    .and_then(|pixel| surface.push(pixel, seq))
                    .is_ok()
            {
                return true;
            }
        }
    }
    publish_bytes(surface, frame, seq)
}

// The compositor's idle pool has three buffers per orientation. Rune may
// keep the current texture plus eight previous bindings per draw. Publishing
// pool pixels directly can permanently stall both Program outputs. Detach
// here on the monitor worker, never on the render or encoder thread.
pub(crate) fn publish_copy(surface: &NativeSurface, frame: &Frame, seq: u64) -> bool {
    #[cfg(target_os = "macos")]
    if surface.last_error().is_none() {
        if let Some(copy) = mirror(frame) {
            return publish(surface, &copy, seq);
        }
    }
    publish_bytes(surface, frame, seq)
}

#[cfg(target_os = "macos")]
fn mirror(frame: &Frame) -> Option<Frame> {
    unsafe extern "C" {
        fn nr_monitor_mirror(src: *mut std::ffi::c_void, w: usize, h: usize) -> *mut std::ffi::c_void;
    }
    // SAFETY: src remains retained throughout the copy. Frame owns the
    // returned +1 buffer and releases it after Rune takes its own retain.
    let mirror = unsafe { nr_monitor_mirror(frame.ptr.as_ptr(), frame.width, frame.height) };
    Some(Frame {
        ptr: std::ptr::NonNull::new(mirror)?,
        at: frame.at,
        generation: frame.generation,
        width: frame.width,
        height: frame.height,
    })
}

fn publish_bytes(surface: &NativeSurface, frame: &Frame, seq: u64) -> bool {
    pack(frame).is_some_and(|bytes| surface.push_bytes(bytes, seq).is_ok())
}

extern "C" {
    fn nr_monitor_planes(
        pixel: *mut std::ffi::c_void,
        w: usize,
        h: usize,
        y: *mut u8,
        uv: *mut u8,
    ) -> i32;
}
fn pack(f: &Frame) -> Option<ByteFrame> {
    let (w, h) = (f.width, f.height);
    if w > 16384 || h > 16384 || w == 0 || h == 0 {
        return None;
    }
    let n = w.checked_mul(h)?;
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn CVPixelBufferGetPixelFormatType(pixel: *mut std::ffi::c_void) -> u32;
            fn nr_monitor_bgra(pixel: *mut std::ffi::c_void, w: usize, h: usize, out: *mut u8) -> bool;
        }
        // Frame retains the pixel and the native reader verifies its exact size.
        if unsafe { CVPixelBufferGetPixelFormatType(f.ptr.as_ptr()) } == u32::from_be_bytes(*b"BGRA") {
            let mut pixels = vec![0; n.checked_mul(4)?];
            return unsafe { nr_monitor_bgra(f.ptr.as_ptr(), w, h, pixels.as_mut_ptr()) }
                .then_some(ByteFrame {
                    width: w as u32,
                    height: h as u32,
                    format: Format::Bgra,
                    color: ColorInfo { matrix: Matrix::Bt709, transfer: Transfer::Srgb },
                    planes: [pixels, Vec::new()],
                });
        }
    }
    if (w | h) % 2 != 0 { return None; }
    let mut y = vec![0; n];
    let mut uv = vec![0; n / 2];
    // The Arc at the call site owns the completed pixel for the duration of this copy.
    let fmt = unsafe { nr_monitor_planes(f.ptr.as_ptr(), w, h, y.as_mut_ptr(), uv.as_mut_ptr()) };
    Some(ByteFrame {
        width: w as u32,
        height: h as u32,
        format: match fmt {
            0 => Format::Nv12Video,
            1 => Format::Nv12Full,
            _ => return None,
        },
        color: ColorInfo {
            matrix: Matrix::Bt601,
            transfer: Transfer::Bt709,
        },
        planes: [y, uv],
    })
}
// Only the UI copy is conditional. The editor needs both orientations.
pub(super) fn output_mask(view: CanvasView, private: bool, pinned: bool, editor: bool) -> u8 {
    if editor {
        return 3;
    }
    if private && !pinned {
        return 0;
    }
    match view {
        CanvasView::Landscape => 1,
        CanvasView::Vertical => 2,
        CanvasView::Both => 3,
    }
}

// A busy slot keeps its previous picture for this tick. An empty slot
// actually lost its signal and needs to clear the auxiliary surface.
enum Sample {
    Busy,
    Ready(Option<Arc<Frame>>),
}
fn output(bus: &Mutex<Option<Arc<crate::platform::Shared>>>, index: usize) -> Sample {
    let media = match bus.try_lock() {
        Ok(slot) => slot.clone(),
        Err(_) => return Sample::Busy,
    };
    let Some(media) = media else {
        return Sample::Ready(None);
    };
    let Ok(slot) = media.frames[index + 3].try_lock() else {
        return Sample::Busy;
    };
    Sample::Ready(slot.clone())
}

// Anchor to the last scheduled deadline. Small sleep overshoots otherwise
// accumulate, periodically dropping a frame even with a steady 30 Hz source.
const MONITOR_PERIOD: Duration = Duration::from_nanos(1_000_000_000 / 30);
fn next_tick(previous: Instant, now: Instant) -> Instant {
    (previous + MONITOR_PERIOD).max(now)
}

// The timeline, Studio's 30 Hz housekeeping timer and the live worker used to
// request independent composites of the same window. Only the notification is
// shared here. Capture, the audio clock and each latest-frame slot stay separate.
#[derive(Clone)]
pub(super) struct DisplayWake {
    clock: Arc<Mutex<DisplayClock>>,
    wake: Waker,
}

struct DisplayClock {
    deadline: Instant,
    outstanding: bool,
    timeline: Option<Instant>,
    driving: bool,
    deferred_live: bool,
}

impl DisplayClock {
    // Let a normally paced timeline lead through small amounts of timer jitter.
    const MAX_GAP: Duration = Duration::from_millis(36);

    fn new(now: Instant) -> Self {
        Self {
            deadline: now + MONITOR_PERIOD,
            outstanding: false,
            timeline: None,
            driving: false,
            deferred_live: false,
        }
    }

    fn picture(&mut self, now: Instant, timeline: bool) -> bool {
        if timeline {
            // Landscape and portrait can land back to back. Count the pair
            // once for cadence detection, but still wake if Rune already polled.
            if let Some(previous) = self.timeline {
                let gap = now.saturating_duration_since(previous);
                if gap >= Duration::from_millis(8) {
                    self.driving = gap <= Self::MAX_GAP;
                    self.timeline = Some(now);
                }
            } else {
                self.timeline = Some(now);
            }
            self.deferred_live = false;
        }
        if self.outstanding && now < self.deadline {
            return false;
        }
        if !timeline && self.driving && !self.deferred_live && now < self.deadline {
            // A healthy timeline will wake us before the next live batch.
            // If playback pauses, either that batch or the timer takes over.
            self.deferred_live = true;
            return false;
        }
        if !timeline {
            self.driving = false;
        }
        self.deferred_live = false;
        self.deadline = now + Self::MAX_GAP;
        self.outstanding = true;
        true
    }

    fn heartbeat(&mut self, now: Instant) -> bool {
        if now < self.deadline {
            return false;
        }
        // Keep idle ticks phase locked. After suspension issue one poll,
        // never a burst of expired ticks.
        self.deadline += MONITOR_PERIOD;
        if self.deadline <= now {
            self.deadline = now + MONITOR_PERIOD;
        }
        self.driving = false;
        self.deferred_live = false;
        self.outstanding = true;
        true
    }
}

impl DisplayWake {
    pub(super) fn new(wake: Waker) -> Self {
        Self {
            clock: Arc::new(Mutex::new(DisplayClock::new(Instant::now()))),
            wake,
        }
    }
    fn picture(&self, timeline: bool) -> Waker {
        let display = self.clone();
        Arc::new(move || {
            let send = display.clock.lock().unwrap().picture(Instant::now(), timeline);
            if send {
                (display.wake)();
            }
        })
    }
    pub(super) fn timeline(&self) -> Waker {
        self.picture(true)
    }
    pub(super) fn live(&self) -> Waker {
        self.picture(false)
    }
    pub(super) fn polled(&self) {
        self.clock.lock().unwrap().outstanding = false;
    }
    pub(super) fn heartbeat(&self) -> Duration {
        let (send, due) = {
            let mut clock = self.clock.lock().unwrap();
            (clock.heartbeat(Instant::now()), clock.deadline)
        };
        if send {
            (self.wake)();
        }
        due.saturating_duration_since(Instant::now())
    }
}

// Route configuration runs on the UI thread. Check borrowed workspace routes
// before touching the render loop's input lock or cloning source identifiers.
#[derive(Default)]
pub(super) struct RouteCache(Vec<(PanelId, crate::workspace::MonitorRoute)>, Vec<String>);
impl RouteCache {
    pub(super) fn sync_project(&mut self, project: &crate::model::RoomProject, taps: &monitor_taps::Taps) -> bool {
        let ws = &project.workspace;
        // Only subscribe to thumbnail taps for panels rendering pictures.
        // Full-rate monitor assignments are routed separately in sync().
        let pictures = |id| ws.panel_mounted(id)
            && ws.panels[&id].view != crate::workspace::PanelView::Compact;
        let thumbnails = pictures(PanelId::Sources) || pictures(PanelId::Scenes)
            || pictures(PanelId::Controls)
            || ((pictures(PanelId::People) || pictures(PanelId::Assistant))
                && super::rehearsal::enabled(project));
        let ids = project.lanes.iter().filter(|lane| thumbnails && lane.kind == "video"
            && monitor_taps::source_slot(project, &lane.source).is_some()).map(|lane| &lane.source);
        self.sync(ws, ids, taps)
    }
    fn sync<'a>(&mut self, ws: &crate::workspace::Workspace, ids: impl Iterator<Item=&'a String> + Clone, taps: &monitor_taps::Taps) -> bool {
        if self.0.iter().map(|(id, route)| (*id, route)).eq(ws.aux_monitors()) && self.1.iter().eq(ids.clone()) {
            return false;
        }
        self.0.clear();
        self.0.extend(ws.aux_monitors().map(|(id, r)| (id, r.clone())));
        self.1.clear();
        self.1.extend(ids.cloned());
        taps.configure_with_sources(ws, &self.1);
        true
    }
}

pub(super) fn spawn(
    handle: Arc<Handle>,
    surfaces: [NativeSurface; 2],
    guest_thumbnail: NativeSurface,
    previewing: Arc<AtomicBool>,
    reviewing: Arc<AtomicBool>,
    guest_view: Arc<AtomicBool>,
) -> anyhow::Result<std::thread::JoinHandle<()>> {
    let closed = handle.closed.clone();
    let job = std::thread::Builder::new()
        .name("studio-monitor".into())
        .spawn(move || {
            // This worker mirrors the latest completed frame for the UI.
            // Use the same interactive QoS as the Program clock on macOS.
            #[cfg(target_os = "macos")]
            {
                unsafe extern "C" { fn pthread_set_qos_class_self_np(class: u32, relative: i32) -> i32; }
                // SAFETY: modifies only the calling thread, no retained state.
                unsafe { pthread_set_qos_class_self_np(0x21, 0); }
            }
            let mut previous: [Weak<Frame>; 2] = Default::default();
            let mut last_guest = Weak::new();
            let mut routes = monitor_taps::Routes::default();
            let mut next_thumbnail = Instant::now();
            let mut tapped = std::collections::BTreeMap::<Feed, (usize, Weak<Frame>)>::new();
            let mut seq = 0;
            let mut deadline = Instant::now();
            let mut linked = false;
            while !handle.closed.load(Ordering::Acquire) {
                if !linked {
                    if let Ok(media) = handle.media.try_lock() {
                        if let Some(primary) = media.as_ref() {
                            linked = primary.monitor_reader.get_or_init(std::thread::current).id()
                                == std::thread::current().id();
                        }
                    }
                }
                let rtc = handle.rtc_feed.try_lock().ok().and_then(|feed| feed.clone());
                let guest = guest_view.load(Ordering::Acquire);
                let review = reviewing.load(Ordering::Acquire);
                let preview = previewing.load(Ordering::Acquire);
                let mask = if guest {
                    1
                } else if review {
                    3
                } else {
                    handle.monitor_outputs.load(Ordering::Acquire)
                };
                let bus = if review {
                    &handle.set_edit_media
                } else if preview {
                    &handle.preview_media
                } else {
                    &handle.media
                };
                let mut busy = false;
                if mask != 0 {
                    for (i, surface) in surfaces.iter().enumerate() {
                        if mask & (1 << i) == 0 {
                            continue;
                        }
                        let next = if guest {
                            Sample::Ready(rtc.as_ref().and_then(|g| g.frame()))
                        } else {
                            output(bus, i)
                        };
                        if matches!(next, Sample::Busy) {
                            busy = true;
                            continue;
                        }
                        if let Sample::Ready(Some(frame)) = next {
                            let current = Arc::downgrade(&frame);
                            if previous[i].ptr_eq(&current) {
                                continue;
                            }
                            seq += 1;
                            let send = if guest { publish } else { publish_copy };
                            if send(surface, &frame, seq) {
                                previous[i] = current;
                                #[cfg(debug_assertions)]
                                if !guest && !review && !preview {
                                    if let Ok(slot) = bus.try_lock() {
                                        if let Some(trace) = slot.as_ref().and_then(|m| m.frame_trace.as_ref()) {
                                            trace.mark(true, i, frame.at, frame.generation, frame.width, frame.height);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                // Additional views always tap their own bus, even when the primary
                // Monitor is reviewing a set, auditioning a source or on Timeline.
                let ready = handle.monitor_taps.read_into(&mut routes);
                tapped.retain(|feed, _| routes.feeds.contains_key(feed));
                // Share full-rate auxiliary feeds. Source-only tiles need a
                // small fraction of that cadence, never a second decoder.
                let thumbnails_due = Instant::now() >= next_thumbnail;
                if thumbnails_due { next_thumbnail = Instant::now() + Duration::from_millis(150); }
                for (feed, tap) in &mut routes.feeds {
                    if tap.thumbnail_only && !thumbnails_due { continue; }
                    let sample = match feed {
                        Feed::Program(i) => output(&handle.media, *i),
                        Feed::Preview(i) if preview => output(&handle.preview_media, *i),
                        Feed::Preview(_) => Sample::Ready(None),
                        Feed::Input(_) if ready => Sample::Ready(tap.input.take()),
                        Feed::Input(_) => Sample::Busy,
                    };
                    let Sample::Ready(next) = sample else { continue };
                    if let Some(frame) = next {
                        let key = tap.surface.key();
                        let weak = Arc::downgrade(&frame);
                        if tapped
                            .get(feed)
                            .is_some_and(|(k, prev)| *k == key && prev.ptr_eq(&weak))
                        {
                            continue;
                        }
                        seq += 1;
                        let send = match feed {
                            Feed::Input(_) => publish,
                            Feed::Program(_) | Feed::Preview(_) => publish_copy,
                        };
                        if send(&tap.surface, &frame, seq) {
                            if let Some(value) = tapped.get_mut(feed) {
                                *value = (key, weak);
                            } else {
                                tapped.insert(feed.clone(), (key, weak));
                            }
                        }
                    } else if tapped.remove(feed).is_some() {
                        tap.surface.clear();
                    }
                }
                handle.monitor_taps.flush();
                // Fetch the guest tile last so it cannot stall the Program wake.
                if let Some(f) = rtc.as_ref().and_then(|feed| feed.thumbnail()) {
                    let current = Arc::downgrade(&f);
                    if !last_guest.ptr_eq(&current) {
                        seq += 1;
                        if publish(&guest_thumbnail, &f, seq) {
                            last_guest = current;
                        }
                    }
                }
                let now = Instant::now();
                if linked && !review && !guest && !preview {
                    // Follow actual GPU completions instead of racing another
                    // independent 30 Hz clock. Retain a timeout for lost frames,
                    // startup, source-only updates and shutdown.
                    // A failed try_lock consumes the completion wake.
                    // Retry that slot before the next 33 ms frame replaces it.
                    std::thread::park_timeout(if busy {
                        Duration::from_millis(2)
                    } else {
                        DisplayClock::MAX_GAP
                    });
                    deadline = Instant::now();
                } else {
                    deadline = next_tick(deadline, now);
                    if deadline > now {
                        std::thread::sleep(deadline - now);
                    }
                }
            }
        });
    if job.is_err() {
        closed.store(true, Ordering::Release);
    }
    Ok(job?)
}

// Share the hardware regression with the opt-in Dev proof, where the signed
// app has a Metal device even if a standalone test process does not.
#[cfg(all(target_os = "macos", any(test, debug_assertions)))]
pub(super) fn verify_monitor_history() -> anyhow::Result<()> {
    use anyhow::Context;
    use crate::platform::{Draw, NativeRoom, TextCache};
    use producer_native_media::boundary::OutputSize;
    let native = NativeRoom::new()?;
    let sizes = [
        OutputSize { width: 320, height: 180 },
        OutputSize { width: 180, height: 320 },
    ];
    native.prepare(sizes)?;
    let cache = TextCache::with_graphs(&[], &[])?;
    let inputs = std::array::from_fn(|_| None);
    let surfaces = [NativeSurface::new(), NativeSurface::new()];
    let mut retained = std::collections::VecDeque::new();
    for generation in 1..=24 {
        let draws = [Draw::solid([0., 0., 1., 1.], [generation as f32 / 24., 0., 0., 1.])];
        for (i, size) in sizes.iter().enumerate() {
            anyhow::ensure!(native.target.render(i, size.width, size.height, &draws, &inputs,
                &cache, crate::platform::host_time(), generation),
                "Program refused orientation {i} frame {generation}");
            let deadline = Instant::now() + Duration::from_secs(3);
            let frame = loop {
                if let Some(f) = native.shared.frame(i + 3).filter(|f| f.generation == generation) {
                    break f;
                }
                anyhow::ensure!(Instant::now() < deadline, "Program did not complete");
                std::thread::sleep(Duration::from_millis(2));
            };
            if generation == 1 || generation == 24 {
                let detached = mirror(&frame).context("monitor mirror")?;
                anyhow::ensure!(detached.ptr != frame.ptr, "Shared Program buffer");
                anyhow::ensure!(pack(&detached).context("mirror pixels")?.planes == pack(&frame).context("source pixels")?.planes, "Mirror mismatch");
            }
            anyhow::ensure!(publish_copy(&surfaces[i], &frame, generation), "Monitor copy failed");
            let shown = surfaces[i].latest().context("missing display frame")?;
            anyhow::ensure!(shown.id == generation, "Stale generation");
            anyhow::ensure!(shown.size == [size.width, size.height], "Wrong size");
            retained.push_back(shown);
            if retained.len() > 18 {
                retained.pop_front();
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[cfg(target_os = "macos")]
    fn packed_camera_fallback_preserves_odd_width_and_padded_rows() {
        let pixels = (0..(17 * 5 * 4)).map(|i| i as u8).collect::<Vec<_>>();
        // No IOSurface or connection to a display server is required.
        unsafe extern "C" {
            fn CVPixelBufferCreateWithBytes(
                allocator: *const std::ffi::c_void, width: usize, height: usize, format: u32,
                base: *mut u8, stride: usize, release: *const std::ffi::c_void,
                context: *mut std::ffi::c_void, attrs: *const std::ffi::c_void,
                out: *mut *mut std::ffi::c_void,
            ) -> i32;
        }
        let mut padded = vec![255; 80 * 5];
        for (row, data) in pixels.chunks_exact(68).enumerate() {
            padded[row * 80..row * 80 + 68].copy_from_slice(data);
        }
        let mut ptr = std::ptr::null_mut();
        // The padded vector outlives the buffer, which Frame releases at scope exit.
        assert_eq!(unsafe {
            CVPixelBufferCreateWithBytes(std::ptr::null(), 17, 5, u32::from_be_bytes(*b"BGRA"),
                padded.as_mut_ptr(), 80, std::ptr::null(), std::ptr::null_mut(), std::ptr::null(), &mut ptr)
        }, 0);
        let frame = Frame { ptr: std::ptr::NonNull::new(ptr).unwrap(),
            width: 17, height: 5, generation: 0, at: 0. };
        let packed = pack(&frame).unwrap();
        assert_eq!(packed.format, Format::Bgra);
        assert_eq!(packed.planes[0], pixels);
        assert!(publish_bytes(&NativeSurface::new(), &frame, 1));
    }

    #[test]
    fn compact_lists_do_not_demand_video_or_disable_real_monitors() {
        let mut p = crate::model::RoomProject::demo();
        let taps = monitor_taps::Taps::default();
        let mut cache = RouteCache::default();
        for panel in PanelId::ALL {
            p.workspace.apply(WorkspaceCommand::SetPanelView {
                panel, view: crate::workspace::PanelView::Compact,
            }).unwrap();
        }
        cache.sync_project(&p, &taps);
        let feed = Feed::Input("camera".into());
        assert!(!taps.active().contains_key(&feed));
        p.workspace.apply(WorkspaceCommand::PlaceCenter { panel: PanelId::Monitor3, index: None }).unwrap();
        cache.sync_project(&p, &taps);
        assert!(!taps.active()[&feed].thumbnail_only);
    }

    #[test]
    fn thumbnail_promotes_to_full_rate_and_reuses_surface_across_docks() {
        let mut p = crate::model::RoomProject::demo();
        let taps = monitor_taps::Taps::default();
        let mut cache = RouteCache::default();
        cache.sync_project(&p, &taps);
        let feed = Feed::Input("camera".into());
        let key = taps.surface(&feed).unwrap().key();
        assert!(taps.active()[&feed].thumbnail_only);
        for (panel, full) in [(PanelId::Sources, false), (PanelId::Monitor3, true)] {
            p.workspace.apply_studio(WorkspaceCommand::PlaceCenter { panel, index: None }).unwrap();
            cache.sync_project(&p, &taps);
            assert_eq!(taps.surface(&feed).unwrap().key(), key);
            assert_eq!(taps.active()[&feed].thumbnail_only, !full);
        }
        p.workspace.apply_studio(WorkspaceCommand::Visibility {
            panel: PanelId::Monitor3, visible: false,
        }).unwrap();
        cache.sync_project(&p, &taps);
        assert!(taps.active()[&feed].thumbnail_only);
        p.workspace.apply_studio(WorkspaceCommand::Visibility {
            panel: PanelId::Sources, visible: false,
        }).unwrap();
        for panel in [PanelId::Scenes, PanelId::Controls] {
            p.workspace.apply_studio(WorkspaceCommand::Visibility {panel,visible:true}).unwrap();
            cache.sync_project(&p, &taps);
            assert_eq!(taps.surface(&feed).unwrap().key(),key);
            assert!(taps.active()[&feed].thumbnail_only);
            p.workspace.apply_studio(WorkspaceCommand::Visibility {panel,visible:false}).unwrap();
        }
        cache.sync_project(&p, &taps);
        assert!(taps.surface(&feed).is_none());
    }

    #[test]
    #[cfg(target_os = "macos")]
    #[ignore = "Requires native Metal output"]
    fn retained_monitor_history_does_not_block_program() {
        verify_monitor_history().unwrap();
    }

    #[test]
    fn steady_transport_and_live_group_share_one_composite_per_tick() {
        let start = Instant::now();
        let mut clock = DisplayClock::new(start);
        let mut sends = 0;
        for i in 0..300 {
            let now = start + MONITOR_PERIOD * i;
            // First orientation wakes immediately. While the redraw is still
            // queued, the second orientation joins the same window request.
            assert!(clock.picture(now, true));
            assert!(!clock.picture(now + Duration::from_micros(40), true));
            clock.outstanding = false;
            sends += 1;
            if clock.picture(now + Duration::from_millis(15), false) {
                sends += 1;
            }
            clock.outstanding = false;
            assert!(!clock.heartbeat(now + Duration::from_millis(30)));
        }
        // Only the first batch arrives before timeline cadence is known.
        assert_eq!(sends, 301);
    }
    #[test]
    fn live_wakes_resume_after_pause_and_remain_independent_at_24fps() {
        let now = Instant::now();
        let mut clock = DisplayClock::new(now);
        let tick = |ms| now + Duration::from_millis(ms);
        assert!(clock.picture(now, true));
        clock.outstanding = false;
        assert!(clock.picture(tick(33), true));
        clock.outstanding = false;
        assert!(!clock.picture(tick(48), false));
        assert!(clock.heartbeat(tick(69)));
        clock.outstanding = false;
        assert!(clock.picture(tick(81), false));
        clock.outstanding = false;
        assert!(clock.picture(tick(103), true));
        clock.outstanding = false;
        assert!(clock.picture(tick(145), true));
        clock.outstanding = false;
        assert!(clock.picture(tick(151), false));
        // No wall-clock drift in Studio's ordinary idle updates.
        let due = clock.deadline;
        for i in 0..60 {
            assert!(clock.heartbeat(due + MONITOR_PERIOD * i + Duration::from_millis(2)));
        }
        assert_eq!(clock.deadline, due + MONITOR_PERIOD * 60);
    }
    #[test]
    fn stalled_polls_have_a_deadline_and_new_input_wakes_after_poll() {
        use std::sync::atomic::AtomicUsize;
        let calls = Arc::new(AtomicUsize::new(0));
        let count = calls.clone();
        let display = DisplayWake::new(Arc::new(move || {
            count.fetch_add(1, Ordering::Relaxed);
        }));
        let timeline = display.timeline();
        let live = display.live();
        timeline();
        live();
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        display.polled();
        timeline();
        assert_eq!(calls.load(Ordering::Relaxed), 2);
        let mut clock = display.clock.lock().unwrap();
        let expired = clock.deadline;
        assert!(clock.picture(expired, false));
    }
    #[test]
    fn unchanged_monitor_routes_skip_configuration_until_a_panel_changes() {
        use crate::workspace::Workspace;
        let taps = monitor_taps::Taps::default();
        let mut cache = RouteCache::default();
        let mut ws = Workspace::default();
        ws.apply_studio(WorkspaceCommand::PlaceCenter {
            panel: PanelId::Monitor2,
            index: None,
        }).unwrap();
        assert!(cache.sync(&ws, std::iter::empty(), &taps));
        assert!(!cache.sync(&ws, std::iter::empty(), &taps));
        assert!(taps.surface(&Feed::Program(0)).is_some());
        assert!(cache.sync(&Workspace::default(), std::iter::empty(), &taps));
        assert!(taps.active().is_empty());
    }
    #[test]
    fn busy_bus_does_not_clear_a_live_picture_or_block_other_monitors() {
        let bus = Mutex::new(None);
        let locked = bus.lock().unwrap();
        assert!(matches!(output(&bus, 0), Sample::Busy));
        assert!(matches!(output(&Mutex::new(None), 1), Sample::Ready(None)));
        drop(locked);
        assert!(matches!(output(&bus, 0), Sample::Ready(None)));
    }
    #[test]
    fn monitor_phase_absorbs_sleep_jitter_without_queuing_catchup_frames() {
        let start = Instant::now();
        let mut due = start;
        for _ in 0..30 {
            due = next_tick(due, due + Duration::from_millis(3));
        }
        assert_eq!(due, start + MONITOR_PERIOD * 30);
        let late = due + Duration::from_millis(150);
        assert_eq!(next_tick(due, late), late);
        assert_eq!(next_tick(late, late), late + MONITOR_PERIOD);
    }
    #[test]
    fn only_copy_visible_program_views() {
        for (view, expected) in [
            (CanvasView::Landscape, 1),
            (CanvasView::Vertical, 2),
            (CanvasView::Both, 3),
        ] {
            assert_eq!(output_mask(view, false, false, false), expected);
            assert_eq!(output_mask(view, true, false, false), 0);
            assert_eq!(output_mask(view, true, true, false), expected);
            assert_eq!(output_mask(view, true, false, true), 3);
        }
    }
}
