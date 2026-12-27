//! Rune owns the operator window. The native engine owns capture, timing, recording and output.
mod motion_cue;
mod brand_review;
mod catalog;
mod onboarding;
mod channels;
mod chat;
mod voice;
mod editor;
mod glyphs;
mod mixer;
mod monitor;
pub(crate) use monitor::publish_copy as publish_show_frame;
#[cfg(all(debug_assertions, target_os = "macos"))]
mod panel_proof;
#[cfg(all(debug_assertions, target_os = "macos"))]
pub(crate) mod studio_capture;
mod source_tools;
mod network;
mod panels;
#[cfg(test)] mod test_capture;
mod panel_frame;
mod controls;
mod theme;
mod people;
mod rehearsal;
mod publish;
mod quick_controls;
mod publish_options;
mod publish_history;
mod settings;
mod set_library;
mod layout_posters;
mod second_controller;
mod set_sources;
mod show_cues;
pub(crate) mod timeline;
mod updates;
mod release_show;
use crate::{
    engine::{self, Handle, RoomCommand, Snapshot},
    model::CanvasView,
    platform::Frame,
    studio_presets::Setup,
    workspace::{Edge, PanelId, WorkspaceCommand},
};
use rune::{
    col, el, row, text, text_input, tok::TextStyle, AppSpec, Color, Cx, El, NativeSurface,
    SurfaceFit, TextEdit, Tx, Waker,
};
use serde_json::json;
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};

const BG: u32 = 0x080d14;
const PANEL: u32 = 0x0c141e;
const SURFACE: u32 = 0x14222d;
const TEXT: u32 = 0xe4edf3;
const MUTED: u32 = 0x8ca2af;
const MINT: u32 = 0x78ddba;
fn color(c: u32) -> Color {
    theme::color(c)
}
fn title(s: impl Into<String>, size: f32, weight: f32, c: u32) -> El {
    text(s.into())
        .font(TextStyle::new(size, weight))
        .color(color(c))
        .truncate()
        .min_w(0.)
}
fn button(
    key: impl Into<String>,
    name: impl Into<String>,
    active: bool,
    f: impl Fn(&mut Studio) + 'static,
) -> El {
    let name = name.into();
    el().key(key.into())
        .role("button")
        .label(name.clone())
        .focusable(true)
        .radius(panel_frame::CONTROL)
        .px(8.)
        .h(28.)
        .center()
        .fill(color(if active { theme::TOOL_SELECTED } else { SURFACE }))
        .hover_fill(color(if active { theme::SELECTED_HOVER } else { theme::GRIP_HOVER }))
        .press_fill(color(theme::ROW)).focus_ring(2., 2., color(theme::SLIDER_VALUE))
        .child(title(&name, 12., if active { 600. } else { 500. }, TEXT)
            .min_w(0.).shrink().help_when_truncated(name.clone()))
        .on_press(f)
}
fn command(key: impl Into<String>, name: impl Into<String>, active: bool, c: RoomCommand) -> El {
    button(key, name, active, move |s| s.send(c.clone()))
}
fn field(
    key: &'static str,
    value: &TextEdit,
    get: impl for<'a> Fn(&'a mut Studio) -> &'a mut TextEdit + 'static,
) -> El {
    text_input(value, TextStyle::new(13., 450.))
        .key(key)
        .label(match key {
            "assistant-input" => "Message to studio assistant",
            "email" => "Boomin email",
            "code" => "Verification code",
            "studio-name" => "Studio name",
            "profile-name" => "Workspace display name",
            "profile-username" => "Public username",
            "brand-review-handle" => "TikTok handle",
            "qa-line-one" => "Question, line 1",
            "qa-line-two" => "Question, line 2",
            _ => key,
        })
        .placeholder(
            if key.starts_with("assistant") {
                "Ask Assistant…"
            } else if key == "brand-review-handle" {
                "@handle"
            } else {
                ""
            },
            color(MUTED),
        )
        .w_full()
        .min_w(0.)
        .h(32.)
        .px(8.)
        .radius(5.)
        .fill(color(SURFACE))
        .color(color(TEXT))
        .focus_ring(2., 1., color(theme::SLIDER_VALUE))
        .on_edit(get)
}
#[derive(PartialEq, Clone, Copy)]
enum Page {
    Studios,
    Starters,
    Studio,
    Settings,
}
struct StudioPerformance {
    sampled: Instant,
    cpu_seconds: Option<f64>,
    frames: u64,
    cpu: Option<f64>,
    fps: Option<f64>,
}

impl StudioPerformance {
    fn new(frames: u64) -> Self {
        Self { sampled: Instant::now(), cpu_seconds: Self::process_seconds(), frames, cpu: None, fps: None }
    }

    #[cfg(unix)]
    fn process_seconds() -> Option<f64> {
        let mut usage = std::mem::MaybeUninit::uninit();
        // getrusage initializes the record when it returns success.
        if unsafe { libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) } != 0 { return None; }
        let usage = unsafe { usage.assume_init() };
        let seconds = |t: libc::timeval| t.tv_sec as f64 + t.tv_usec as f64 / 1_000_000.;
        Some(seconds(usage.ru_utime) + seconds(usage.ru_stime))
    }
    #[cfg(not(unix))]
    fn process_seconds() -> Option<f64> { None }

    fn update(&mut self, counts: [u64; 2]) {
        let elapsed = self.sampled.elapsed().as_secs_f64();
        if elapsed < 1. { return; }
        let frames = counts[0].max(counts[1]);
        self.fps = frames.checked_sub(self.frames).map(|delta| delta as f64 / elapsed);
        let cpu = Self::process_seconds();
        self.cpu = cpu.zip(self.cpu_seconds).map(|(new, old)| 100. * (new - old).max(0.) / elapsed);
        self.frames = frames;
        self.cpu_seconds = cpu;
        self.sampled = Instant::now();
    }
}

