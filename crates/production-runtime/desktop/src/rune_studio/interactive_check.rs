//! Debug-only, detached UI exercise. Drive the regular Edit desk and surface
//! observers. Live ingest is opt-in and requires a fresh isolated root.
//! This harness never starts streaming, recording, mic or screen capture.
use super::*;
use std::io::Write;

// The independent 60 Hz input generator is only needed for scrubs and
// grade edits. During play use the actual Studio heartbeat and display wake.
// Retain the original timer as an explicit stress case.
static PLAYING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
thread_local! { static RUN:std::cell::RefCell<Option<Trial>>=const{std::cell::RefCell::new(None)}; }
#[derive(Clone, Copy, PartialEq, Eq)]
enum Cameras {
    Synthetic,
    FaceTime,
    FaceTimeIPhone,
    FaceTimeMiniFhd,
}
fn cameras() -> Cameras {
    static MODE: std::sync::OnceLock<Cameras> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| match std::env::var("PRODUCER_DEV_CHECK_CAMERAS").as_deref() {
        Ok("facetime") => Cameras::FaceTime,
        Ok("facetime-iphone") => Cameras::FaceTimeIPhone,
        Ok("facetime-minifhd") => Cameras::FaceTimeMiniFhd,
        _ => Cameras::Synthetic,
    })
}
fn second_camera() -> Option<&'static str> {
    match cameras() {
        Cameras::FaceTimeIPhone => Some("iPhone Camera"),
        Cameras::FaceTimeMiniFhd => Some("MiniFHD"),
        _ => None,
    }
}
fn real_cameras() -> bool {
    cameras() != Cameras::Synthetic
}

