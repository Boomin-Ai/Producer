//! Editorial documents and the private viewer belong to a studio. Only an
//! explicit, revision-checked take may move a rendered edit onto Program.
mod analysis;
#[cfg(all(debug_assertions, target_os = "macos"))]
mod agent_edit;
pub(crate) mod voice;
mod clock;
#[cfg(all(debug_assertions,target_os="macos"))]
pub(crate) mod motion_bench;
mod compositor;
#[cfg(target_os="macos")]
mod gpu_mix;
#[cfg(target_os="macos")]
mod fast_overlay;
mod telemetry;
mod scheduler;
pub(crate) mod curves;
mod grade_frame;
mod interactive;
mod listen;
pub(crate) mod live;
pub(crate) mod motion;
mod package;
mod playback;
pub(crate) use playback::inspect::{Inspection, ScrubAudio};
pub(crate) use playback::decoder::DecoderShutdown;
mod project;
pub(crate) mod instruments;
pub(crate) mod show_run;
mod render;
pub(crate) use render::motion::Plan as MotionPlan;
pub(crate) mod review;
pub(crate) mod set_overlays;
mod storage;
mod subtitles;
#[cfg(test)]
mod sync_tests;

use crate::{
    engine::{Handle, Snapshot},
    model::CanvasView,
    rune_studio::timeline::Ui,
};
use producer_production_contract::editorial::{Asset, Edit, Op};
use rune::NativeSurface;
use std::{
    collections::{BTreeMap, VecDeque},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, Arc,
    },
    thread,
    time::{Duration, Instant},
};

type Paths = BTreeMap<String, PathBuf>;
type Document = (Arc<Edit>, Arc<Paths>);
type Result<T> = anyhow::Result<T>;
type Thumbs = BTreeMap<u64, Arc<[u8]>>;

pub(crate) fn ffmpeg() -> PathBuf {
    #[cfg(test)]
    if let Some(path) = std::env::var_os("LIVE_TEST_FFMPEG") {
        return path.into();
    }
    std::env::current_exe()
        .unwrap_or_default()
        .with_file_name(if cfg!(windows) {
            "ffmpeg.exe"
        } else {
            "ffmpeg"
        })
}
pub(crate) enum Dialog {
    Import,
    TimelineImport(String),
    Relink(String),
    ImportCaptions(u64),
    ExportCaptions(u64),
    Open,
    Save,
    Export,
}
enum Message {
    Probed(u64, PathBuf, Result<Asset>, Option<String>),
    Data(u64, String, analysis::Analysis),
    Loaded(u64, PathBuf, Result<project::Loaded>),
    Collected(PathBuf),
    Exported(std::sync::Weak<Edit>, [PathBuf; 2]),
    Saved(u64, Result<()>),
    Notice(String),
    Output(Result<String>),
}
enum Job {
    Import(u64, PathBuf, u32, Option<(String, String)>, Option<String>),
    Analyze(u64, PathBuf, Asset, u32),
    Open(u64, PathBuf),
}
#[derive(Clone, Copy)]
enum Output {
    Start(u64),
    Return,
}

pub(crate) const SHOW_PLAYING_HINT: &str = "Pause the show in Set Controls to play the timeline";

pub(crate) struct Session {
    pub(crate) music: instruments::Music,
    followed_show: Option<Option<(String,String)>>,
    pub(crate) program_follow: bool,
    pub(crate) show_playing: bool,
    program_seen: Option<(u64,bool)>,
    pub(crate) live_stage_available: bool,
    pub(crate) preview_from_recording: bool,
    live_stage: bool,
    pub(crate) show_picture: crate::engine::show_preview::Player,
    pub edit: Arc<Edit>,
    pub(crate) voice:voice::Recorder,
    pub(crate) capture: live::Capture,
    review_media: live::Window,
    pub(crate) review_ranges: Vec<(u64,u64)>,
    pub ui: Ui,
    pub visible: bool,
    pub selected: Option<String>,
    pub position: u64,
    pub playing: bool,
    shuttle_clock: Option<(Instant, u64, i8)>,
    pub status: String,
    pub(crate) preview_issue: Option<String>,
    // Private, session-only. A new document, relink or edit invalidates the
    // suggestion without holding the previous media graph alive.
    latest_export: Option<(std::sync::Weak<Edit>, [PathBuf; 2])>,
    pub dialog: Option<Dialog>,
    pub surfaces: [NativeSurface; 2],
    monitor_waker: Option<rune::Waker>,
    paths: Arc<Paths>,
    history: VecDeque<Document>,
    future: Vec<Document>,
    root: PathBuf,
    timeline: bool,
    aux_timeline: Option<CanvasView>,
    transport_paint: Option<Instant>,
    review: Option<Arc<Edit>>,
    adjustment: Option<Arc<Edit>>,
    saved_position: u64,
    epoch: Arc<AtomicU64>,
    tx: mpsc::SyncSender<Message>,
    rx: mpsc::Receiver<Message>,
    jobs: Option<mpsc::Sender<Job>>,
    saves: Option<mpsc::Sender<(Arc<Edit>, Arc<Paths>, project::Meta, u64)>>,
    project: project::Project,
    save_serial: AtomicU64,
    saved: u64,
    motion_sync_serial: Option<u64>,
    failed_save: bool,
    last_saved: Option<std::time::SystemTime>,
    sizes: BTreeMap<String, u64>,
    recent: Vec<PathBuf>,
    thumbs: BTreeMap<String, Thumbs>,
    peaks: BTreeMap<String, Arc<Vec<f32>>>,
    view: CanvasView,
    player: playback::Player,
    dirty: bool,
    due: Instant,
    intent: Option<Output>,
    rendering: Option<Output>,
    generation: Arc<AtomicU64>,
    read_only: bool,
    #[cfg(all(debug_assertions, target_os = "macos"))]
    agent_edit: Option<agent_edit::Inbox>,
}
impl Default for Session {
    fn default() -> Self {
        let (tx, rx) = mpsc::sync_channel(128);
        let session = Self {
            followed_show: None,
            program_follow: false,
            show_playing: false,
            program_seen: None,
            live_stage_available: false,
            preview_from_recording: false,
            live_stage: false,
            show_picture: Default::default(),
            edit: Default::default(),
            music: Default::default(),
            voice: voice::Recorder::configured(),
            capture: Default::default(),
            review_media: Default::default(),
            review_ranges: Vec::new(),
            ui: Default::default(),
            visible: false,
            selected: None,
            position: 0,
            playing: false,
            shuttle_clock: None,
            status: String::new(),
            preview_issue: None,
            latest_export: None,
            dialog: None,
            surfaces: std::array::from_fn(|_| NativeSurface::new()),
            monitor_waker: None,
            paths: Default::default(),
            history: Default::default(),
            future: vec![],
            root: Default::default(),
            timeline: false,
            aux_timeline: None,
            transport_paint: None,
            review: None,
            adjustment: None,
            saved_position: 0,
            epoch: Arc::default(),
            tx,
            rx,
            jobs: None,
            saves: None,
            project: Default::default(),
            save_serial: Default::default(),
            saved: 0,
            motion_sync_serial: None,
            failed_save: false,
            last_saved: None,
            sizes: Default::default(),
            recent: vec![],
            thumbs: Default::default(),
            peaks: Default::default(),
            view: CanvasView::Both,
            player: Default::default(),
            dirty: false,
            due: Instant::now(),
            intent: None,
            rendering: None,
            generation: Default::default(),
            read_only: false,
            #[cfg(all(debug_assertions, target_os = "macos"))]
            agent_edit: None,
        };
        session.observe_monitor();
        session
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        self.epoch.fetch_add(1, Ordering::AcqRel);
        self.generation.fetch_add(1, Ordering::AcqRel);
        self.player.stop();
    }
}