struct Live {
    performance: StudioPerformance,
    handle: Arc<Handle>,
    snapshot: Snapshot,
    broadcast_view: (crate::broadcast::Status, bool),
    clip_view: Option<(crate::clips::Status, Arc<Vec<crate::clips::Saved>>)>,
    surfaces: [NativeSurface; 2],
    guest_thumbnail: NativeSurface,
    worker: Option<std::thread::JoinHandle<()>>,
    reviewing: Arc<AtomicBool>,
    previewing: Arc<AtomicBool>,
    guest_view: Arc<AtomicBool>,
    updated: Instant,
}
impl Live {
    fn start(path: PathBuf, pending: Option<String>, capture: bool) -> anyhow::Result<Self> {
        let listener = crate::ipc::reserve(&path)?;
        crate::starter_sets::install(&path)?;
        let handle = engine::start(path.clone(), capture && pending.is_none())?;
        if let Err(e) = crate::ipc::serve(listener, handle.clone()) {
            handle.closed.store(true, Ordering::Release);
            return Err(e);
        }
        let snap = handle.snapshot();
        if !rehearsal::enabled(&snap.project) {
            crate::room_share::maintain_presence(&handle);
        }
        if pending.is_some() {
            *handle.pending_rtc_link.lock().unwrap() = pending;
        } else if capture && std::env::var_os("PRODUCER_PROGRAM_CAMERAS_ONLY").is_none() {
            let has = |name| snap.project.lanes.iter().any(|l| l.source == name);
            if let Err(e) = handle.send(RoomCommand::Capture {
                camera: has("camera"),
                screen: false,
                mic: has("microphone") && std::env::var_os("PRODUCER_NO_AUTO_MICROPHONE").is_none(),
            }) {
                handle.closed.store(true, Ordering::Release);
                return Err(e);
            }
        }
        let surfaces = std::array::from_fn(|_| NativeSurface::new());
        let previewing = Arc::new(AtomicBool::new(snap.previewing));
        let reviewing = Arc::new(AtomicBool::new(false));
        let guest_view = Arc::new(AtomicBool::new(false));
        let guest_thumbnail = NativeSurface::new();
        let worker = monitor::spawn(
            handle.clone(),
            surfaces.clone(),
            guest_thumbnail.clone(),
            previewing.clone(),
            reviewing.clone(),
            guest_view.clone(),
        ).inspect_err(|_| handle.closed.store(true, Ordering::Release))?;
        Ok(Self {
            handle,
            performance: StudioPerformance::new(snap.output_frames[0].max(snap.output_frames[1])),
            snapshot: snap,
            clip_view: None,
            broadcast_view: Default::default(),
            surfaces,
            guest_thumbnail,
            worker: Some(worker),
            guest_view,
            reviewing,
            previewing,
            updated: Instant::now(),
        })
    }
    fn sync_monitor_outputs(&self, private: bool, editing: bool) {
        let project = &self.snapshot.project;
        let mask = if editing || project.workspace.monitor_mounted(PanelId::Monitor) {
            monitor::output_mask(project.canvas.view, private, project.workspace.layout.pin_program, editing)
        } else {
            0
        };
        self.handle.monitor_outputs.store(mask, Ordering::Release);
    }
    fn accept_snapshot(&mut self, mut next: Snapshot, switching: bool) {
        if switching {
            // Keep the entire projected layout, including resizes parked on
            // other tabs. Program and controller updates can still arrive.
            std::mem::swap(&mut next.project.workspace, &mut self.snapshot.project.workspace);
        }
        self.snapshot = next;
    }
    fn refresh(&mut self, switching: bool) -> bool {
        if self.updated.elapsed() < Duration::from_millis(150) {
            // Keep expensive project snapshots throttled, but never hold a take
            // or a transport edge behind the housekeeping timer. No wait on
            // the control thread and no clone for an ordinary motion tick.
            let transport_changed = self.handle.snapshot.try_lock().is_ok_and(|now| {
                (now.program_kind == "show" || self.snapshot.program_kind == "show")
                    && (now.program_revision != self.snapshot.program_revision
                        || now.program_playing != self.snapshot.program_playing)
            });
            if !transport_changed {
                return false;
            }
        }
        if let Ok(media) = self.handle.media.try_lock() {
            if let Some(media) = media.as_ref() {
                // Count completed Program frames directly. Snapshot delivery
                // can stall while a new scene compiles or saves to disk.
                self.performance.update([3, 4].map(|i| media.counts[i].load(Ordering::Relaxed)));
                if let Some(view) = media.clips.try_view() { self.clip_view = Some(view); }
                if let Some(view) = media.broadcast.try_view() { self.broadcast_view = view; }
            }
        }
        let Some(snapshot) = self.handle.try_snapshot() else { return false };
        self.accept_snapshot(snapshot, switching);
        self.previewing
            .store(self.snapshot.previewing, Ordering::Release);
        self.guest_view.store(
            self.snapshot.producer_rtc["role"] == "guest"
                && self.snapshot.producer_rtc["phase"] == "connected",
            Ordering::Release,
        );
        self.updated = Instant::now();
        true
    }
    fn switch_blocker(&self) -> Option<&'static str> {
        let state = self.handle.snapshot();
        if state.recording || state.take.busy() {
            return Some("Finish the recording before switching studios.");
        }
        if let Some(media) = self.handle.media.lock().unwrap().as_ref() {
            if media.broadcast.active() {
                return Some("Stop the broadcast before switching studios.");
            }
            if media.clips.status().saving {
                return Some("Wait for the clip to finish saving before switching studios.");
            }
        }
        state.producer_rtc["phase"].as_str()
            .filter(|phase| !matches!(*phase, "idle" | "ended" | "failed"))
            .map(|_| "Leave the call before switching studios.")
    }
}
impl Drop for Live {
    fn drop(&mut self) {
        self.handle.monkey.end_browser();
        self.handle.closed.store(true, Ordering::Release);
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}
struct RoomTransition {
    preview_set: Option<String>,
    tour: bool,
    started: Instant,
    opening: bool,
    result: mpsc::Receiver<anyhow::Result<Option<Live>>>,
}

struct Studio {
    #[cfg(all(debug_assertions, target_os = "macos"))]
    capture_view: Option<(studio_capture::Panel, f32, f32)>,
    nle: crate::nle::Session,
    updates: updates::Updates,
    release_show: release_show::Viewer,
    room_transition: Option<RoomTransition>,
    chat: chat::Chat,
    editor: Option<editor::Editor>,
    set_library: set_library::Library,
    job_rx: mpsc::Receiver<(PathBuf, anyhow::Result<String>)>,
    job_tx: mpsc::Sender<(PathBuf, anyhow::Result<String>)>,
    base: PathBuf,
    page: Page,
    rooms: Vec<catalog::RoomEntry>,
    card_menu: Option<catalog::Manage>,
    live: Option<Live>,
    error: String,
    wake_stop: Arc<AtomicBool>,
    display_wake: Option<monitor::DisplayWake>,
    monitor_routes: monitor::RouteCache,
    name: TextEdit,
    setup: Setup,
    creating: Option<(Setup, bool)>,
    tour: Option<usize>,
    pending: Option<String>,
    quiet: bool,
    resize: Option<WorkspaceCommand>,
    pending_resize: Option<(Option<WorkspaceCommand>, mpsc::Receiver<serde_json::Value>)>,
    source_tools: source_tools::Ui,
    desk_ui: panels::DeskUi,
    editing_docks: bool,
    moving_panel: Option<PanelId>,
    drag_tile: Option<(PanelId, [f32; 2])>,
    studio_panels: bool,
    panel_menu: Option<panels::PanelTarget>,
    set_selection: Option<editor::ControllerSelection>,
    pending_trim: Option<RoomCommand>,
    channels: channels::Channels,
    show_tour: bool,
    controller_window: second_controller::Launcher,
    first_studio: bool,
    choose_layout: bool,
    pending_link: Option<(crate::room_share::LinkKind, Option<PanelId>, String)>,
    activity: bool,
    switch_notice: Option<&'static str>,
    show_chat: bool,
    settings: settings::Settings,
    studio_settings: Option<settings::StudioSheet>,
    browser_visible: bool,
    scenes: panels::SceneUi,
    mixer_scrub: Option<(f32, Instant)>,
    network: network::Network,
    publish: publish::Publish,
    quick_controls: quick_controls::QuickControls,
    audio_ui: panels::AudioUi,
    dj_deck: usize,
    sound_library: bool,
    sound_query: TextEdit,
    pan_grab: Option<([f32; 2], [f32; 2])>,
    people_settings: bool,
    people: people::People,
    clip_settings: bool,
    clip_desk: panels::clips::Desk,
    camera_info: serde_json::Value,
    source: Option<(String, PanelId, String)>,
    marquee: TextEdit,
    marquee_cue: Option<(String, String)>,
    city_slot: Option<crate::weather::CitySlot>,
    city_query: TextEdit,
    city_results: Vec<crate::weather::Place>,
    city_searched: String,
    city_worker: Option<mpsc::Receiver<anyhow::Result<Vec<crate::weather::Place>>>>,
    headline: TextEdit,
    brand_review: brand_review::Review,
    qa_question: Option<[TextEdit; 2]>,
    mic_delay_edit: Option<((String, String, String), TextEdit)>,
    expanded_rundown: Option<String>,
    folded_shots: std::collections::BTreeSet<String>,
    controller_scrubs: std::collections::BTreeMap<(String, String), panels::ControllerScrub>,
    controller_folds: std::collections::BTreeSet<String>,
    pending_controller_text: std::collections::BTreeMap<String, (String, mpsc::Receiver<serde_json::Value>)>,
    controller_edits: std::collections::BTreeMap<String, TextEdit>,
    motion_pickers: std::collections::BTreeMap<String, String>,
    viewpoint: panels::viewpoint::State,
    folded_global_controls: std::collections::BTreeSet<String>,
    compact_control: Option<(String, crate::workspace::DockControl)>,
    expanded_layout_controls: std::collections::BTreeSet<String>,
    slot_picker: Option<(String, String)>,
    headline_notice: Option<(String, &'static str)>,
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    camera: crate::virtual_camera::Camera,
}
// Recording folders use nanoseconds and replay IDs use milliseconds. Convert
// to seconds at the call site so both views show the same local clock.
fn local_stamp(seconds: u64) -> Option<(String, String)> {
    #[cfg(unix)]
    {
        let time = libc::time_t::try_from(seconds).ok()?;
        // SAFETY: localtime_r initializes the stack-local tm on success.
        let mut tm = std::mem::MaybeUninit::<libc::tm>::uninit();
        if !unsafe { libc::localtime_r(&time, tm.as_mut_ptr()) }.is_null() {
            let t = unsafe { tm.assume_init() };
            return Some((format!("{:02}/{:02}", t.tm_mon + 1, t.tm_mday),
                format!("{:02}:{:02}:{:02}", t.tm_hour, t.tm_min, t.tm_sec)));
        }
    }
    None
}

impl Studio {
    fn header_label(&self, id: PanelId) -> bool {
        self.panel_labels() && self.live.as_ref().is_some_and(|l|
            l.snapshot.project.workspace.panels[&id].header == crate::workspace::HeaderMode::Standard)
    }
    fn panel_view(&self, id: PanelId) -> crate::workspace::PanelView {
        self.live.as_ref().map(|l| l.snapshot.project.workspace.panels[&id].view).unwrap_or_default()
    }
    fn expanded_view(&self, id: PanelId) -> bool {
        self.panel_view(id)==crate::workspace::PanelView::Expanded
    }
    fn compact_view(&self, id: PanelId) -> bool {
        self.panel_view(id) == crate::workspace::PanelView::Compact
    }
    fn panel_labels(&self) -> bool {
        self.live.as_ref().is_some_and(|l| l.snapshot.project.workspace.layout.panel_labels)
    }
    fn dev_startup_studio(&self) -> PathBuf {
        let saved = std::fs::read(self.base.join("last-studio.json")).ok()
            .and_then(|bytes| serde_json::from_slice::<PathBuf>(&bytes).ok())
            .filter(|path| path.components().all(|part| matches!(part, std::path::Component::Normal(_))))
            .map(|path| self.base.join(path));
        saved.filter(|path| path.join("room.json").is_file()).unwrap_or_else(|| self.base.clone())
    }