struct Trial {
    sample: Option<(Instant, [u64; 4], u64, u64)>,
    file: std::fs::File,
    tab: usize,
    phase: usize,
    start: Instant,
    step: u64,
    prepared: bool,
}
impl Trial {
    fn new() -> Studio {
        let root = crate::workspace_root();
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(root.join("screen.txt"))
            .unwrap();
        writeln!(file, "Opening isolated Edit desk").unwrap();
        let handle = if real_cameras() {
            assert!(root.join("grid").is_file() && root.join("multiview").is_file());
            assert!(!root.join("room.json").exists(), "Use a fresh detached room");
            // Optionally stage an offline set fixture before starting the engine.
            // Keep the regular fresh-root guard and bind only enumerated cameras.
            if root.join("check-set.json").is_file() {
                let data = std::fs::read(root.join("check-set.json")).unwrap();
                let room: crate::model::RoomProject = serde_json::from_slice(&data).unwrap();
                assert!(room.inputs.is_empty() && room.mounted_set.is_some());
                std::fs::write(root.join("room.json"), data).unwrap();
                writeln!(file, "Set {:?}",room.mounted_set).unwrap();
            }
            let handle = engine::start(root.clone(), false).unwrap();
            let control = handle.clone();
            let mut status = file.try_clone().unwrap();
            std::thread::spawn(move || {
                for _ in 0..180 {
                    let cameras = crate::platform::cameras();
                    let find = |model: &str| cameras.as_array()?.iter()
                        .find(|d| d["name"].as_str().is_some_and(|v| v.contains(model)))?["id"]
                        .as_str().map(String::from);
                    if let Some(primary) = find("FaceTime") {
                        let requested = second_camera();
                        let secondary = requested.and_then(find).filter(|id| *id != primary);
                        if control.media.lock().unwrap().is_some() && requested.is_some() == secondary.is_some() {
                            let _ = writeln!(status, "Starting FaceTime{}", requested.map(|id| format!(" and {id}")).unwrap_or_default());
                            control.send(engine::RoomCommand::ConfigureInput {
                                source: "camera".into(), kind: "camera".into(), device: primary,
                            }).unwrap();
                            if let Some(device) = secondary {
                                control.send(engine::RoomCommand::AddInput {
                                    kind: "camera".into(), device,
                                }).unwrap();
                            }
                            return;
                        }
                    }
                    std::thread::sleep(Duration::from_millis(250));
                }
                let _ = writeln!(status, "Requested cameras unavailable");
            });
            handle
        } else {
            engine::initial_room(&root).unwrap().0
        };
        let mut snapshot = handle.snapshot();
        snapshot
            .project
            .workspace
            .apply_studio(WorkspaceCommand::EditDesk { enabled: true })
            .unwrap();
        snapshot.project.canvas.view = CanvasView::Both;
        let mut desk = Studio::new(root.clone());
        desk.page = Page::Studio;
        desk.live = Some(Live {
            handle,
            snapshot,
            performance: StudioPerformance::new(0),
            clip_view: Some(Default::default()),
            broadcast_view: Default::default(),
            surfaces: std::array::from_fn(|_| NativeSurface::new()),
            guest_thumbnail: NativeSurface::new(),
            worker: None,
            reviewing: Default::default(),
            previewing: Default::default(),
            guest_view: Default::default(),
            updated: Instant::now(),
        });
        desk.nle.bench_load(&root).unwrap();
        writeln!(file, "Loaded {} tabs", desk.nle.tabs().len()).unwrap();
        RUN.with(|state| {
            state.replace(Some(Self {
                file,
                sample: None,
                tab: 0,
                phase: 0,
                start: Instant::now(),
                step: 0,
                prepared: std::env::var("PRODUCER_DEV_MOTION_BENCH").as_deref() == Ok("screen-hd"),
            }))
        });
        desk
    }
    fn setup(desk: &mut Studio, wake: Waker) {
        timeline::setup(wake.clone());
        let display = monitor::DisplayWake::new(wake.clone());
        extra_signals(desk, display.live());
        desk.nle.set_monitor_waker(display.timeline());
        desk.display_wake = Some(display.clone());
        let stress = std::env::var_os("PRODUCER_DEV_STRESS_TIMER").is_some();
        std::thread::spawn(move || loop {
            if !stress && PLAYING.load(Ordering::Acquire) {
                std::thread::sleep(display.heartbeat());
            } else {
                std::thread::sleep(std::time::Duration::from_millis(16));
                wake();
            }
        });
    }
    fn poll(&mut self, desk: &mut Studio) -> bool {
        if let Some(display) = &desk.display_wake { display.polled(); }
        let live = desk.live.as_mut().unwrap();
        if self.phase == 0 && self.step == 0 {
            let _ = writeln!(self.file, "poll");
            self.step = 1;
        }
        let n = &mut desk.nle;
        let t = self.start.elapsed().as_secs_f64();
        let mut changed = false;
        let next = match self.phase {
            0 => {
                if real_cameras() && self.tab == 0 && self.step == 1 {
                    let ready = SIGNALS.with(|s| s.borrow().as_ref().unwrap().seen
                        .iter().all(|n| n.load(Ordering::Relaxed) >= 15));
                    if !ready {
                        if t > 80. {
                            let state = live.handle.snapshot();
                            let counts = SIGNALS.with(|s| s.borrow().as_ref().unwrap().seen
                                .each_ref().map(|n| n.load(Ordering::Relaxed)));
                            let _ = writeln!(self.file, "Missing camera frames {counts:?} {:?}", state.error);
                            n.shutdown_bench_decoders();
                            std::process::exit(2);
                        }
                        // Attach a newly populated surface before waiting for
                        // Rune to acknowledge its first native draw.
                        return true;
                    }
                    let current = live.handle.snapshot();
                    let data = &mut live.snapshot;
                    let ws = data.project.workspace.clone();
                    data.project = current.project;
                    data.project.workspace = ws;
                    data.project.canvas.view = CanvasView::Both;
                    // Camera permission and window activation are independent
                    // of the source decoder's priming budget.
                    self.start = Instant::now();
                    self.step = 2;
                    n.bench_prime();
                    return true;
                }
                n.bench_prime();
                if n.bench_primed() || t > 15. {
                    let _ = writeln!(
                        self.file,
                        "tab {} source_ready={} after {:.3}s",
                        self.tab,
                        n.bench_primed(),
                        t
                    );
                    if self.prepared {
                        n.poll_hd_preview();
                        // Wait for the ordinary asynchronous restore to finish
                        // before asking for a render on a cache miss.
                    }
                    true
                } else {
                    false
                }
            }
            1 => {
                if self.prepared && n.hd_preview_label() == "Prepare HD" && self.step == 0 {
                    n.prepare_hd_preview();
                    self.step = 1;
                    false
                } else if self.prepared && n.hd_preview_label() == "Cancel HD render" && t < 180. {
                    false
                } else {
                    let _ = writeln!(
                        self.file,
                        "{} prepared={} after {:.3}s status={}",
                        n.edit.name,
                        n.hd_preview_label().starts_with("Clear HD"),
                        t,
                        n.status
                    );
                    true
                }
            }
            2 => {
                if t < 2. {
                    if self.step as f64 <= t * 60. {
                        let pos = (1. - (1. - t).abs()) * (n.edit.duration() - 1) as f64;
                        n.scrub(pos.round() as u64);
                        changed = true;
                        self.step += 1;
                    }
                    false
                } else {
                    n.seek(n.edit.duration() / 3);
                    true
                }
            }
            3 => t > 0.32,
            4 => {
                if t < 2. {
                    if self.step as f64 <= t * 60. {
                        n.bench_grade(self.step);
                        self.step += 1;
                        changed = true;
                    }
                    false
                } else {
                    n.preview(None);
                    n.seek(0);
                    true
                }
            }
            5 => {
                if t > 0.35 {
                    let _ = writeln!(self.file, "drag {}", n.bench_log());
                    n.toggle_play();
                    true
                } else {
                    false
                }
            }
            6 => !n.playing || t > 50.,
            _ => {
                if t < 0.25 {
                    return false;
                }
                let _ = writeln!(self.file, "play {} status={}", n.bench_log(), n.status);
                let _ = writeln!(self.file, "{}", n.bench_delivery());
                SIGNALS.with(|s| {
                    if let Some(signals) = s.borrow().as_ref() {
                        if real_cameras() {
                            let sizes = signals.surfaces.each_ref().map(|s| s.latest().map(|f| f.size));
                            let third = match cameras() {
                                Cameras::FaceTimeIPhone => "iPhone",
                                Cameras::FaceTimeMiniFhd => "MiniFHD",
                                _ => "Program portrait",
                            };
                            let _ = writeln!(self.file, "Program, FaceTime, {third} sizes={sizes:?}");
                            return;
                        }
                        let _ = writeln!(
                            self.file,
                            "test signals drawn {:?} 1920x1080",
                            signals
                                .seen
                                .each_ref()
                                .map(|n| n.swap(0, Ordering::Relaxed))
                        );
                    }
                });
                self.tab += 1;
                if self.tab >= n.tabs().len() {
                    n.shutdown_bench_decoders();
                    let _ = writeln!(self.file, "done");
                    std::process::exit(0);
                }
                let id = n.tabs()[self.tab].0.to_owned();
                n.switch_tab(&id);
                self.phase = 0;
                self.start = Instant::now();
                self.step = 0;
                return true;
            }
        };
        if next {
            if real_cameras() && matches!(self.phase, 1..=6) {
                let current = live.handle.snapshot();
                let input2 = second_camera().and_then(|_| current.input_status.get("camera-2")).map_or(0, |i| i.frames);
                let outputs = live.handle.media.lock().unwrap().as_ref().map(|media| {
                    let read = |i: usize| media.counts[i].load(Ordering::Relaxed);
                    [read(3), read(4), read(0), input2]
                }).unwrap_or_default();
                let missed = current.skipped_render_deadlines;
                let refused = current.refused_frames;
                let drawn = SIGNALS.with(|s| s.borrow().as_ref().unwrap().seen
                    .each_ref().map(|n| n.swap(0, Ordering::Relaxed)));
                if let Some((start, frames, gaps, rejected)) = self.sample.take() {
                    let _ = writeln!(self.file,
                        "live phase={} dt={:.4} output={:?} missed={} refused={} drawn={drawn:?}",
                        self.phase, start.elapsed().as_secs_f64(), std::array::from_fn::<_, 4, _>(|i| outputs[i].saturating_sub(frames[i])),
                        missed.saturating_sub(gaps), refused.saturating_sub(rejected));
                } else {
                    self.sample = Some((Instant::now(), outputs, missed, refused));
                }
            }
            self.start = Instant::now();
            self.phase += 1;
            PLAYING.store(self.phase == 6, Ordering::Release);
            self.step = 0;
        }
        if self.phase == 0 {
            return false;
        }
        n.tick(live.handle.clone(), &live.snapshot) || changed || next
    }
}
pub(super) fn run() {
    std::panic::set_hook(Box::new(|info| {
        let _ = std::fs::write(crate::workspace_root().join("panic.txt"), format!("{info}"));
    }));
    rune::App::new(AppSpec {
        families: ("System Font, Inter", "ui-monospace"),
        setup: Some(Trial::setup),
        poll: Some(|s, _, _| RUN.with(|r| r.borrow_mut().as_mut().unwrap().poll(s))),
        ..AppSpec::new(
            "Producer • Private playback checks",
            (1320., 820.),
            Trial::new,
            |s, cx| {
                let width = cx.layout_size("app").map_or(1320., |v| v[0]);
                let height = cx
                    .layout_size("test-window")
                    .or_else(|| cx.layout_size("app"))
                    .map_or(820., |v| v[1]);
                render_desk(s, width, height)
            },
        )
    })
    .run()
}