impl Session {
    #[cfg(all(test, debug_assertions, target_os="macos"))]
    pub(crate) fn disable_fixture_saves(&mut self) {
        self.read_only = true;
        self.saves = None;
    }
    pub(crate) fn clip_writable(&self) -> bool {
        !self.read_only
    }

    pub(crate) fn clip_asset(&self, path: &Path) -> Option<&Asset> {
        self.paths.iter().find_map(|(id, p)| {
            (p == path).then(|| self.edit.assets.get(id)).flatten()
        })
    }

    // Wake Rune when a private picture lands, even while transport and
    // controls are idle. Keep this binding across studio changes.
    pub(crate) fn set_monitor_waker(&mut self, wake: rune::Waker) {
        // A direct play or seek publishes both orientations under the same
        // generation gate. Notify the window only after the last push.
        let batch = Arc::new(playback::PictureWake::new(wake.clone()));
        let signal = batch.waker();
        for surface in &self.surfaces {
            surface.set_waker(signal.clone());
        }
        self.player.display = Some(batch);
        self.show_picture.wake = Some(wake.clone());
        self.monitor_waker = Some(wake);
    }

    pub(crate) fn reset_room(&mut self) {
        let wake = self.monitor_waker.take();
        *self = Self::default();
        if let Some(wake) = wake {
            self.set_monitor_waker(wake);
        }
    }