    fn new(base: PathBuf) -> Self {
        let rooms = catalog::catalog(&base);
        let error = rooms
            .as_ref()
            .err()
            .map(ToString::to_string)
            .unwrap_or_default();
        let (job_tx, job_rx) = mpsc::channel();
        Self {
            #[cfg(all(debug_assertions, target_os = "macos"))]
            capture_view: None,
            room_transition: None,
            nle: Default::default(),
            job_tx,
            job_rx,
            editor: None,
            set_library: Default::default(),
            chat: Default::default(),
            base,
            page: Page::Studios,
            updates: Default::default(),
            release_show: Default::default(),
            rooms: rooms.unwrap_or_default(),
            card_menu: None,
            error,
            live: None,
            wake_stop: Default::default(),
            display_wake: None,
            monitor_routes: Default::default(),
            name: TextEdit::new(""),
            setup: Setup::default(),
            creating: None,
            tour: None,
            pending: None,
            quiet: crate::CHROMIUM_DEV_BUILD || std::env::var_os("PRODUCER_NO_AUTO_CAPTURE").is_some(),
            resize: None,
            pending_resize: None,
            source_tools: Default::default(),
            desk_ui: Default::default(),
            editing_docks: false,
            drag_tile: None,
            studio_panels: false,
            moving_panel: None,
            panel_menu: None,
            set_selection: None,
            pending_trim: None,
            channels: Default::default(),
            show_tour: true,
            controller_window: Default::default(),
            first_studio: false,
            choose_layout: false,
            pending_link: None,
            activity: false,
            switch_notice: None,
            show_chat: false,
            settings: Default::default(),
            network: Default::default(),
            publish: Default::default(),
            quick_controls: Default::default(),
            audio_ui: Default::default(),
            dj_deck: 0,
            sound_library: false,
            sound_query: TextEdit::new(""),
            pan_grab: None,
            people_settings: false,
            people: Default::default(),
            clip_settings: false,
            clip_desk: Default::default(),
            camera_info: Default::default(),
            source: None,
            marquee: TextEdit::new(""),
            marquee_cue: None,
            city_slot: None,
            city_query: TextEdit::new(""),
            studio_settings: None,
            browser_visible: false,
            scenes: Default::default(),
            mixer_scrub: None,
            city_searched: String::new(),
            city_results: vec![],
            city_worker: None,
            headline: TextEdit::new(""),
            brand_review: Default::default(),
            qa_question: None,
            mic_delay_edit: None,
            expanded_rundown: None,
            folded_shots: Default::default(),
            controller_scrubs: Default::default(),
            controller_folds: Default::default(),
            controller_edits: Default::default(),
            pending_controller_text: Default::default(),
            motion_pickers: Default::default(),
            viewpoint: Default::default(),
            folded_global_controls: Default::default(),
            expanded_layout_controls: Default::default(),
            compact_control: None,
            slot_picker: None,
            headline_notice: None,
            #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
            camera: Default::default(),
        }
    }
    fn open(&mut self, path: PathBuf) {
        self.open_prepared(Some(path.clone()), false, move || Ok(path));
    }
    fn open_remote(&mut self, brand: String, room: crate::boomin_account::RemoteRoom, creation: Option<(Setup, bool)>) {
        let base = self.base.clone();
        let Some(account) = &self.settings.account else { return };
        if account.login.brand != brand { return; }
        let storage = account.login.storage_brand.clone();
        let path = crate::boomin_account::room_path(&base, &storage, room.id);
        self.open_prepared(Some(path), creation.is_some_and(|(_, tour)| tour), move ||
            crate::boomin_account::prepare_room(&base, &storage, &brand, &room, creation.map(|(setup, _)| setup)));
    }
    fn open_prepared(&mut self, existing: Option<PathBuf>, tour: bool, prepare: impl FnOnce() -> anyhow::Result<PathBuf> + Send + 'static) {
        if self.room_transition.is_some() { return; }
        self.switch_notice = None;
        if let Some(l) = &self.live {
            if Some(&l.handle.root) == existing.as_ref() {
                self.page = Page::Studio;
                return;
            }
            if let Some(reason) = l.switch_blocker() {
                self.switch_notice = Some(reason);
                return;
            }
        }
        let pending = self.pending.clone();
        let capture = !self.quiet;
        self.transition(true, move || {
            let live = Live::start(prepare()?, pending, capture)?;
            #[cfg(all(debug_assertions, target_os = "macos"))]
            let live = panel_proof::capture(rehearsal::cue_broadcast(live));
            Ok(Some(live))
        });
        if let Some(t) = &mut self.room_transition { t.tour = tour; }
    }
    fn transition(&mut self, opening: bool, task: impl FnOnce() -> anyhow::Result<Option<Live>> + Send + 'static) {
        let (send, result) = mpsc::channel();
        self.clip_desk = Default::default();
        self.room_transition = Some(RoomTransition { preview_set: None, tour: false, started: Instant::now(), opening, result });
        std::thread::spawn(move || { let _ = send.send(task()); });
    }
    fn remember_cloud_studio_set(&mut self) {
        let (Some(live), Some(account)) = (&self.live, &mut self.settings.account) else { return };
        let project = &live.handle.snapshot().project;
        let used = project.last_output_set.as_ref().or(project.mounted_set.as_ref());
        if let Some(studio) = account.rooms.iter_mut().find(|entry| crate::boomin_account::room_path(&self.base, &account.login.storage_brand, entry.id) == live.handle.root) {
            studio.last_set = used.map(|id| crate::model::set_label(id));
        }
    }
    fn close_room(&mut self) {
        if self.room_transition.is_some() { return; }
        if let Some(reason) = self.live.as_ref().and_then(Live::switch_blocker) {
            self.switch_notice = Some(reason);
            return;
        }
        self.chat.voice = Default::default();
        self.remember_cloud_studio_set();
        if let Some(live) = self.live.take() {
            self.nle.reset_room();
            self.transition(false, move || {
                let handle = live.handle.clone();
                drop(live);
                while !handle.done.load(Ordering::Acquire) { std::thread::sleep(Duration::from_millis(10)); }
                Ok(None)
            });
        }
    }
    fn sync_studio_title(&self) {
        let (Some(live), Some(account)) = (&self.live, &self.settings.account) else { return };
        let Some(studio) = account.rooms.iter().find(|r| crate::boomin_account::room_path(&self.base, &account.login.storage_brand, r.id) == live.handle.root) else { return };
        if let Some(title) = studio.title.as_ref().filter(|name| **name != live.snapshot.project.production.title) {
            let _ = live.handle.send(RoomCommand::RenameStudio { title: title.clone() });
        }
    }
    fn finish_open(&mut self, result: anyhow::Result<Live>) {
        match result {
            Ok(l) => {
                self.tour = None;
                self.source_tools = Default::default();
                self.clip_desk = Default::default();
                #[cfg(debug_assertions)]
                rehearsal::prepare_decks(&l);
                self.audio_ui = Default::default();
                self.sound_query = TextEdit::new("");
                self.sound_library = false;
                self.dj_deck = 0;
                self.show_chat = false;
                self.clip_settings = false;
                #[cfg(debug_assertions)]
                { self.source_tools.rehearsal = std::env::var_os("PRODUCER_DEV_PANEL_DEMO").is_some()
                    && l.snapshot.project.workspace.panel_mounted(PanelId::Inspector); }
                *crate::ACTIVE_ROOT.write().unwrap() = Some(l.handle.root.clone());
                if std::env::var_os("PRODUCER_DEV_OPEN_LOCAL_ROOM").is_some() {
                    if let Ok(relative) = l.handle.root.strip_prefix(&self.base) {
                        if let (Ok(bytes), Ok(mut file)) = (
                            serde_json::to_vec(relative),
                            tempfile::NamedTempFile::new_in(&self.base),
                        ) {
                            use std::io::Write;
                            if file.write_all(&bytes).is_ok() {
                                let _ = file.persist(self.base.join("last-studio.json"));
                            }
                        }
                    }
                }
                #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
                self.camera.stop();
                self.editor = None;
                self.quick_controls = Default::default();
                self.studio_settings = None;
                self.controller_scrubs.clear();
                self.scenes = Default::default();
                self.mixer_scrub = None;
                self.set_selection = None;
                self.slot_picker = None;
                self.pending_link = None;
                self.activity = false;
                self.editing_docks = false;
                self.studio_panels = false;
                self.moving_panel = None;
                self.panel_menu = None;
                self.resize = None;
                self.pending_resize = None;
                self.drag_tile = None;
                self.brand_review = Default::default();
                self.city_worker = None;
                self.city_slot = None;
                self.marquee_cue = None;
                self.headline_notice = None;
                self.chat = Default::default();
                self.remember_cloud_studio_set();
                if crate::CHROMIUM_DEV_BUILD && self.live.is_none() {
                    l.handle.monkey.open_browser(false);
                }
                self.monitor_routes = Default::default();
                self.monitor_routes.sync_project(&l.snapshot.project, &l.handle.monitor_taps);
                if let Some(display) = &self.display_wake {
                    let signal = l.handle.monitor_taps.bind(display.live());
                    for surface in &l.surfaces { surface.set_waker(signal.clone()); }
                }
                if let Some(previous) = self.live.replace(l) {
                    std::thread::spawn(move || drop(previous));
                }
                self.sync_studio_title();
                self.rooms = catalog::catalog(&self.base).unwrap_or_default();
                self.pending = None;
                self.page = Page::Studio;
                self.network = Default::default();
                self.people = Default::default();
                self.people_settings = false;
                self.error.clear();
                self.source = None;
                self.pending_trim = None;
                self.controller_edits.clear();
                self.pending_controller_text.clear();
                self.viewpoint = Default::default();
                self.desk_ui=Default::default();
                self.channels = Default::default();
                channels::Channels::preferences(self);
                self.show_chat = false;
            }
            Err(e) => self.error = format!("Couldn’t open this studio.\n{e:#}"),
        }
    }
    fn commit_resize(&mut self, command: WorkspaceCommand) {
        self.resize = None;
        let Some(live) = &self.live else { return };
        match live.handle.submit(RoomCommand::Workspace { command: command.clone() }) {
            Ok(reply) => self.pending_resize = Some((Some(command), reply)),
            Err(error) => self.error = error.to_string(),
        }
    }
    fn send(&mut self, c: RoomCommand) {
        if let Some(l) = &mut self.live {
            let select_program = matches!(
                &c,
                RoomCommand::RunSegment { .. }
                    | RoomCommand::RunBlock { .. }
                    | RoomCommand::ShowPlayback { .. }
                    | RoomCommand::SeekShow { .. }
                    | RoomCommand::Workspace {
                        command: WorkspaceCommand::Visibility {
                            panel: PanelId::Timeline,
                            visible: false,
                        },
                    }
            );
            match l.handle.send(c) {
                Ok(()) => {
                    if select_program {
                        self.nle.select_program();
                        l.sync_monitor_outputs(false, self.editor.is_some());
                        if l.snapshot.previewing {
                            if let Err(e) = l.handle.send(RoomCommand::Monitor { preview: false }) {
                                self.error = e.to_string();
                            }
                        }
                    }
                    l.updated = Instant::now() - Duration::from_secs(1);
                }
                Err(e) => self.error = e.to_string(),
            }
        }
    }
    fn setup(&mut self, wake: Waker) {
        let display = monitor::DisplayWake::new(wake.clone());
        self.nle.set_monitor_waker(display.timeline());
        self.display_wake = Some(display.clone());
        #[cfg(target_os = "macos")]
        crate::platform::install_window_resize();
        self.updates.start();
        if crate::native_update::installed_app().is_some() { self.release_show.start(&self.base); }
        if crate::CHROMIUM_DEV_BUILD || std::env::var_os("PRODUCER_DEV_OPEN_LOCAL_ROOM").is_some() {
            self.open(self.dev_startup_studio());
        }
        self.set_library.setup(wake.clone());
        timeline::setup(wake.clone());
        self.settings.restore(self.base.clone(), wake.clone());
        let stop = self.wake_stop.clone();
        std::thread::spawn(move || {
            while !stop.load(Ordering::Acquire) {
                std::thread::sleep(display.heartbeat());
            }
        });
    }
    fn tick(&mut self, _: f64, tx: &mut Tx) -> bool {
        if let Some(display) = &self.display_wake {
            display.polled();
        }
        if self.tour.is_some() && !onboarding::available(self) { onboarding::close(self); }
        timeline::follow_score(self);
        self.nle.ui.tick_motion_preview(tx);
        source_tools::check(self, tx);
        if self.page != Page::Studio || self.editor.is_some() || self.room_transition.is_some()
            || self.release_show.open || self.studio_settings == Some(settings::StudioSheet::DeskTheme)
            || quick_controls::publish_open(self) {
            unsafe { crate::monkey::nr_browser_collapse(); }
        }
        second_controller::sync(self, false);
        let update_changed = self.updates.poll();
        if let Some(transition) = &self.room_transition {
            let result = match transition.result.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Empty) => return true,
                Err(mpsc::TryRecvError::Disconnected) => Err(anyhow::anyhow!("Studio transition interrupted")),
            };
            let tour = transition.tour;
            let preview_set = self.room_transition.take().and_then(|t| t.preview_set);
            match result {
                Ok(None) => {
                    *crate::ACTIVE_ROOT.write().unwrap() = None;
                    self.rooms = catalog::catalog(&self.base).unwrap_or_default();
                    self.page = Page::Studios;
                }
                Ok(Some(live)) => {
                    self.finish_open(Ok(live));
                    if tour && preview_set.is_none() { onboarding::start(self); }
                    if let Some(id) = preview_set { set_library::studios::preview(self, id); }
                }
                Err(error) => {
                    self.finish_open(Err(error));
                    if preview_set.is_some() { self.set_library.switch_error(self.error.clone()); }
                }
            }
            return true;
        }
        let settings_changed = self.settings.poll(&mut self.error);
        if settings_changed {
            self.sync_studio_title();
            if self.editor.as_ref().is_some_and(|e| e.picker) {
                set_library::studios::refresh(self);
            }
        }
        let mut accounts =
            update_changed | settings_changed | self.channels.poll(&mut self.error) | self.people.poll();
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        { accounts |= settings::poll_camera(self); }
        accounts |= panels::poll_controller_text(self);
        accounts |= panels::poll_controller_scrubs(self);
        accounts |= panels::viewpoint::hotkeys::tick(self, tx);
        accounts |= timeline::flight::tick(self, tx);
        accounts |= panels::viewpoint::poll(self);
        accounts |= self.brand_review.poll();
        accounts |= brand_review::sync_grid(self);
        accounts |= panels::clips::poll(self) | publish::poll(self) | network::poll(self) | self.set_library.poll() | set_library::finish_install(self);
        let browser_visible = self.live.as_ref().is_some_and(|l| l.handle.monkey.browser_visible());
        accounts |= self.browser_visible != browser_visible;
        self.browser_visible = browser_visible;
        let status = self.live.as_ref().map(|l| l.handle.monkey.status()).unwrap_or_default();
        accounts |= self.people.monkey_status != status;
        self.people.monkey_status = status;
        if crate::BUNDLED_CHROMIUM {
            let roster = crate::discord::roster();
            accounts |= self.people.discord_roster != roster;
            self.people.discord_roster = roster;
        }
        accounts |= voice::poll(self);
        accounts |= people::poll_direct_invitation(self);
        if self.settings.account.is_some() {
            if let Some((kind, panel, anchor)) = self.pending_link.take() {
                panels::copy_link(self, kind, panel, &anchor);
                accounts = true;
            }
        }
        if let Some((brand, room)) = self.settings.created.take() {
            let creation = self.creating.take();
            self.open_remote(brand, room, creation);
        } else if !self.settings.busy() {
            self.creating = None;
        }
        if let Some(result) = self.city_worker.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.city_worker = None;
            match result {
                Ok(places) => self.city_results = places,
                Err(e) => self.error = e.to_string(),
            }
            accounts = true;
        }
        while let Ok((root, result)) = self.job_rx.try_recv() {
            if self.live.as_ref().is_some_and(|l| l.handle.root == root) {
                self.error = result.unwrap_or_else(|e| e.to_string());
                accounts = true;
            }
        }
        let assistant_target = self.live.as_ref()
            .filter(|live| !live.handle.assistant_requests.lock().unwrap().is_empty())
            .and_then(|live| chat::target(self, &live.snapshot.project));
        if let Some(l) = &mut self.live {
            if self.editor.as_mut().is_some_and(|e| e.tick(l)) {
                self.editor = None;
                l.reviewing.store(false, Ordering::Release);
                let _ = l.handle.send(RoomCommand::SetEditPreview {
                    id: None,
                    draft: None,
                    layout: None,
                });
                accounts = true;
            }
            self.nle.prioritize_output(l.snapshot.recording || l.snapshot.take.busy() || l.broadcast_view.0.active);
            if self.nle.edit.show_run.is_some() && l.snapshot.program_kind == "show" {
                l.handle.sample_program_clock(&mut l.snapshot);
            }
            accounts |= self.nle.tick(l.handle.clone(), &l.snapshot);
            let project = &l.snapshot.project;
            self.monitor_routes.sync_project(project, &l.handle.monitor_taps);
            if let Ok(mut listen) = l.handle.listen.try_lock() {
                if let Some(id) = listen.as_deref() {
                    if !project.workspace.panel_mounted(PanelId::Mixer) ||
                        (id != "@program" && !project.lanes.iter().any(|v| v.source == id)) {
                        *listen = None;
                    }
                }
            }
            // A paused tab for the mounted set can be taken to Program at
            // any frame. Keep its independent output surfaces warm while the
            // private picture stays selected. Only follow_program changes
            // the visible monitor. Unrelated timelines retain the idle path.
            let standby = !self.nle.playing && self.nle.edit.show_run.as_ref()
                .is_some_and(|run| project.mounted_set.as_ref() == Some(&run.set));
            l.sync_monitor_outputs(self.nle.private() && !standby, self.editor.is_some());
            let notice = if self.error.is_empty() { l.snapshot.error.as_deref() } else { Some(self.error.as_str()) };
            accounts |= self.desk_ui.observe(&self.nle, &project.canvas, l.snapshot.recording,
                channels::health(&l.broadcast_view.0).0, self.activity, notice);

            if let Some(dialog) = self.nle.dialog.take() {
                let root = l.handle.root.clone();
                if let crate::nle::Dialog::ImportCaptions(revision)=&dialog {
                    let revision=*revision;
                    tx.open_files(rune::FileDialogOptions::default().filter("Captions", &["srt","vtt"]), move |s:&mut Studio,result,_| {
                        if !s.live.as_ref().is_some_and(|l| l.handle.root == root) { return; }
                        match result {
                            Ok(Some(_)) if revision!=s.nle.edit.revision || s.nle.reviewed().is_some()=>s.nle.status="Timeline changed · import captions again".into(),
                            Ok(Some(paths)) if paths.len()==1=>s.nle.import_captions(paths[0].clone()),
                            Ok(Some(_))=>s.nle.status="Choose one SRT or WebVTT file".into(),
                            Err(err) => s.nle.status = err.to_string(),
                            _ => (),
                        }
                    });
                }else if matches!(dialog, crate::nle::Dialog::Import | crate::nle::Dialog::TimelineImport(_) | crate::nle::Dialog::Relink(_)) {
                    tx.open_files(rune::FileDialogOptions::default().filter("Media", &["mov","mp4","m4v","mkv","webm","wav","mp3","m4a","flac","aac","aiff","jpg","jpeg","png"]), move |s:&mut Studio,result,_| {
                        if !s.live.as_ref().is_some_and(|l| l.handle.root == root) { return; }
                        match result {
                            Ok(Some(paths)) => if let crate::nle::Dialog::Relink(id)=&dialog {
                                if paths.len()==1 {s.nle.relink_path(id,paths[0].clone());}
                                else {s.nle.status="Choose one original file to relink".into();}
                            } else if let crate::nle::Dialog::TimelineImport(tab)=&dialog {
                                for path in paths {s.nle.queue_import(path, Some(tab.clone()));}
                            } else {for path in paths { s.nle.import_path(path); }},
                            Err(err) => s.nle.status = err.to_string(),
                            _ => (),
                        }
                    });
                } else {
                    tx.open_folder(rune::FileDialogOptions::default(), move |s:&mut Studio,result,_| {
                        if !s.live.as_ref().is_some_and(|l| l.handle.root == root) { return; }
                        match result {
                            Ok(Some(path)) => s.nle.folder(dialog, path),
                            Err(err) => s.nle.status = err.to_string(),
                            _ => (),
                        }
                    });
                }
            }
            let assistant = &l.snapshot.project.workspace.panels[&PanelId::Assistant];
            let dock = &l.snapshot.project.workspace.docks[&assistant.edge];
            let mut changed_chat = false;
            let has_chat_panel = l.snapshot.project.workspace.centered(PanelId::Assistant)
                || (assistant.visible && !dock.hidden && (!dock.collapsed || !assistant.edge.side()));
            if self.show_chat && (self.editor.is_some() || self.editing_docks || !has_chat_panel
                || l.snapshot.project.workspace.layout.maximized) {
                self.show_chat = false;
                changed_chat = true;
            }
            if self.editor.as_mut().is_some_and(editor::Editor::take_assistant_save) {
                self.chat.saved_set();
                changed_chat = true;
            }
            let chat_visible = self.show_chat || has_chat_panel;
            changed_chat |= self.chat.tick(l, self.editor.as_ref(), chat_visible, assistant_target, &mut self.nle);
            if self.editor.is_none() {
                if let Some(editor) = self.chat.take_review(l) {
                    self.editor = Some(editor);
                    self.show_chat = false;
                    changed_chat = true;
                }
            }
            if let Some((_, reply)) = &self.pending_resize {
                match reply.try_recv() {
                    Err(mpsc::TryRecvError::Empty) => {}
                    result => {
                        self.pending_resize = None;
                        match result {
                            Ok(reply) if reply["ok"] == true => {}
                            Ok(reply) => self.error = reply["error"].as_str().unwrap_or("Dock resize failed").into(),
                            Err(_) => self.error = "Room controls stopped before the dock was saved.".into(),
                        }
                        l.updated = Instant::now() - Duration::from_secs(1);
                        changed_chat = true;
                    }
                }
            }
            // Read the receipt before the snapshot. An older room update must
            // never roll back the local tab while the control thread catches up.
            let pending = self.desk_ui.pending_selection(l, &mut self.error);
            let changed = l.refresh(pending);
            accounts || changed || changed_chat
        } else {
            accounts
        }
    }
    fn room_task(
        &self,
        task: impl FnOnce(&std::path::Path) -> anyhow::Result<String> + Send + 'static,
    ) {
        if let Some(l) = &self.live {
            let root = l.handle.root.clone();
            let tx = self.job_tx.clone();
            std::thread::spawn(move || {
                let result = task(&root);
                let _ = tx.send((root, result));
            });
        }
    }
    fn create(&mut self) {
        if self.room_transition.is_some() || self.settings.busy() || self.creating.is_some() { return; }
        let name = self.name.text.trim();
        if name.is_empty() || name.chars().count() > 80 {
            self.error = "Enter a studio name (up to 80 characters)".into();
            return;
        }
        if let Some(reason) = self.live.as_ref().and_then(Live::switch_blocker) {
            self.switch_notice = Some(reason);
            return;
        }
        self.error.clear();
        self.switch_notice = None;
        let setup = self.setup;
        if let Some(a) = &self.settings.account {
            self.creating = Some((setup, self.show_tour));
            self.settings.dispatch(self.base.clone(), crate::boomin_account::Action::Create(
                a.login.clone(), name.into(), self.settings.reference.clone(),
            ));
        } else {
            let base = self.base.clone();
            let name = name.to_owned();
            self.open_prepared(None, self.show_tour, move || catalog::create_room(&base, &name, setup));
        }
    }
    fn stop(&mut self) {
        self.clip_desk = Default::default();
        self.wake_stop.store(true, Ordering::Release);
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        self.camera.stop();
        if let Some(l) = self.live.take() {
            self.nle = Default::default();
            // A detached test fixture has no worker to signal completion.
            // Live::drop still closes the handle when returning here.
            #[cfg(test)]
            if l.worker.is_none() {
                return;
            }
            let h = l.handle.clone();
            drop(l);
            let until = Instant::now() + Duration::from_secs(5);
            while !h.done.load(Ordering::Acquire) && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
}
impl Drop for Studio {
    fn drop(&mut self) {
        self.stop();
    }
}
// Compare real window sizes without changing either monitor texture.
fn startup_size() -> (f32, f32) {
    #[cfg(debug_assertions)]
    if let Ok(size) = std::env::var("PRODUCER_DEV_WINDOW_SIZE") {
        if let Some((w, h)) = size.split_once('x') {
            if let (Ok(w @ 580..=4096), Ok(h @ 380..=4096)) = (w.parse::<u16>(), h.parse::<u16>()) {
                return (w as f32, h as f32);
            }
        }
    }
    (1320., 820.)
}
pub(super) fn run() {
    // Rune uses a function pointer to construct a fresh state for native and headless hosts.
    let mut app = rune::App::new(AppSpec {
        #[cfg(target_os = "macos")]
        families: ("System Font, Inter", "ui-monospace"),
        setup: Some(Studio::setup),
        poll: Some(Studio::tick),
        on_key: Some(panels::layout_key),
        min_size: Some((580., 380.)),
        ..AppSpec::new(
            "Producer",
            startup_size(),
            || Studio::new(crate::workspace_root()),
            view,
        )
    })
    .window_options(rune::WindowOptions {
        transparent: cfg!(target_os = "macos"),
        ..Default::default()
    })
    .on_open_url(|s, url, _| {
        let Ok(uri) = url::Url::parse(url) else {
            return;
        };
        if uri.scheme() == "producer-rtc" && uri.host_str() == Some("join") {
            if let Some((_, v)) = uri.query_pairs().find(|(k, _)| k == "url") {
                if crate::rtc_signaling::parse(&v).is_ok() {
                    if let Some(l) = &s.live {
                        *l.handle.pending_rtc_link.lock().unwrap() = Some(v.into_owned());
                    } else {
                        s.pending = Some(v.into_owned());
                    }
                }
            }
        }
    })
    .on_quit(|s, _| s.stop());
    second_controller::register(&mut app);
    app.run()
}
fn view(s: &Studio, cx: &mut Cx<Studio>) -> El {
    let palette = s.live.as_ref().filter(|_| s.page == Page::Studio).map(|l| l.snapshot.project.workspace.theme).unwrap_or_default();
    let content = theme::with(palette, || {
        if let Some(t) = &s.room_transition {
            let elapsed = t.started.elapsed().as_millis();
            if elapsed >= 180 {
                let mut dots = row().gap(4.);
                for i in 0..3 {
                    dots = dots.child(el().size(5., 5.).radius(3.)
                        .fill(color(if (elapsed / 180) % 3 == i { MINT } else { MUTED })));
                }
                return col().key("room-transition").w_full().h_full().center().gap(9.).fill(color(BG))
                    .child(dots).child(title(if t.opening { "Opening studio…" } else { "Closing studio…" }, 12., 500., TEXT));
            }
            return desk_view(s, cx).disabled(true);
        }
        desk_view(s, cx)
    });
    let root = if cx.is_full_screen() { content } else { window_edges(content) };
    root.on_key_up(|s: &mut Studio, event, tx| {
            timeline::flight::release(s, event) || panels::viewpoint::hotkeys::release(s, event, tx)
        })
        .on_window_focus(|s: &mut Studio, focused, _| {
            if !focused {
                panels::viewpoint::hotkeys::finish(s, true);
                timeline::flight::leave(s, true);
            }
        })
        .on_any_press(|s: &mut Studio, _, _, _| {
            panels::viewpoint::hotkeys::finish(s, true);
            timeline::flight::finish(s);
        })
}

// Keep the perimeter outside the dock layout so panels never reserve space for a grip.
fn window_edges(content: El) -> El {
    use rune::ResizeEdge::*;
    let mut frame = el().w_full().h_full().child(content);
    for (direction, x, y) in [
        (West, -1, 0), (East, 1, 0), (North, 0, 1), (South, 0, -1),
        (NorthWest, -1, 1), (NorthEast, 1, 1), (SouthWest, -1, -1), (SouthEast, 1, -1),
    ] {
        let corner = x != 0 && y != 0;
        let width = if corner { 10. } else { 6. };
        let mut edge = el().key(format!("window-edge-{direction:?}")).pin(
            (x <= 0).then_some(0.), (y >= 0).then_some(0.),
            (x >= 0).then_some(0.), (y <= 0).then_some(0.),
        );
        if x != 0 { edge = edge.w(width); }
        if y != 0 { edge = edge.h(width); }
        #[cfg(target_os = "macos")]
        {
            let cursor = match direction {
                East | West => rune::Cursor::ResizeEw,
                North | South => rune::Cursor::ResizeNs,
                NorthWest | SouthEast => rune::Cursor::ResizeNwse,
                NorthEast | SouthWest => rune::Cursor::ResizeNesw,
            };
            edge = edge.window_resize(direction).cursor(cursor);
        }
        #[cfg(not(target_os = "macos"))]
        { edge = edge.window_resize(direction); }
        frame = frame.child(edge);
    }
    frame
}
fn desk_view(s: &Studio, cx: &mut Cx<Studio>) -> El {
    cx.help_look(rune::HelpLook::system(true)
        .fill(color(0x16232e))
        .ink(color(TEXT))
        .ring(1., color(0x314251))
        .delay(0.08)
        .skip_delay(0.3));
    let width = cx.layout_size("app").map_or(1320., |v| v[0]);
    let height = cx.layout_size("app").map_or(820., |v| v[1]);
    let content = desk_content(s, width, height);
    if s.release_show.open {
        return el().w_full().h_full()
            .child(content.disabled(true))
            .child(release_show::overlay(width, height));
    }
    content
}

fn desk_content(s: &Studio, width: f32, height: f32) -> El {
    let root = col().key("app").w_full().h_full().fill(color(BG)).gap(4.);
    if s.page == Page::Studio && s.live.is_some() {
        if s.live.as_ref().unwrap().snapshot.producer_rtc["role"] == "guest" {
            return root.fill(color(BG)).child(panels::guest_stage(s));
        }
        if s.set_library.open && s.live.is_some() {
            return root.child(set_library::view(s, width, "").absolute(0.,0.).size(width,height));
        }
        if s.editor.is_some() {
            return root.child(editor::view(s, width, height));
        }
        if s.studio_settings == Some(settings::StudioSheet::DeskTheme) {
            return root
                .child(panels::workspace(s, width, height).disabled(true))
                .child(settings::theme_overlay(s, width, height));
        }
        // Space must drive the Edit desk transport before Rune activates
        // whichever button was last clicked (including Delete or Export).
        if let Some(step) = s.tour.filter(|_| onboarding::available(s)) {
            return root.child(panels::workspace(s, width, height).disabled(true))
                .child(onboarding::guide(s, width, height, step));
        }
        let desk = root.on_key_preview(timeline::preview_key).child(panels::workspace(s, width, height));
        return updates::popover(desk, s, width, height, true);
    }
    updates::popover(settings::shell(s, width, height), s, width, height, false)
}

#[cfg(test)]
mod window_edge_tests {
    use super::*;

    #[test]
    fn side_borders_are_resizable_along_their_height() {
        for (w, h) in [(580., 380.), (1320., 820.)] {
            let mut rt = rune::App::new(AppSpec::new(
                "Window edge test", (w, h), || Studio::new(PathBuf::new()), view,
            )).headless_runtime((w, h), rune::Env::default());
            rt.frame(0.);
            for x in [2., w - 2.] {
                for y in [12., h / 2., h - 12.] {
                    rt.pointer_move(x, y);
                    assert_eq!(rt.cursor(), rune::Cursor::ResizeEw, "border at ({x}, {y})");
                }
            }
            rt.pointer_move(w - 2., h - 2.);
            assert_eq!(rt.cursor(), rune::Cursor::ResizeNwse);
            rt.pointer_move(w - 20., h / 2.);
            assert_ne!(rt.cursor(), rune::Cursor::ResizeEw);
        }
    }
}

#[cfg(all(debug_assertions,target_os="macos"))]
mod interactive_check;
#[cfg(all(debug_assertions,target_os="macos"))]
pub(crate) fn check_monitor(){interactive_check::run();}

/// Capture the local broadcast rehearsal without opening a second studio window.
#[cfg(all(debug_assertions, target_os = "macos"))]
pub(crate) fn broadcast_house_proof() -> anyhow::Result<()> {
    let root = crate::workspace_root();
    let project = serde_json::from_slice(&std::fs::read(root.join("room.json"))?)?;
    anyhow::ensure!(rehearsal::enabled(&project) && project.room == "broadcast-house", "Expected a private Broadcast House fixture");
    let destination = PathBuf::from(std::env::var_os("PRODUCER_DEV_PANEL_PROOF").ok_or_else(|| anyhow::anyhow!("Choose a proof directory"))?);
    anyhow::ensure!(destination.join("render.once").is_file(), "Missing capture request");
    let live = rehearsal::cue_broadcast(Live::start(root, None, false)?);
    anyhow::ensure!(live.snapshot.program_kind == "show", "Rehearsal could not cue show · {:?}",live.snapshot.error);
    let live = panel_proof::capture(live);
    let done = live.handle.done.clone();
    drop(live);
    let start = Instant::now();
    while !done.load(Ordering::Acquire) && start.elapsed() < Duration::from_secs(8) {
        std::thread::sleep(Duration::from_millis(40));
    }
    anyhow::ensure!(done.load(Ordering::Acquire), "Rehearsal is still closing");
    let result = std::fs::read_to_string(destination.join("result.txt"))?;
    anyhow::ensure!(result == "Ok(())", "{result}");
    Ok(())
}