// Real NativeSurface draws for a reproducible four-monitor stress test.
// Generated signals isolate display load from permissions, capture and network.
struct Signals {
    grid: bool,
    surfaces: [NativeSurface; 3],
    seen: Arc<[std::sync::atomic::AtomicU64; 3]>,
}
thread_local! {static SIGNALS: std::cell::RefCell<Option<Signals>> = const {std::cell::RefCell::new(None)};}
fn extra_signals(desk: &mut Studio, wake: Waker) {
    if !crate::workspace_root().join("multiview").is_file() {
        return;
    }
    let grid = crate::workspace_root().join("grid").is_file();
    let surfaces: [NativeSurface; 3] = if grid {
        use crate::workspace::{MonitorRoute, MonitorTarget};
        let l = desk.live.as_mut().unwrap();
        let ws = &mut l.snapshot.project.workspace;
        let routes = [
            (MonitorTarget::Program, CanvasView::Landscape),
            (MonitorTarget::Source("camera".into()), CanvasView::Landscape),
            match cameras() {
                Cameras::FaceTime => (MonitorTarget::Program, CanvasView::Vertical),
                Cameras::Synthetic => (MonitorTarget::Source("screen".into()), CanvasView::Landscape),
                _ => (MonitorTarget::Source("camera-2".into()), CanvasView::Landscape),
            },
        ];
        for (panel, (target, view)) in PanelId::AUX_MONITORS.into_iter().zip(routes.iter()) {
            ws.apply_studio(WorkspaceCommand::PlaceCenter { panel, index: None })
                .unwrap();
            ws.apply_studio(WorkspaceCommand::RouteMonitor {
                panel,
                route: MonitorRoute {
                    target: target.clone(),
                    view: *view,
                },
            })
            .unwrap();
        }
        l.handle.monitor_taps.configure(ws);
        if real_cameras() {
            l.handle.monitor_outputs.store(0, Ordering::Release);
            let _ = l.handle.monitor_taps.bind(wake.clone());
            l.worker = Some(monitor::spawn(
                l.handle.clone(), l.surfaces.clone(), l.guest_thumbnail.clone(),
                l.previewing.clone(), l.reviewing.clone(), l.guest_view.clone(),
            ).unwrap());
        }
        routes.map(|(t, view)| {
            let index = usize::from(view == CanvasView::Vertical);
            l.handle
                .monitor_taps
                .surface(&engine::monitor_taps::Feed::for_target(&t, index).unwrap())
                .unwrap()
        })
    } else {
        std::array::from_fn(|_| NativeSurface::new())
    };
    let seen = Arc::new([const { std::sync::atomic::AtomicU64::new(0) }; 3]);
    let batch = engine::monitor_taps::BatchWake::new(wake);
    for (i, s) in surfaces.iter().enumerate() {
        if !real_cameras() { s.set_waker(batch.waker()); }
        let seen = seen.clone();
        let last = std::sync::atomic::AtomicU64::new(0);
        s.set_observer(Arc::new(move |event| {
            if event.completed_at.is_none()
                && last.swap(event.frame_id, Ordering::Relaxed) != event.frame_id
            {
                seen[i].fetch_add(1, Ordering::Relaxed);
            }
        }));
    }
    SIGNALS.with(|s| {
        s.replace(Some(Signals {
            grid,
            surfaces: surfaces.clone(),
            seen,
        }))
    });
    if real_cameras() { return; }
    std::thread::spawn(move || {
        extern "C" {
            fn nr_stage_surface(p: *const u8, w: usize, h: usize) -> *mut std::ffi::c_void;
        }
        let start = Instant::now();
        let mut last = 0;
        loop {
            let id = (start.elapsed().as_secs_f64() * 30.) as u64 + 1;
            if id == last {
                std::thread::sleep(Duration::from_millis(1));
                continue;
            }
            last = id;
            for (i, s) in surfaces.iter().enumerate() {
                let mut y = vec![48 + 32 * i as u8; 1920 * 1080];
                let mut uv = vec![128; 1920 * 540];
                for row in y.chunks_exact_mut(1920) {
                    let x = ((id as usize) * (11 + i * 3)) % 1800;
                    row[x..x + 120].fill(214);
                }
                for row in uv.chunks_exact_mut(1920) {
                    row[..(i + 1) * 400].fill(88 + i as u8 * 31);
                }
                y.extend_from_slice(&uv);
                // SAFETY: nr_stage_surface consumes one complete tight NV12 image
                // and returns a retained, immutable IOSurface-backed pixel.
                let raw = unsafe { nr_stage_surface(y.as_ptr(), 1920, 1080) };
                let frame = Frame {
                    ptr: std::ptr::NonNull::new(raw).unwrap(),
                    at: id as f64 / 30.,
                    generation: id,
                    width: 1920,
                    height: 1080,
                };
                assert!(monitor::publish(s, &frame, id));
            }
            batch.flush();
        }
    });
}
fn render_desk(s: &Studio, width: f32, height: f32) -> El {
    SIGNALS.with(|a| {
        let value = a.borrow();
        let Some(signals) = value.as_ref() else {
            return desk_content(s, width, height);
        };
        if signals.grid {
            return desk_content(s, width, height);
        }
        let mut strip = row().w_full().h(126.).gap(2.);
        for (i, surface) in signals.surfaces.iter().enumerate() {
            strip = strip.child(
                el().size((width - 4.) / 3., 126.)
                    .fill(Color::BLACK)
                    .key(format!("signal-{i}"))
                    .native_surface(surface, SurfaceFit::Fit)
                    .child(title(
                        ["Program · test", "A · test", "B · test"][i],
                        11.,
                        600.,
                        TEXT,
                    )),
            );
        }
        col()
            .key("test-window")
            .w_full()
            .h_full()
            .child(strip)
            .child(
                col()
                    .size(width, height - 126.)
                    .child(desk_content(s, width, height - 126.)),
            )
    })
}