    #[cfg(any(test, all(debug_assertions,target_os="macos")))]
    pub(crate) fn pump_import(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            self.event(msg);
        }
    }
    pub(crate) fn attach(&mut self, root: &Path) {
        if !self.root.as_os_str().is_empty() {
            self.reset_room();
        }
        self.root = root.to_owned();
        #[cfg(all(debug_assertions, target_os = "macos"))]
        { self.agent_edit = agent_edit::Inbox::open(root); }
        self.player.cache_root = root.join("Editorial/Cache");
        let (send, receive) = mpsc::channel::<(Arc<Edit>, Arc<Paths>, project::Meta, u64)>();
        self.saves = Some(send);
        self.last_saved = root
            .join("Editorial/current.json")
            .metadata()
            .and_then(|m| m.modified())
            .ok();
        self.load_recent();
        let path = self.root.clone();
        let reply = self.tx.clone();
        thread::spawn(move || {
            while let Ok(mut doc) = receive.recv() {
                for newer in receive.try_iter() {
                    doc = newer;
                }
                let result = storage::save_project(&path, &doc.0, &doc.1, Some(doc.2));
                let _ = reply.send(Message::Saved(doc.3, result));
            }
        });
        let (send, receive) = mpsc::channel();
        self.jobs = Some(send);
        // One serial worker per lane. Covers are dispatched before long
        // filmstrip jobs and only metadata goes into the next queue. Pixel
        // data always goes directly to the bounded session reply channel.
        #[derive(Clone)]
        struct IndexJob {
            epoch: u64,
            path: PathBuf,
            asset: Arc<Asset>,
            fps: u32,
            has_cover: bool,
        }
        enum Lane {
            Cover(mpsc::SyncSender<IndexJob>),
            Filmstrip,
            Speech,
            Proxy,
        }
        let worker = |lane: Lane| {
            let cache = root.join("Editorial/Cache");
            // Bound work to one project of lightweight metadata per lane.
            // The coordinator sends to these queues, never the UI thread.
            let (tx, rx) = mpsc::sync_channel::<IndexJob>(producer_production_contract::NODES);
            let analyses = self.tx.clone();
            let media_epoch = Arc::downgrade(&self.epoch);
            thread::spawn(move || {
                while let Ok(mut job) = rx.recv() {
                    let IndexJob { epoch, ref path, ref asset, fps, .. } = job;
                    let active = || {
                        media_epoch
                            .upgrade()
                            .is_some_and(|state| state.load(Ordering::Acquire) == epoch)
                    };
                    if !active() {
                        continue;
                    }
                    let dir = cache.join(format!("{}-{fps}", asset.hash));
                    let _ = std::fs::create_dir_all(&dir);
                    let send = |data| {
                        if active() {
                            let _ = analyses.send(Message::Data(epoch, asset.id.clone(), data));
                        }
                    };
                    match &lane {
                        Lane::Cover(index) => {
                            job.has_cover = analysis::cover(&ffmpeg(), path, &dir, asset, fps, &active, send);
                            if active() && index.send(job).is_err() {
                                break;
                            }
                        }
                        Lane::Filmstrip => analysis::analyze(
                            &ffmpeg(), path, &dir, asset, fps, job.has_cover, &active, send,
                        ),
                        Lane::Proxy => analysis::proxy(&ffmpeg(), path, &dir, asset, fps, &active, send),
                        Lane::Speech => analysis::transcribe(&ffmpeg(), path, &dir, asset, fps, &active, send),
                    }
                }
            });
            tx
        };
        let index = worker(Lane::Filmstrip);
        let covers = worker(Lane::Cover(index));
        let speech = worker(Lane::Speech);
        let proxy = worker(Lane::Proxy);
        let reply = self.tx.clone();
        let media_epoch = Arc::downgrade(&self.epoch);
        thread::spawn(move || {
            while let Ok(job) = receive.recv() {
                if media_epoch.strong_count() == 0 {
                    break;
                }
                match job {
                    Job::Import(epoch, path, fps, relink, target) => {
                        let res = storage::probe(&ffmpeg(), &path, fps).and_then(|mut a| {
                            if let Some((id, hash)) = relink {
                                anyhow::ensure!(
                                    a.hash == hash,
                                    "This is a different file. Choose the original media."
                                );
                                a.id = id;
                            }
                            Ok(a)
                        });
                        if reply.send(Message::Probed(epoch, path, res, target)).is_err() {
                            break;
                        }
                    }
                    Job::Open(epoch, path) => {
                        if reply
                            .send(Message::Loaded(
                                epoch,
                                path.clone(),
                                package::load_project(&path),
                            ))
                            .is_err()
                        {
                            break;
                        }
                    }
                    Job::Analyze(epoch, path, asset, fps) => {
                        let task = IndexJob { epoch, path, asset: Arc::new(asset), fps, has_cover: false };
                        if task.asset.video {
                            let _ = proxy.send(task.clone());
                        }
                        if task.asset.audio && !task.asset.id.starts_with("inst-") && task.asset.words.is_empty() && task.path.is_file() {
                            let _ = speech.send(task.clone());
                        }
                        if covers.send(task).is_err() {
                            break;
                        }
                    }
                }
            }
        });
        match storage::load_project(root) {
            Ok(Some((edit, paths, meta))) => {
                self.paths = Arc::new(paths);
                self.edit = Arc::new(edit);
                self.set_project(meta);
                self.index_media();
            }
            Ok(None) => (),
            Err(e) => {
                self.status = format!("Autosave unreadable · {e} · Use Save as to recover");
                self.read_only = true;
            }
        }
    }
    fn index_media(&mut self) {
        self.sizes.clear();
        self.player.proxies.clear();
        self.player.proxies_hd.clear();
        self.player.monitor_audio.clear();
        self.thumbs
            .retain(|id, _| self.edit.assets.contains_key(id));
        self.peaks.retain(|id, _| self.edit.assets.contains_key(id));
        for (id, a) in &self.edit.assets {
            if let Some(path) = self.paths.get(id) {
                if let Some(m) = path.metadata().ok().filter(|m| m.is_file()) {
                    self.sizes.insert(id.clone(), m.len());
                } else {
                    self.status = format!("Offline · Relink {}", a.name);
                }
                self.job(Job::Analyze(
                    self.epoch.load(Ordering::Acquire),
                    path.clone(),
                    a.clone(),
                    self.edit.fps,
                ));
            } else {
                self.status = format!("Offline · Import {} again to relink", a.name);
            }
        }
    }
    fn job(&self, job: Job) {
        if let Some(sender) = &self.jobs {
            let _ = sender.send(job);
        }
    }
    fn persist(&self) {
        if !self.read_only {
            if let Some(s) = &self.saves {
                let _ = s.send((
                    self.edit.clone(),
                    self.paths.clone(),
                    self.metadata(),
                    self.save_serial.fetch_add(1, Ordering::AcqRel) + 1,
                ));
            }
        }
    }
    fn changed(&mut self) {
        self.end_source();
        self.generation.fetch_add(1, Ordering::AcqRel);
        self.review = None;
        self.review_media = Default::default();
        self.adjustment = None;
        self.position = self.position.min(self.edit.duration());
        if self
            .selected
            .as_ref()
            .is_some_and(|id| !self.edit.clips.iter().any(|c| &c.id == id))
        {
            self.selected = None;
        }
        self.refresh();
        self.persist();
    }
    fn remember(&mut self) {
        if self.history.len() >= 60 {
            self.history.pop_front();
        }
        self.history
            .push_back((self.edit.clone(), self.paths.clone()));
        self.future.clear();
    }
    pub fn apply(&mut self, ops: Vec<Op>) {
        self.commit_edit(self.edit.apply(self.edit.revision, &ops));
    }
    pub(crate) fn arrange(&mut self, ops: &[Op], groups: Option<Vec<Vec<String>>>) {
        if self.review.is_none() && (!ops.is_empty() || groups.as_ref().is_some_and(|g| *g != self.edit.groups)) {
            self.commit_edit(self.edit.arrange(ops, groups));
        }
    }
    fn commit_edit(&mut self, result: std::result::Result<Edit, String>) {
        match result {
            Ok(next) => {
                self.remember();
                self.edit = Arc::new(next);
                self.status.clear();
                self.changed();
            }
            Err(reason) => {
                self.status = reason;
                self.preview(None);
            }
        }
    }
    fn restore(&mut self, (doc, paths): Document) {
        let mut next = (*doc).clone();
        let paths = if self.tabs().len() > 1 || self.can_restore_tab() {
            next.assets.clone_from(&self.edit.assets);
            self.paths.clone()
        } else {
            paths
        };
        next.revision = self.edit.revision + 1;
        let reindex =
            next.fps != self.edit.fps || next.assets != self.edit.assets || self.paths != paths;
        self.edit = Arc::new(next);
        self.paths = paths;
        self.changed();
        if reindex {
            self.epoch.fetch_add(1, Ordering::AcqRel);
            self.index_media();
        }
    }
    pub fn undo(&mut self) {
        self.capture.stop_auto_add();
        if let Some(prior) = self.history.pop_back() {
            self.future.push((self.edit.clone(), self.paths.clone()));
            self.restore(prior);
        }
    }
    pub fn redo(&mut self) {
        if let Some(next) = self.future.pop() {
            self.history
                .push_back((self.edit.clone(), self.paths.clone()));
            self.restore(next);
        }
    }
    // An independent Timeline monitor can consume edits while the main viewer
    // stays on Program. Only an explicit switch changes the primary in this case.
    fn focus_timeline(&mut self) {
        if self.aux_timeline.is_none() { self.timeline = true; }
    }
    pub fn private(&self) -> bool {
        self.timeline || self.review.is_some()
    }
    // A transport handoff also stops an auxiliary timeline. A simple viewer
    // switch below may leave it running while the main viewer watches Program.
    pub(crate) fn select_program(&mut self) {
        self.timeline = false;
        self.end_source();
        self.review(None);
    }
    pub fn monitor(&mut self, private: bool) {
        self.timeline = private;
        // A second timeline view keeps ownership of ordinary playback. Avoid
        // stopping the decoder and audio clock when only the main tab changes.
        // tick() reconciles any change in required output orientations.
        if self.aux_timeline.is_some()
            && self.playing
            && self.shuttle_clock.is_none()
            && self.review.is_none()
            && !self.source_preview()
            && self.adjustment.is_none()
        {
            return;
        }
        if !private {
            self.select_program();
        } else {
            self.refresh();
        }
    }
    pub fn review(&mut self, edit: Option<Arc<Edit>>) {
        if edit.is_some() {
            self.end_source();
        }
        self.review_ranges.clear();
        if let Some(draft) = edit.as_ref().filter(|draft| !Arc::ptr_eq(draft, &self.edit)) {
            // Diff once per review. The draw loop only sees a sorted list of marks.
            let clips: BTreeMap<_,_> = self.edit.clips.iter().map(|c|(&c.id,c)).collect();
            let titles: BTreeMap<_,_> = self.edit.titles.iter().map(|t|(&t.id,t)).collect();
            self.review_ranges.extend(draft.clips.iter()
                .filter(|c| clips.get(&c.id) != Some(c)).map(|c|(c.start,c.end())));
            self.review_ranges.extend(draft.titles.iter()
                .filter(|t| titles.get(&t.id) != Some(t)).map(|t|(t.start,t.end())));
            self.review_ranges.sort_unstable();
            self.review_ranges.dedup();
        }
        if edit.is_some() && self.review.is_none() {
            self.saved_position = self.position;
            self.position = self.review_ranges.first().map_or(0, |range| range.0);
        }
        if self.review.is_some() && edit.is_none() {
            self.position = self.saved_position;
        }
        self.adjustment = None;
        if edit.is_none() { self.review_media = Default::default(); }
        self.review = edit;
        self.refresh();
    }
    pub(crate) fn inspector_preview(&self) -> Option<&Edit> {
        self.adjustment.as_deref()
    }
    // Keep the playhead fixed while auditioning an effect. A change outside
    // the current frame still needs to be visible, especially at a cut.
    fn audition_at(&self, op: &Op) -> u64 {
        let at = self.position;
        let id = match op {
            Op::Title { value } => return at.clamp(value.start, value.end().saturating_sub(1)),
            Op::Transform { id, .. }
            | Op::Grade { id, .. }
            | Op::Crop { id, .. }
            | Op::Fades { id, .. }
            | Op::Transition { id, .. } => id,
            _ => return at,
        };
        let Some(c) = self.edit.clips.iter().find(|c| &c.id == id) else {
            return at;
        };
        let local = at.clamp(c.start, c.end() - 1) - c.start;
        match op {
            Op::Transition { value: Some(t), .. } => t.range(c.start).start + (t.frames / 2).min(3),
            Op::Fades { video_in, .. } if *video_in != c.video_in => {
                c.start + (*video_in / 2).min(3)
            }
            Op::Fades { video_out, .. } if *video_out != c.video_out => (c.end() - 1)
                .saturating_sub((*video_out / 2).min(3))
                .max(c.start),
            _ => c.start + local,
        }
    }
    pub fn preview(&mut self, op: Option<Op>) {
        let input = Instant::now();
        let Some(op) = op.filter(|_| self.review.is_none()) else {
            self.adjustment = None;
            self.refresh();
            return;
        };
        let Ok(next) = self
            .edit
            .apply(self.edit.revision, std::slice::from_ref(&op))
        else {
            self.adjustment = None;
            self.refresh();
            return;
        };
        if self.adjustment.is_none() || self.playing {
            self.refresh();
        }
        let at = self.audition_at(&op);
        let grading = matches!(op, Op::Grade { .. });
        let edit = Arc::new(next);
        self.adjustment = Some(edit.clone());
        self.focus_timeline();
        self.dirty = false;
        self.player.stats.telemetry.input(telemetry::Mode::Edit, input);
        self.player.adjust(
            edit,
            self.paths.clone(),
            at,
            self.view,
            self.surfaces.clone(),
            grading,
        );
    }
    pub fn monitored_edit(&self) -> &Edit {
        self.review
            .as_deref()
            .or(self.project.source.as_deref())
            .unwrap_or(&self.edit)
    }
    fn current(&self) -> Arc<Edit> {
        self.review
            .as_ref()
            .or(self.adjustment.as_ref())
            .or(self.project.source.as_ref())
            .unwrap_or(&self.edit)
            .clone()
    }
    fn refresh(&mut self) {
        self.ui.stop_precision();
        self.player.stop();
        self.player.stats.telemetry.scope(self);
        self.player.stats.telemetry.input(telemetry::Mode::Hold, Instant::now());
        self.playing = false;
        self.shuttle_clock = None;
        self.dirty = true;
        self.due = Instant::now();
    }
    pub(crate) fn retry_preview(&mut self) {
        if self.private() && self.preview_issue.is_some() && !self.playing {
            self.refresh();
        }
    }
    pub fn seek(&mut self, frame: u64) {
        self.ui.stop_precision();
        // Keep the last requested skim alive on pointer-up. Immediately
        // canceling it leaves the previous clip visible during a cold seek.
        if self.player.skimming() && !self.playing && !self.player.original {
            self.scrub(frame);
            self.due = Instant::now() + Duration::from_millis(85);
            return;
        }
        self.position = frame.min(self.current().duration());
        self.focus_timeline();
        self.refresh();
    }
    fn show_only(&self) -> bool {
        (self.live_stage || self.edit.show_run.is_some() && self.edit.titles.is_empty()) && self.edit.clips.is_empty()
            && self.review.is_none() && self.adjustment.is_none() && !self.source_preview()
            && self.aux_timeline.is_none()
    }
    pub fn scrub(&mut self, frame: u64) {
        self.player.stats.telemetry.input(telemetry::Mode::Scrub, Instant::now());
        self.position = frame.min(self.current().duration());
        self.focus_timeline();
        self.playing = false;
        self.shuttle_clock = None;
        self.dirty = true;
        // The private show compositor already reads position on every tick.
        // Do not allocate another pair of empty movie surfaces during a drag.
        if self.show_only() {
            self.player.stop();
            self.dirty = false;
            return;
        }
        self.player.skim(
            &self.current(),
            self.position,
            self.view,
            &self.surfaces,
            &self.paths,
        );
        self.due = Instant::now() + Duration::from_millis(125);
    }
    /// J/K/L. Normal forward runs the A/V decoder. Fast and reverse shuttle
    /// use the monotonic clock and skim frames, never time-stretched output.
    pub fn shuttle(&mut self, direction: i8) {
        if direction != 0 && self.show_playing {
            self.status = SHOW_PLAYING_HINT.into();
            return;
        }
        let end = self.current().duration();
        let speed = self
            .shuttle_clock
            .map_or(i8::from(self.playing), |(_, _, rate)| rate);
        self.refresh();
        if direction == 0 || end == 0 {
            return;
        }
        let rate = if speed.signum() == direction.signum() {
            (speed * 2).clamp(-8, 8)
        } else {
            direction.signum()
        };
        if rate == 1 {
            self.toggle_play();
            return;
        }
        if rate < 0 && self.position == 0 {
            self.position = end;
        }
        if rate > 0 && self.position >= end {
            self.position = 0;
        }
        self.shuttle_clock = Some((Instant::now(), self.position, rate));
        self.focus_timeline();
        self.playing = true;
        self.dirty = false;
    }
    fn advance_shuttle(&mut self, now: Instant) -> bool {
        let Some((start, origin, rate)) = self.shuttle_clock else {
            return false;
        };
        let edit = self.current();
        let delta = (now.saturating_duration_since(start).as_secs_f64()
            * f64::from(edit.fps)
            * f64::from(rate)) as i64;
        let at = origin.saturating_add_signed(delta).min(edit.duration());
        if self.position == at {
            return false;
        }
        self.position = at;
        if at == 0 || at == edit.duration() {
            self.refresh();
        } else if !self.show_only() {
            self.player
                .skim(&edit, at, self.view, &self.surfaces, &self.paths);
        }
        true
    }
    pub fn toggle_play(&mut self) {
        let input = Instant::now();
        if self.playing {
            self.refresh();
            return;
        }
        if self.show_playing {
            self.status = SHOW_PLAYING_HINT.into();
            return;
        }
        let length = self.current().duration();
        if length == 0 {
            return;
        }
        if self.position >= length {
            self.position = 0;
        }
        if self.review.is_none() {
            self.focus_timeline();
        }
        self.refresh();
        self.player.stats.telemetry.input(telemetry::Mode::Play, input);
        self.playing = true;
    }
    pub(crate) fn original_preview(&self) -> bool {
        self.player.original
    }
    pub(crate) fn set_original_preview(&mut self, original: bool) {
        self.set_preview_quality(if original { "Original" } else { "Auto" });
    }
    pub(crate) fn preview_stats(&self) -> String {
        self.monitor_readout()
    }
    pub(crate) fn proxy_ready(&self, id: &str) -> bool {
        self.player.proxies.contains_key(id) || self.player.proxies_hd.contains_key(id)
    }
    pub fn thumbnail(&self, id: &str, frame: u64) -> Option<Arc<[u8]>> {
        let map = self.thumbs.get(id)?;
        map.range(..=frame)
            .next_back()
            .or_else(|| map.first_key_value())
            .map(|(_, b)| b.clone())
    }
    pub fn peaks(&self, id: &str) -> Option<Arc<Vec<f32>>> {
        self.peaks.get(id).cloned()
    }
    pub fn import(&mut self) {
        self.dialog = Some(Dialog::Import)
    }
    pub fn new_edit(&mut self) {
        self.add_tab(false);
    }
    pub fn open(&mut self) {
        self.dialog = Some(Dialog::Open)
    }
    pub fn save_as(&mut self) {
        self.dialog = Some(Dialog::Save)
    }
    pub(crate) fn export_files(&self) -> Option<&[PathBuf; 2]> {
        let (edit, files) = self.latest_export.as_ref()?;
        (self.review.is_none() && std::ptr::eq(edit.as_ptr(), Arc::as_ptr(&self.edit)))
            .then_some(files)
    }

    pub fn export(&mut self) {
        if self.edit.show_run.is_some() { self.status="Show runs are available in private preview only".into(); return; }
        if self.edit.duration() == 0 {
            self.status = "Add a clip before exporting".into();
            return;
        }
        self.dialog = Some(Dialog::Export)
    }
    pub fn show_output(&mut self) {
        if self.edit.show_run.is_some() { self.status="Show runs are available in private preview only".into(); return; }
        if self.review.is_some() || self.edit.duration() == 0 || self.rendering.is_some() {
            self.status = "Choose a committed timeline with media first".into();
            return;
        }
        self.intent = Some(Output::Start(self.generation.load(Ordering::Acquire)));
    }
    pub(crate) fn preparing_output(&self) -> bool {
        matches!(self.intent.or(self.rendering), Some(Output::Start(expected)) if self.generation.load(Ordering::Acquire)==expected)
    }
    pub(crate) fn cancel_output(&mut self) {
        if let Some(Output::Start(expected)) = self.intent.or(self.rendering) {
            if self
                .generation
                .compare_exchange(
                    expected,
                    expected.wrapping_add(1),
                    Ordering::AcqRel,
                    Ordering::Acquire,
                )
                .is_ok()
            {
                self.status = if self.intent.take().is_some() {
                    "Timeline take canceled"
                } else {
                    "Canceling take…"
                }
                .into();
            }
        }
    }
    pub fn return_output(&mut self) {
        self.intent = Some(Output::Return);
    }
    pub fn import_path(&mut self, path: PathBuf) {
        self.queue_import(path, None);
    }
    pub(crate) fn queue_import(&mut self, path: PathBuf, target: Option<String>) {
        self.status = "Reading media…".into();
        self.job(Job::Import(
            self.epoch.load(Ordering::Acquire),
            path,
            self.edit.fps,
            None, target,
        ));
    }
    pub fn relink_path(&mut self, id: &str, path: PathBuf) {
        if let Some(a) = self.edit.assets.get(id) {
            self.status = "Checking original…".into();
            self.job(Job::Import(
                self.epoch.load(Ordering::Acquire),
                path,
                self.edit.fps,
                Some((id.to_owned(), a.hash.clone())), None,
            ));
        }
    }
    pub fn folder(&mut self, action: Dialog, path: PathBuf) {
        let edit = self.edit.clone();
        let paths = self.paths.clone();
        let tx = self.tx.clone();
        let name = edit
            .name
            .chars()
            .filter(|c| c.is_alphanumeric() || " _-".contains(*c))
            .take(68)
            .collect::<String>();
        let dest = path.join(format!(
            "{}-{}",
            name.trim(),
            &uuid::Uuid::new_v4().to_string()[..8]
        ));
        match action {
            Dialog::ExportCaptions(rev) if rev == self.edit.revision => self.export_captions(path),
            Dialog::ExportCaptions(_) => {
                self.status = "Timeline changed · export captions again".into()
            }
            Dialog::Open => {
                self.status = "Checking package…".into();
                self.job(Job::Open(self.edit.revision, path));
            }
            Dialog::Save | Dialog::Export => {
                if self.review.is_some() {
                    self.status = "Apply or dismiss the preview first".into();
                    return;
                }
                self.status = "Preparing files…".into();
                let meta = self.metadata();
                thread::spawn(move || {
                    let (dest, result) = if matches!(action, Dialog::Save) {
                        let p = dest.with_extension("produceredit");
                        let res = if analysis::proxy_cache::free(&path).is_some_and(|free| {
                            free < paths
                                .values()
                                .filter_map(|p| p.metadata().ok())
                                .map(|m| m.len())
                                .sum::<u64>()
                                + 64 * 1024 * 1024
                        }) {
                            Err(anyhow::anyhow!("Not enough free space to collect media"))
                        } else {
                            package::collect_project(&edit, &paths, &p, Some(meta))
                        };
                        if res.is_ok() {
                            let _ = tx.send(Message::Collected(p.clone()));
                        }
                        (p, res)
                    } else {
                        let res = render::pair(&edit, &paths, &dest, || true).map(|files| {
                            let _ = tx.send(Message::Exported(Arc::downgrade(&edit), files));
                        });
                        (dest, res)
                    };
                    let _ = tx.send(Message::Notice(match result {
                        Ok(()) if matches!(action, Dialog::Export) =>
                            format!("Export ready · {}", dest.display()),
                        Ok(()) => format!("Saved · {}", dest.display()),
                        Err(e) => format!("Save failed · {e}"),
                    }));
                });
            }
            _ => (),
        }
    }
    fn output(&mut self, handle: Arc<Handle>, revision: u64, action: Output) {
        let tx = self.tx.clone();
        let edit = self.edit.clone();
        let paths = self.paths.clone();
        let guard = self.generation.clone();
        self.refresh();
        self.rendering = Some(action);
        self.status = if matches!(action, Output::Return) {
            "Returning to Program…"
        } else {
            "Preparing both outputs…"
        }
        .into();
        let start = if self.position >= edit.duration() {
            0
        } else {
            self.position
        };
        thread::spawn(move || {
            let work = || -> Result<String> {
                match action {
                    Output::Return => {
                        handle.return_from_edit(revision)?;
                        Ok("Live program".into())
                    }
                    Output::Start(gen) => {
                        let epoch = handle.journal.permission_epoch();
                        let current = || {
                            guard.load(Ordering::Acquire) == gen
                                && !handle.closed.load(Ordering::Acquire)
                        };
                        anyhow::ensure!(current(), "Timeline take canceled");
                        let base = handle.root.join("Editorial/Playout");
                        std::fs::create_dir_all(&base)?;
                        let temp = tempfile::tempdir_in(&base)?;
                        let pair =
                            render::pair(&edit, &paths, &temp.path().join("pair"), &current)?;
                        anyhow::ensure!(current(), "Timeline changed · canceled take");
                        handle.show_edit(
                            pair,
                            start as f64 / edit.fps as f64,
                            revision,
                            epoch,
                            (guard.clone(), gen),
                        )?;
                        let _ = tx.send(Message::Notice("Timeline on Program".into()));
                        while !handle.closed.load(Ordering::Acquire) {
                            let state = handle.snapshot();
                            if !state.edit_on_output || state.program_revision != revision + 1 {
                                break;
                            }
                            thread::sleep(Duration::from_millis(250));
                        }
                        Ok("Returned to Program".into())
                    }
                }
            };
            let _ = tx.send(Message::Output(work()));
        });
    }
    fn event(&mut self, msg: Message) {
        match msg {
            Message::Output(res) => {
                self.rendering = None;
                self.status = res.unwrap_or_else(|e| e.to_string());
            }
            Message::Saved(serial, result) => {
                self.saved = serial;
                self.failed_save = result.is_err();
                match result {
                    Ok(()) => self.last_saved = Some(std::time::SystemTime::now()),
                    Err(e) => self.status = format!("Could not save timeline · {e}"),
                }
            }
            Message::Exported(source, files) => {
                if std::ptr::eq(source.as_ptr(), Arc::as_ptr(&self.edit)) {
                    self.latest_export = Some((source, files));
                }
            }
            Message::Notice(n) => self.status = n,
            Message::Probed(epoch, path, res, target) if epoch == self.epoch.load(Ordering::Acquire) => {
                let asset = match res {
                    Ok(a) => a,
                    Err(e) => {
                        self.status = e.to_string();
                        return;
                    }
                };
                let id = asset.id.clone();
                let mut next = (*self.edit).clone();
                if !next.assets.contains_key(&id) {
                    next.assets.insert(id.clone(), asset.clone());
                }
                next.revision += 1;
                if let Err(e) = next.validate() {
                    self.status = e;
                    return;
                }
                let mut status = format!("Imported · {}", asset.name);
                if let Some(tab) = target {
                    if self.timeline_id() == tab && self.review.is_none() && !self.read_only && !self.voice.active() {
                        let lane = (1..=8).map(|i| if asset.video {i} else {-i})
                            .find(|&l| !next.lane(l).locked && (!asset.video || !next.audio_lane(l)));
                        if let Some(lane) = lane {
                            let start = next.duration();
                            let clip = format!("import-{}", uuid::Uuid::new_v4().simple());
                            let op = Op::Insert {asset:id.clone(), id:clip.clone(), start, duration:asset.frames, source_in:0, lane};
                            match next.apply(next.revision, &[op]) {
                                Ok(edit) => {
                                    next = edit;
                                    self.selected = Some(clip);
                                    self.position = start;
                                    self.ui.first = 0.;
                                    self.ui.zoom = 0.;
                                    self.ui.track_y = 0.;
                                    self.focus_timeline();
                                    status = format!("Added to timeline · {}", asset.name);
                                }
                                Err(e) => status = format!("Assets only · {e}"),
                            }
                        } else {status = "Assets only · unlock a compatible lane".into();}
                    } else {status = "Assets only · timeline changed or busy".into();}
                }
                self.remember();
                if let Ok(m) = path.metadata() {
                    self.sizes.insert(id.clone(), m.len());
                }
                Arc::make_mut(&mut self.paths).insert(id, path.clone());
                self.edit = Arc::new(next);
                self.status = status;
                self.changed();
                self.job(Job::Analyze(
                    epoch,
                    path,
                    self.edit.assets[&asset.id].clone(),
                    self.edit.fps,
                ));
            }
            Message::Data(epoch, id, data)
                if epoch == self.epoch.load(Ordering::Acquire)
                    && self.edit.assets.contains_key(&id) =>
            {
                use analysis::Analysis::*;
                match data {
                    MonitorAudio(path) => {
                        self.player.monitor_audio.insert(id, path);
                    }
                    ProxyHd(path) => {
                        self.player.proxies_hd.insert(id, path);
                    }
                    Proxy(path) => {
                        self.player.proxies.insert(id, path);
                    }
                    Thumbnail(frame, b) => {
                        self.thumbs.entry(id).or_default().insert(frame, b.into());
                    }
                    Peaks(p) => {
                        self.peaks.insert(id, Arc::new(p));
                    }
                    Words(words) => {
                        let mut doc = (*self.edit).clone();
                        if doc.assets[&id].words == words {
                            return;
                        }
                        doc.assets.get_mut(&id).unwrap().words = words;
                        doc.revision += 1;
                        match doc.validate() {
                            Ok(()) => {
                                self.edit = Arc::new(doc);
                                self.persist();
                                self.status = "Transcript ready".into();
                            }
                            Err(e) => self.status = e,
                        }
                    }
                    Notice(s) => self.status = s,
                }
            }
            Message::Collected(path) => self.remember_path(path),
            Message::Loaded(revision, path, res) => {
                if self.edit.revision != revision {
                    self.status = "Timeline changed · open again".into();
                    return;
                }
                match res {
                    Ok((mut edit, paths, meta)) => {
                        self.remember_path(path);
                        self.epoch.fetch_add(1, Ordering::AcqRel);
                        edit.revision = self.edit.revision + 1;
                        self.thumbs.clear();
                        self.peaks.clear();
                        self.edit = Arc::new(edit);
                        self.paths = Arc::new(paths);
                        self.set_project(meta);
                        self.changed();
                        self.index_media();
                        self.status = "Package opened".into();
                    }
                    Err(e) => self.status = e.to_string(),
                }
            }
            _ => (),
        }
    }
    pub(crate) fn prioritize_output(&self, busy:bool) {
        self.player.direct.output_busy.store(busy,Ordering::Release);
    }
    pub fn tick(&mut self, handle: Arc<Handle>, snapshot: &Snapshot) -> bool {
        if self.root != handle.root {
            self.attach(&handle.root);
        }
        let running = snapshot.program_kind == "show" && snapshot.program_playing;
        let transport_changed = running != self.show_playing;
        self.show_playing = running;
        if transport_changed && !running && self.status == SHOW_PLAYING_HINT {
            self.status.clear();
        }
        let mut changed = self.ui.poll_precision() | self.poll_voice() | self.poll_music();
        changed |= transport_changed;
        #[cfg(all(debug_assertions, target_os = "macos"))]
        if let Some(mut inbox) = self.agent_edit.take() {
            changed |= inbox.poll(self, snapshot.take.busy());
            self.agent_edit = Some(inbox);
        }
        let visible = snapshot.project.workspace.timeline_visible();
        let aux = snapshot.project.workspace.aux_monitors()
            .filter(|(_, route)| route.target == crate::workspace::MonitorTarget::Timeline)
            .map(|(_, route)| route.view)
            .reduce(|a,b|if a==b {a} else {CanvasView::Both});
        if self.aux_timeline != aux {
            let attached = self.aux_timeline.is_some();
            self.aux_timeline = aux;
            if !self.private() && attached != aux.is_some() { self.refresh(); }
            changed = true;
        }
        changed |= self.capture.tick(&handle, &snapshot.take, self.edit.fps, visible);
        let dock_changed = visible != self.visible;
        if dock_changed {
            self.visible = visible;
            if visible {
                self.timeline = !running && aux.is_none() && !snapshot.take.busy() && !self.capture.running;
                self.refresh();
            }
            changed = true;
        }
        let main = snapshot.project.canvas.view;
        let view = match aux {
            Some(v) if !self.private() || !snapshot.project.workspace.monitor_mounted(crate::workspace::PanelId::Monitor) => v,
            Some(v) if v != main => CanvasView::Both,
            _ => main,
        };
        if view != self.view {
            let resume = self.playing && self.shuttle_clock.is_none();
            self.view = view;
            self.refresh();
            self.playing = resume;
            changed = true;
        }
        while let Ok(msg) = self.rx.try_recv() {
            self.event(msg);
            changed = true;
        }
        changed |= self.follow_show(&snapshot.project, visible);
        // The mounted show can start from another controller while a different
        // edit is open. Matching a show block is only needed to follow its frame.
        let closing = dock_changed && !visible;
        let select_live = running && (transport_changed || dock_changed) && self.private();
        if closing || select_live || (running && self.playing) {
            self.select_program();
            changed = true;
        }
        self.sync_motion(&handle, snapshot);
        if !visible { self.capture.stop_auto_add(); }
        changed |= self.append_ready();
        changed |= self.poll_hd_preview();
        if (visible || aux.is_some()) && (self.timeline || aux.is_some()) && !self.dirty && !self.playing && !self.player.skimming()
            && !self.player.original && self.fast_scrub() && self.review.is_none()
            && !self.source_preview() && self.adjustment.is_none() && self.rendering.is_none()
            && !snapshot.recording && !snapshot.take.busy() && !self.capture.running
            && !self.root.as_os_str().is_empty()
        {
            if let Some(next) = self.next_open_edit() {
                self.player.direct.warm_neighbor(&self.edit, &self.paths, next);
            }
        }
        if let Some(intent) = self.intent.take() {
            self.output(handle.clone(), snapshot.program_revision, intent);
            changed = true;
        }
        let linked = snapshot.project.motion_link.as_ref().filter(|l|
            self.project_id()==l.project && self.timeline_id()==l.tab && self.edit.show_run.is_none()
            && self.edit.titles.iter().any(|t| t.style.motion.as_ref().is_some_and(|m| m.world.is_some() && !m.inputs.is_empty())));
        self.live_stage_available = linked.is_some() && snapshot.captured_camera_id.is_some();
        let stage = linked.filter(|_| self.live_stage_available && !self.preview_from_recording &&
            self.review.is_none() && !self.source_preview() && self.adjustment.is_none() &&
            self.private() && visible && self.edit.titles.iter().all(|t| t.style.motion.as_ref().is_some_and(|m| m.composition.is_some())));
        if self.live_stage != stage.is_some() {
            let resume = self.playing;
            self.live_stage = stage.is_some();
            self.refresh();
            self.playing = resume;
            changed = true;
        }
        // Camera-only shows have no media decoder to clock. Keep their playhead on the
        // same transport as scrubbing, even when the panel redraw is coalesced.
        if self.private() && self.dirty && self.playing && self.show_only() && self.shuttle_clock.is_none() {
            self.player.stop();
            self.shuttle_clock = Some((Instant::now(), self.position, 1));
            self.dirty = false;
        }
        changed |= self.advance_shuttle(Instant::now());
        if self.private() && self.dirty && !self.playing && self.show_only() {
            self.dirty = false;
        }
        if (self.private() || aux.is_some()) && self.dirty && Instant::now() >= self.due && !self.awaiting_hd() {
            self.dirty = false;
            changed = true;
            self.player.start(
                self.current(),
                self.review_media.paths(&self.paths),
                self.position,
                self.playing,
                view,
                self.surfaces.clone(),
            );
        }
        if let Some((pos, ended, err)) = self.player.poll() {
            if let Some(pos) = pos {
                self.position = pos;
            }
            if ended {
                self.playing = false;
                if err.is_none() {
                    self.dirty = true;
                    self.due = Instant::now();
                }
            }
            // Transport failures remain actionable even if an unrelated
            // import or edit updates the ordinary status string.
            self.preview_issue = err;
            // Rune wakes on every published surface even when the surrounding
            // desk can be reused. Under pressure coalesce only the HUD refresh;
            // the playhead model, both pictures and audio always run at rate.
            let now=Instant::now();
            if !self.playing || ended || pos.is_none() || self.transport_paint.is_none_or(|last|
                now.duration_since(last)>=Duration::from_millis(44)) {
                self.transport_paint=Some(now);
                changed=true;
            }
        }
        changed |= self.follow_program(snapshot, visible);
        // The Monitor can explicitly select Timeline with its dock closed.
        // Keep the native shot renderer attached for that private view.
        let active = self.private() && !self.source_preview() && self.review.is_none();
        changed |= if let Some(link) = stage {
            self.show_picture.drive(&handle,snapshot,&self.edit,self.position,active,Some(&link.set))
        } else {
            self.show_picture.update(&handle,snapshot,&self.edit,self.position,active)
        };
        changed
    }
}

#[test]
fn cancel_take_can_win_before_or_during_preparation_but_never_after_commit() {
    use producer_production_contract::editorial::Title;
    let mut session = Session::default();
    session.apply(vec![Op::Title {
        value: Title {
            id: "slate".into(),
            text: "Test".into(),
            duration: 30,
            ..Title::default()
        },
    }]);
    session.show_output();
    assert!(session.preparing_output());
    session.cancel_output();
    assert!(!session.preparing_output());
    assert!(session.intent.is_none());
    session.show_output();
    session.rendering = session.intent.take();
    let start = session.generation.load(Ordering::Acquire);
    assert!(session.preparing_output());
    session.cancel_output();
    assert!(!session.preparing_output());
    assert_ne!(session.generation.load(Ordering::Acquire), start);
    session.event(Message::Output(Err(anyhow::anyhow!("Canceled"))));
    session.show_output();
    session.rendering = session.intent.take();
    let claimed = session.generation.fetch_add(1, Ordering::AcqRel) + 1;
    assert!(!session.preparing_output());
    session.cancel_output();
    assert_eq!(session.generation.load(Ordering::Acquire), claimed);
    session.return_output();
    assert!(!session.preparing_output());
}

impl Session {
    /// The provisional document is read-only until the operator accepts it.
    pub fn reviewed(&self) -> Option<&Edit> {
        self.review.as_deref()
    }

    /// Long transcripts cross the protocol's per-message limit. Stage every
    /// batch together so generation is atomic and requires only one undo.
    pub fn apply_caption_blocks(&mut self, ops: &[Op]) -> bool {
        if ops.is_empty() || self.review.is_some() {
            return false;
        }
        if ops.len() + self.edit.titles.len() > producer_production_contract::NODES {
            self.status = "Too many captions. Select a shorter cut.".into();
            return false;
        }
        if !ops
            .iter()
            .all(|op| matches!(op, Op::Title { value } if value.kind == "caption"))
        {
            self.status = "Only captions can be generated from speech.".into();
            return false;
        }
        self.apply_overlay_batches(ops)
    }
    pub(crate) fn apply_overlay_deletions(&mut self, ops:&[Op])->bool {
        !ops.is_empty() && self.review.is_none()
            && ops.iter().all(|op| matches!(op,Op::DeleteTitle{..}))
            && self.apply_overlay_batches(ops)
    }
    fn apply_overlay_batches(&mut self,ops:&[Op])->bool {
        let mut draft = self.edit.clone();
        for chunk in ops.chunks(producer_production_contract::OPERATIONS) {
            match draft.apply(draft.revision, chunk) {
                Ok(next) => draft = Arc::new(next),
                Err(message) => {
                    self.status = message;
                    return false;
                }
            }
        }
        self.remember();
        self.edit = draft;
        self.changed();
        true
    }
}

#[cfg(test)]
mod rehearsal;

pub(crate) fn motion_swatch(t:&producer_production_contract::editorial::Title,fps:u32,local:u64,portrait:bool)->anyhow::Result<image::RgbaImage>{
    let (w,h)=if portrait {(360,640)}else{(640,360)};
    compositor::swatch(t,fps,local,w,h)
}

#[cfg(test)]
#[test]
fn timeline_import_targets_only_the_requesting_tab() {
    let mut s = Session::default();
    let tab = s.timeline_id().to_owned();
    let epoch = s.epoch.load(Ordering::Acquire);
    let import = |s: &mut Session, target: Option<String>, video: bool| {
        let name = if video { "sample.mp4" } else { "sample.wav" };
        let hash = if video { "a" } else { "b" }.repeat(64);
        let asset = Asset {
            id: format!("media-{}", &hash[..40]), hash, name: name.into(),
            frames: 30, video, audio: true, words: vec![],
            width: if video { 1920 } else { 0 }, height: if video { 1080 } else { 0 },
        };
        s.event(Message::Probed(epoch, name.into(), Ok(asset), target));
    };
    import(&mut s, None, true);
    assert_eq!(s.edit.assets.len(), 1, "{}", s.status);
    assert!(s.edit.clips.is_empty());
    import(&mut s, Some("other".into()), false);
    assert!(s.edit.clips.is_empty());
    import(&mut s, Some(tab.clone()), true);
    assert_eq!(s.edit.duration(), 30, "{}", s.status);
    assert_eq!(s.edit.clips[0].lane, 1);
    import(&mut s, Some(tab), false);
    assert_eq!(s.edit.duration(), 60, "{}", s.status);
    assert!(s.edit.clips.iter().any(|c|c.lane == -1 && c.start == 30));
    s.undo();
    assert_eq!(s.edit.duration(), 30);
}

#[cfg(all(debug_assertions,target_os="macos"))]
mod agent_export;
#[cfg(all(debug_assertions,target_os="macos"))]
pub(crate) use agent_export::agent_export;

#[cfg(all(debug_assertions, target_os = "macos"))]
impl Session {
    /// Offscreen export has no device clock. Submit a full quality paused
    /// seek and wait for both new pictures before advancing the UI clock.
    pub(crate) fn capture_seek(&mut self, frame: u64, pictures: bool) -> Result<()> {
        self.seek(frame);
        if !pictures { return Ok(()); }
        let before = self.surfaces.each_ref().map(|s| s.latest().map(|f| f.id));
        self.player.select_quality("1080p");
        self.player.start(self.edit.clone(), self.paths.clone(), frame, false,
            CanvasView::Both, self.surfaces.clone());
        let deadline = Instant::now() + Duration::from_secs(20);
        while self.surfaces.iter().enumerate().any(|(i,s)| s.latest().map(|f| f.id)==before[i]) {
            if let Some((_, _, Some(error))) = self.player.poll() {
                anyhow::bail!("Frame {frame}: {error}");
            }
            anyhow::ensure!(Instant::now()<deadline, "Timed out waiting for frame {frame}");
            std::thread::sleep(Duration::from_millis(2));
        }
        Ok(())
    }
}

#[cfg(all(debug_assertions, target_os = "macos"))]
impl Session {
    pub(crate) fn capture_snapshot(&self) -> impl FnOnce(&Path) -> Result<()> + Send + 'static {
        let (edit, paths, meta) = (self.edit.clone(), self.paths.clone(), self.metadata());
        move |root| storage::save_project(root, &edit, &paths, Some(meta))
    }
}
