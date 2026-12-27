#[cfg(all(test, target_os = "macos", debug_assertions))]
mod scene_bench;
mod scene_mix;
pub(crate) mod audience;
mod set_camera;
mod camera_cue;
mod controller;
pub(crate) use camera_cue::CameraCue;
pub(crate) mod show_lane;
#[cfg(debug_assertions)]
pub(crate) mod show_music;
pub(crate) mod show_preview;
pub(crate) mod program_run;
#[cfg(debug_assertions)]
pub(crate) mod motion_rehearsal;
mod edit_output;
mod resonance_audio;
pub(crate) mod mix;
pub(crate) mod monitor_taps;
pub(crate) mod motion_output;
use crate::{
    assets,
    model::{self, CanvasView, RoomProject, SetLayoutPair},
    platform::{self, Frame, Movie, NativeRoom, ScreenCaptureTarget, Shared},
};
use anyhow::{anyhow, bail, Context, Result};
use producer_native_media::boundary::{OutputSize, BLOCK_FRAMES, BLOCK_SAMPLES};
use producer_production_contract::{Counter, Time};
use producer_production_core::{
    commands,
    compile::Plan,
    transport::{OutputInstant, Transport},
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, SyncSender},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
pub enum RoomCommand {
    // These are consumed on the same-user control socket, outside the
    // document command queue. Never replay or export a chat identity.
    #[serde(skip_serializing)]
    AudienceJoin {
        set: String, platform: String, user: String, handle: String, message: String,
        #[serde(default)] avatar: Option<String>,
        #[serde(default, rename = "showCount")] show_count: bool,
    },
    #[serde(skip_serializing)]
    AudienceReset { set: String },
    // Only a locally prepared and verified decoder pair may enter this path.
    #[serde(skip)]
    EditOutput(edit_output::Request),
    #[serde(skip)]
    RunBlock { link: program_run::ProgramRun, paused: bool, restart: bool },
    // Local linked rehearsal only. Never accept a timeline from the socket.
    #[serde(skip)]
    SyncMotion { link: crate::authored_set::motion::Link, edit: Arc<producer_production_contract::editorial::Edit> },
    GlobalCue { set: String, cue: String, visible: bool },
    RenameStudio { title: String },
    Resonance { key:String, value:f64 },
    P0StartCall,
    ForecastCity { slot: crate::weather::CitySlot, location: crate::weather::Connection },
    CameraBorderWave { enabled: bool },
    ForecastView { view: crate::weather::View },
    StageHistory {participant:Option<String>, before:Option<String>},
    RtcStart { #[serde(default,rename="displayName")] display_name:Option<String>, link: Option<String>, #[serde(default)] lan:bool, #[serde(default)] rehearsal:bool, #[serde(default)] output:Option<crate::model::CanvasView> },
    RtcAdmit,
    RtcAdmitBoomin { #[serde(rename="sessionId")] session_id:String, #[serde(rename="answerFingerprint")] answer_fingerprint:String, brand:String },
    RtcStage { enabled:bool },
    RtcGuestMute { session_id: String, muted: bool },
    RtcLink,
    RtcMedia {microphone:Option<bool>,camera:Option<bool>},
    RtcEnd,
    #[serde(skip)]
    ClosePendingGuest(String),
    #[cfg(debug_assertions)]
    P0StallProgram,
    /// Select the monitor, never the recording bus.
    Monitor {
        preview: bool,
    },
    /// Explicitly put the editorial snapshot and its playhead on program.
    SendToOutput {
        #[serde(default, rename="operationId")]
        operation_id:Option<String>,
        #[serde(default, rename="expectedProgramRevision")]
        expected_program_revision:Option<u64>,
        #[serde(default, rename="permissionEpoch")]
        permission_epoch:Option<u64>,
    },
    OperationOutcome { #[serde(rename="operationId")] operation_id:String },
    RevokePermission { permission:String, #[serde(rename="permissionEpoch")] permission_epoch:u64, #[serde(default,rename="operationId")] operation_id:Option<String> },
    GrantPermission { permission:String, #[serde(rename="permissionEpoch")] permission_epoch:u64 },
    RunSegment { show: String, segment: String, #[serde(default)] paused: bool, #[serde(default)] restart: bool, #[serde(default, skip_serializing_if="Option::is_none")] layout: Option<SetLayoutPair> },
    #[serde(skip)]
    CreateShow { set: String, layout: SetLayoutPair },
    #[serde(skip)]
    SeekShow { show: String, segment: String, ms: u64 },
    #[serde(skip)]
    SetCue { show: String, segment: String, ms: u64, remove: bool, from: Option<u64> },
    #[serde(skip)]
    SetCameraCue(CameraCue),
    SegmentTiming { show: String, segment: String, timed: bool },
    MfmDirection { show: String, segment: String, enabled: bool, settings: crate::model::HostDirection },
    ShowPlayback { show: String, segment: String, playing: bool },
    ShowLayout { show: String, segment: String, layout: Option<SetLayoutPair> },
    SceneAdd,
    SceneMove { before: Vec<String>, from: usize, to: usize },
    #[serde(skip)]
    SceneTake { id: String, from: String, mix_ms: u16 },
    SceneRemove {
        id: String,
    },
    #[serde(skip)]
    LiveSource(crate::live_sources::Change),
    SourceOrder { scene: String, before: Vec<String>, after: Vec<String> },
    CameraZoom { set: String, layout: SetLayoutPair, role: String, percent: u16 },
    SetCamera { set: String, layout: SetLayoutPair, action: model::SetCameraAction },
    StageLook { set: String, layout: SetLayoutPair, look: model::StageLook },
    ControllerValue { set: String, field: String, value: producer_production_contract::Value },
    #[serde(skip)]
    ControllerScrub { set: String, field: String, value: producer_production_contract::Value },
    // Both coordinates must reach the same frame and the same persisted revision.
    ControllerPosition { set: String, field: String, x: f64, y: f64, #[serde(skip)] preview: bool },
    AicQuestion { layout: String, lines: [String; 2] },
    MfmZoom { layout: SetLayoutPair, subject: crate::model::MfmSubject, percent: u16 },
    MicSync { source: String, microphone: String, camera: String, ms: u16 },
    CameraGrade { source: String, grade: crate::model::CameraGrade },
    SourceRemove {
        source: String,
    },
    StopCamera,
    SceneSelect {
        id: String,
    },
    SetMotion { id: String, layout: SetLayoutPair, revision: u64, playing: bool },
    MountedLayout { id: String, layout: SetLayoutPair },
    SetMount {
        id: Option<String>,
        #[serde(default)]
        layout: Option<SetLayoutPair>,
    },
    AddInput {
        kind: String,
        device: String,
    },
    ConfigureInput {
        source: String,
        kind: String,
        device: String,
    },
    CameraDevice {
        id: String,
    },
    RecordOriginals {
        camera: bool,
        screen: bool,
        microphone: bool,
    },
    ClipsStatus,
    StudioAudio { command: crate::studio_audio::Command },
    BroadcastStart, BroadcastStop, BroadcastStatus,
    #[serde(skip)]
    OpenShow(Arc<crate::show_presence::Prepared>),
    ShowGuestRequest { id: String, accept: bool },
    ClipsConfigure { settings:crate::clips::Settings },
    ClipsEnable { enabled:bool },
    ClipsSave,
    ClipsRename { id:String, name:String },
    TakeList,
    /// Add a frozen committed video track on its own editorial lane.
    TakePlace {
        name: String,
        track: u32,
        start: f64,
        #[serde(default)]
        duration: Option<f64>,
        #[serde(default)]
        source_in: Option<f64>,
    },
    /// Publish a newer source snapshot; preserve existing clip trims.
    TakeRefresh,
    TakeInspect {
        name: String,
    },
    TakeRecover {
        name: String,
    },
    State,
    ClearError,
    MarqueeReveal { id: String, revision: u64, text: String },
    Headline {
        id: String,
        revision: u64,
        text: Option<String>,
        size: Option<u16>,
        wrap: Option<crate::headline::Wrap>,
    },
    SetEditPreview {
        id: Option<String>,
        draft: Option<producer_production_contract::Set>,
        #[serde(default)]
        layout: Option<SetLayoutPair>,
    },
    CloneSet { id: String },
    // Reviewed internal proposal. Socket clients submit ordinary studio commands.
    #[serde(skip_deserializing)]
    ApplyAuthoredDesign { revision: u64, candidate: Arc<crate::authored_set::Prepared> },
    #[serde(skip)]
    AddLibrarySet { revision: u64, candidate: Arc<crate::authored_set::package::Edition> },
    SetBindSource { id: String, layout: SetLayoutPair, key: String, source: String },
    SetEditSave {
        id: String,
        expected: producer_production_contract::Set,
        draft: producer_production_contract::Set,
        #[serde(default)]
        layout: Option<SetLayoutPair>,
    },
    ScaffoldSet {
        id: String,
        title: String,
    },
    Document {
        command: commands::Command,
    },
    Play,
    Pause,
    Seek {
        seconds: f64,
    },
    Trim {
        clip: String,
        start: f64,
        duration: f64,
        source_in: f64,
    },
    CanvasView {
        view: CanvasView,
    },
    CanvasSize {
        target: String,
        width: u32,
        height: u32,
    },
    Workspace {
        command: crate::workspace::WorkspaceCommand,
    },
    Panel {
        panel: String,
        visible: bool,
    },
    TimelineDock {
        edge: String,
    },
    Select {
        clip: Option<String>,
    },
    Capture {
        camera: bool,
        screen: bool,
        mic: bool,
    },
    ScreenCapture { target: ScreenCaptureTarget },
    ImportMov {
        path: PathBuf,
    },
    ImportFailed {
        message: String,
    },
    Imported {
        grant: assets::ImportedAsset,
        duration: f64,
    },
    Record {
        enabled: bool,
    },
    ChannelFx { source: String, fx: mix::Fx },
    Gain {
        source: String,
        gain: f32,
        muted: bool,
    },
    Quit,
}
impl RoomCommand {
    // Monitor orientation only selects which of the existing outputs the operator sees.
    // Desk preferences persist independently of the program and timeline preview.
    pub(crate) fn changes_workspace_only(&self) -> bool {
        matches!(self, Self::CanvasView { .. } | Self::Workspace { .. }
            | Self::Panel { .. } | Self::TimelineDock { .. })
    }
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Originals {
    pub camera: bool,
    pub screen: bool,
    pub microphone: bool,
}
pub struct Envelope {
    pub command: RoomCommand,
    pub reply: Option<SyncSender<serde_json::Value>>,
    // Local tab presses need an ordering fence, not a serialized room snapshot.
    desk_applied: Option<SyncSender<Result<(), String>>>,
}
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    #[cfg(debug_assertions)]
    #[serde(skip)]
    pub(crate) show_music: Option<Arc<show_music::Backing>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) audience_member: Option<audience::Member>,
    #[serde(skip)]
    sampled_stage: Option<(u64, model::StageLook)>,
    #[serde(skip)]
    sampled_camera: Option<(u64, model::SetCamera)>,
    pub global_cues: crate::global_cues::BySet,
    pub cue_media_status: Option<(String, crate::global_cues::Visibility)>,
    pub primary_camera_stopped: bool,
    pub camera_border_wave: bool,
    pub forecast_cities: [Option<String>; 2],
    pub forecast_view: Option<crate::weather::View>,
    #[serde(skip)]
    camera_inventory_revision: u64,
    pub captured_camera_id: Option<String>,
    pub cameras: serde_json::Value,
    pub microphones: serde_json::Value,
    pub input_status: std::collections::BTreeMap<String, InputStatus>,
    pub originals: Originals,
    pub producer_rtc: serde_json::Value,
    pub rtc_capacity: serde_json::Value,
    pub guest_audio_received: bool,
    pub guest_video_received: bool,
    pub monkey_staged: bool,
    #[serde(skip)]
    pub(crate) discord_guest_video_ready: [bool; 2],
    pub take: crate::recording::Progress,
    pub take_playback: serde_json::Value,
    pub project: RoomProject,
    pub revision: u64,
    pub previewing: bool,
    pub program_position: f64,
    #[serde(skip)]
    pub(crate) program_run: Option<program_run::ProgramRun>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub program_segment: Option<(String, String)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub program_layout: Option<SetLayoutPair>,
    pub program_playing: bool,
    pub show_elapsed: f64,
    pub segment_elapsed: f64,
    pub active_host_shot: Option<usize>,
    pub set_motion_playing: bool,
    pub set_motion_position: f64,
    pub program_kind: String,
    pub program_revision: u64,
    pub edit_on_output: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authored_pair_receipt: Option<serde_json::Value>,
    pub preview_output_frames: [u64; 2],
    pub preview_cpu_p99_ms: f64,
    pub position: f64,
    pub playing: bool,
    pub recording: bool,
    pub selected_clip: Option<String>,
    pub error: Option<String>,
    pub record_path: Option<PathBuf>,
    pub render_frames: u64,
    pub refused_frames: u64,
    pub skipped_render_deadlines: u64,
    pub cpu_p99_ms: f64,
    movie_playback: VideoDiagnostics,
    pub frame_age_ms: [f64; 3],
    pub source_frames: [u64; 3],
    pub output_frames: [u64; 2],
    pub video_draw_slot_masks: [u32; 2],
    pub motion_response: f32,
    pub microphone_peak: f32,
    #[serde(skip)]
    pub(crate) microphone_ready: bool,
    pub program_peak: [f32;2],
    pub mixer_peaks: std::collections::BTreeMap<String, f32>,
    pub audio_frames: u64,
    pub audio_dropped: u64,
    pub audio_diagnostics: platform::AudioDiagnostics,
    pub native_status: [String; 5],
    pub assistant_context: serde_json::Value,
}
impl Snapshot {
    pub fn movie_loaded(&self) -> bool { self.movie_playback.loaded }

    pub(crate) fn stage_guest_video_ready(&self, source: &str) -> bool {
        let Some(index) = crate::model::GUEST_SOURCES.iter().position(|&id| id == source) else {
            return false;
        };
        self.project.guest_video_slots()[index].is_some()
            && (self.discord_guest_video_ready[index]
                || (index == 0 && (self.monkey_staged
                    || (self.producer_rtc["phase"] == "connected" && self.guest_video_received))))
    }
}
pub struct Handle {
    #[cfg(debug_assertions)]
    show_music: Option<Arc<show_music::Backing>>,
    audience: audience::Audience,
    camera_preview: set_camera::Preview,
    stage_preview: set_camera::Preview<model::StageLook>,
    // Last submitted show frame. Full statistics are only published at 10 Hz.
    // Never wait on the desk or sample an outgoing segment after a cut.
    show_frame: Mutex<Option<(u64, f64)>>,
    stage_pulse: std::sync::atomic::AtomicU64,
    raised_hands: std::sync::atomic::AtomicUsize,
    pub monkey: Arc<crate::monkey::Session>,
    /// UI subscribers only. Never gates recording, broadcast or the virtual camera.
    pub monitor_outputs: std::sync::atomic::AtomicU8,
    pub(crate) monitor_taps: monitor_taps::Taps,
    pub live_sources: crate::live_sources::Controls,
    grades: crate::platform::GradeSlots,
    framing: std::sync::RwLock<Arc<crate::model::MfmFraming>>,
    camera_framing: std::sync::RwLock<Arc<crate::model::CameraFraming>>,
    /// Private cue, never serialized into the room and never sent to Program.
    pub listen: Mutex<Option<Arc<str>>>,
    pub studio_audio: crate::studio_audio::Desk,
    pub waiting_guests: Mutex<Vec<crate::room_share::WaitingGuest>>,
    pub root:PathBuf,
    pub assistant_requests: Mutex<std::collections::VecDeque<(crate::ipc::AssistantRequest, SyncSender<serde_json::Value>, Instant)>>,
    pub ipo_line_chart: std::sync::atomic::AtomicBool,
    pub host_zoom: std::sync::atomic::AtomicU32,
    speaker_share: std::sync::atomic::AtomicU32,
    pub screen_zoom: std::sync::atomic::AtomicU32,
    screen_pan: AtomicU64,
    pub quiz_answer: std::sync::atomic::AtomicI32,
    camera_border_wave: AtomicBool,
    pub rtc_feed:Mutex<Option<crate::p0_call::Guest>>,
    pub pending_rtc_link:Mutex<Option<String>>,
    pub journal: crate::take_control::Journal,
    pub(crate) motion: motion_output::Bus,
    pub tx: SyncSender<Envelope>,
    pub snapshot: Arc<Mutex<Snapshot>>,
    pub media: Arc<Mutex<Option<Arc<Shared>>>>,
    pub set_edit_media: Arc<Mutex<Option<Arc<Shared>>>>,
    pub preview_media: Arc<Mutex<Option<Arc<Shared>>>>,
    program: Arc<Mutex<Arc<RoomProject>>>,
    pub closed: Arc<AtomicBool>,
    pub done: Arc<AtomicBool>,
}
#[derive(Debug)]
pub(crate) struct RoomQueueFull;
impl std::fmt::Display for RoomQueueFull {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Room control queue busy")
    }
}
impl std::error::Error for RoomQueueFull {}

impl Handle {
    fn enqueue(&self, envelope: Envelope) -> Result<()> {
        self.tx.try_send(envelope).map_err(|err| match err {
            mpsc::TrySendError::Full(_) => anyhow::Error::new(RoomQueueFull),
            mpsc::TrySendError::Disconnected(_) => {
                let error = self.snapshot.try_lock().ok().and_then(|s| s.error.clone());
                anyhow!("Room controls stopped. Reopen this studio.{}", error.map_or(String::new(), |e| format!(" {e}")))
            }
        })
    }
    pub fn send(&self, command: RoomCommand) -> Result<()> {
        self.enqueue(Envelope { command, reply: None, desk_applied: None })
    }
    pub(crate) fn select_desk(&self, id: u32) -> Result<Receiver<Result<(), String>>> {
        let (tx, rx) = mpsc::sync_channel(1);
        self.enqueue(Envelope {
            command: RoomCommand::Workspace { command: crate::workspace::WorkspaceCommand::SelectDesk { id } },
            reply: None,
            desk_applied: Some(tx),
        })?;
        Ok(rx)
    }
    pub(crate) fn submit(&self, command: RoomCommand) -> Result<Receiver<serde_json::Value>> {
        let (tx, rx) = mpsc::sync_channel(1);
        self.enqueue(Envelope { command, reply: Some(tx), desk_applied: None })?;
        Ok(rx)
    }
    pub fn request(&self, command: RoomCommand) -> Result<serde_json::Value> {
        if matches!(command, RoomCommand::AudienceJoin { .. } | RoomCommand::AudienceReset { .. }) {
            let production = self.snapshot.lock().unwrap().project.production.clone();
            return self.audience.request(command, &production, &self.root);
        }
        let broadcast=matches!(command,RoomCommand::BroadcastStart|RoomCommand::OpenShow(_)|RoomCommand::BroadcastStop);
        let private_edit=matches!(command,RoomCommand::AddLibrarySet{..}|RoomCommand::ApplyAuthoredDesign{..}|RoomCommand::MountedLayout{..}|RoomCommand::SetMount{..}|RoomCommand::SetEditPreview{..}|RoomCommand::SetEditSave{..}|RoomCommand::SetBindSource{..});
        let rx = self.submit(command)?;
        if broadcast{return rx.recv().map_err(Into::into)}
        rx.recv_timeout(Duration::from_secs(if private_edit { 45 } else { 8 })).map_err(Into::into)
    }
    pub fn snapshot(&self) -> Snapshot {
        self.snapshot.lock().unwrap().clone()
    }

    // Read only the transport between full desk refreshes. A cut must first
    // deliver the matching rundown occurrence with its new revision.
    pub(crate) fn sample_program_clock(&self, dest: &mut Snapshot) {
        let Ok(now) = self.snapshot.try_lock() else { return };
        if now.program_revision == dest.program_revision && now.program_kind == "show"
            && dest.program_kind == "show" && now.program_segment == dest.program_segment {
            dest.program_position = now.program_position;
            dest.program_playing = now.program_playing;
            dest.segment_elapsed = now.segment_elapsed;
            dest.show_elapsed = now.show_elapsed;
            drop(now);
            if dest.program_playing {
                let Ok(frame) = self.show_frame.try_lock() else { return };
                if let Some((revision, position)) = *frame {
                    if revision == dest.program_revision {
                        dest.program_position = position;
                        show_lane::sync_clock(dest);
                    }
                }
            }
        }
    }

    pub fn try_snapshot(&self) -> Option<Snapshot> {
        Some(self.snapshot.try_lock().ok()?.clone())
    }

    pub(crate) fn screen_pan(&self) -> [f32; 2] {
        let packed = self.screen_pan.load(Ordering::Relaxed);
        [f32::from_bits(packed as u32), f32::from_bits((packed >> 32) as u32)]
    }

    pub(crate) fn set_screen_pan(&self, [x, y]: [f32; 2]) {
        // Both axes reach the renderer in the same frame.
        let packed = u64::from(x.to_bits()) | (u64::from(y.to_bits()) << 32);
        self.screen_pan.store(packed, Ordering::Relaxed);
    }

}
static MOVIE_WORKERS: AtomicU64 = AtomicU64::new(0);
struct MovieAdmission;
impl Drop for MovieAdmission {
    fn drop(&mut self) {
        MOVIE_WORKERS.fetch_sub(1, Ordering::AcqRel);
    }
}

struct MovieRequest {
    at: f64,
    generation: u64,
}
struct MovieAudioRequest {
    at: f64,
    generation: u64,
    start: i64,
    // Only a pending editorial take needs a receipt, never the live mix.
    primed: Option<SyncSender<bool>>,
}
struct MovieWorker {
    tx: SyncSender<MovieRequest>,
    audio_tx: SyncSender<MovieAudioRequest>,
    result: Arc<Mutex<Option<crate::presentation::Decoded<Frame>>>>,
    audio: Arc<producer_native_media::boundary::AudioQueue>,
    generation: Arc<AtomicU64>,
    closed: Arc<AtomicBool>,
    error: Arc<Mutex<Option<String>>>,
    decoded: Arc<AtomicU64>,
    missed: Arc<AtomicU64>,
}
fn movie_fence(generation: u64) -> producer_native_media::boundary::MediaFence {
    producer_native_media::boundary::MediaFence {
        execution: 1,
        epoch: 1,
        source_incarnation: 1,
        request: generation,
    }
}
enum ReaderInput {
    File(PathBuf),
    Take {
        root: PathBuf,
        name: String,
        track: u32,
        frozen: Option<crate::take_playback::TakeGrant>,
    },
}
#[derive(Debug)]
struct ReaderInfo {
    available: producer_production_contract::Range,
    grant: Option<crate::take_playback::TakeGrant>,
}
enum Reader {
    File(Movie, Option<platform::MovieAudio>),
    Take(crate::take_playback::TakeDecoder),
}
impl Reader {
    fn open(input: ReaderInput) -> Result<(Self, ReaderInfo)> {
        match input {
            ReaderInput::File(path) => {
                let movie = Movie::open(&path)?;
                let info = ReaderInfo {
                    available: producer_production_contract::Range {
                        start: Time::ZERO,
                        duration: model::time(movie.duration)?,
                    },
                    grant: None,
                };
                Ok((Self::File(movie, platform::MovieAudio::open(&path)), info))
            }
            ReaderInput::Take {
                root,
                name,
                track,
                frozen,
            } => {
                let reader = crate::take_playback::TakeDecoder::open(&root, &name, track, frozen)?;
                let info = ReaderInfo {
                    available: reader.available(),
                    grant: Some(reader.grant.clone()),
                };
                Ok((Self::Take(reader), info))
            }
        }
    }
    fn frame(&mut self, at: f64, generation: u64) -> Result<Option<Arc<Frame>>> {
        match self {
            Self::File(m, _) => Ok(m.frame(at, generation)),
            Self::Take(t) => t.frame(at, generation),
        }
    }
    fn read(&mut self, at: f64, generation: u64, pcm: &mut [f32; BLOCK_SAMPLES]) -> Result<()> {
        match self {
            Self::File(_, s) => {
                if let Some(s) = s {
                    s.read(at, generation, pcm);
                }
                Ok(())
            }
            Self::Take(t) => t.read(at, generation, pcm),
        }
    }
}
impl Drop for Reader {
    fn drop(&mut self) {
        if let Self::File(movie, _) = self {
            movie.cancel();
        }
    }
}
impl MovieWorker {
    fn start(path: PathBuf) -> Result<(Self, f64)> {
        let (worker, info) = Self::start_reader(ReaderInput::File(path))?;
        Ok((worker, info.available.duration.as_f64()))
    }
    fn start_reader(input: ReaderInput) -> Result<(Self, ReaderInfo)> {
        if MOVIE_WORKERS
            .try_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                if n < 6 {
                    Some(n + 1)
                } else {
                    None
                }
            })
            .is_err()
        {
            bail!("MOV worker budget reached; wait for prior reader to close");
        }
        let (tx, rx) = mpsc::sync_channel::<MovieRequest>(1);
        let (audio_tx, audio_rx) = mpsc::sync_channel::<MovieAudioRequest>(16);
        let (result, generation, closed) = (
            Arc::new(Mutex::new(None)),
            Arc::new(AtomicU64::new(1)),
            Arc::new(AtomicBool::new(false)),
        );
        let audio = Arc::new(producer_native_media::boundary::AudioQueue::new(
            movie_fence(1),
            32,
        )?);
        let (r, g, c, q) = (
            result.clone(),
            generation.clone(),
            closed.clone(),
            audio.clone(),
        );
        let error = Arc::new(Mutex::new(None));
        let decoded = Arc::new(AtomicU64::new(0));
        let missed = Arc::new(AtomicU64::new(0));
        let worker_missed = missed.clone();
        let (worker_error, worker_decoded) = (error.clone(), decoded.clone());
        let (ready, opened) = mpsc::sync_channel(1);
        let spawn = std::thread::Builder::new()
            .name("producer-mov".into())
            .spawn(move || {
                let _admission = MovieAdmission;
                let (mut reader, info) = match Reader::open(input) {
                    Ok(r) => r,
                    Err(e) => {
                        let _ = ready.send(Err(e.to_string()));
                        return;
                    }
                };
                let first_at = (info.available.start.as_f64() * 48000.).ceil() / 48000.;
                let first = match reader.frame(first_at, 1) {
                    Ok(Some(f)) => f,
                    other => {
                        let _ = ready.send(Err(format!(
                            "Video could not decode its first committed frame: {}",
                            other.err().map_or("no frame".into(), |e| e.to_string())
                        )));
                        return;
                    }
                };
                *r.lock().unwrap() = Some(crate::presentation::Decoded {
                    at: first_at,
                    generation: 1,
                    published: Instant::now(),
                    frame: first,
                });
                worker_decoded.fetch_add(1, Ordering::Relaxed);
                if ready.send(Ok(info)).is_err() {
                    return;
                }
                while !c.load(Ordering::Acquire) {
                    if let Ok(req) = rx.try_recv() {
                        if req.generation == g.load(Ordering::Acquire) {
                            let frame = match reader.frame(req.at, req.generation) {
                                Ok(f) => f,
                                Err(e) => {
                                    *worker_error.lock().unwrap() = Some(e.to_string());
                                    None
                                }
                            };
                            if frame.is_some() {
                                worker_decoded.fetch_add(1, Ordering::Relaxed);
                            } else {
                                worker_missed.fetch_add(1, Ordering::Relaxed);
                            }
                            if req.generation == g.load(Ordering::Acquire)
                                && !c.load(Ordering::Acquire)
                            {
                                if let Some(frame) = frame {
                                    *r.lock().unwrap() = Some(crate::presentation::Decoded {
                                        at: req.at,
                                        generation: req.generation,
                                        published: Instant::now(),
                                        frame,
                                    });
                                }
                            }
                        }
                    }
                    for _ in 0..8 {
                        let Ok(req) = audio_rx.try_recv() else {
                            break;
                        };
                        if req.generation != g.load(Ordering::Acquire) {
                            continue;
                        }
                        {
                            let mut block = producer_native_media::boundary::AudioBlock::silence(
                                movie_fence(req.generation),
                                req.start,
                            );
                            let decoded = reader.read(req.at, req.generation, &mut block.samples);
                            let valid = decoded.is_ok();
                            if let Err(e) = decoded {
                                *worker_error.lock().unwrap() = Some(e.to_string());
                            }
                            if req.generation == g.load(Ordering::Acquire) {
                                let queued = q.push(&block).is_ok();
                                if let Some(primed) = req.primed {
                                    let _ = primed.try_send(valid && queued);
                                }
                            }
                        }
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
            });
        if let Err(e) = spawn {
            MOVIE_WORKERS.fetch_sub(1, Ordering::AcqRel);
            return Err(e.into());
        }
        let info = match opened.recv_timeout(Duration::from_secs(3)) {
            Ok(Ok(d)) => d,
            result => {
                closed.store(true, Ordering::Release);
                bail!("MOV opening failed or timed out: {result:?}");
            }
        };
        Ok((
            Self {
                tx,
                audio_tx,
                result,
                audio,
                generation,
                closed,
                error,
                decoded,
                missed,
            },
            info,
        ))
    }
    fn request(&self, at: f64, generation: u64) -> bool {
        self.generation.store(generation, Ordering::Release);
        self.tx.try_send(MovieRequest { at, generation }).is_ok()
    }
    fn request_audio(
        &self, at: f64, generation: u64, start: i64, primed: Option<SyncSender<bool>>,
    ) -> bool {
        self.audio_tx
            .try_send(MovieAudioRequest {
                at,
                generation,
                start,
                primed,
            })
            .is_ok()
    }
    fn reset_audio(&self, generation: u64) -> bool {
        self.generation.store(generation, Ordering::Release);
        self.audio.reset(movie_fence(generation)).is_ok()
    }
    fn latest(&self) -> Option<crate::presentation::Decoded<Frame>> {
        self.result.try_lock().ok().and_then(|r| {
            r.as_ref().map(|f| crate::presentation::Decoded {
                at: f.at,
                generation: f.generation,
                published: f.published,
                frame: f.frame.clone(),
            })
        })
    }
}
impl Drop for MovieWorker {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Release);
    }
}

#[derive(Clone, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InputStatus {
    pub frames: u64,
    pub peak: f32,
    pub age_ms: f64,
    pub dropped: u64,
    pub message: String,
}
#[derive(Clone, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct VideoDiagnostics {
    loaded: bool,
    requested: f64,
    decoded_at: f64,
    decode_age_ms: f64,
    decoded_frames: u64,
    decode_misses: u64,
    missing_presentations: u64,
    frame_ready: bool,
}
#[derive(Clone, Default)]
struct RenderStats {
    sampled_stage: Option<(u64, model::StageLook)>,
    sampled_camera: Option<(u64, model::SetCamera)>,
    cue_media_status: Option<(String, crate::global_cues::Visibility)>,
    active_host_shot: Option<usize>,
    clock_revision: u64,
    edit_on_output: bool,
    finished_show_revision: Option<u64>,
    set_motion_playing: bool,
    set_motion_position: f64,
    input_status: std::collections::BTreeMap<String, InputStatus>,
    position: f64,
    playing: bool,
    render_frames: u64,
    refused_frames: u64,
    skipped_render_deadlines: u64,
    cpu_p99_ms: f64,
    movie_playback: VideoDiagnostics,
    source_frames: [u64; 3],
    output_frames: [u64; 2],
    video_draw_slot_masks: [u32; 2],
    frame_age_ms: [f64; 3],
    motion_response: f32,
    microphone_peak: f32,
    microphone_ready: bool,
    program_peak: [f32;2],
    mixer_peaks: std::collections::BTreeMap<String, f32>,
    audio_frames: u64,
    audio_dropped: u64,
    audio_diagnostics: platform::AudioDiagnostics,
    captured_camera_id: Option<String>,
    native_status: [String; 5],
    take: crate::recording::Progress,
    take_playback: serde_json::Value,
    error: Option<String>,
}
impl RenderStats {
    fn merge(&self, s: &mut Snapshot) {
        if self.clock_revision == s.program_revision {
            s.edit_on_output = self.edit_on_output;
            s.sampled_camera = self.sampled_camera;
            s.sampled_stage = self.sampled_stage;
        }
        s.cue_media_status.clone_from(&self.cue_media_status);
        s.input_status = self.input_status.clone();
        // The control lane can acknowledge a cut before the next telemetry
        // sample. A timestamp from the outgoing segment cannot describe the new one.
        if s.program_kind != "show" || self.clock_revision == s.program_revision {
            s.program_position = self.position;
            s.program_playing = self.playing;
        }
        show_lane::sync_clock(s);
        s.active_host_shot = self.active_host_shot.filter(|_| self.clock_revision == s.program_revision);
        s.program_segment = s.project.playing_segment.clone().filter(|_| s.program_kind == "show");
        s.program_layout = s.program_segment.as_ref().and_then(|_| s.project.show_layout_at(s.program_position));
        if let Some(i) = s.active_host_shot {
            let host = ["shaan","sam"][i];
            s.program_layout = Some(SetLayoutPair { landscape: format!("focus-{host}-landscape"), vertical: format!("focus-{host}-vertical") });
        }
        s.set_motion_playing = self.set_motion_playing;
        s.set_motion_position = self.set_motion_position;
        s.render_frames = self.render_frames;
        s.refused_frames = self.refused_frames;
        s.skipped_render_deadlines = self.skipped_render_deadlines;
        s.cpu_p99_ms = self.cpu_p99_ms;
        s.movie_playback = self.movie_playback.clone();
        s.source_frames = self.source_frames;
        s.video_draw_slot_masks = self.video_draw_slot_masks;
        s.output_frames = self.output_frames;
        s.frame_age_ms = self.frame_age_ms;
        s.motion_response = self.motion_response;
        s.microphone_peak = self.microphone_peak;
        s.microphone_ready = self.microphone_ready;
        s.program_peak = self.program_peak;
        s.mixer_peaks.clone_from(&self.mixer_peaks);
        s.audio_frames = self.audio_frames;
        s.audio_dropped = self.audio_dropped;
        s.audio_diagnostics = self.audio_diagnostics.clone();
        s.captured_camera_id.clone_from(&self.captured_camera_id);
        s.native_status = self.native_status.clone();
        // A render snapshot can lag an acknowledged new recording by one
        // polling interval. Never let the prior take's Saved/Failed state
        // clear a newer session or expose its old committed head as the new one.
        merge_recording_progress(&mut s.take, &mut s.recording, &self.take);
        s.take_playback = self.take_playback.clone();
        s.assistant_context["editing"] = serde_json::json!({"committedTake":s.take_playback,"commands":["takeList","takeInspect","takePlace","takeRefresh","trim","seek"],"policy":"Edits target the immutable committed snapshot; refresh never changes trims. Recording clock remains independent."});
        s.assistant_context["recording"] = serde_json::json!({"originals":s.originals,"take":s.take,"commands":["recordOriginals","record","takeInspect","takeRecover"],"policy":"Originals require explicit selection; paused editorial time does not pause capture. Only committed chunks are readable. Recovery does not resume devices."});
        if let Some(e) = &self.error {
            s.error = Some(e.clone());
        }
    }
}
fn merge_recording_progress(
    current: &mut crate::recording::Progress,
    recording: &mut bool,
    incoming: &crate::recording::Progress,
) {
    if incoming.session < current.session {
        return;
    }
    *current = incoming.clone();
    if matches!(current.phase.as_str(), "failed" | "saved") {
        *recording = false;
    }
}
// Only the on-air output graph can detach from the timeline. Live inputs and
// editorial transport retain their own clocks throughout a hold.
#[derive(Default)]
enum SetMotionClock {
    #[default]
    Timeline,
    Held(f64),
    Running { position: f64, started: f64 },
}

impl SetMotionClock {
    fn sample(&self, host: f64, timeline: f64, playing: bool) -> (f64, bool) {
        match *self {
            Self::Timeline => (timeline, playing),
            Self::Held(position) => (position, false),
            Self::Running { position, started } => (position + (host - started), true),
        }
    }

    fn set_playing(&mut self, playing: bool, host: f64, last_frame: f64, transport_playing: bool) {
        if self.sample(host, last_frame, transport_playing).1 != playing {
            *self = if playing {
                Self::Running { position: last_frame, started: host }
            } else {
                Self::Held(last_frame)
            };
        }
    }
}

// Both directions use the animated layout's graph. Retaining its visuals
// keeps the outgoing live source available until its final transition frame.
struct ReversibleLayout {
    visuals: Arc<crate::visuals::Visuals>,
    started: f64,
    duration: f64,
    initial: f32,
    reverse: bool,
}

impl ReversibleLayout {
    fn phase(&self, now: f64) -> f32 {
        let elapsed = ((now - self.started) / self.duration).max(0.) as f32;
        (self.initial + if self.reverse { -elapsed } else { elapsed }).clamp(0., 1.)
    }

    fn graph_progress(&self, now: f64) -> f32 {
        let phase = self.phase(now);
        phase * phase * (3. - 2. * phase)
    }

    fn done(&self, phase: f32) -> bool {
        phase == if self.reverse { 0. } else { 1. }
    }

    fn between(
        old: &RoomProject, next: &RoomProject,
        old_visuals: &Arc<crate::visuals::Visuals>, next_visuals: &Arc<crate::visuals::Visuals>,
        prior: Option<&Self>, now: f64,
    ) -> Option<Self> {
        let set = next.production.sets.get(&next.scene)?;
        let before = old.output_layout_pair();
        let after = next.output_layout_pair();
        let matches = |animated: &SetLayoutPair, resting: &SetLayoutPair| {
            animated.ids().into_iter().zip(resting.ids()).all(|(a, b)| {
                set.reversible_layout_transitions.get(a).is_some_and(|target| target == b)
            })
        };
        let reverse = matches(&before, &after);
        if !reverse && !matches(&after, &before) {
            return None;
        }
        let visuals = if reverse { old_visuals } else { next_visuals };
        let initial = prior.filter(|p| p.reverse != reverse)
            .map_or(if reverse { 1. } else { 0. }, |p| p.phase(now));
        Some(Self { visuals: visuals.clone(), started: now,
            duration: f64::from(set.layout_transition_ms?)/1000., initial, reverse })
    }
}

enum RenderOp {
    SetControls { project: Arc<RoomProject>, stage: bool },
    CueTrack(show_lane::OverlayTrack),
    EditOutput { playback: Option<Box<edit_output::Playback>>, next: u64, deadline: Instant },
    GlobalCue { set: String, cue: String, visible: bool },
    MicSync(crate::mic_sync::Routes),
    SetMotion(bool),
    ReplaceVisuals(Arc<crate::visuals::Visuals>),
    P0Guest(crate::p0_call::Guest),
    DetachGuest,
    #[cfg(debug_assertions)]
    P0StallProgram,
    Monitor(bool),
    Publish {
        // Only an automatically advancing, linked Program block may inherit time.
        predecessor: Option<(u64, Time)>,
        run_track: Option<show_lane::OverlayTrack>,
        editorial: Option<(Arc<set_camera::PreviewClock>, crate::global_cues::Visibility)>,
        dissolve_ms: u16,
        continue_inputs: bool,
        project: Arc<RoomProject>,
        plan: Arc<Plan>,
        visuals: Arc<crate::visuals::Visuals>,
        revision: u64,
        position: Time,
        playing: bool,
        movie: Option<MovieWorker>,
        take: Option<(MovieWorker, String, serde_json::Value)>,
    },
    Layout {
        editorial: Option<(Arc<set_camera::PreviewClock>,crate::global_cues::Visibility)>,
        project: Arc<RoomProject>,
        plan: Arc<Plan>,
        visuals: Arc<crate::visuals::Visuals>,
        revision: u64,
    },
    Stack(crate::live_sources::Stack),
    Resonance(crate::render_graph::resonance::Controls),
    Mix {
        project: Arc<RoomProject>,
    },
    Adopt {
        visuals: Arc<crate::visuals::Visuals>,
        project: Arc<RoomProject>,
        plan: Arc<Plan>,
        revision: u64,
    },
    Play,
    Pause,
    Seek(Time),
    Capture(bool, bool, bool),
    StopCamera,
    ScreenCapture(ScreenCaptureTarget),
    RemoveSource(String),
    CameraDevice(String),
    StartBoundCamera { source: String, device: String },
    Input {
        source: String,
        endpoint: platform::CaptureInput,
    },
    MicrophoneDevice(String),
    Record(u64, producer_native_media::recording::RecordingHeader),
    StopRecord,
    StartBroadcast(u64,Vec<usize>), StopBroadcast,
    StartClips(u64,crate::clips::Settings),
    StopClips,
    Movie(MovieWorker),
    Take {
        visuals: Arc<crate::visuals::Visuals>,
        worker: MovieWorker,
        info: serde_json::Value,
        hash: String,
        project: Arc<RoomProject>,
        plan: Arc<Plan>,
        revision: u64,
    },
}
struct RenderEnvelope {
    op: RenderOp,
    reply: SyncSender<std::result::Result<(), String>>,
}
struct Renderer {
    prepared: Mutex<(Arc<RoomProject>,Arc<Plan>)>,
    tx: SyncSender<RenderEnvelope>,
    stats: Arc<Mutex<RenderStats>>,
}
impl Renderer {
    fn request(&self, op: RenderOp) -> Result<()> {
        let next = match &op {
            RenderOp::SetControls {project, ..} => Some((project.clone(), self.prepared.lock().unwrap().1.clone())),
            RenderOp::Layout { project, plan, .. } | RenderOp::Publish { project, plan, .. } | RenderOp::Adopt { project, plan, .. } | RenderOp::Take {project, plan, ..} => Some((project.clone(),plan.clone())),
            _ => None,
        };
        let (tx, rx) = mpsc::sync_channel(1);
        self.tx
            .try_send(RenderEnvelope { op, reply: tx })
            .map_err(|_| anyhow!("Render control busy"))?;
        rx.recv_timeout(Duration::from_secs(2))
            .context("Renderer acknowledgement timed out")?
            .map_err(|e| anyhow!(e))?;
        if let Some(next) = next { *self.prepared.lock().unwrap() = next; }
        Ok(())
    }
    fn switch_layout(
        &self, project: RoomProject, revision: u64, cache: &mut crate::visuals::VisualCache,
        root: &Path,
    ) -> Result<()> {
        self.request(self.prepare_layout(project, revision, cache, root)?)
    }
    fn prepare_layout(
        &self, project: RoomProject, revision: u64, cache: &mut crate::visuals::VisualCache,
        root: &Path,
    ) -> Result<RenderOp> {
        let (previous, plan) = self.prepared.lock().unwrap().clone();
        // Compilation depends on the document, selected set, and both output sizes.
        // A staged document edit still takes the full validation and publish path.
        if previous.scene != project.scene || previous.production != project.production
            || previous.canvas.landscape != project.canvas.landscape
            || previous.canvas.vertical != project.canvas.vertical
        {
            return prepare_publish(root, project, 0., true, revision, cache);
        }
        // The plan contains all named sequences. A show cut changes which
        // one supplies "main", even when the artwork hasn't changed.
        let plan = if previous.rendering_show || project.rendering_show {
            let sequence = |p: &RoomProject| -> Result<Option<String>> {
                if !p.rendering_show { return Ok(None) }
                Ok(p.active_segment()?.and_then(|b| b.sequence.clone()))
            };
            let from = sequence(&previous)?;
            let to = sequence(&project)?;
            if previous.controller_values != project.controller_values
                || (from != to && to.as_deref().is_none_or(|id| id == "main"))
            {
                return prepare_publish(root, project, 0., true, revision, cache);
            }
            if from == to { plan } else { project.select_compiled_sequence((*plan).clone())? }
        } else { plan };
        let visuals = cache.prepare(&project, &plan)?;
        Ok(RenderOp::Layout { editorial: None, project: Arc::new(project), plan, visuals, revision })
    }

    fn warm_layouts(&self, root: PathBuf) -> std::thread::JoinHandle<crate::visuals::VisualCache> {
        let (project, plan) = self.prepared.lock().unwrap().clone();
        std::thread::spawn(move || {
            let mut cache = crate::visuals::VisualCache::new(&root);
            if project.mounted_set.as_ref() == Some(&project.scene) {
                let current = project.output_layout_pair();
                for choice in project.set_layout_choices(&project.scene).into_iter()
                    .filter(|choice| choice.pair != current).take(2)
                {
                    let mut candidate = (*project).clone();
                    candidate.mounted_layout = Some(choice.pair);
                    let _ = cache.prepare(&candidate, &plan);
                }
            }
            cache
        })
    }
    fn refresh_fields(&self, cache: &mut crate::visuals::VisualCache) -> Result<()> {
        let (project,plan)=self.prepared.lock().unwrap().clone();
        let visuals=cache.prepare(&project,&plan)?;
        self.request(RenderOp::ReplaceVisuals(visuals))
    }
}
pub fn camera_border_wave(root: &Path) -> Result<bool> {
    match fs::read(root.join("atmosphere-camera-wave.json")) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}
pub(crate) fn initial_room(root: &Path) -> Result<(Arc<Handle>,Receiver<Envelope>,Arc<Plan>)> {
    use std::os::unix::fs::PermissionsExt;
    fs::create_dir_all(&root)?;
    fs::set_permissions(&root, fs::Permissions::from_mode(0o700))?;
    let project_path = root.join("room.json");
    let mut project: RoomProject = if project_path.exists() {
        let bytes = fs::read(&project_path)?;
        if bytes.len() > 8 * 1024 * 1024 {
            bail!("Native room project too large");
        }
        serde_json::from_slice(&bytes)?
    } else {
        RoomProject::demo()
    };
    project.upgrade_legacy_camera_framing();
    let plan = project.compile()?;
    let program = Arc::new(project.live_set()?);
    let camera_border_wave = camera_border_wave(&root)?;
    let snapshot = Snapshot {
        #[cfg(debug_assertions)]
        show_music: show_music::Backing::open(root).unwrap_or_else(|error| {
            eprintln!("Show music disabled: {error:#}");
            None
        }),
        audience_member: None,
        sampled_camera: None,
        sampled_stage: None,
        program_run: None,
        global_cues: Default::default(), cue_media_status: None,
        primary_camera_stopped: false,
        camera_border_wave,
        forecast_cities: [crate::weather::CitySlot::Primary,crate::weather::CitySlot::Comparison].map(|slot|slot.location(&root).map(|c|c.city)),
        forecast_view: root.join("weather.json").is_file().then(|| crate::weather::selected_view(&root).unwrap_or_default()),
        producer_rtc: crate::producer_rtc::idle(),
        rtc_capacity: crate::producer_rtc::capacity(&root),
        guest_audio_received: false,
        guest_video_received: false,
        monkey_staged: false,
        discord_guest_video_ready: [false; 2],
        camera_inventory_revision: platform::camera_inventory_revision(),
        captured_camera_id: None,
        cameras: platform::cameras(),
        microphones: platform::microphones(),
        input_status: Default::default(),
        originals: Originals::default(),
        take: crate::recording::Progress::default(),
        take_playback: serde_json::json!(null),
        assistant_context: project.assistant_context(),
        project,
        revision: 1,
        previewing: false,
        program_position: 0.,
        program_segment: None,
        program_layout: None,
        program_playing: true,
        show_elapsed: 0., segment_elapsed: 0., active_host_shot: None,
        set_motion_playing: true,
        set_motion_position: 0.,
        program_kind: "set".into(),
        program_revision: 1,
        edit_on_output: false,
        authored_pair_receipt: None,
        preview_output_frames: [0; 2],
        preview_cpu_p99_ms: 0.,
        position: 0.,
        playing: false,
        recording: false,
        selected_clip: None,
        error: None,
        record_path: None,
        render_frames: 0,
        refused_frames: 0,
        skipped_render_deadlines: 0,
        cpu_p99_ms: 0.,
        movie_playback: VideoDiagnostics::default(),
        frame_age_ms: [-1.; 3],
        source_frames: [0; 3],
        output_frames: [0; 2],
        video_draw_slot_masks: [0; 2],
        motion_response: 0.,
        microphone_peak: 0.,
        microphone_ready: false,
        program_peak: [0.;2],
        mixer_peaks: Default::default(),
        audio_frames: 0,
        audio_dropped: 0,
        audio_diagnostics: platform::AudioDiagnostics::default(),
        native_status: std::array::from_fn(|_| String::new()),
    };
    let (tx, rx) = mpsc::sync_channel(16);
    let journal = crate::take_control::Journal::open(&root)?;
    let handle = Arc::new(Handle {
        #[cfg(debug_assertions)]
        show_music: snapshot.show_music.clone(),
        audience: Default::default(),
        camera_preview: Default::default(),
        stage_preview: Default::default(),
        show_frame: Mutex::default(),
        stage_pulse: Default::default(), raised_hands: Default::default(),
        monkey: Arc::default(),
        monitor_outputs: std::sync::atomic::AtomicU8::new(3),
        monitor_taps: Default::default(),
        live_sources: crate::live_sources::Controls::new(snapshot.project.live_sources.clone()),
        framing: std::sync::RwLock::new(Arc::new(snapshot.project.mfm_framing.clone())),
        camera_framing: std::sync::RwLock::new(Arc::new(snapshot.project.camera_framing.clone())),
        grades: Arc::new(std::sync::RwLock::new(snapshot.project.grade_slots())),
        listen: Mutex::default(),
        studio_audio: crate::studio_audio::Desk::open(root)?,
        waiting_guests: Mutex::default(),
        root:root.to_path_buf(),
        assistant_requests:Mutex::default(),
        ipo_line_chart: std::sync::atomic::AtomicBool::new(false),
        host_zoom: std::sync::atomic::AtomicU32::new(1.0f32.to_bits()),
        speaker_share: std::sync::atomic::AtomicU32::new(crate::speaker_split::CENTER.to_bits()),
        screen_zoom: std::sync::atomic::AtomicU32::new(1.0f32.to_bits()),
        screen_pan: AtomicU64::new(0),
        quiz_answer: std::sync::atomic::AtomicI32::new(0),
        camera_border_wave: AtomicBool::new(camera_border_wave),
        rtc_feed:Mutex::default(),
        pending_rtc_link:Mutex::default(),
        motion: motion_output::Bus::new(journal.live.clone()),
        journal,
        tx,
        snapshot: Arc::new(Mutex::new(snapshot)),
        media: Arc::new(Mutex::new(None)),
        set_edit_media: Arc::new(Mutex::new(None)),
        preview_media: Arc::new(Mutex::new(None)),
        program: Arc::new(Mutex::new(program)),
        closed: Arc::new(AtomicBool::new(false)),
        done: Arc::new(AtomicBool::new(false)),
    });
    Ok((handle,rx,plan))
}
pub fn start(root: PathBuf, restore_program_cameras: bool) -> Result<Arc<Handle>> {
    let (handle,rx,plan)=initial_room(&root)?;
    let shared = handle.clone();
    std::thread::Builder::new()
        .name("producer-room-control".into())
        .spawn(move || {
            if let Err(e) = control(root, shared.clone(), rx, plan, restore_program_cameras) {
                shared.snapshot.lock().unwrap().error = Some(format!("Native runtime: {e:#}"));
                shared.closed.store(true, Ordering::Release);
            }
            shared.done.store(true, Ordering::Release);
        })?;
    Ok(handle)
}
fn now(origin: f64) -> OutputInstant {
    OutputInstant(Counter(
        ((platform::host_time() - origin).max(0.) * 1e9) as u64,
    ))
}
pub(crate) fn persist(root: &Path, p: &RoomProject) -> Result<()> {
    let pending = root.join("room.pending");
    let mut file = File::create(&pending)?;
    let mut bytes = serde_json::to_vec_pretty(p)?;
    bytes.push(b'\n');
    file.write_all(&bytes)?;
    file.sync_all()?;
    fs::rename(pending, root.join("room.json"))?;
    File::open(root)?.sync_all()?;
    Ok(())
}
fn apply(
    state: &mut Snapshot,
    command: RoomCommand,
    root: &Path,
    render: &Renderer,
    handle: &Arc<Handle>,
    importing: &Arc<AtomicBool>,
    prepared_plan: &mut Option<Arc<Plan>>,
) -> Result<bool> {
    let mut changed = false;
    match command {
        RoomCommand::EditOutput(_) => unreachable!("Handled by Program control"),
        RoomCommand::AudienceJoin { .. } | RoomCommand::AudienceReset { .. } => bail!("Audience requests require local control"),
        RoomCommand::Resonance { key, value } => {
            anyhow::ensure!(matches!(state.program_kind.as_str(), "set" | "show") && !state.previewing &&
                crate::authored_set::motion::resonance_values(&state.project).is_some(),
                "Select the live kinetic stage");
            if key=="trigger" {
                anyhow::ensure!(value==1., "Expected one light cue");
                handle.stage_pulse.fetch_add(1,Ordering::Relaxed);
            } else {
                changed=crate::authored_set::motion::adjust_stage(&mut state.project,&key,value)?;
            }
        }
        RoomCommand::RenameStudio { title } => {
            let name = title.trim();
            anyhow::ensure!(!name.is_empty() && name.chars().count() <= 80, "Enter a studio name (up to 80 characters)");
            state.project.production.title = name.into();
            changed = true;
        }
        RoomCommand::CloneSet { id } => {
            let template = state.project.production.sets.get(&id).context("Unknown set")?.clone();
            let base = format!("{id}-copy");
            let name = (1..).map(|i| if i == 1 { base.clone() } else { format!("{base}-{i}") })
                .find(|key| !state.project.production.sets.contains_key(key)).unwrap();
            if let Some(design) = state.project.authored_designs.get(&id) {
                let copy = design.renamed(&name)?;
                state.project.authored_designs.insert(name.clone(), Arc::new(copy));
            }
            state.project.production.sets.insert(name, template);
            changed = true;
        }
        c @ (RoomCommand::AddInput { .. } | RoomCommand::ConfigureInput { .. }) => {
            if state.recording || state.take.busy() {
                bail!("Stop and finalize recording before changing device inputs");
            }
            let (kind, device, source) = match c {
                RoomCommand::AddInput { kind, device } => (kind, device, None),
                RoomCommand::ConfigureInput {
                    source,
                    kind,
                    device,
                } => (kind, device, Some(source)),
                _ => unreachable!(),
            };
            let devices = match kind.as_str() {
                "camera" => platform::cameras(),
                "microphone" => platform::microphones(),
                _ => bail!("Unknown input type"),
            };
            let label = devices
                .as_array()
                .and_then(|a| a.iter().find(|d| d["id"].as_str() == Some(&device)))
                .and_then(|d| d["name"].as_str())
                .ok_or_else(|| anyhow!("Device disconnected; choose an available input"))?
                .to_owned();
            let restoring =
                source.is_none() && !state.project.lanes.iter().any(|l| l.source == kind);
            if restoring {
                state.project.restore_source_lane(&kind)?;
            }
            // Claim the existing default endpoint before admitting a second
            // capture of the same physical device.
            if !restoring && !state.project.inputs.contains_key(&kind)
                && state.project.lanes.iter().any(|lane| lane.source == kind) {
                let devices = devices.as_array().map(Vec::as_slice).unwrap_or_default();
                let captured = (kind == "camera").then_some(state.captured_camera_id.as_deref()).flatten();
                if let Some(id) = captured {
                    let name = devices.iter().find(|d| d["id"] == id)
                        .and_then(|d| d["name"].as_str()).unwrap_or("Camera");
                    state.project.configure_input_inner(&kind, &kind, id, name)?;
                } else if let Some(d) = devices.iter().find(|d| d["default"] == true) {
                    if let (Some(id), Some(name)) = (d["id"].as_str(), d["name"].as_str()) {
                        state.project.configure_input_inner(&kind, &kind, id, name)?;
                    }
                }
            }
            let source = if restoring {
                state
                    .project
                    .configure_input_inner(&kind, &kind, &device, &label)?;
                kind.clone()
            } else if let Some(source) = source {
                state
                    .project
                    .configure_input_inner(&source, &kind, &device, &label)?;
                source
            } else {
                state.project.add_input_inner(&kind, &device, &label)?
            };
            // Validate before opening hardware; a rejected candidate opens nothing.
            *prepared_plan = Some(state.project.compile()?);
            if source == "camera" {
                render.request(RenderOp::CameraDevice(device))?;
                render.request(RenderOp::Capture(true, false, false))?;
            } else if source == "microphone" {
                render.request(RenderOp::MicrophoneDevice(device))?;
                render.request(RenderOp::Capture(false, false, true))?;
            } else {
                let origin = handle
                    .media
                    .lock()
                    .unwrap()
                    .as_ref()
                    .context("Capture service is starting")?
                    .origin;
                let endpoint = platform::CaptureInput::new(kind == "microphone", &device, origin)?;
                render.request(RenderOp::Input { source, endpoint })?;
            }
            if kind == "camera" { state.cameras = devices; } else { state.microphones = devices; }
            changed = true;
        }
        RoomCommand::SourceOrder { scene, before, after } => {
            anyhow::ensure!(state.can_stack_sources(), "Return to the unmounted Studio to reorder sources");
            changed = state.project.reorder_sources(&scene, before, after)?;
        }
        RoomCommand::LiveSource(_) => unreachable!("Handled by Program control"),
        RoomCommand::SetCamera { .. } | RoomCommand::StageLook { .. } | RoomCommand::SetCameraCue(_) => unreachable!("Handled by Program control"),
        RoomCommand::CameraZoom { set, layout, role, percent } => {
            changed = state.project.set_camera_zoom(&set, &layout, &role, percent)?;
        }
        RoomCommand::MfmZoom { layout, subject, percent } => {
            changed = state.project.set_mfm_zoom(&layout, subject, percent)?;
        }
        RoomCommand::MicSync { source, microphone, camera, ms } => {
            anyhow::ensure!(ms <= crate::mic_sync::MAX_MS, "Mic delay must be 0–1000 ms");
            anyhow::ensure!(state.input_device(&source, "microphone") == Some(&microphone)
                && state.sync_camera() == Some(&camera) && state.project.lanes.iter().any(|l| l.source == source),
                "The microphone or camera changed. Reopen Audio sync.");
            let profiles = &mut state.project.mic_sync;
            changed = profiles.get(&microphone).and_then(|p| p.get(&camera)).copied().unwrap_or(0) != ms;
            if ms > 0 {
                profiles.entry(microphone).or_default().insert(camera, ms);
            } else if let Some(cameras) = profiles.get_mut(&microphone) {
                cameras.remove(&camera);
                if cameras.is_empty() { profiles.remove(&microphone); }
            }
        }
        RoomCommand::CameraGrade { source, grade } => {
            state.project.validate_grade(&source, grade)?;
            changed = state.project.camera_grades.get(&source).copied().unwrap_or_default() != grade;
            if grade == Default::default() { state.project.camera_grades.remove(&source); }
            else { state.project.camera_grades.insert(source, grade); }
        }
        RoomCommand::SourceRemove { source } => {
            if state.recording || state.take.busy() {
                bail!("Stop and finalize recording before removing a source");
            }
            *prepared_plan = Some(state.project.remove_source(&source)?);

            if state.selected_clip.as_ref().is_some_and(|id| {
                !state.project.production.sequences["main"]
                    .placements
                    .iter()
                    .any(|p| &p.id == id)
            }) {
                state.selected_clip = None;
            }
            changed = true;
        }
        RoomCommand::ScaffoldSet { id, title } => {
            state.project.scaffold_set(&id, &title)?;
            changed = true;
        }
        RoomCommand::RtcStart{..}|RoomCommand::RtcAdmit|RoomCommand::RtcAdmitBoomin{..}|RoomCommand::RtcStage{..}|RoomCommand::RtcGuestMute{..}|RoomCommand::RtcLink|RoomCommand::RtcMedia{..}|RoomCommand::RtcEnd|RoomCommand::ClosePendingGuest(_)|RoomCommand::StageHistory{..}|RoomCommand::P0StartCall => unreachable!("probe command handled on control lane"),
        RoomCommand::ForecastCity { slot, location } => {
            crate::weather::set_city(root, slot, &location)?;
            state.forecast_cities[slot as usize] = Some(location.city);
        }
        RoomCommand::CameraBorderWave { enabled } => {
            let pending = root.join("atmosphere-camera-wave.pending");
            fs::write(&pending, serde_json::to_vec(&enabled)?)?;
            fs::rename(pending, root.join("atmosphere-camera-wave.json"))?;
            handle.camera_border_wave.store(enabled, Ordering::Relaxed);
            state.camera_border_wave = enabled;
        }
        RoomCommand::ForecastView { view } => {
            crate::weather::select(root, view)?;
            state.forecast_view = Some(view);
        }
        RoomCommand::GlobalCue { .. } => unreachable!("handled on the live cue lane"),
        RoomCommand::State => {}
        #[cfg(debug_assertions)]
        RoomCommand::P0StallProgram => { render.request(RenderOp::P0StallProgram)?; }
        RoomCommand::ClearError => {
            state.error = None;
        }
        RoomCommand::Monitor { .. }
        | RoomCommand::AddLibrarySet { .. } | RoomCommand::ApplyAuthoredDesign { .. } | RoomCommand::SyncMotion { .. }
        | RoomCommand::MarqueeReveal { .. } | RoomCommand::Headline { .. } | RoomCommand::AicQuestion { .. } | RoomCommand::ControllerValue { .. } | RoomCommand::ControllerScrub { .. } | RoomCommand::ControllerPosition { .. }
        | RoomCommand::SetEditPreview { .. } | RoomCommand::SetEditSave { .. } | RoomCommand::SetBindSource { .. }
        | RoomCommand::OperationOutcome { .. } | RoomCommand::RevokePermission { .. } | RoomCommand::GrantPermission { .. }
        | RoomCommand::SendToOutput { .. }
        | RoomCommand::SceneRemove { .. }
        | RoomCommand::SceneAdd
        | RoomCommand::SceneTake { .. } | RoomCommand::SceneMove { .. }
        | RoomCommand::SceneSelect { .. }
        | RoomCommand::MountedLayout { .. } | RoomCommand::SetMount { .. }
        | RoomCommand::CreateShow { .. } | RoomCommand::SeekShow { .. } | RoomCommand::SetCue { .. }
        | RoomCommand::RunBlock { .. } | RoomCommand::RunSegment { .. } | RoomCommand::ShowLayout { .. } | RoomCommand::ShowPlayback { .. } | RoomCommand::SegmentTiming { .. } | RoomCommand::MfmDirection { .. }
        | RoomCommand::SetMotion { .. }
        | RoomCommand::Play
        | RoomCommand::Pause
        | RoomCommand::Seek { .. } => {
            unreachable!("monitor commands are routed before room mutations")
        }
        RoomCommand::Document { command } => {
            state.project.command(command)?;
            changed = true;
        }
        RoomCommand::Trim {
            clip,
            start,
            duration,
            source_in,
        } => {
            state.project.trim(&clip, start, duration, source_in)?;
            changed = true;
        }
        RoomCommand::CanvasView { view } => {
            state.project.canvas.view = view;
            changed = true;
        }
        RoomCommand::CanvasSize {
            target,
            width,
            height,
        } => {
            if state.recording {
                bail!("Stop recording before changing output dimensions");
            }
            let size = OutputSize { width, height }.validate()?;
            match target.as_str() {
                "landscape" => state.project.canvas.landscape = size,
                "vertical" => state.project.canvas.vertical = size,
                _ => bail!("Unknown output target"),
            };
            changed = true;
        }
        RoomCommand::Workspace { command } => {
            state.project.workspace.apply_studio(command)?;
            changed = true;
        }
        RoomCommand::Panel { panel, visible } => {
            state
                .project
                .workspace
                .apply_studio(crate::workspace::WorkspaceCommand::Visibility {
                    panel: crate::workspace::PanelId::parse(&panel)?,
                    visible,
                })?;
            changed = true;
        }
        RoomCommand::TimelineDock { edge } => {
            let edge = match edge.as_str() {
                "top" => crate::workspace::Edge::Top,
                "bottom" => crate::workspace::Edge::Bottom,
                _ => bail!("Timeline supports top/bottom docks"),
            };
            state
                .project
                .workspace
                .apply_studio(crate::workspace::WorkspaceCommand::Move {
                    panel: crate::workspace::PanelId::Timeline,
                    edge,
                })?;
            changed = true;
        }
        RoomCommand::Select { clip } => {
            state.project.workspace.selected = clip.clone();
            state.selected_clip = clip;
        }
        RoomCommand::Capture {
            camera,
            screen,
            mic,
        } => {
            for (enabled, source) in [(camera, "camera"), (screen, "screen"), (mic, "microphone")] {
                if enabled && !state.project.lanes.iter().any(|l| l.source == source) {
                    state.project.restore_source(source)?;
                    changed = true;
                }
            }
            render.request(RenderOp::Capture(camera, screen, mic))?;
        }
        RoomCommand::ScreenCapture { target } => {
            if !matches!(target, ScreenCaptureTarget::Stop)
                && !state.project.lanes.iter().any(|l| l.source == "screen")
            {
                state.project.restore_source("screen")?;
                changed = true;
            }
            render.request(RenderOp::ScreenCapture(target))?;
        }
        RoomCommand::StopCamera => render.request(RenderOp::StopCamera)?,
        RoomCommand::ImportMov { path } => {
            if importing.swap(true, Ordering::AcqRel) {
                bail!("An asset import is already running");
            }
            let root = root.to_path_buf();
            let h = handle.clone();
            let busy = importing.clone();
            std::thread::Builder::new()
                .name("producer-asset-import".into())
                .spawn(move || {
                    let result = assets::import(&path, &root.join("assets"));
                    match result {
                        Ok(grant) => {
                            if h.send(RoomCommand::Imported {
                                grant,
                                duration: 0.,
                            })
                            .is_err()
                            {
                                h.snapshot.lock().unwrap().error =
                                    Some("Import completion queue busy; please retry".into());
                            }
                        }
                        Err(e) => {
                            let _ = h.send(RoomCommand::ImportFailed {
                                message: e.to_string(),
                            });
                        }
                    }
                    busy.store(false, Ordering::Release);
                })?;
        }
        RoomCommand::ImportFailed { message } => {
            bail!("{message}");
        }
        RoomCommand::Imported { grant, .. } => {
            let (worker, duration) = MovieWorker::start(grant.path.clone())?;
            state.project.restore_source("movie")?;
            state.project.bind_movie(&grant.hash, duration)?;
            drop(worker);
            fs::write(root.join("movie.json"), serde_json::to_vec(&grant)?)?;
            changed = true;
        }
        RoomCommand::CameraDevice { id } => {
            if state.recording || state.take.busy() {
                bail!("Stop recording before changing camera devices");
            }
            if !state
                .cameras
                .as_array()
                .is_some_and(|v| v.iter().any(|d| d["id"].as_str() == Some(&id)))
            {
                bail!("Unknown camera device");
            }
            let label = state
                .cameras
                .as_array()
                .unwrap()
                .iter()
                .find(|d| d["id"].as_str() == Some(&id))
                .unwrap()["name"]
                .as_str()
                .context("Camera has no label")?
                .to_owned();
            state
                .project
                .configure_input("camera", "camera", &id, &label)?;
            render.request(RenderOp::CameraDevice(id))?;
            changed = true;
        }
        RoomCommand::RecordOriginals {
            camera,
            screen,
            microphone,
        } => {
            if state.recording || state.take.busy() {
                bail!("Stop and finalize the take before changing originals");
            }
            state.originals = Originals {
                camera,
                screen,
                microphone,
            };
        }
        RoomCommand::TakePlace { .. } | RoomCommand::TakeRefresh => {
            unreachable!("Handled on control worker")
        }
        RoomCommand::StudioAudio { .. } | RoomCommand::BroadcastStart | RoomCommand::OpenShow(_) | RoomCommand::ShowGuestRequest {..} | RoomCommand::BroadcastStop | RoomCommand::BroadcastStatus | RoomCommand::ClipsStatus | RoomCommand::ClipsConfigure{..} |
        RoomCommand::ClipsEnable{..} | RoomCommand::ClipsSave | RoomCommand::ClipsRename{..} => unreachable!("Handled on control worker"),
        RoomCommand::TakeList => unreachable!("Handled on control worker"),
        RoomCommand::TakeInspect { name } | RoomCommand::TakeRecover { name } => {
            let _ = name;
            unreachable!("Handled on control worker")
        }
        RoomCommand::Record { enabled } => {
            let media = handle
                .media
                .lock()
                .unwrap()
                .clone()
                .context("Native media is starting")?;
            if enabled && !state.recording {
                if media.recorder.snapshot().busy() {
                    bail!("The previous take is still finalizing");
                }
                let stamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)?
                    .as_nanos();
                let parent = root.join("recordings");
                fs::create_dir_all(&parent)?;
                let path = parent.join(format!("take-{stamp}"));
                let program = handle.program.lock().unwrap().clone();
                let mut tracks = Vec::new();
                for (source, size) in [
                    ("program-landscape", program.canvas.landscape),
                    ("program-vertical", program.canvas.vertical),
                ] {
                    tracks.push(producer_native_media::recording::RecordingTrack {
                        id: tracks.len() as u32,
                        source: source.into(),
                        incarnation: 1,
                        width: size.width,
                        height: size.height,
                        audio: true,
                    });
                }
                for (i, selected) in [state.originals.camera, state.originals.screen]
                    .into_iter()
                    .enumerate()
                {
                    if selected {
                        let frame = media
                            .frame(i)
                            .filter(|f| platform::host_time() - f.at < 1.)
                            .context(
                                "Selected original has no fresh frames; enable its capture first",
                            )?;
                        OutputSize {
                            width: frame.width as u32,
                            height: frame.height as u32,
                        }
                        .validate()?;
                        tracks.push(producer_native_media::recording::RecordingTrack {
                            id: tracks.len() as u32,
                            source: ["camera", "screen"][i].into(),
                            incarnation: frame.generation,
                            width: frame.width as u32,
                            height: frame.height as u32,
                            audio: false,
                        });
                    }
                }
                if state.originals.microphone {
                    if !media.mic_ready() {
                        bail!("Selected original microphone has no fresh samples");
                    }
                    tracks.push(producer_native_media::recording::RecordingTrack {
                        id: tracks.len() as u32,
                        source: "microphone".into(),
                        incarnation: 1,
                        width: 0,
                        height: 0,
                        audio: true,
                    });
                }
                let asset_refs = program
                    .production
                    .sources
                    .iter()
                    .filter_map(|(id, source)| {
                        if let producer_production_contract::Source::Player { asset } = source {
                            program
                                .production
                                .assets
                                .get(asset)
                                .map(|a| (id.clone(), a.hash.clone()))
                        } else {
                            None
                        }
                    })
                    .collect();
                let header = producer_native_media::recording::RecordingHeader {
                    version: 1,
                    room: state.project.room.clone(),
                    host_origin_ns: (platform::host_time() * 1e9).round() as u64,
                    tracks,
                    asset_refs,
                };
                let session = media.recorder.start(path.clone(), header.clone())?;
                if let Err(e) = render.request(RenderOp::Record(session, header)) {
                    media.recorder.event(
                        session,
                        0,
                        3,
                        e.to_string().as_bytes(),
                        Default::default(),
                        0,
                    );
                    return Err(e);
                }
                state.record_path = Some(path);
                state.recording = true;
                state.take = media.recorder.snapshot();
            } else if !enabled && (state.recording || media.recorder.snapshot().busy()) {
                render.request(RenderOp::StopRecord)?;
                state.recording = false;
                state.take = media.recorder.snapshot();
            }
        }
        RoomCommand::ChannelFx { source, fx } => {
            anyhow::ensure!(state.project.lanes.iter().any(|l| l.source == source &&
                (l.kind == "audio" || matches!(source.as_str(), "movie" | "take"))), "Unknown mixer channel");
            if fx == mix::Fx::default() {
                state.project.channel_fx.remove(&source);
            } else { state.project.channel_fx.insert(source, fx); }
            changed = true;
        }
        RoomCommand::Gain {
            source,
            gain,
            muted,
        } => {
            if !gain.is_finite() || !(0.0..=2.).contains(&gain) {
                bail!("Gain outside 0..2");
            }
            let lane = state
                .project
                .lanes
                .iter_mut()
                .find(|l| l.source == source)
                .ok_or_else(|| anyhow!("Unknown audio lane"))?;
            lane.gain = gain;
            lane.muted = muted;
            changed = true;
        }
        RoomCommand::Quit => handle.closed.store(true, Ordering::Release),
    }
    Ok(changed)
}
fn take_asset_digest(project: &RoomProject) -> Option<&str> {
    let producer_production_contract::Source::Player { asset } =
        project.production.sources.get("take")?
    else {
        return None;
    };
    Some(&project.production.assets.get(asset)?.hash)
}
fn take_asset_hash(project: &RoomProject) -> Option<String> {
    take_asset_digest(project).map(str::to_owned)
}
fn load_take_grant(root: &Path, hash: &str) -> Result<crate::take_playback::TakeGrant> {
    if hash.len() != 64
        || !hash
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        bail!("Invalid take asset digest");
    }
    let path = root.join("assets").join(format!("take-{hash}.json"));
    let meta = fs::symlink_metadata(&path)?;
    if !meta.is_file() || meta.len() > 32768 {
        bail!("Invalid take grant");
    }
    let g: crate::take_playback::TakeGrant = serde_json::from_reader(File::open(path)?)?;
    if g.hash != hash {
        bail!("Take grant digest mismatch");
    }
    Ok(g)
}
fn save_take_grant(root: &Path, g: &crate::take_playback::TakeGrant) -> Result<()> {
    fs::create_dir_all(root.join("assets"))?;
    let path = root.join("assets").join(format!("take-{}.json", g.hash));
    if path.exists() {
        load_take_grant(root, &g.hash)?;
        return Ok(());
    }
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    serde_json::to_writer(&mut f, g)?;
    f.sync_all()?;
    File::open(root.join("assets"))?.sync_all()?;
    Ok(())
}
fn take_summary(info: &ReaderInfo) -> serde_json::Value {
    let g = info.grant.as_ref().unwrap();
    serde_json::json!({"name":g.name,"track":g.track,"headRevision":g.head.revision,"asset":g.hash,"available":info.available,"decodedFrames":0,"error":null,"policy":"Frozen committed snapshot; refresh does not change clip trims or record clock"})
}
/// Each monitor owns its transport and decoder requests. Only program owns
/// hardware capture, mixing and recording. Preview reuses retained live surfaces.
struct PreviewRuntime {
    render: Renderer,
    worker: std::thread::JoinHandle<()>,
}
impl PreviewRuntime {
    fn merge(&self, state: &mut Snapshot) {
        if let Ok(stats) = self.render.stats.try_lock() {
            state.position = stats.position;
            state.playing = stats.playing;
            state.preview_output_frames = stats.output_frames;
            state.preview_cpu_p99_ms = stats.cpu_p99_ms;
            state.take_playback = stats.take_playback.clone();
            if let Some(e) = &stats.error {
                state.error = Some(e.clone());
            }
        }
    }
}
fn publish(
    renderer: &Renderer,
    root: &Path,
    project: RoomProject,
    position: f64,
    playing: bool,
    revision: u64,
    cache: &mut crate::visuals::VisualCache,
) -> Result<()> {
    renderer.request(prepare_publish(root,project,position,playing,revision,cache)?)
}
fn prepare_publish(root:&Path,project:RoomProject,position:f64,playing:bool,revision:u64,cache:&mut crate::visuals::VisualCache)->Result<RenderOp>{
    // All fallible preparation precedes the single render adoption boundary.
    prepare_switch(root, project, position, playing, revision, cache, None, 0)
}

fn prepare_switch(
    root: &Path, project: RoomProject, position: f64, playing: bool, revision: u64,
    cache: &mut crate::visuals::VisualCache, continuing: Option<&RoomProject>, dissolve_ms: u16,
) -> Result<RenderOp> {
    let continue_inputs = continuing.is_some_and(|old| scene_mix::same_inputs(old, &project));
    let plan = project.compile()?;
    let visuals = cache.prepare(&project, &plan)?;
    let movie = if continue_inputs { None } else if let Ok(bytes) = fs::read(root.join("movie.json")) {
        let grant: assets::ImportedAsset = serde_json::from_slice(&bytes)?;
        let bound = project
            .production
            .sources
            .get("movie")
            .and_then(|s| match s {
                producer_production_contract::Source::Player { asset } => {
                    project.production.assets.get(asset)
                }
                _ => None,
            })
            .is_some_and(|a| a.hash == grant.hash);
        if bound && project.lanes.iter().any(|lane| lane.source == "movie") {
            Some(MovieWorker::start(grant.path)?.0)
        } else {
            None
        }
    } else {
        None
    };
    let take = if continue_inputs { None } else if let Some(hash) = take_asset_hash(&project) {
        let g = load_take_grant(root, &hash)?;
        let (worker, info) = MovieWorker::start_reader(ReaderInput::Take {
            root: root.into(),
            name: g.name.clone(),
            track: g.track,
            frozen: Some(g),
        })?;
        Some((worker, hash, take_summary(&info)))
    } else {
        None
    };
    let position = model::time(position)?;
    if position > plan.sequences["main"].duration {
        bail!("Playhead outside timeline");
    }
    Ok(RenderOp::Publish {
        predecessor: None,
        run_track: None,
        editorial: None,
        dissolve_ms,
        continue_inputs,
        project: Arc::new(project),
        plan,
        visuals,
        revision,
        position,
        playing,
        movie,
        take,
    })
}
fn ensure_preview<'a>(
    slot: &'a mut Option<PreviewRuntime>,
    handle: &Arc<Handle>,
    root: &Path,
    state: &Snapshot,
) -> Result<&'a PreviewRuntime> {
    if slot.is_none() {
        let mut cache = crate::visuals::VisualCache::new(&root);
        *slot = Some(start_preview_worker(handle, state.project.clone(), handle.preview_media.clone())?);
        publish(
            &slot.as_ref().unwrap().render,
            root,
            state.project.clone(),
            state.position,
            state.playing,
            state.revision,
            &mut cache,
        )?;
    }
    Ok(slot.as_ref().unwrap())
}

fn start_preview_worker(
    handle: &Arc<Handle>,
    project: RoomProject,
    output: Arc<Mutex<Option<Arc<Shared>>>>,
) -> Result<PreviewRuntime> {
    let plan = project.compile()?;
    let visuals = crate::visuals::VisualCache::new(&handle.root).prepare(&project, &plan)?;
    start_prepared_preview(handle, Arc::new(project), plan, visuals, output)
}

fn start_prepared_preview(handle: &Arc<Handle>, project: Arc<RoomProject>, plan: Arc<Plan>,
    visuals: Arc<crate::visuals::Visuals>, output: Arc<Mutex<Option<Arc<Shared>>>>) -> Result<PreviewRuntime> {
    let (tx, rx) = mpsc::sync_channel(16);
    let stats = Arc::new(Mutex::new(RenderStats::default()));
    let worker_stats = stats.clone();
    let handle = handle.clone();
    let prepared=Mutex::new((project.clone(),plan.clone()));
    let worker = std::thread::Builder::new().name("producer-preview".into()).spawn(move || {
        if let Err(error) = render_loop(handle, rx, project, plan, worker_stats.clone(), visuals, Some(output)) {
            worker_stats.lock().unwrap().error = Some(format!("Preview: {error:#}"));
        }
    })?;
    Ok(PreviewRuntime {render: Renderer {tx, stats, prepared}, worker})
}

pub type SetSlotBounds = std::collections::BTreeMap<String, std::collections::BTreeMap<String, producer_production_contract::Rect>>;

fn editor_slot_bounds(project: &RoomProject, plan: &Plan, id: &str) -> SetSlotBounds {
    let prefix = format!("sets/{id}/layouts/");
    let mut slots = SetSlotBounds::new();
    for node in plan.nodes.iter().filter(|node| node.source.is_some()) {
        if let Some((layout, path)) = node.path.strip_prefix(&prefix).and_then(|path| path.split_once('/')) {
            let set = &project.production.sets[id];
            let fit = project.canvas.transform(set, &set.layouts[layout]);
            slots.entry(layout.to_owned()).or_default().insert(path.to_owned(), fit.rect(node.frame));
        }
    }
    slots
}

pub(crate) fn set_edit_project(project: &RoomProject, id: &str, draft: &producer_production_contract::Set) -> Result<RoomProject> {
    let mut next = project.clone();
    use producer_production_contract::{Content, Node, Role, Source};
    fn references_guest(node: &Node, guest: &str) -> bool {
        matches!(&node.content, Content::Source { source, .. } if source == guest)
            || node.children.iter().any(|child| references_guest(child, guest))
    }
    let mut operations = Vec::new();
    for guest in model::GUEST_SOURCES {
        let guest_graph = draft.graphs.values().flat_map(|g| &g.passes).any(|pass| {
            pass.inputs().iter().any(|i| matches!(i,producer_production_contract::GraphInput::Source{id} if id == guest))
        });
        if guest_graph || draft.layouts.values().any(|layout| references_guest(&layout.root, guest)) {
            match next.production.sources.get(guest) {
                None => operations.push(commands::Operation::AddSource {
                    id: guest.into(), value: Source::Live { role: Role::Guest },
                }),
                Some(Source::Live { role: Role::Guest }) => {}
                Some(_) => bail!("The {guest} source name is already in use"),
            }
        }
    }
    if operations.is_empty() && next.production.sets.get(id) == Some(draft) { return Ok(next); }
    operations.push(commands::Operation::ReplaceSet { id: id.into(), value: draft.clone() });
    next.command(commands::Command::Transaction { operations })?;
    crate::render_graph::inspect(draft)?;
    if let Some(design) = project.authored_designs.get(id) {
        if let Some(updated) = design.with_camera_hotkeys(id, &project.production.sets[id], &next.production.sets[id])? {
            next.authored_designs.insert(id.into(), Arc::new(updated));
        }
    }
    Ok(next)
}

/// Native callbacks carry the exact adopted revision. Queue acceptance alone cannot confirm a picture.
fn completed_pair(handle: &Handle, revision: u64) -> Result<[f64; 2]> {
    let media = handle.media.lock().unwrap().clone().context("Program outputs are unavailable")?;
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let mut times = [None; 2];
        for (i, timestamp) in times.iter_mut().enumerate() {
            if let Ok(slot) = media.frames[i + 3].try_lock() {
                if let Some(frame) = slot.as_ref() {
                    anyhow::ensure!(frame.generation <= revision, "Program revision {revision} was superseded");
                    if frame.generation == revision {
                        *timestamp = Some(f64::from_bits(media.first_revision_at[i].load(Ordering::Relaxed)));
                    }
                }
            }
        }
        if let [Some(landscape), Some(vertical)] = times { return Ok([landscape, vertical]); }
        anyhow::ensure!(Instant::now() < deadline, "Timed out waiting for both program outputs at revision {revision}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Finish a native design take only when both output surfaces report its revision.
/// Keep the previous document durable until the candidate has produced both pictures.
fn activate_authored(
    root: &Path, handle: &Handle, state: &mut Snapshot, next: &RoomProject, id: &str,
    render: &Renderer, cache: &mut crate::visuals::VisualCache, op: RenderOp,
) -> Result<()> {
    let source_hash = next.authored_designs[id].verified_revision(id, &next.production.sets[id])?;
    let (revision, pair) = match &op {
        RenderOp::Layout { revision, project, .. } | RenderOp::Publish { revision, project, .. } =>
            (*revision, project.output_layout_pair()),
        _ => bail!("Expected a prepared pair"),
    };
    let recovery = revision.checked_add(1).context("Program revision exhausted")?;
    let previous = handle.program.lock().unwrap().clone();
    let result = (|| -> Result<_> {
        render.request(op)?;
        let first = completed_pair(handle, revision)?;
        persist(root, next)?;
        Ok(first)
    })();
    match result {
        Ok(first) => {
            state.authored_pair_receipt = Some(serde_json::json!({"set":id,"sourceHash":source_hash,
                "programRevision":revision,"layouts":pair,"firstFrameAt":{"landscape":first[0],"vertical":first[1]}}));
            Ok(())
        }
        Err(error) => {
            // A timed-out submission may already have reached the GPU. Reserve fresh generations
            // even on failure so a callback from the rejected candidate cannot satisfy a retry.
            state.program_revision = recovery;
            state.authored_pair_receipt = None;
            let restore = (|| -> Result<()> {
                publish(render, root, (*previous).clone(), state.program_position, state.program_playing, recovery, cache)?;
                completed_pair(handle, recovery)?;
                persist(root, &state.project)
            })();
            *handle.snapshot.lock().unwrap() = state.clone();
            if let Err(restore_error) = restore {
                bail!("Authored take failed: {error:#}. Previous output could not be confirmed: {restore_error:#}");
            }
            Err(error.context("Authored take failed; restored previous program"))
        }
    }
}

fn commit_set_edit(
    root: &Path, handle: &Handle, state: &mut Snapshot, next: RoomProject, id: &str,
    render: &Renderer, visual_cache: &mut crate::visuals::VisualCache,
) -> Result<()> {
    // Publish the current program composition, including its running show and
    // shot override. The layout inspected in the editor can be a different shot.
    let active = matches!(state.program_kind.as_str(), "set" | "show")
        && state.project.mounted_set.as_deref() == Some(id);
    let revision = state.program_revision + 1;
    let change = if active {
        let program = next.live_set()?;
        let plan = program.compile()?;
        let visuals = visual_cache.prepare(&program, &plan)?;
        Some(RenderOp::Layout { editorial: None, project: Arc::new(program), plan, visuals, revision })
    } else { None };
    if let Some(change) = change {
        let reviewed = next.authored_designs.get(id).is_some_and(|r| r.verified_revision(id, &next.production.sets[id]).is_ok());
        if reviewed {
            activate_authored(root, handle, state, &next, id, render, visual_cache, change)?;
        } else {
            persist(root, &next)?;
            if let Err(error) = render.request(change) {
                persist(root, &state.project)?;
                return Err(error);
            }
        }
        state.program_revision = revision;
    } else {
        persist(root, &next)?;
    }
    state.project = next;
    state.revision += 1;
    state.assistant_context = state.project.assistant_context();
    *handle.snapshot.lock().unwrap() = state.clone();
    Ok(())
}

// A saved binding names a device. The program renderer still needs a capture
// session when the room reopens or a newly selected layout first uses it.
fn program_camera_bindings(project: &RoomProject, pair: &SetLayoutPair) -> std::collections::BTreeMap<String, String> {
    let mut cameras = std::collections::BTreeMap::new();
    let Some(set) = project.mounted_set.as_ref().and_then(|id| project.production.sets.get(id)) else {
        return cameras;
    };
    for slot in crate::set_slots::for_pair(project, set, pair) {
        let source = slot.source;
        if !project.lanes.iter().any(|lane| lane.source == source) { continue; }
        if let Some(binding) = project.inputs.get(&source).filter(|binding| binding.kind == "camera") {
            cameras.insert(source, binding.device.clone());
        } else if source == "camera" {
            cameras.insert(source, String::new());
        }
    }
    cameras
}

// Apply tab changes in order so edits between presses always belong to the
// correct workspace. Only the disk write can wait for the burst to settle.
#[derive(Default)]
struct DeskSave {
    started: Option<Instant>,
    deadline: Option<Instant>,
}
impl DeskSave {
    fn changed(&mut self, now: Instant) {
        if self.started.is_none() && self.deadline.is_some() {
            return; // A failed write is already scheduled for retry.
        }
        let start = *self.started.get_or_insert(now);
        self.deadline = Some((now + Duration::from_millis(240)).min(start + Duration::from_secs(1)));
    }
    fn retry(&mut self, now: Instant) {
        self.started = None;
        self.deadline = Some(now + Duration::from_secs(5));
    }
    fn due(&self, now: Instant) -> bool {
        self.deadline.is_some_and(|deadline| now >= deadline)
    }
}

fn hide_closed_preview(state: &mut Snapshot, had_timeline: bool, preview: Option<&PreviewRuntime>) {
    if had_timeline && !state.project.workspace.visible(crate::workspace::PanelId::Timeline)
        && state.previewing
    {
        state.previewing = false;
        if let Some(p) = preview {
            let _ = p.render.request(RenderOp::Monitor(false));
        }
    }
}

fn control(
    root: PathBuf,
    handle: Arc<Handle>,
    rx: Receiver<Envelope>,
    _plan: Arc<Plan>,
    restore_program_cameras: bool,
) -> Result<()> {
    let mut state = handle.snapshot();
    let (tx, render_rx) = mpsc::sync_channel(16);
    let stats = Arc::new(Mutex::new(RenderStats::default()));
    let worker_stats = stats.clone();
    let worker_handle = handle.clone();
    let project = Arc::new(state.project.live_set()?);
    let plan = project.compile()?;
    let mut visual_cache = crate::visuals::VisualCache::new(&root);
    let visuals = visual_cache.prepare(&project, &plan)?;
    let prepared=Mutex::new((project.clone(),plan.clone()));
    let worker = std::thread::Builder::new()
        .name("producer-render-audio".into())
        .spawn(move || {
            if let Err(e) = render_loop(
                worker_handle.clone(),
                render_rx,
                project,
                plan,
                worker_stats.clone(),
                visuals,
                None,
            ) {
                worker_stats.lock().unwrap().error = Some(format!("Render/audio: {e:#}"));
                worker_handle.closed.store(true, Ordering::Release);
            }
        })?;
    let render = Renderer { tx, stats, prepared };
    let mut warmed_set = None;
    let mut warmed_run_revision = None;
    let mut warmer: Option<std::thread::JoinHandle<crate::visuals::VisualCache>> = None;
    let mut history=crate::stage_history::History::open(&root)?;
    let mut rtc_staged=false;
    let mut peer:Option<crate::producer_rtc::Peer>=None;
    let mut observed_guest = None;
    let mut p0 = crate::p0_call::Probe::default();
    let mut preview: Option<PreviewRuntime> = None;
    let mut set_edit: Option<PreviewRuntime> = None;
    let mut set_edit_cache = crate::visuals::VisualCache::new(&root);
    let importing = Arc::new(AtomicBool::new(false));
    if let Ok(bytes) = fs::read(root.join("movie.json")) {
        if let Ok(grant) = serde_json::from_slice::<assets::ImportedAsset>(&bytes) {
            if state.project.lanes.iter().any(|l| l.source == "movie") {
                if let Ok((movie, _)) = MovieWorker::start(grant.path) {
                    render.request(RenderOp::Movie(movie))?;
                }
            }
        }
    }
    persist(&root, &state.project)?;
    let watch_weather=root.join("weather.json").is_file();
    if watch_weather { crate::weather::start(root.clone(),handle.closed.clone())?; }
    let mut last_fields=Default::default();
    let mut field_check=Instant::now();
    let mut preview_field_cache=crate::visuals::VisualCache::new(&root);
    let mut handled_show_end = None;
    let mut last_cue = None;
    let mut run_clock = crate::show_playback::RunClock::default();
    let update_run_time = |clock: &crate::show_playback::RunClock, state: &mut Snapshot| {
        let (show, segment) = clock.elapsed(Instant::now());
        state.show_elapsed = show.as_secs_f64();
        state.segment_elapsed = segment.as_secs_f64();
        show_lane::sync_clock(state);
    };
    let mut camera_revision = None;
    let mut camera_layout = None;
    let mut requested_cameras = std::collections::BTreeMap::new();
    let mut mic_routes = crate::mic_sync::Routes::new();
    let mut media_poll = Instant::now();
    let mut desk_save = DeskSave::default();
    while !handle.closed.load(Ordering::Acquire) {
        if desk_save.due(Instant::now()) {
            // The control thread owns all room writes. Always save the current
            // project, never an earlier copy that could overwrite a later edit.
            match persist(&root, &state.project) {
                Ok(()) => {
                    desk_save = DeskSave::default();
                    if state.error.as_deref().is_some_and(|e| e.starts_with("Couldn't save workspace: ")) {
                        state.error = None;
                    }
                }
                Err(error) => {
                    state.error = Some(format!("Couldn't save workspace: {error}"));
                    desk_save.retry(Instant::now());
                }
            }
        }
        handle.studio_audio.service_queues();
        let inventory_revision = platform::camera_inventory_revision();
        if state.camera_inventory_revision != inventory_revision {
            state.camera_inventory_revision = inventory_revision;
            state.cameras = platform::cameras();
        }
        if media_poll.elapsed() >= Duration::from_millis(250) {
            media_poll = Instant::now();
            let media = handle.media.lock().unwrap().clone();
            if let Some(media) = media {
                let on_air = state.program_segment.as_ref().filter(|_| state.program_kind == "show")
                    .map(|(id, _)| id.as_str());
                if let Some(reason) = media.broadcast.brand_stop_reason(on_air) {
                    media.broadcast.end(Some(reason.into()));
                } else {
                    media.broadcast.poll();
                    let count=media.broadcast.hand_count();
                    if count>handle.raised_hands.swap(count,Ordering::Relaxed) {
                        handle.stage_pulse.fetch_add(1,Ordering::Relaxed);
                    }
                }
                if let Some(recovery) = media.clips.recover_stalled_capture() {
                    let operation = match recovery {
                        crate::clips::CaptureRecovery::Restart(session, settings) => RenderOp::StartClips(session, settings),
                        crate::clips::CaptureRecovery::Stop => RenderOp::StopClips,
                    };
                    if let Err(error) = render.request(operation) {
                        media.clips.end(Some(error.to_string()));
                    }
                }
            }
        }
        if watch_weather && field_check.elapsed()>=Duration::from_millis(300) {
            field_check=Instant::now();
            let result=(|| -> Result<()> {
                let fields=crate::weather::fields(&root)?;
                if fields!=last_fields {
                    render.refresh_fields(&mut visual_cache)?;
                    if let Some(p)=&preview {p.render.refresh_fields(&mut preview_field_cache)?;}
                    if let Some(p)=&set_edit {p.render.refresh_fields(&mut set_edit_cache)?;}
                    last_fields=fields;
                }
                Ok(())
            })();
            if let Err(e)=result {state.error=Some(format!("Room data: {e}"));}
        }
        let observed=peer.as_mut().map(|p|p.status()).unwrap_or_default();
        if rtc_staged && observed["phase"]!="connected" {
            render.request(RenderOp::DetachGuest)?;rtc_staged=false;
            if let Some(p)=peer.as_ref(){let _=p.tally(false);}
        }
        let live=handle.program.lock().unwrap().clone();
        if restore_program_cameras && (camera_revision != Some(state.program_revision) || camera_layout != state.program_layout) {
            camera_revision = Some(state.program_revision);
            camera_layout.clone_from(&state.program_layout);
            let mut needed = if matches!(state.program_kind.as_str(), "set" | "show") {
                let pair = camera_layout.clone().unwrap_or_else(|| live.output_layout_pair());
                program_camera_bindings(&live, &pair)
            } else { Default::default() };
            needed.retain(|source, device| {
                if source == "camera" && state.primary_camera_stopped { return false; }
                if requested_cameras.get(source) == Some(device) { return true; }
                let start = if source == "camera" {
                    RenderOp::Capture(true, false, false)
                } else {
                    RenderOp::StartBoundCamera { source: source.clone(), device: device.clone() }
                };
                if let Err(error) = render.request(start) {
                    state.error = Some(format!("Could not start camera {source}: {error}"));
                    return false;
                }
                true
            });
            requested_cameras = needed;
        }
        history.observe(&observed,rtc_staged,&live,state.program_revision)?;
        // A completed sequence belongs to one specific program revision. An old
        // frame must never advance a segment that the operator has already cut.
        if state.program_kind != "show" { run_clock.leave(); state.program_run=None; }
        update_run_time(&run_clock, &mut state);
        if let Err(error) = show_lane::advance(&mut state, &handle, &render, &mut visual_cache, &mut last_cue) {
            state.error = Some(format!("Scheduled controller failed: {error}"));
            if render.request(RenderOp::Pause).is_ok() {
                state.program_playing = false;
                run_clock.set_playing(false, Instant::now());
            }
        }
        let mut control_poll = Duration::from_millis(50);
        let ended = render.stats.try_lock().ok().and_then(|stats| {
            let cut = state.program_run.as_ref().is_some_and(|r| {
                if stats.clock_revision != state.program_revision || !stats.playing {
                    return false;
                }
                let remaining = r.seconds(r.index) - stats.position;
                // Avoid a 50 ms control sleep across the transition, without
                // changing the display or audio clock or advancing early.
                if remaining < 0.10 || r.next_control_soon(stats.position) {
                    control_poll = Duration::from_millis(4);
                }
                // Give the control thread a frame to prepare the next shot. The
                // render thread keeps sampling this one right up to its boundary.
                remaining <= 0. || (remaining < 0.048 && r.index + 1 < r.run.segments.len()
                    && !r.next_cue_soon(stats.position))
            });
            if cut { Some(stats.clock_revision) } else { stats.finished_show_revision }
        });
        let boundary = ended.filter(|rev| state.program_kind == "show" && state.program_playing
            && *rev == state.program_revision && Some(*rev) != handled_show_end);
        let advance = boundary.and_then(|rev| {
            let (show, current) = state.project.playing_segment.as_ref()?;
            let mut segments = state.project.production.shows.get(show)?.segments.iter();
            let segment = segments.find(|s| &s.id == current)?;
            state.project.segment_duration(show, segment)?;
            handled_show_end = Some(rev);
            if let Some(run) = &state.program_run { return Some(run.next()); }
            Some(match segments.next() {
                Some(next) => RoomCommand::RunSegment { show: show.clone(), segment: next.id.clone(), paused: false, restart: false, layout: None },
                None => RoomCommand::ShowPlayback { show: show.clone(), segment: current.clone(), playing: false },
            })
        });
        let advancing = matches!(&advance, Some(RoomCommand::RunBlock { .. }));
        let incoming = match advance {
            Some(command) => Ok(Envelope { command, reply: None, desk_applied: None }),
            None => rx.recv_timeout(control_poll),
        };
        if warmer.as_ref().is_some_and(|worker| worker.is_finished()) {
            if let Ok(cache) = warmer.take().unwrap().join() {
                let current = match warmed_run_revision {
                    Some(revision) => revision == state.program_revision && state.program_run.is_some(),
                    None => warmed_set.as_ref() == Some(&live.scene),
                };
                if current { visual_cache.merge_warmed(cache); }
            }
        }
        if warmer.is_none() && matches!(incoming, Err(mpsc::RecvTimeoutError::Timeout))
            && state.program_kind == "set" && warmed_set.as_ref() != Some(&live.scene)
        {
            warmer = Some(render.warm_layouts(root.clone()));
            warmed_set = Some(live.scene.clone());
            warmed_run_revision = None;
        } else if warmer.is_none() && matches!(incoming, Err(mpsc::RecvTimeoutError::Timeout))
            && state.program_kind == "show" && warmed_run_revision != Some(state.program_revision)
        {
            if let Some(run) = &state.program_run {
                warmed_run_revision = Some(state.program_revision);
                warmed_set = None;
                // One upcoming cut only. Leave rapid-fire segments alone
                // rather than starting a new worker on every display tick.
                if run.seconds(run.index) - state.program_position >= 0.5 {
                    warmer = run.warm_next(&state.project, &root);
                }
            }
        }
        let mut desk_reply = None;
        if let Ok(Envelope {
            command: RoomCommand::Workspace { command },
            desk_applied: Some(tx), ..
        }) = &incoming {
            let had_timeline = state.project.workspace.visible(crate::workspace::PanelId::Timeline);
            // Workspace::apply validates a private copy and commits atomically.
            // Avoid cloning all scenes and rebuilding the entire Assistant context.
            let result = state.project.workspace.apply_studio(command.clone());
            if result.is_ok() {
                state.assistant_context["workspace"]["layout"] = serde_json::json!(&state.project.workspace);
                hide_closed_preview(&mut state, had_timeline, preview.as_ref());
                desk_save.changed(Instant::now());
            }
            desk_reply = Some((tx.clone(), result.map_err(|error| error.to_string())));
        } else if let Ok(envelope) = incoming {
            state.audience_member = handle.audience.active(&state.project);
            if let RoomCommand::EditOutput(request) = &envelope.command {
                let result = request.run(&handle, &render, &mut state);
                *handle.snapshot.lock().unwrap() = state.clone();
                if let Some(tx) = envelope.reply {
                    let _ = tx.try_send(match result {
                        Ok(()) => serde_json::json!({"ok":true}),
                        Err(error) => serde_json::json!({"ok":false,"error":error.to_string()}),
                    });
                }
                continue;
            }
            match &envelope.command {
                RoomCommand::StopCamera => state.primary_camera_stopped = true,
                RoomCommand::Capture { camera: true, .. } => state.primary_camera_stopped = false,
                RoomCommand::SetBindSource { source, .. } | RoomCommand::ConfigureInput { source, .. }
                    if source == "camera" => state.primary_camera_stopped = false,
                _ => {}
            }
            if let RoomCommand::LiveSource(change) = &envelope.command {
                // A source gesture does not recompile the Set, restart playback
                // or switch to the private timeline. Only release writes disk.
                let result = handle.live_sources.save(change, &mut state, &root);
                handle.live_sources.finish(change.token, result.as_ref().ok().map(|_| state.project.live_sources.clone()));
                state.error = result.err().map(|e| e.to_string());
                if let Some(tx) = envelope.reply {
                    let _ = tx.try_send(serde_json::json!({"ok":state.error.is_none(), "error":state.error}));
                }
                continue;
            }
            if let RoomCommand::GlobalCue { set, cue, visible } = &envelope.command {
                let result = (|| -> Result<()> {
                    anyhow::ensure!(matches!(state.program_kind.as_str(), "show" | "set")
                        && state.project.mounted_set.as_ref() == Some(set), "This set is no longer on output");
                    let definition = state.project.production.sets.get(set).context("Unknown cue set")?;
                    anyhow::ensure!(crate::global_cues::declares(definition, cue)
                        && crate::global_cues::default_visibility(definition, cue).is_some(), "Unknown global cue");
                    render.request(RenderOp::GlobalCue { set: set.clone(), cue: cue.clone(), visible: *visible })?;
                    state.global_cues.entry(set.clone()).or_default().insert(cue.clone(), *visible);
                    handle.snapshot.lock().unwrap().global_cues.clone_from(&state.global_cues);
                    Ok(())
                })();
                if let Some(tx) = envelope.reply {
                    let _ = tx.try_send(match result {
                        Ok(()) => serde_json::json!({"ok":true}),
                        Err(error) => serde_json::json!({"ok":false,"error":error.to_string()}),
                    });
                } else if let Err(error) = result {
                    state.error = Some(error.to_string());
                    handle.snapshot.lock().unwrap().error.clone_from(&state.error);
                }
                continue;
            }
            if let RoomCommand::StageHistory{participant,before}=&envelope.command {
                let reply=history.list(participant.as_deref(),before.as_deref()).unwrap_or_else(|e|serde_json::json!({"ok":false,"error":e.to_string()}));
                if let Some(tx)=envelope.reply{let _=tx.try_send(reply);}continue;
            }
            if matches!(&envelope.command, RoomCommand::AddLibrarySet { .. } | RoomCommand::ApplyAuthoredDesign { .. } | RoomCommand::SyncMotion { .. } | RoomCommand::SetEditPreview { .. } | RoomCommand::SetEditSave { .. } | RoomCommand::SetBindSource { .. }) {
                let result = (|| -> Result<SetSlotBounds> {
                    let mut slots = SetSlotBounds::new();
                    // Resolve a single assignment against the committed document on the
                    // control worker so consecutive selections cannot overwrite one another.
                    let assignment;
                    let edit = if let RoomCommand::SetBindSource { id, layout, key, source } = &envelope.command {
                        let room = &state.project;
                        let set = room.production.sets.get(id).context("Unknown set")?;
                        anyhow::ensure!(source == "rtc-guest" || crate::set_slots::visual_source(room, source), "Choose a visual source");
                        let slot = crate::set_slots::for_pair(room, set, layout).into_iter()
                            .find(|slot| slot.key == *key && !slot.component)
                            .context("Source slot is no longer available")?;
                        let mut draft = set.clone();
                        let shared_role = slot.key.strip_prefix("node/")
                            .and_then(|path| set.camera_role_for_path(path));
                        if let Some((_, role)) = shared_role {
                            for layout in draft.layouts.values_mut() { role.assign(&mut layout.root, source); }
                        } else {
                            crate::set_slots::assign(&mut draft, key, source);
                        }
                        if key.starts_with("node/") {
                            if let Some(design) = room.authored_designs.get(id) {
                                if design.verified_revision(id, set).is_ok() {
                                    design.sync_layer_inputs(&mut draft)?;
                                }
                            }
                        }
                        assignment = RoomCommand::SetEditSave { id: id.clone(), expected: set.clone(), draft, layout: Some(layout.clone()) };
                        &assignment
                    } else { &envelope.command };
                    match edit {
                        RoomCommand::SyncMotion { link, edit } => {
                            anyhow::ensure!(!state.recording && !state.take.busy() && !state.edit_on_output
                                && !handle.media.lock().unwrap().as_ref().is_some_and(|m| m.broadcast.active()),
                                "Finish recording or broadcasting before refreshing linked Motion");
                            if let Some(next) = link.refresh(&state.project, edit)? {
                                commit_set_edit(&root, &handle, &mut state, next, &link.set, &render, &mut visual_cache)?;
                            }
                        }
                        RoomCommand::AddLibrarySet { revision, candidate } => {
                            anyhow::ensure!(state.revision == *revision, "Studio changed while adding the set. Select it again.");
                            let mut next = state.project.clone();
                            candidate.install(&mut next)?;
                            commit_set_edit(&root, &handle, &mut state, next, &candidate.id, &render, &mut visual_cache)?;
                        }
                        RoomCommand::ApplyAuthoredDesign { revision, candidate } => {
                            anyhow::ensure!(state.revision == *revision, "Studio changed after review. Prepare a fresh proposal.");
                            let mut next = state.project.clone();
                            candidate.install(&mut next)?;
                            commit_set_edit(&root, &handle, &mut state, next, candidate.id(), &render, &mut visual_cache)?;
                        }
                        RoomCommand::SetEditPreview { id: Some(id), draft: Some(draft), layout } => {
                            let mut next = set_edit_project(&state.project, id, draft)?;
                            next.mount_set(Some(id.clone()), layout.clone())?;
                            let next = next.live_set()?;
                            let prepared = match &set_edit {
                                Some(preview) => preview.render.prepare_layout(next, state.revision, &mut set_edit_cache, &root)?,
                                None => prepare_publish(&root, next, 0., true, state.revision, &mut set_edit_cache)?,
                            };
                            match &prepared {
                                RenderOp::Publish { project, plan, visuals, .. } | RenderOp::Layout { project, plan, visuals, .. } => {
                                    slots = editor_slot_bounds(project, plan, id);
                                    if set_edit.is_none() {
                                        set_edit = Some(start_prepared_preview(&handle, project.clone(), plan.clone(), visuals.clone(), handle.set_edit_media.clone())?);
                                    }
                                }
                                _ => unreachable!("layout preparation returns a layout or a publish"),
                            }
                            let preview = &set_edit.as_ref().unwrap().render;
                            preview.request(prepared)?;
                            preview.request(RenderOp::Monitor(true))?;
                        }
                        RoomCommand::SetEditPreview { id: None, draft: None, layout: None } => {
                            if let Some(preview) = &set_edit {
                                preview.render.request(RenderOp::Monitor(false))?;
                            }
                        }
                        RoomCommand::SetEditSave { id, expected, draft, layout } => {
                            if state.project.production.sets.get(id) != Some(expected) {
                                bail!("This set changed while you were editing. Reopen it to use the current version.");
                            }
                            let mut next = set_edit_project(&state.project, id, draft)?;
                            if let RoomCommand::SetBindSource { key, source, .. } = &envelope.command {
                                if let Some(design) = next.authored_designs.get(id) {
                                    if let Some(updated) = design.rebound(id, expected, draft, key, source)? {
                                        next.authored_designs.insert(id.clone(), Arc::new(updated));
                                    }
                                }
                            }
                            let previous = crate::set_slots::bindings(expected);
                            let revised = crate::set_slots::bindings(draft);
                            let defaults = next.set_source_defaults.entry(id.clone()).or_default();
                            for (slot, source) in previous {
                                if revised.get(&slot).is_some_and(|new| new != &source) {
                                    defaults.entry(slot).or_insert(source);
                                }
                            }
                            defaults.retain(|slot, default| revised.get(slot).is_some_and(|source| source != default));
                            if defaults.is_empty() { next.set_source_defaults.remove(id); }
                            let mut live = next.clone();
                            live.mount_set(Some(id.clone()), layout.clone())?;
                            let live = live.live_set()?;
                            let plan = live.compile()?;
                            set_edit_cache.prepare(&live, &plan)?;
                            commit_set_edit(&root, &handle, &mut state, next, id, &render, &mut visual_cache)?;
                        }
                        _ => bail!("Choose a set and its draft"),
                    }
                    // Binding and capture have separate lifetimes. Even selecting the
                    // current binding must activate an idle device on the program renderer.
                    if let RoomCommand::SetBindSource { source, .. } = &envelope.command {
                        if source == "camera" {
                            render.request(RenderOp::Capture(true, false, false))?;
                        } else if let Some(input) = state.project.inputs.get(source).filter(|i| i.kind == "camera") {
                            render.request(RenderOp::StartBoundCamera {
                                source: source.clone(),
                                device: input.device.clone(),
                            })?;
                        }
                    }
                    Ok(slots)
                })();
                if let Err(error) = &result {
                    if envelope.reply.is_none() { state.error = Some(error.to_string()); *handle.snapshot.lock().unwrap() = state.clone(); }
                }
                if let Some(tx) = envelope.reply {
                    let _ = tx.try_send(match result {
                        Ok(slots) => serde_json::json!({"ok": true, "programRevision": state.program_revision, "authoredPairReceipt": state.authored_pair_receipt.as_ref().filter(|r|r["programRevision"] == state.program_revision), "slots": slots}),
                        Err(e) => serde_json::json!({"ok": false, "error": e.to_string()}),
                    });
                }
                continue;
            }
            if matches!(&envelope.command, RoomCommand::RtcStart{..}|RoomCommand::RtcAdmit|RoomCommand::RtcAdmitBoomin{..}|RoomCommand::RtcStage{..}|RoomCommand::RtcGuestMute{..}|RoomCommand::RtcLink|RoomCommand::RtcMedia{..}|RoomCommand::RtcEnd|RoomCommand::ClosePendingGuest(_)) {
                let result=(|| -> Result<serde_json::Value> {
                    match &envelope.command {
                        RoomCommand::RtcStart{link,lan,rehearsal,display_name,output}=>{
                            if peer.is_some() || observed_guest.is_some() {bail!("End the current guest session first");}
                            let (phase, _, _) = handle.monkey.status();
                            anyhow::ensure!(!matches!(phase, crate::monkey::Phase::Taking | crate::monkey::Phase::OnAir),
                                "Take the Monkey contestant off air first");
                            anyhow::ensure!(!crate::discord::on_stage(), "Take the Discord guests off stage first");
                            let start_muted=link.is_none() && (state.project.lanes.iter().find(|l|l.source=="microphone").is_none_or(|l| l.muted) || (!*rehearsal && state.audio_frames==0));
                            let view = state.project.canvas.view;
                            let portrait = match view {
                                crate::model::CanvasView::Vertical => true,
                                crate::model::CanvasView::Landscape => false,
                                crate::model::CanvasView::Both => *output == Some(crate::model::CanvasView::Vertical),
                            };
                            let (session,guest)=crate::producer_rtc::Peer::start(&root,link.as_deref(),*lan,*rehearsal,start_muted,display_name.as_deref(),handle.media.clone(),portrait)?;
                            *handle.rtc_feed.lock().unwrap()=Some(guest.clone());
                            // The browser may have been taken while the native peer was opening.
                            let (_, match_id, _) = handle.monkey.status();
                            handle.monkey.control(crate::monkey::Action::Off, match_id);
                            crate::discord::clear_stage();
                            observed_guest=Some(guest);peer=Some(session);
                        }
                        RoomCommand::RtcLink=>return Ok(serde_json::json!({"ok":true,"link":peer.as_ref().context("No direct call")?.link()?})),
                        RoomCommand::RtcAdmit=>peer.as_mut().context("No direct call")?.admit(None)?,
                        RoomCommand::RtcAdmitBoomin{session_id,answer_fingerprint,brand}=>peer.as_mut().context("No direct call")?.admit(Some((session_id,answer_fingerprint,brand)))?,
                        RoomCommand::RtcGuestMute{session_id,muted}=>{
                            let session=peer.as_mut().context("No direct call")?;
                            let status=session.status();
                            if status["role"]!="host" || status["phase"]!="connected" || status["sessionId"].as_str()!=Some(session_id.as_str()) {
                                bail!("A matching connected host session is required");
                            }
                            session.mute_guest(*muted)?;
                        }
                        RoomCommand::RtcStage{enabled}=>{
                            let session=peer.as_mut().context("No direct call")?;
                            let status=session.status();
                            if status["role"]!="host"{bail!("Only the host can change stage membership");}
                            if status["phase"]!="connected"{bail!("A connected guest is required");}
                            if *enabled!=rtc_staged {
                                if *enabled {render.request(RenderOp::P0Guest(observed_guest.clone().context("No guest input")?))?;}
                                else {render.request(RenderOp::DetachGuest)?;}
                                rtc_staged=*enabled;
                                history.observe(&status,*enabled,&live,state.program_revision)?;
                                session.tally(*enabled)?;
                            }
                        }
                        RoomCommand::RtcMedia{microphone,camera}=>peer.as_ref().context("No direct call")?.set_media(*microphone,*camera)?,
                        RoomCommand::ClosePendingGuest(id) if !peer.as_mut().is_some_and(|p| {
                            let status=p.status(); status["sessionId"] == id.as_str() && status["phase"] != "connected"
                        }) => {}
                        RoomCommand::ClosePendingGuest(_) | RoomCommand::RtcEnd=>{if peer.is_some(){if rtc_staged {render.request(RenderOp::DetachGuest)?;}rtc_staged=false;history.finish("leftRoom")?;peer=None;observed_guest=None;*handle.rtc_feed.lock().unwrap()=None;}}
                        _=>unreachable!(),
                    }
                    Ok(serde_json::json!({"ok":true}))
                })();
                let reply = result.unwrap_or_else(|error| {
                    let message = error.to_string();
                    if envelope.reply.is_none() {
                        state.error = Some(message.clone());
                    }
                    serde_json::json!({"ok": false, "error": message})
                });
                state.producer_rtc=peer.as_mut().map(|p|p.status()).unwrap_or_else(crate::producer_rtc::idle);
        state.producer_rtc["onStage"]=serde_json::json!(rtc_staged);
        if observed["sessionId"]==state.producer_rtc["sessionId"] && state.producer_rtc["role"]=="host" {state.producer_rtc["stageTimeMs"]=history.elapsed_ms().into();}
                *handle.snapshot.lock().unwrap()=state.clone();
                if let Some(tx)=envelope.reply{let _=tx.try_send(reply);}
                continue;
            }
            if matches!(envelope.command, RoomCommand::P0StartCall) {
                if peer.is_some(){if let Some(tx)=envelope.reply{let _=tx.try_send(serde_json::json!({"ok":false,"error":"End the direct call first"}));}continue;}
                let reply = match p0.start(&root) {
                    Ok((pid,_guest)) if root.join("p0-sdk-only").is_file() => serde_json::json!({"ok":true,"hostPid":pid}),
                    Ok((pid,guest)) => match render.request(RenderOp::P0Guest(guest.clone())) {
                        Ok(()) => { observed_guest = Some(guest); serde_json::json!({"ok":true,"hostPid":pid}) },
                        Err(e) => serde_json::json!({"ok":false,"error":e.to_string()}),
                    },
                    Err(e) => serde_json::json!({"ok":false,"error":e.to_string()}),
                };
                if let Some(tx) = envelope.reply { let _ = tx.try_send(reply); }
                continue;
            }
            if let RoomCommand::SendToOutput { operation_id,expected_program_revision,permission_epoch } = &envelope.command {
                if operation_id.is_some() || expected_program_revision.is_some() || permission_epoch.is_some() {
                    let result=(|| -> Result<_> {
                        let key=crate::take_control::Key{
                            operation_id:operation_id.clone().context("Missing operationId")?,
                            expected_program_revision:expected_program_revision.context("Missing expectedProgramRevision")?,
                            permission_epoch:permission_epoch.context("Missing permissionEpoch")?,
                        };
                        let revision=state.program_revision;
                        let receipt=handle.journal.execute(&key,revision,||{
                            let prepared=prepare_publish(&root,state.project.clone(),state.position,state.playing,revision.checked_add(1).context("Program revision exhausted")?,&mut visual_cache)?;
                            #[cfg(debug_assertions)]
                            if root.join("p0-hold-take-prep").is_file(){
                                let start=Instant::now();
                                while root.join("p0-hold-take-prep").is_file() && start.elapsed()<Duration::from_secs(4){std::thread::sleep(Duration::from_millis(5));}
                            }
                            Ok(prepared)
                        },|prepared,next|{
                            render.request(prepared)?;
                            state.program_kind="timeline".into();state.program_revision=next;state.previewing=false;
                            Ok(())
                        })?;
                        if receipt.status=="applied" && state.program_revision!=revision {
                            if let Some(p)=&preview {let _=p.render.request(RenderOp::Monitor(false));}
                            state.assistant_context=state.project.assistant_context();
                            *handle.snapshot.lock().unwrap()=state.clone();
                        }
                        Ok(serde_json::json!({"ok":receipt.status=="applied","outcome":receipt}))
                    })().unwrap_or_else(|e|serde_json::json!({"ok":false,"error":e.to_string()}));
                    if let Some(tx)=envelope.reply {let _=tx.try_send(result);}continue;
                }
            }
            if let Ok(stats) = render.stats.try_lock() {
                stats.merge(&mut state);
            }
            if matches!(
                &envelope.command,
                RoomCommand::Monitor { .. }
                    | RoomCommand::SetCamera { .. } | RoomCommand::StageLook { .. } | RoomCommand::SetCameraCue(_)
                    | RoomCommand::SetMotion { .. }
                    | RoomCommand::Play
                    | RoomCommand::Pause
                    | RoomCommand::Seek { .. }
                    | RoomCommand::SendToOutput { .. }
                    | RoomCommand::SceneRemove { .. }
                    | RoomCommand::SceneAdd | RoomCommand::SceneMove { .. } | RoomCommand::SceneTake { .. }
                    | RoomCommand::SceneSelect { .. }
                    | RoomCommand::MarqueeReveal { .. }
                    | RoomCommand::Headline { .. } | RoomCommand::AicQuestion { .. } | RoomCommand::ControllerValue { .. } | RoomCommand::ControllerScrub { .. } | RoomCommand::ControllerPosition { .. }
                    | RoomCommand::MountedLayout { .. } | RoomCommand::SetMount { .. }
                    | RoomCommand::CreateShow { .. } | RoomCommand::SeekShow { .. } | RoomCommand::SetCue { .. }
                    | RoomCommand::RunBlock { .. } | RoomCommand::RunSegment { .. } | RoomCommand::ShowLayout { .. } | RoomCommand::ShowPlayback { .. } | RoomCommand::SegmentTiming { .. } | RoomCommand::MfmDirection { .. }
            ) {
                let result = (|| -> Result<()> {
                    match &envelope.command {
                        RoomCommand::SetCameraCue(cue) => {
                            last_cue = cue.commit(&mut state, &handle, &root, &render)?;
                        }
                        RoomCommand::SetCamera { set, layout, action } => {
                            let result = set_camera::apply(&mut state, set, layout, set_camera::Adjustment::Camera(*action), &root, &render);
                            handle.preview_set_camera(set, layout, None);
                            result?;
                        }
                        RoomCommand::StageLook { set, layout, look } => {
                            let result = set_camera::apply(&mut state, set, layout, set_camera::Adjustment::Stage(*look), &root, &render);
                            handle.preview_stage_look(set, layout, None);
                            result?;
                        }
                        RoomCommand::SetMotion { id, layout, revision, playing } => {
                            let program = handle.program.lock().unwrap().clone();
                            if *revision != state.program_revision || program.scene != *id
                                || program.output_layout_pair() != *layout
                                || !program.production.sets.get(id).is_some_and(|set| layout.has_flythrough(set))
                            {
                                bail!("This flythrough is no longer on output");
                            }
                            render.request(RenderOp::SetMotion(*playing))?;
                            state.set_motion_playing = *playing;
                        }
                        RoomCommand::SceneMove { before, from, to } => {
                            let mut next = state.project.clone();
                            next.move_scene(before, *from, *to)?;
                            persist(&root, &next)?;
                            state.project = next;
                        }
                        RoomCommand::SceneAdd => {
                            let mut next = state.project.clone();
                            next.add_scene()?;
                            persist(&root, &next)?;
                            state.project = next;
                        }
                        RoomCommand::SceneRemove { id } if id != &state.project.active_scene => {
                            let mut next = state.project.clone();
                            next.remove_scene(id)?;
                            persist(&root, &next)?;
                            state.project = next;
                        }
                        RoomCommand::ControllerValue { set, .. } | RoomCommand::ControllerScrub { set, .. }
                        | RoomCommand::ControllerPosition { set, .. } => {
                            let draft = state.project.production.sets.get(set).context("Set no longer exists")?;
                            let edit = controller::Edit::new(&draft.controller, &envelope.command)?;
                            let program = handle.program.lock().unwrap().clone();
                            let active = program.scene == *set && program.production.sets.get(set)
                                .is_some_and(|s| edit.compatible(&draft.controller, &s.controller));
                            if active && edit.changed(&program, set) {
                                let mut program = (*program).clone();
                                edit.apply(&mut program, set);
                                let plan = program.compile()?;
                                let visuals = visual_cache.prepare(&program, &plan)?;
                                let revision = state.program_revision + 1;
                                render.request(RenderOp::Layout { editorial: None, project: Arc::new(program), plan, visuals, revision })?;
                                state.program_revision = revision;
                            }
                            if !controller::preview(&envelope.command) && edit.changed(&state.project, set) {
                                let mut next = state.project.clone();
                                edit.apply(&mut next, set);
                                persist(&root, &next)?;
                                state.project = next;
                                state.revision += 1;
                            }
                        }
                        RoomCommand::AicQuestion { layout, lines } => {
                            let mut next = state.project.clone();
                            let id = crate::aic_layout::SET;
                            let segment = next.production.shows.get(id)
                                .and_then(|show| show.segments.iter().find(|s| s.vertical == *layout || s.landscape == *layout));
                            let mut layouts = vec![layout.clone()];
                            if let Some(segment) = segment {
                                let other = if segment.vertical == *layout { &segment.landscape } else { &segment.vertical };
                                if other != layout && next.production.sets.get(id)
                                    .and_then(|set| crate::aic_layout::question(set, other)).is_some() {
                                    layouts.push(other.clone());
                                }
                            }
                            let set = next.production.sets.get_mut(id).context("AIC is unavailable")?;
                            for target in &layouts { crate::aic_layout::set_question(set, target, lines)?; }
                            let program = handle.program.lock().unwrap().clone();
                            let pair = state.program_layout.clone().unwrap_or_else(|| program.output_layout_pair());
                            let on_program = matches!(state.program_kind.as_str(), "show" | "set")
                                && program.scene == id && (layouts.contains(&pair.vertical) || layouts.contains(&pair.landscape));
                            if on_program {
                                let mut program = (*program).clone();
                                let set = program.production.sets.get_mut(id).context("AIC is unavailable on Program")?;
                                for target in &layouts { crate::aic_layout::set_question(set, target, lines)?; }
                                let plan = program.compile()?;
                                let visuals = visual_cache.prepare(&program, &plan)?;
                                let revision = state.program_revision + 1;
                                render.request(RenderOp::Layout { editorial: None, project: Arc::new(program), plan, visuals, revision })?;
                                state.program_revision = revision;
                            }
                            persist(&root, &next)?;
                            state.project = next;
                            state.revision += 1;
                        }
                        RoomCommand::Headline { id, revision, text, size, wrap } => {
                            if *revision != state.program_revision || state.program_kind != "set"
                                || state.project.mounted_set.as_ref() != Some(id)
                            {
                                bail!("The selected Set is no longer on output");
                            }
                            let mut next = state.project.clone();
                            let pair = next.output_layout_pair();
                            let set = next.production.sets.get_mut(id).context("Missing Set")?;
                            anyhow::ensure!(
                                pair.ids().iter().any(|layout| crate::headline::supports(set, layout)),
                                "This layout has no headline"
                            );
                            crate::headline::apply(set, text.as_deref(), *size, *wrap)?;
                            let program = next.live_set()?;
                            let plan = program.compile()?;
                            let visuals = visual_cache.prepare(&program, &plan)?;
                            let revision = state.program_revision + 1;
                            render.request(RenderOp::Layout { editorial: None, project: Arc::new(program),
                                plan, visuals, revision })?;
                            state.project = next;
                            state.revision += 1;
                            state.program_revision = revision;
                            persist(&root, &state.project)?;
                        }
                        RoomCommand::MfmDirection { show, segment, enabled, settings } => {
                            let production_show = state.project.production.shows.get(show).context("Show unavailable")?;
                            anyhow::ensure!(production_show.set == "my-first-million" && production_show.segments.iter().any(|s| &s.id == segment), "Segment unavailable");
                            anyhow::ensure!(settings.microphones[0] != settings.microphones[1] &&
                                settings.microphones.iter().all(|id| id == "microphone" || id == "microphone-2" || id == "rtc-guest" ||
                                state.project.inputs.get(id).is_some_and(|input| input.kind == "microphone")),
                                "Choose a separate microphone source for each host");
                            let mut next = state.project.clone();
                            let remapped = next.mfm_direction != *settings;
                            next.mfm_direction = settings.clone();
                            let opted_in = next.speaker_segments.entry(show.clone()).or_default();
                            if *enabled { opted_in.insert(segment.clone()); } else { opted_in.remove(segment); }
                            if state.program_kind == "show" && next.mounted_set.as_deref() == Some("my-first-million")
                                && (remapped || next.playing_segment.as_ref().is_some_and(|(id, part)| id == show && part == segment)) {
                                let revision = state.program_revision + 1;
                                render.switch_layout(next.live_set()?, revision, &mut visual_cache, &root)?;
                                state.program_revision = revision;
                            }
                            state.project = next;
                            persist(&root, &state.project)?;
                        }
                        RoomCommand::CreateShow { set, layout } => {
                            let mut next = state.project.clone();
                            show_lane::create(&mut next, set, layout)?;
                            persist(&root, &next)?;
                            state.project = next;
                            state.revision += 1;
                        }
                        RoomCommand::SetCue { show, segment, ms, remove, from } => {
                            let next = show_lane::edit(&state, &handle, show, segment, *ms, *remove, *from)?;
                            anyhow::ensure!(serde_json::to_vec_pretty(&next)?.len() < 8 * 1024 * 1024, "Room is full. Remove cues before saving another.");
                            render.request(RenderOp::CueTrack(show_lane::OverlayTrack::new(&next)))?;
                            if let Err(error) = persist(&root, &next) {
                                render.request(RenderOp::CueTrack(show_lane::OverlayTrack::new(&state.project)))?;
                                return Err(error);
                            }
                            state.project = next;
                            state.revision += 1;
                            last_cue = show_lane::at(&state.project, (state.program_position * 1000.) as u64).map(|c|c.0);
                        }
                        RoomCommand::SegmentTiming { show, segment, timed } => {
                            anyhow::ensure!(!state.program_run.as_ref().is_some_and(|r| &r.run.show == show
                                && r.run.segments.iter().any(|b| &b.segment == segment)),
                                "Leave the active timeline run before changing the source timing");
                            let part = state.project.production.shows.get(show)
                                .and_then(|s| s.segments.iter().find(|p| &p.id == segment)).context("Segment unavailable")?;
                            anyhow::ensure!(!timed || part.sequence.is_some(), "This segment has no authored duration");
                            if *timed {
                                if let Some(ids) = state.project.untimed_segments.get_mut(show) { ids.remove(segment); }
                            } else {
                                state.project.untimed_segments.entry(show.clone()).or_default().insert(segment.clone());
                            }
                            handled_show_end = None;
                            persist(&root, &state.project)?;
                        }
                        RoomCommand::ShowPlayback { show, segment, playing } => {
                            anyhow::ensure!(state.program_kind == "show" &&
                                state.project.playing_segment.as_ref() == Some(&(show.clone(), segment.clone())),
                                "The selected segment is no longer on output");
                            render.request(if *playing { RenderOp::Play } else { RenderOp::Pause })?;
                            run_clock.set_playing(*playing, Instant::now());
                            state.program_playing = *playing;
                        }
                        RoomCommand::ShowLayout { show, segment, layout } => {
                            anyhow::ensure!(state.program_kind == "show"
                                && state.project.playing_segment.as_ref() == Some(&(show.clone(), segment.clone())),
                                "The selected segment is no longer on output");
                            let mut next = state.project.clone();
                            let set = &next.production.sets[&next.scene];
                            anyhow::ensure!(layout.as_ref().is_none_or(|pair| pair.exists_in(set)),
                                "Unknown shot for this set");
                            next.shot_override = layout.clone();
                            let revision = state.program_revision + 1;
                            render.switch_layout(next.live_set()?, revision, &mut visual_cache, &root)?;
                            state.project = next;
                            state.program_revision = revision;
                        }
                        RoomCommand::RunBlock { .. } | RoomCommand::RunSegment { .. } | RoomCommand::SeekShow { .. }
                        | RoomCommand::MarqueeReveal { .. }
                        | RoomCommand::MountedLayout { .. } | RoomCommand::SetMount { .. }
                        | RoomCommand::SceneSelect { .. } | RoomCommand::SceneTake { .. }
                        | RoomCommand::SceneRemove { .. } => {
                            let mut next = state.project.clone();
                            let mut offset = 0.;
                            let mut admitted = None;
                            let restored = match &envelope.command {
                                RoomCommand::RunBlock { link, paused, restart } => {
                                    admitted = Some(link.pin(&next)?);
                                    Some(RoomCommand::RunSegment { show:link.run.show.clone(),
                                        segment:link.run.segments[link.index].segment.clone(), paused:*paused, restart:*restart, layout:None })
                                }
                                RoomCommand::SeekShow { show, segment, ms } => {
                                    let part = next.production.shows.get(show)
                                        .and_then(|s|s.segments.iter().find(|s| &s.id == segment)).context("Segment unavailable")?;
                                    let duration = next.segment_duration(show, part).context("Enable segment timing first")?;
                                    offset = (*ms as f64 / 1000.).min(duration);
                                    if let Some(run) = &state.program_run {
                                        anyhow::ensure!(&run.run.show == show && &run.run.segments[run.index].segment == segment,
                                            "Take the desired timeline block before seeking it");
                                        offset = offset.min(run.seconds(run.index));
                                        admitted = Some(run.pin(&next)?);
                                    }
                                    Some(RoomCommand::RunSegment { show: show.clone(), segment: segment.clone(), paused: true, restart: true, layout: None })
                                }
                                RoomCommand::SetMount { id: Some(id), layout } => {
                                    next.entry_show_for_set(id).map(|(show, segment)| RoomCommand::RunSegment {
                                        show: show.to_owned(), segment: segment.id.clone(), paused: true, restart: true, layout: layout.clone(),
                                    })
                                }
                                _ => None,
                            };
                            let command = restored.as_ref().unwrap_or(&envelope.command);
                            match command {
                                RoomCommand::MarqueeReveal {id, revision, text} => {
                                    if *revision != state.program_revision || state.program_kind!="set" || next.mounted_set.as_ref()!=Some(id) {
                                        bail!("The selected set is no longer on output");
                                    }
                                    let set=next.production.sets.get_mut(id).context("Missing set")?;
                                    crate::marquee::apply(set,text)?;
                                }
                                RoomCommand::RunSegment { show, segment, layout, .. } => next.enter_segment_with_layout(show, segment, layout.as_ref())?,
                                RoomCommand::MountedLayout { id, layout } => {
                                    anyhow::ensure!(state.program_kind == "set" && next.mounted_set.as_ref() == Some(id),
                                        "The selected set is no longer on output");
                                    anyhow::ensure!(next.production.sets.get(id).is_some_and(|set| layout.exists_in(set)),
                                        "Unknown shot for this set");
                                    next.mounted_layout = Some(layout.clone());
                                    next.remember_scene_set();
                                }
                                RoomCommand::SetMount { id, layout } => {
                                    next.mount_set(id.clone(), layout.clone())?;
                                }
                                RoomCommand::SceneSelect { id } => next.select_scene(id)?,
                                RoomCommand::SceneTake { id, from, mix_ms } => {
                                    anyhow::ensure!(from == &next.active_scene && from != id && *mix_ms <= 2000,
                                        "Program changed. Prepare the scene again.");
                                    next.select_scene(id)?;
                                }
                                RoomCommand::SceneRemove { id } => next.remove_scene(id)?,
                                _ => unreachable!(),
                            }
                            if let Some(id) = &next.mounted_set {
                                next.scene = id.clone();
                            }
                            let scheduled = if let Some(run) = &admitted {
                                run.at(offset).map(|(t,cue)| (t,cue.clone()))
                            } else if matches!(command, RoomCommand::RunSegment { layout: None, .. }) {
                                show_lane::at(&next, (offset * 1000.).round() as u64)
                            } else { None };
                            if let Some((_, cue)) = &scheduled { cue.apply(&mut next)?; }
                            // This candidate is persisted only if switching Program succeeds.
                            let set_on_program = next.playing_segment.as_ref()
                                .and_then(|(show, _)| next.production.shows.get(show)).map(|show| &show.set)
                                .or(next.mounted_set.as_ref());
                            if let Some(id) = set_on_program {
                                next.last_output_set = Some(id.clone());
                            } else if next.last_output_set.is_none() {
                                next.last_output_set = state.project.mounted_set.clone();
                            }
                            let has_set = next.mounted_set.is_some();
                            let live = next.live_set()?;
                            let revision = state.program_revision + 1;
                            let switch = state.program_kind == "set" && has_set
                                && matches!(command, RoomCommand::MountedLayout { .. } | RoomCommand::SetMount { .. })
                                && state.project.mounted_set == next.mounted_set
                                && state.project.mounted_layout != next.mounted_layout;
                            let playing = !matches!(command, RoomCommand::RunSegment { paused: true, .. });
                            let mut prepared = if switch {
                                render.prepare_layout(live, revision, &mut visual_cache, &root)?
                            } else if let RoomCommand::SceneTake { mix_ms, .. } = command {
                                let previous = render.prepared.lock().unwrap().0.clone();
                                let keep = state.program_playing && !state.edit_on_output
                                    && matches!(state.program_kind.as_str(), "room" | "set");
                                prepare_switch(&root, live, 0., playing, revision, &mut visual_cache,
                                    keep.then_some(previous.as_ref()), *mix_ms)?
                            } else {
                                prepare_publish(&root, live, offset, playing, revision, &mut visual_cache)?
                            };
                            if let Some(run) = &admitted {
                                // The layout, transport and its visibility table switch on one render tick.
                                let RenderOp::Publish { run_track, predecessor, .. } = &mut prepared else {
                                    bail!("Missing prepared timeline cut");
                                };
                                if advancing {
                                    let previous = state.program_run.as_ref().context("No previous block")?;
                                    let length = previous.run.segments[previous.index].duration;
                                    let ticks = producer_production_core::timeline_graph::samples(length,previous.fps);
                                    *predecessor = Some((state.program_revision,Time::new(ticks as i64,48_000)?));
                                }
                                *run_track = Some(show_lane::OverlayTrack::from_run(run));
                            }
                            let continues = matches!(&prepared, RenderOp::Publish { continue_inputs: true, .. });
                            let authored = next.mounted_set.as_deref().filter(|id|
                                matches!(command, RoomCommand::MountedLayout { .. } | RoomCommand::SetMount { .. }) && next.authored_designs.contains_key(*id));
                            let confirmed = authored.is_some();
                            if let Some(id) = authored {
                                activate_authored(&root, &handle, &mut state, &next, id, &render, &mut visual_cache, prepared)?;
                            } else {
                                render.request(prepared)?;
                            }
                            if !switch && !continues {
                                state.program_position = offset;
                                state.program_playing = playing;
                            }
                            state.project = next;
                            state.program_kind = if state.project.playing_segment.is_some() { "show" } else if has_set { "set" } else { "room" }.into();
                            state.program_revision += 1;
                            state.program_run = admitted;
                            if let RoomCommand::RunSegment { show, restart, paused, .. } = command {
                                run_clock.enter(show, *restart, !paused, Instant::now());
                                if offset > 0. { run_clock.seek_paused(offset); }
                                last_cue = if state.program_run.is_some() {
                                    scheduled.as_ref().map(|c| c.0)
                                } else {
                                    show_lane::at(&state.project, (offset * 1000.).round() as u64).map(|c| c.0)
                                };
                                if let Some((_, cue)) = scheduled {
                                    cue.controls(&state.project, &mut state.global_cues, &handle);
                                }
                            } else { run_clock.leave(); }
                            state.program_segment = state.project.playing_segment.clone();
                            state.program_layout = state.program_segment.as_ref().and_then(|_| state.project.show_layout_at(state.program_position));
                            state.previewing = false;
                            if let Some(p) = &preview {
                                p.render.request(RenderOp::Monitor(false))?;
                            }
                            // Publish the accepted cut to the UI immediately. The control
                            // worker still orders disk commits and durable CLI replies.
                            if matches!(envelope.command, RoomCommand::MountedLayout { .. } | RoomCommand::SetMount { .. }) {
                                state.error = None;
                                state.assistant_context = state.project.assistant_context();
                                *handle.snapshot.lock().unwrap() = state.clone();
                            }
                            if !confirmed { persist(&root, &state.project)?; }
                        }
                        RoomCommand::SendToOutput { .. } => {
                            handle.journal.legacy(||publish(
                                &render,
                                &root,
                                state.project.clone(),
                                state.position,
                                state.playing,
                                state.program_revision + 1,
                                &mut visual_cache,
                            ))?;
                            state.program_kind = "timeline".into();
                            state.program_revision += 1;
                            state.previewing = false;
                            if let Some(p) = &preview {
                                p.render.request(RenderOp::Monitor(false))?;
                            }
                        }
                        RoomCommand::Monitor { preview: false } => {
                            if let Some(p) = &preview {
                                p.render.request(RenderOp::Monitor(false))?;
                            }
                            state.previewing = false;
                        }
                        command => {
                            let p = ensure_preview(&mut preview, &handle, &root, &state)?;
                            p.render.request(RenderOp::Monitor(true))?;
                            state.previewing = true;
                            match command {
                                RoomCommand::Play => p.render.request(RenderOp::Play)?,
                                RoomCommand::Pause => p.render.request(RenderOp::Pause)?,
                                RoomCommand::Seek { seconds } => {
                                    p.render.request(RenderOp::Seek(model::time(*seconds)?))?
                                }
                                _ => {}
                            }
                            p.merge(&mut state);
                        }
                    }
                    Ok(())
                })();
                if matches!(envelope.command, RoomCommand::SceneAdd | RoomCommand::SceneRemove { .. }) {
                    handle.live_sources.finish(0, Some(state.project.live_sources.clone()));
                }
                if controller::preview(&envelope.command) {
                    handle.snapshot.lock().unwrap().program_revision = state.program_revision;
                    if let Some(tx) = envelope.reply {
                        let reply = match result {
                            Ok(()) => serde_json::json!({"ok":true}),
                            Err(error) => serde_json::json!({"ok":false,"error":error.to_string()}),
                        };
                        let _ = tx.try_send(reply);
                    }
                    continue;
                }
                state.assistant_context = state.project.assistant_context();
                update_run_time(&run_clock, &mut state);
                state.audience_member = handle.audience.active(&state.project);
                state.error = result.err().map(|err| err.to_string());
                *handle.snapshot.lock().unwrap() = state.clone();
                if let Some(tx) = envelope.reply {
                    let reply = match &state.error {
                        Some(error) => serde_json::json!({"ok":false,"error":error}),
                        None => serde_json::json!({"ok":true,"state":state}),
                    };
                    let _ = tx.try_send(reply);
                }
                continue;
            }
            if matches!(envelope.command,RoomCommand::BroadcastStart|RoomCommand::OpenShow(_)|RoomCommand::ShowGuestRequest {..}|RoomCommand::BroadcastStop|RoomCommand::BroadcastStatus){
                let result=(||->Result<_>{
                    let media=handle.media.lock().unwrap().clone().context("Program renderer is starting")?;
                    match envelope.command {
                        RoomCommand::OpenShow(ref prepared) => {
                            anyhow::ensure!(state.producer_rtc["role"] != "guest", "Only the host can open the show");
                            anyhow::ensure!(state.program_kind == "show" && state.program_segment.as_ref().is_some_and(|(s,_)| s == &prepared.show_key), "The on-air show changed");
                            media.broadcast.open_show(prepared, Arc::downgrade(&handle))?;
                        }
                        RoomCommand::ShowGuestRequest { ref id, accept } => media.broadcast.guest_request(id, accept)?,
                        RoomCommand::BroadcastStart => {
                            anyhow::ensure!(state.producer_rtc["role"]!="guest","Only the host can start streaming");
                            let (epoch,outputs)=media.broadcast.begin(&crate::workspace_root(),&root)?;
                            if let Err(e)=render.request(RenderOp::StartBroadcast(epoch,outputs)){
                                media.broadcast.end(Some(e.to_string()));return Err(e);
                            }
                        }
                        RoomCommand::BroadcastStop => {
                            if media.broadcast.encoding() {
                                render.request(RenderOp::StopBroadcast)?;
                            }
                            media.broadcast.finish();
                        }
                        _=>{}
                    }
                    Ok(serde_json::json!({"ok":true,"broadcast":media.broadcast.status()}))
                })();
                let reply=result.unwrap_or_else(|e|{state.error=Some(e.to_string());serde_json::json!({"ok":false,"error":e.to_string()})});
                if let Some(tx)=envelope.reply{let _=tx.try_send(reply);}
                continue;
            }
            if let RoomCommand::StudioAudio { command } = &envelope.command {
                let result=handle.studio_audio.execute(command.clone());
                if let Some(tx)=envelope.reply {
                    let _=tx.try_send(result.unwrap_or_else(|error|serde_json::json!({"ok":false,"error":error.to_string()})));
                }
                continue;
            }
            if matches!(envelope.command,RoomCommand::ClipsStatus|RoomCommand::ClipsConfigure{..}|RoomCommand::ClipsEnable{..}|RoomCommand::ClipsSave|RoomCommand::ClipsRename{..}){
                let result=(||->Result<_>{
                    let media=handle.media.lock().unwrap().clone().context("Native media is starting")?;
                    let clips=&media.clips;
                    match envelope.command{
                        RoomCommand::ClipsConfigure{settings}=>clips.configure(settings)?,
                        RoomCommand::ClipsEnable{enabled:true}=>{
                            let (session,settings)=clips.begin()?;
                            if let Err(err)=render.request(RenderOp::StartClips(session,settings)){clips.end(Some(err.to_string()));return Err(err);}
                        }
                        RoomCommand::ClipsEnable{enabled:false}=>{render.request(RenderOp::StopClips)?;clips.end(None);}
                        RoomCommand::ClipsSave=>clips.save()?,
                        RoomCommand::ClipsRename{id,name}=>clips.rename(id.parse()?,name)?,
                        _=>{}
                    }
                    Ok(serde_json::json!({"ok":true,"clips":clips.status()}))
                })();
                let reply=result.unwrap_or_else(|e|serde_json::json!({"ok":false,"error":e.to_string()}));
                if let Some(tx)=envelope.reply{let _=tx.try_send(reply);}
                continue;
            }
            if matches!(envelope.command, RoomCommand::TakeList) {
                let result = (|| -> Result<serde_json::Value> {
                    let mut names = Vec::new();
                    let mut truncated = false;
                    if root.join("recordings").exists() {
                        for (scanned, entry) in fs::read_dir(root.join("recordings"))?
                            .take(1001)
                            .enumerate()
                        {
                            if scanned >= 1000 {
                                truncated = true;
                                break;
                            }
                            let entry = entry?;
                            let name = entry.file_name().to_string_lossy().into_owned();
                            if entry.file_type()?.is_dir()
                                && name.starts_with("take-")
                                && name[5..].bytes().all(|c| c.is_ascii_digit())
                            {
                                names.push(name);
                            }
                        }
                    }
                    names.sort();
                    names.reverse();
                    Ok(serde_json::json!({"ok":true,"takes":names,"truncated":truncated}))
                })();
                if let Some(tx) = envelope.reply {
                    let _ =
                        tx.try_send(result.unwrap_or_else(
                            |e| serde_json::json!({"ok":false,"error":e.to_string()}),
                        ));
                }
                continue;
            }
            if let RoomCommand::TakeInspect { name } | RoomCommand::TakeRecover { name } =
                &envelope.command
            {
                let result = (|| -> Result<serde_json::Value> {
                    if !name.starts_with("take-")
                        || name.len() > 64
                        || !name[5..].bytes().all(|c| c.is_ascii_digit())
                    {
                        bail!("Invalid local take name");
                    }
                    let path = root.join("recordings").join(name);
                    if matches!(envelope.command, RoomCommand::TakeRecover { .. }) {
                        producer_native_media::recording::RecordingStore::recover(&path)?;
                    }
                    let (header, head) =
                        producer_native_media::recording::RecordingStore::inspect(&path)?;
                    Ok(serde_json::json!({"ok":true,"header":header,"head":head}))
                })();
                if let Some(tx) = envelope.reply {
                    let _ =
                        tx.try_send(result.unwrap_or_else(
                            |e| serde_json::json!({"ok":false,"error":e.to_string()}),
                        ));
                }
                continue;
            }
            if matches!(
                envelope.command,
                RoomCommand::TakePlace { .. } | RoomCommand::TakeRefresh
            ) {
                let result = (|| -> Result<()> {
                    let (name, track, frozen) = match &envelope.command {
                        RoomCommand::TakePlace { name, track, .. } => (name.clone(), *track, None),
                        _ => {
                            let hash = take_asset_hash(&state.project)
                                .context("No committed take is placed")?;
                            let grant = load_take_grant(&root, &hash)?;
                            // Verify the old snapshot before accepting an extension.
                            crate::take_playback::TakeDecoder::open(
                                &root,
                                &grant.name,
                                grant.track,
                                Some(grant.clone()),
                            )?;
                            (grant.name, grant.track, None)
                        }
                    };
                    let (worker, info) = MovieWorker::start_reader(ReaderInput::Take {
                        root: root.clone(),
                        name,
                        track,
                        frozen,
                    })?;
                    let grant = info.grant.as_ref().context("Missing take grant")?;
                    let placement = match &envelope.command {
                        RoomCommand::TakePlace {
                            start,
                            duration,
                            source_in,
                            ..
                        } => {
                            let source_in = source_in.unwrap_or(
                                (info.available.start.as_f64() * 48000.).ceil() / 48000.,
                            );
                            let end = (info.available.end()?.as_f64() * 48000.).floor() / 48000.;
                            let duration = duration.unwrap_or((end - source_in).min(8.));
                            Some((*start, duration, source_in))
                        }
                        _ => None,
                    };
                    let mut project = state.project.clone();
                    project.bind_take(&grant.hash, info.available, placement)?;
                    let plan = project.compile()?;
                    let revision = state
                        .revision
                        .checked_add(1)
                        .context("Room revision exhausted")?;
                    save_take_grant(&root, grant)?;
                    let summary = take_summary(&info);
                    let target = ensure_preview(&mut preview, &handle, &root, &state)?;
                    target.render.request(RenderOp::Monitor(true))?;
                    state.previewing = true;
                    target.render.request(RenderOp::Take {
                        visuals: visual_cache.prepare(&project, &plan)?,
                        worker,
                        hash: grant.hash.clone(),
                        info: summary.clone(),
                        project: Arc::new(project.clone()),
                        plan,
                        revision,
                    })?;
                    state.project = project;
                    state.revision = revision;
                    state.take_playback = summary;
                    persist(&root, &state.project)?;
                    state.assistant_context = state.project.assistant_context();
                    state.error = None;
                    Ok(())
                })();
                let reply = match result {
                    Ok(()) => serde_json::json!({"ok":true,"state":state}),
                    Err(e) => {
                        state.error = Some(e.to_string());
                        serde_json::json!({"ok":false,"error":e.to_string()})
                    }
                };
                *handle.snapshot.lock().unwrap() = state.clone();
                if let Some(tx) = envelope.reply {
                    let _ = tx.try_send(reply);
                }
                continue;
            }
            let read_only = matches!(envelope.command, RoomCommand::State);
            let rtc_mic = match &envelope.command {
                RoomCommand::Gain{source, muted, ..} if source=="microphone" => Some(!*muted),
                RoomCommand::Capture{mic:true,..} => Some(state.project.lanes.iter().find(|l|l.source=="microphone").is_some_and(|l|!l.muted)),
                RoomCommand::SourceRemove{source} if source=="microphone" => Some(false),
                _ => None,
            };
            let framing_only = matches!(&envelope.command, RoomCommand::MfmZoom { .. } | RoomCommand::CameraZoom { .. });
            let grade_only = matches!(&envelope.command, RoomCommand::CameraGrade { .. });
            let sync_only = matches!(&envelope.command, RoomCommand::MicSync { .. });
            let stage_only = matches!(&envelope.command,RoomCommand::Resonance{..});
            let stack_only = matches!(&envelope.command, RoomCommand::SourceOrder { .. });
            let gain_only = matches!(&envelope.command, RoomCommand::Gain { .. } | RoomCommand::ChannelFx { .. });
            let workspace_only = envelope.command.changes_workspace_only();
            let register_assets_only = matches!(
                &envelope.command,
                RoomCommand::Document { command: commands::Command::Transaction { operations } }
                    if !operations.is_empty()
                        && operations.iter().all(|operation| matches!(operation, commands::Operation::AddAsset { .. }))
            );
            let removing_source = match &envelope.command {
                RoomCommand::SourceRemove { source } => Some(source.clone()),
                _ => None,
            };
            let restoring_capture = match &envelope.command {
                RoomCommand::Capture {
                    camera,
                    screen,
                    mic,
                } => [
                    (*camera, "camera"),
                    (*screen, "screen"),
                    (*mic, "microphone"),
                ]
                .iter()
                .any(|(enabled, id)| {
                    *enabled && !state.project.lanes.iter().any(|l| l.source == *id)
                }),
                RoomCommand::ScreenCapture { target } => !matches!(target, ScreenCaptureTarget::Stop)
                    && !state.project.lanes.iter().any(|l| l.source == "screen"),
                _ => false,
            };
            let input_or_size = restoring_capture
                || matches!(
                    &envelope.command,
                    RoomCommand::AddInput { .. }
                        | RoomCommand::SourceRemove { .. }
                        | RoomCommand::ConfigureInput { .. }
                        | RoomCommand::CameraDevice { .. }
                        | RoomCommand::CanvasSize { .. }
                );
            let imported = matches!(&envelope.command, RoomCommand::Imported { .. });
            let before = state.project.clone();
            let mut prepared_plan = None;
            let result = if matches!(&envelope.command,RoomCommand::CanvasSize{..})
                && handle.media.lock().unwrap().as_ref().is_some_and(|media|media.clips.enabled() || media.broadcast.encoding()){
                Err(anyhow!("Stop streaming and rolling capture before changing output dimensions"))
            } else if input_or_size && state.program_kind == "timeline" {
                Err(anyhow!("Return to a live Set before changing output dimensions or device bindings"))
            } else { apply(
                &mut state,
                envelope.command,
                &root,
                &render,
                &handle,
                &importing,
                &mut prepared_plan,
            ) }
            .and_then(|changed| {
                if changed && framing_only {
                    persist(&root, &state.project)?;
                    *handle.framing.write().unwrap() = Arc::new(state.project.mfm_framing.clone());
                    *handle.camera_framing.write().unwrap() = Arc::new(state.project.camera_framing.clone());
                } else if changed && (grade_only || sync_only) {
                    persist(&root, &state.project)?;
                } else if changed && stage_only {
                    // Live material edits change uniforms only. No source, scene or clock restart.
                    let next=crate::authored_set::motion::resonance(&state.project)?.context("No stage")?;
                    let revision=state.revision.checked_add(1).context("Room revision exhausted")?;
                    persist(&root,&state.project)?;
                    if let Err(error)=render.request(RenderOp::Resonance(next)){
                        persist(&root,&before)?;
                        return Err(error);
                    }
                    state.revision=revision;
                } else if changed && stack_only {
                    // No capture restart, scene take, clock reset or preview switch.
                    persist(&root, &state.project)?;
                    if let Err(error) = render.request(RenderOp::Stack(crate::live_sources::Stack::new(&state.project))) {
                        persist(&root, &before)?;
                        return Err(error);
                    }
                } else if changed && gain_only {
                    // Mixer changes do not alter layout, capture, transport or
                    // graphics resources. Keep them off the compilation path.
                    render.request(RenderOp::Mix {
                        project: Arc::new(state.project.clone()),
                    })?;
                    persist(&root, &state.project)?;
                } else if changed && register_assets_only {
                    // Asset registration does not change the active composition.
                    // Keep Program in view while a graphic imports its images.
                    persist(&root, &state.project)?;
                    state.revision += 1;
                    state.assistant_context = state.project.assistant_context();
                } else if changed && workspace_only {
                    state.project.workspace.validate()?;
                    persist(&root, &state.project)?;
                    desk_save = DeskSave::default();
                    state.assistant_context = state.project.assistant_context();
                    hide_closed_preview(&mut state, before.workspace.visible(crate::workspace::PanelId::Timeline), preview.as_ref());
                } else if changed {
                    let next = match prepared_plan { Some(plan) => plan, None => state.project.compile()? };
                    let revision = state
                        .revision
                        .checked_add(1)
                        .context("Room revision exhausted")?;
                    if input_or_size {
                        // Hardware and output size are explicit live room operations.
                        // Timeline edits never enter this branch.
                        if state.program_kind != "timeline" {
                            publish(&render, &root, state.project.live_set()?, state.program_position, state.program_playing, state.program_revision + 1, &mut visual_cache)?;
                            state.program_revision += 1;
                        } else {
                            bail!("Return to a live Set before changing output size or device bindings");
                        }
                    }
                    if !input_or_size || preview.is_some() {
                        let target = ensure_preview(&mut preview, &handle, &root, &state)?;
                        if imported {
                            publish(&target.render, &root, state.project.clone(), state.position, state.playing, revision, &mut visual_cache)?;
                        } else {
                            target.render.request(RenderOp::Adopt {
                                visuals: visual_cache.prepare(&state.project, &next)?,
                                project: Arc::new(state.project.clone()), plan: next, revision,
                            })?;
                        }
                        if !input_or_size || state.previewing {
                            target.render.request(RenderOp::Monitor(true))?;
                            state.previewing = true;
                        }
                    }
                    if let Some(source) = &removing_source { render.request(RenderOp::RemoveSource(source.clone()))?; }
                    state.revision = revision;
                    persist(&root, &state.project)?;
                    state.assistant_context = state.project.assistant_context();
                }
                Ok(())
            });
            let result=result.and_then(|()|{
                if grade_only || input_or_size {
                    *handle.grades.write().unwrap() = state.project.grade_slots();
                    if removing_source.is_some() {
                        handle.live_sources.finish(0, Some(state.project.live_sources.clone()));
                    }
                }
                if let (Some(enabled),Some(session))=(rtc_mic,peer.as_ref()){
                    if state.producer_rtc["role"]=="host"{session.set_media(Some(enabled),None)?;}
                }
                Ok(())
            });
            let reply = match result {
                Ok(()) => {
                    if !read_only {
                        state.error = None;
                    }
                    if envelope.reply.is_some() { serde_json::json!({"ok":true,"state":state}) } else { serde_json::Value::Null }
                }
                Err(e) => {
                    state.project = before;
                    eprintln!("Room command failed: {e:#}");
                    state.error = Some(e.to_string());
                    serde_json::json!({"ok":false,"error":e.to_string()})
                }
            };
            if let Some(tx) = envelope.reply {
                if workspace_only {
                    handle.snapshot.lock().unwrap().project.workspace.clone_from(&state.project.workspace);
                }
                let _ = tx.try_send(reply);
            }
        }
        if let Ok(stats) = render.stats.try_lock() {
            stats.merge(&mut state);
        }
        if let Some(p) = &preview {
            p.merge(&mut state);
        }
        let routes = state.mic_sync_routes();
        if routes != mic_routes {
            match render.request(RenderOp::MicSync(routes.clone())) {
                Ok(()) => mic_routes = routes,
                Err(error) => state.error = Some(format!("Could not apply microphone sync: {error}")),
            }
        }
        state.producer_rtc=peer.as_mut().map(|p|p.status()).unwrap_or_else(crate::producer_rtc::idle);
        state.producer_rtc["onStage"]=serde_json::json!(rtc_staged);
        if observed["sessionId"]==state.producer_rtc["sessionId"] && state.producer_rtc["role"]=="host" {state.producer_rtc["stageTimeMs"]=history.elapsed_ms().into();}
        if peer.is_some() {if let Some(guest)=&observed_guest {state.producer_rtc["programAudio"]=guest.program_audio_vitals();}}
        state.monkey_staged = handle.monkey.frame().is_some();
        if crate::BUNDLED_CHROMIUM {
            state.discord_guest_video_ready = crate::discord::video_ready();
        }
        (state.guest_audio_received, state.guest_video_received) = observed_guest.as_ref().map(|g| g.recent_media()).unwrap_or_default();
        state.assistant_context["monitor"] = serde_json::json!({"previewing":state.previewing,"programKind":state.program_kind,"programRevision":state.program_revision,"commands":["monitor","sendToOutput","setMount","runSegment","showPlayback","showLayout"],"policy":"Timeline play/seek/edit target preview. Show playback controls the current program segment. Recording reads program."});
        state.audience_member = handle.audience.active(&state.project);
        let published = state.clone();
        let old = std::mem::replace(&mut *handle.snapshot.lock().unwrap(), published);
        if let Some((tx, result)) = desk_reply {
            let _ = tx.try_send(result);
        }
        drop(old);
    }
    // A window can close immediately after a dock edit. Save accepted workspace
    // commands even if shutdown won the race with the next control-loop tick.
    let mut layout_changed = desk_save.deadline.is_some();
    for envelope in rx.try_iter() {
        if envelope.command.changes_workspace_only() {
            match apply(&mut state, envelope.command, &root, &render, &handle, &importing, &mut None) {
                Ok(changed) => layout_changed |= changed,
                Err(error) => eprintln!("Workspace command at shutdown failed: {error:#}"),
            }
        }
    }
    if layout_changed {
        persist(&root, &state.project)?;
    }
    if let Some(warmer) = warmer { let _ = warmer.join(); }
    history.finish("roomClosed")?;
    if let Some(p) = preview {
        let _ = p.worker.join();
    }
    if let Some(preview) = set_edit {
        let _ = preview.worker.join();
    }
    let _ = worker.join();
    if let Some(media)=handle.media.lock().unwrap().as_ref(){media.broadcast.end(None);}
    persist(&root, &state.project)?;
    Ok(())
}
fn mix_metered_channel(program: &mut [f32], input: &[f32], gain: f32, peak: &mut f32) {
    for (output, &sample) in program.iter_mut().zip(input) {
        *peak = peak.max(sample.abs());
        *output = (*output + sample * gain).clamp(-1., 1.);
    }
}

// Read the diagnostics clock after acquiring the frame. Capture can publish a
// newer frame while the render loop is working on the current composition.
fn captured_frame_age_ms(timestamp: Option<f64>) -> f64 {
    match timestamp {
        Some(at) if at.is_finite() => (platform::host_time() - at).max(0.) * 1000.,
        _ => -1.,
    }
}

fn render_loop(
    handle: Arc<Handle>,
    rx: Receiver<RenderEnvelope>,
    mut project: Arc<RoomProject>,
    mut plan: Arc<Plan>,
    stats: Arc<Mutex<RenderStats>>,
    mut visuals: Arc<crate::visuals::Visuals>,
    preview_output: Option<Arc<Mutex<Option<Arc<Shared>>>>>,
) -> Result<()> {
    let mut cue_visibility = crate::global_cues::BySet::new();
    let mut cue_track = show_lane::OverlayTrack::default();
    let mut program_grid: Option<program_run::PictureGrid> = None;
    let mut editorial_clock:Option<Arc<set_camera::PreviewClock>>=None;
    let mut set_camera = set_camera::CameraFrame::default();
    let mut stage_frame = set_camera::StageFrame::default();
    let mut framing = handle.framing.read().unwrap().clone();
    let mut camera_framing = handle.camera_framing.read().unwrap().clone();
    let preview = preview_output.is_some();
    let editor = preview_output.as_ref().is_some_and(|output| Arc::ptr_eq(output, &handle.set_edit_media));
    let mut program_clock: Option<crate::program_clock::Clock> = None;
    let mut guest: Option<crate::p0_call::Guest> = None;
    let mut native = NativeRoom::new()?;
    native.configure_render_thread(preview);
    native.target.set_grades(handle.grades.clone());
    // Only the Program target (including its guest-clock clones) owns
    // transient Motion. Private preview and Set Editor stay independent.
    if !preview { native.target.set_motion(handle.motion.clone()); }
    if let Some(output) = preview_output {
        *output.lock().unwrap() = Some(native.shared.clone());
    } else {
        if let Some(binding) = project.inputs.get("camera") {
            native.camera_device(&binding.device)?;
        }
        if let Some(binding) = project.inputs.get("microphone") {
            native.microphone_device(&binding.device)?;
        }
        native.shared.clips.load(&handle.root);
        *handle.media.lock().unwrap() = Some(native.shared.clone());
    }
    native.prepare([project.canvas.landscape, project.canvas.vertical])?;
    if (visuals.motion_scene.is_some() || visuals.resonance.is_some())
        && !native.target.prepare_motion_scene(visuals.resonance.is_some()) {
        eprintln!("Motion scene unavailable. Continuing with the live sources.");
    }
    let origin = native.shared.origin;
    let mut transport = Transport::new(plan.sequences["main"].duration, now(origin))?
        .with_host_timebase(48000)?;
    transport.looping = !project.rendering_show || project.active_segment()?.is_some_and(|s| s.sequence.is_none());
    if !preview {
        transport.play(now(origin))?;
    }
    let mut chart_mix = 0f32;
    let mut chart_tick = platform::host_time();
    let mut speaker_focus = crate::speaker_split::Focus::default();
    let mut director = crate::host_director::Director::default();
    let mut director_revision = None;
    let mut headline_opacity = f32::from(project.production.sets.get(&project.scene)
        .is_some_and(crate::headline::visible));
    let mut set_motion = SetMotionClock::Timeline;
    let mut layout_blend:Option<crate::visuals::LayoutBlend>=None;
    let mut reversible_layout: Option<ReversibleLayout> = None;
    let mut visible = !preview;
    let (mut generation, mut revision) = (1u64, 1u64);
    let mut inputs = std::collections::BTreeMap::<String, platform::CaptureInput>::new();
    // Stop device sessions away from the output clock when replacing an input.
    let (retire_tx, retire_rx) = mpsc::sync_channel::<platform::CaptureInput>(16);
    let _retire_worker = std::thread::Builder::new()
        .name("producer-input-cleanup".into())
        .spawn(move || {
            for input in retire_rx {
                drop(input);
            }
        })?;
    let mut movie: Option<MovieWorker> = None;
    let mut edit_output: Option<Box<edit_output::Playback>> = None;
    let mut take: Option<MovieWorker> = None;
    let mut presentations = [
        crate::presentation::Presentation::default(),
        crate::presentation::Presentation::default(),
    ];
    let mut take_hash = String::new();
    let mut take_frame_ready = false;
    let mut take_draws = [0; 2];
    let mut samples = vec![None; plan.sequences["main"].tracks.len()];
    let mut scene_mix: Option<scene_mix::SceneMix> = None;
    let mut transforms = crate::live_sources::FrameEdits::default();
    let mut stack = crate::live_sources::Stack::new(&project);
    // Optional, local-only rehearsal inputs. Exercise the ordinary compositor,
    // selection and monitor taps without opening a camera, capture or microphone.
    #[cfg(debug_assertions)]
    // The private show renderer sees hardware frames through Shared, but
    // rehearsal movies live only in the render loop. Give previews their own
    // readers so a segment can use a slot that Program isn't displaying.
    let rehearsal = if std::env::var_os("PRODUCER_DEV_PANEL_DEMO").is_some()
        && std::env::var_os("PRODUCER_NO_AUTO_CAPTURE").is_some() {
        ["camera", "screen", "movie"].into_iter().enumerate().filter_map(|(slot, id)| {
            let path = handle.root.join("Inputs").join(format!("{id}.mp4"));
            let (worker, duration) = MovieWorker::start(path).ok()?;
            Some((slot, worker, duration.max(0.1)))
        }).collect::<Vec<_>>()
    } else { Vec::new() };
    let mut draws = [
        Vec::with_capacity(crate::visuals::MAX_DRAWS),
        Vec::with_capacity(crate::visuals::MAX_DRAWS),
    ];
    let render_interval = Duration::from_nanos(1_000_000_000 / 30);
    let (mut next_render, mut last_snapshot) = (Instant::now(), Instant::now());
    let mut state = RenderStats::default();
    state.playing = !preview;
    let mut frame_times = [0f64; 1024];
    let (mut times_index, mut times_len) = (0usize, 0usize);
    let mut audio_cursor = 0i64;
    let mut pcm = [0f32; BLOCK_SAMPLES];
    let mut microphone_peak = 0.0_f32;
    let mut voice_meter = crate::render_graph::procedural::Meter::default();
    let mut stage_director=crate::render_graph::resonance::Director::default();
    let mut stage_controls=visuals.resonance;
    let mut resonance_meter = resonance_audio::Meter::default();
    let mut movie_peaks = [0.0_f32; 2];
    let mut input_peaks = std::collections::BTreeMap::<String, f32>::new();
    let mut mic_delays = crate::mic_sync::Delays::default();
    let mut rack = mix::Rack::default();
    rack.configure(&project.channel_fx);
    let mut program_peak = [0.;2];
    #[cfg(debug_assertions)]
    let stems = mix::Stems::load(&handle.root, !preview && !rehearsal.is_empty());
    let mut raw_mic = [0f32; BLOCK_SAMPLES];
    let mut browser_guest_pcm = [0f32; BLOCK_SAMPLES];
    let mut last_media_time = [-1.; 2];
    let mut media_generation = [0; 2];
    let mut audio_generation = [0; 2];
    let mut media_audio_cursor = [0i64; 2];
    let mut movie_pcm = [0f32; BLOCK_SAMPLES];
    let mut recording = false;
    #[cfg(debug_assertions)]
    let (mut music_run, mut music_contiguous, mut music_streaming) = (false, false, false);
    let mut pending_cut: Option<RenderEnvelope> = None;
    let (mut mic_mix_contended, mut mic_mix_missing, mut clock_skipped) = (0u64, 0u64, 0u64);
    while !handle.closed.load(Ordering::Acquire) {
        let tick = Instant::now();
        for _ in 0..4 {
            let envelope = if let Some(op) = pending_cut.take() {
                op
            } else {
                match rx.try_recv() {
                    Ok(op) => op,
                    Err(mpsc::TryRecvError::Disconnected) if preview => return Ok(()),
                    Err(_) => break,
                }
            };
            if let RenderOp::Publish { predecessor: Some((previous, length)), .. } = &envelope.op {
                if *previous != revision || !state.playing || transport.is_paused() {
                    let _ = envelope.reply.try_send(Err("The playing show has changed".into()));
                    continue;
                }
                // Do not block audio, skip an outgoing frame or commit the
                // control state early. An incoming seek has its own anchor.
                let elapsed = transport.unbounded_position(now(origin))?;
                if elapsed < *length {
                    if length.as_f64() - elapsed.as_f64() > 0.1 {
                        let _ = envelope.reply.try_send(Err("Show clock changed before the cut".into()));
                        continue;
                    }
                    pending_cut = Some(envelope);
                    break;
                }
            }
            let result = (|| -> Result<()> {
                match envelope.op {
                    RenderOp::EditOutput { mut playback, next, deadline } => {
                        anyhow::ensure!(!preview && Instant::now() <= deadline, "Program edit request expired");
                        if let Some(item) = &mut playback {
                            item.start(next, platform::host_time() - origin);
                        }
                        edit_output = playback;
                        revision = next;
                    }
                    RenderOp::MicSync(routes) => mic_delays.configure(routes),
                    RenderOp::SetMotion(playing) => {
                        set_motion.set_playing(playing, platform::host_time(), state.set_motion_position, state.playing);
                        state.set_motion_playing = playing;
                    }
                    RenderOp::CueTrack(track) => cue_track.replace(track),
                    RenderOp::SetControls { project: next, stage } => {
                        if stage {
                            stage_frame.set_controls(&next, platform::host_time());
                            state.sampled_stage = None;
                            if let Ok(mut latest) = stats.try_lock() { latest.sampled_stage = None; }
                            cue_track.cameras.manual_stage = true;
                        } else {
                            set_camera.invalidate();
                            state.sampled_camera = None;
                            if let Ok(mut latest) = stats.try_lock() { latest.sampled_camera = None; }
                            cue_track.cameras.manual = true;
                        }
                        *handle.program.lock().unwrap() = next.clone();
                        project = next;
                    }
                    RenderOp::GlobalCue { set, cue, visible } => {
                        anyhow::ensure!(project.scene == set, "Cue set changed before playback");
                        cue_visibility.entry(set).or_default().insert(cue, visible);
                    }
                    RenderOp::Resonance(settings) => stage_controls=Some(settings),
                    RenderOp::ReplaceVisuals(next) => { stage_controls=next.resonance; visuals = next; },
                    RenderOp::DetachGuest => {program_clock=None;guest=None;}
                    RenderOp::P0Guest(input) => {
                        program_clock = Some(crate::program_clock::Clock::start(native.target.clone(),input.clone())?);
                        guest = Some(input);
                    }
                    #[cfg(debug_assertions)]
                    RenderOp::P0StallProgram => {
                        let start=platform::host_time();
                        std::thread::sleep(Duration::from_millis(200));
                        let end=platform::host_time();
                        if let Some(guest)=&guest {guest.stall_receipt(start,end)?;}
                    },
                    RenderOp::Monitor(enabled) => visible = enabled,
                    RenderOp::Publish {
                        predecessor,
                        run_track,
                        editorial,
                        dissolve_ms,
                        continue_inputs,
                        project: next,
                        plan: next_plan,
                        visuals: next_visuals,
                        revision: next_revision,
                        position,
                        playing,
                        movie: next_movie,
                        take: next_take,
                    } => {
                        anyhow::ensure!(editorial.is_none() || preview, "Editorial clock is private");
                        native.prepare([next.canvas.landscape, next.canvas.vertical])?;
                        let started = platform::host_time();
                        let old_clock = (!preview && dissolve_ms > 0 && edit_output.is_none()
                            && project.canvas.landscape == next.canvas.landscape
                            && project.canvas.vertical == next.canvas.vertical)
                            .then(|| transport.clone());
                        let cut_at = now(origin);
                        let position = if let Some((_, length)) = predecessor {
                            transport.unbounded_position(cut_at)?.checked_sub(length)?
                                .min(next_plan.sequences["main"].duration)
                        } else { position };
                        if !continue_inputs {
                            transport.duration = next_plan.sequences["main"].duration;
                            transport.looping = !next.rendering_show || next.active_segment()?.is_some_and(|s| s.sequence.is_none());
                            transport.seek(position, cut_at)?;
                            if playing {
                                transport.resume("operator", cut_at)?;
                                transport.play(cut_at)?;
                            } else {
                                transport.pause("operator", cut_at)?;
                            }
                        }
                        // Only the compositor branches. Both sides sample the same
                        // capture, grade, player, and audio queues exactly once.
                        scene_mix = old_clock.map(|clock| scene_mix::SceneMix {
                            previous: revision, incoming: next_revision,
                            project: project.clone(), plan: plan.clone(), visuals: visuals.clone(),
                            directed: state.active_host_shot, transport: clock,
                            motion: std::mem::take(&mut set_motion),
                            layout: layout_blend.take(), reversible: reversible_layout.take(),
                            opacity: headline_opacity, stack: crate::live_sources::Stack::new(&project),
                            edits: std::mem::take(&mut transforms),
                            samples: std::mem::take(&mut samples),
                            output: platform::OutgoingScene {
                                draws: std::mem::take(&mut draws), visuals: visuals.clone(), dj_title: None,
                                started, duration: f64::from(dissolve_ms) / 1000.,
                            },
                        });
                        #[cfg(debug_assertions)]
                        {
                            music_run = run_track.is_some();
                            music_contiguous = predecessor.is_some();
                        }
                        program_grid = (run_track.is_some() && !preview && next.rendering_show)
                            .then(program_run::PictureGrid::default);
                        cue_track = run_track.unwrap_or_else(|| show_lane::OverlayTrack::new(&next));
                        state.playing = playing;
                        // A running show can keep its camera open across a cut, but
                        // its graphics must still follow segment seeks, holds and playback.
                        set_motion = if continue_inputs && editorial.is_none() && !next.rendering_show { SetMotionClock::Running { position: 0., started } }
                            else { SetMotionClock::Timeline };
                        state.set_motion_position = position.as_f64();
                        state.set_motion_playing = playing;
                        if !preview {
                            *handle.program.lock().unwrap() = next.clone();
                        }
                        reversible_layout = None;
                        let ms=next.production.sets.get(&next.scene).and_then(|s|s.layout_transition_ms).unwrap_or(0);
                        // Adopt a private seek in a single render tick. Never crossfade
                        // from the shot under the mouse on the previous tick.
                        if let Some((clock, visibility)) = editorial {
                            cue_visibility.insert(next.scene.clone(), visibility);
                            editorial_clock = Some(clock);
                            visible = true;
                            next_render = Instant::now();
                        }
                        layout_blend=if editorial_clock.is_none() && scene_mix.is_none() && ms>0 && next.scene==project.scene && next.output_layout_pair()!=project.output_layout_pair() {
                            Some(crate::visuals::LayoutBlend::begin(&visuals,&next_visuals,layout_blend.as_ref(),platform::host_time(),ms))
                        }else{None};
                        rack.configure(&next.channel_fx);
                        project = next;
                        stack = crate::live_sources::Stack::new(&project);
                        plan = next_plan;
                        stage_controls=next_visuals.resonance;
                        visuals = next_visuals;
                        revision = next_revision;
                        if !continue_inputs {
                            movie = next_movie;
                            if let Some((worker, hash, info)) = next_take {
                                take = Some(worker);
                                take_hash = hash;
                                state.take_playback = info;
                            } else {
                                take = None;
                                take_hash.clear();
                                state.take_playback = serde_json::Value::Null;
                            }
                            generation += 1;
                        }
                        samples.resize(plan.sequences["main"].tracks.len(), None);
                    }
                    RenderOp::Layout { project: next, plan: next_plan, visuals: next_visuals, revision: next_revision, editorial } => {
                        if let Some((clock,visibility))=editorial {
                            anyhow::ensure!(preview,"Editorial layout is private");
                            transport.duration = next_plan.sequences["main"].duration;
                            transport.looping = !next.rendering_show || next.active_segment()?.is_some_and(|b| b.sequence.is_none());
                            let cut = now(origin);
                            transport.seek(model::time(0.)?, cut)?;
                            transport.pause("operator", cut)?;
                            samples.resize(next_plan.sequences["main"].tracks.len(), None);
                            generation += 1;
                            cue_visibility.insert(next.scene.clone(),visibility);
                            set_motion=SetMotionClock::Timeline;
                            editorial_clock=Some(clock);
                            visible=true;
                            next_render=Instant::now();
                            reversible_layout=None;
                            layout_blend=None;
                        } else {
                        let now = platform::host_time();
                        reversible_layout = ReversibleLayout::between(
                            &project, &next, &visuals, &next_visuals, reversible_layout.as_ref(), now,
                        );
                        let ms = next.production.sets.get(&next.scene).and_then(|s|s.layout_transition_ms).unwrap_or(0);
                        layout_blend = if reversible_layout.is_none() && ms > 0
                            && next.output_layout_pair() != project.output_layout_pair()
                        {
                            Some(crate::visuals::LayoutBlend::begin(&visuals, &next_visuals, layout_blend.as_ref(), now, ms))
                        } else { None };
                        }
                        if !preview { *handle.program.lock().unwrap() = next.clone(); }
                        rack.configure(&next.channel_fx);
                        project = next;
                        stack = crate::live_sources::Stack::new(&project);
                        stage_controls=next_visuals.resonance;
                        visuals = next_visuals;
                        plan = next_plan;
                        revision = next_revision;
                    }
                    RenderOp::Stack(next) => stack = next,
                    RenderOp::Mix { project: next } => {
                        let mut mixed = (*project).clone();
                        mixed.lanes = next.lanes.clone();
                        mixed.channel_fx.clone_from(&next.channel_fx);
                        rack.configure(&mixed.channel_fx);
                        project = Arc::new(mixed);
                    }
                    RenderOp::Adopt {
                        visuals: next_visuals,
                        project: next,
                        plan: next_plan,
                        revision: next_revision,
                    } => {
                        native.prepare([next.canvas.landscape, next.canvas.vertical])?;
                        layout_blend=None;
                        reversible_layout = None;
                        stage_controls=next_visuals.resonance;
                        visuals = next_visuals;
                        transport.duration = next_plan.sequences["main"].duration;
                        let sequence_changed = project.production.sequences.get("main")
                            != next.production.sequences.get("main");
                        rack.configure(&next.channel_fx);
                        project = next;
                        stack = crate::live_sources::Stack::new(&project);
                        plan = next_plan;
                        revision = next_revision;
                        samples.resize(plan.sequences["main"].tracks.len(), None);
                        if sequence_changed {
                            generation = generation
                                .checked_add(1)
                                .context("Media generation exhausted")?;
                        }
                    }
                    RenderOp::Play => {
                        transport.resume("operator", now(origin))?;
                        transport.play(now(origin))?;
                        cue_track.cameras.manual = false;
                        cue_track.cameras.manual_stage = false;
                        stage_frame = Default::default();
                        state.playing = true;
                        if let Ok(mut observed) = stats.try_lock() {
                            observed.playing = true;
                            observed.finished_show_revision = None;
                        }
                    }
                    RenderOp::Pause => {
                        transport.pause("operator", now(origin))?;
                        state.playing = false;
                        if let Ok(mut observed) = stats.try_lock() {
                            observed.playing = false;
                            observed.position = transport.position(now(origin))?.as_f64();
                            observed.finished_show_revision = None;
                        }
                    }
                    RenderOp::Seek(t) => {
                        transport.seek(t, now(origin))?;
                        stage_frame = Default::default();
                        generation = generation
                            .checked_add(1)
                            .context("Media generation exhausted")?;
                    }
                    RenderOp::Capture(c, s, m) => native.capture(c, s, m),
                    RenderOp::StopCamera => {
                        native.stop_capture(0);
                        *native.shared.frames[0].lock().unwrap() = None;
                    }
                    RenderOp::ScreenCapture(target) => native.screen_capture(target),
                    RenderOp::RemoveSource(source) => {
                        if let Some(old) = inputs.remove(&source) {
                            retire_tx
                                .send(old)
                                .map_err(|_| anyhow!("Input cleanup worker unavailable"))?;
                        }
                        match source.as_str() {
                            "camera" => native.stop_capture(0),
                            "screen" => native.stop_capture(1),
                            "microphone" => native.stop_capture(3),
                            "movie" => {
                                movie = None;
                            }
                            _ => {}
                        }
                    }
                    RenderOp::StartBoundCamera { source, device } => {
                        match inputs.entry(source) {
                            std::collections::btree_map::Entry::Occupied(entry) => entry.get().start_camera(),
                            std::collections::btree_map::Entry::Vacant(entry) => {
                                entry.insert(platform::CaptureInput::new(false, &device, origin)?);
                            }
                        }
                    }
                    RenderOp::CameraDevice(id) => native.camera_device(&id)?,
                    RenderOp::MicrophoneDevice(id) => native.microphone_device(&id)?,
                    RenderOp::Input { source, endpoint } => {
                        // Reserve cleanup capacity before replacing a live endpoint.
                        if let Some(old) = inputs.remove(&source) {
                            retire_tx
                                .send(old)
                                .map_err(|_| anyhow!("Input cleanup worker unavailable"))?;
                        }
                        inputs.insert(source, endpoint);
                    }
                    RenderOp::Movie(worker) => {
                        movie = Some(worker);
                        generation += 1;
                    }
                    RenderOp::Take {
                        visuals: next_visuals,
                        worker,
                        hash,
                        info,
                        project: next,
                        plan: next_plan,
                        revision: next_revision,
                    } => {
                        native.prepare([next.canvas.landscape, next.canvas.vertical])?;
                        generation = generation
                            .checked_add(1)
                            .context("Media generation exhausted")?;
                        layout_blend=None;
                        reversible_layout = None;
                        stage_controls=next_visuals.resonance;
                        visuals = next_visuals;
                        take = Some(worker);
                        take_hash = hash;
                        state.take_playback = info;
                        rack.configure(&next.channel_fx);
                        project = next;
                        stack = crate::live_sources::Stack::new(&project);
                        plan = next_plan;
                        revision = next_revision;
                        transport.duration = plan.sequences["main"].duration;
                        samples.resize(plan.sequences["main"].tracks.len(), None);
                    }
                    RenderOp::Record(session, header) => {
                        state.error = None;
                        native.record(session, &header)?;
                        recording = true;
                    }
                    RenderOp::StartBroadcast(epoch,outputs) => {
                        native.start_broadcast(epoch,&outputs,[project.canvas.landscape,project.canvas.vertical])?;
                        #[cfg(debug_assertions)]
                        { music_streaming = true; }
                    }
                    RenderOp::StopBroadcast => {
                        native.stop_broadcast();
                        #[cfg(debug_assertions)]
                        { music_streaming = false; }
                    }
                    RenderOp::StartClips(session,settings)=>{
                        native.start_clips(session,settings,[project.canvas.landscape,project.canvas.vertical])?;
                    }
                    RenderOp::StopClips=>native.stop_clips(),
                    RenderOp::StopRecord => {
                        native.stop_record();
                        recording = false;
                    }
                }
                Ok(())
            })();
            let _ = envelope.reply.try_send(result.map_err(|e| e.to_string()));
        }
        if preview && !visible {
            state.position = transport.position(now(origin))?.as_f64();
            if let Ok(mut dest) = stats.try_lock() {
                *dest = state.clone();
            }
            std::thread::sleep(Duration::from_millis(20));
            continue;
        }
        // Decide before sampling the clocks. If audio work spans the next
        // deadline, take a fresh sample on the next pass without sleeping.
        let woke = Instant::now();
        let render_due = woke >= next_render;
        let host = platform::host_time();
        let sample_time = now(origin);
        let position = if let Some(clock)=&editorial_clock {
            Time::new(clock.ticks.load(Ordering::Acquire) as i64,48000)?.min(transport.duration)
        } else { transport.position(sample_time)? };
        // Keep audio, capture, recording PTS and the transport on host time.
        // Only linked, finite show pictures use scheduled presentation times.
        let position = if let Some(grid) = program_grid.as_mut().filter(|_| {
            render_due && state.playing && !transport.is_paused() && !transport.looping
        }) {
            grid.sample(transport.epoch, position, next_render, woke)?.min(transport.duration)
        } else { position };
        if !preview { handle.motion.retire(revision, host); }
        // Any subsequent Program cut supersedes the temporary paired edit.
        if edit_output.as_mut().is_some_and(|p| !p.tick(revision, host - origin, audio_cursor)) {
            edit_output = None;
        }
        state.edit_on_output = edit_output.is_some();
        #[cfg(debug_assertions)]
        let backing = handle.show_music.as_deref()
            .filter(|_| music_run && !preview && !music_streaming && guest.is_none() && edit_output.is_none())
            .and_then(|track| track.frame(&project).map(|frame| (track, frame)));
        if !preview && project.rendering_show && render_due {
            cue_track.sample(position, &project.scene, &mut cue_visibility);
        }
        state.position = position.as_f64();
        state.clock_revision = revision;
        state.finished_show_revision = (!preview && project.rendering_show && state.playing
            && position == transport.duration).then_some(revision);
        let seq = &plan.sequences["main"];
        let roles = visuals.at(position).role_inputs;
        let source_times = [
            active_source_time(seq, "camera", position)?,
            video_source_time(&project, seq, "screen", position, roles[1])?,
            video_source_time(&project, seq, "movie", position, roles[2])?,
            video_source_time(&project, seq, "take", position, roles[3])?,
        ];
        let take_bound = take_asset_digest(&project).is_some_and(|h| h == take_hash);
        for (i, (source, worker)) in [
            ("movie", movie.as_ref()),
            ("take", take.as_ref().filter(|_| take_bound)),
        ]
        .into_iter()
        .enumerate()
        {
            let Some(worker) = worker else {
                continue;
            };
            if let Some(t) = source_times[i + 2] {
                if media_generation[i] != generation || (t - last_media_time[i]).abs() > 0.015 {
                    if worker.request(t, generation) {
                        last_media_time[i] = t;
                        media_generation[i] = generation;
                    }
                }
            }
            if audio_generation[i] != generation && worker.reset_audio(generation) {
                audio_generation[i] = generation;
                media_audio_cursor[i] = ((host - origin) * 48000.) as i64 / 480 * 480;
            }
            if !preview && state.playing && audio_generation[i] == generation {
                let ahead = ((host - origin + 0.06) * 48000.) as i64;
                for _ in 0..12 {
                    if media_audio_cursor[i] >= ahead {
                        break;
                    }
                    let at_host = OutputInstant(Counter(
                        media_audio_cursor[i].max(0) as u64 * 1_000_000_000 / 48000,
                    ));
                    if let Ok(content) = transport.position(at_host) {
                        if let Some(t) = active_source_time(seq, source, content)? {
                            if !worker.request_audio(t, generation, media_audio_cursor[i], None) {
                                break;
                            }
                        }
                    }
                    media_audio_cursor[i] += 480;
                }
            }
        }
        let review_overlay = !preview && crate::aic_layout::review_on_pair(&project.scene, &visuals.at(position).pair)
            && visuals.at(position).pair.ids().iter().any(|layout| crate::aic_layout::review_panel(&project, layout).is_some());
        let wanted = ((host - origin - 0.04).max(0.) * 48000.) as i64;
        let eligible = !preview && visuals.host_shots.iter().all(Option::is_some)
            && project.mfm_direction.microphones.iter().all(|id| id == "microphone" || (id == "rtc-guest" && guest.is_some()) || inputs.contains_key(id));
        let direct = eligible && state.playing;
        let current_director = eligible.then_some(revision);
        if director_revision != current_director {
            director.reset();
            director_revision = current_director;
        }
        let measure_speakers = !preview && visuals.at(position).has_speaker_split();
        let measure_resonance = !preview && edit_output.is_none()
            && visuals.at(position).resonance.is_some();
        let mut discord_slots = [None; 2];
        if crate::BUNDLED_CHROMIUM && !preview && guest.is_none() && crate::discord::on_stage() {
            let visible = visuals.at(position).browser_guest_slots();
            discord_slots = project.guest_video_slots();
            for (slot, visible) in discord_slots.iter_mut().zip(visible) {
                if !visible { *slot = None; }
            }
        }
        if wanted - audio_cursor > 4800 {
            mic_delays.clear();
            resonance_meter = resonance_audio::Meter::default();
            clock_skipped += (wanted - audio_cursor) as u64;
            audio_cursor = wanted / 480 * 480;
        }
        for _ in 0..if preview { 0 } else { 4 } {
            if audio_cursor + BLOCK_FRAMES as i64 > wanted {
                break;
            }
            pcm.fill(0.);
            let gain = project
                .lanes
                .iter()
                .find(|l| l.source == "microphone")
                .map_or(0., |l| if l.muted { 0. } else { l.gain });
            match native
                .audio
                .mix(native.shared.fence, audio_cursor, &mut pcm, 1.)
            {
                Ok(frames) => mic_mix_missing += (BLOCK_FRAMES - frames) as u64,
                Err(producer_native_media::Error::Busy) => mic_mix_contended += 1,
                Err(_) => mic_mix_missing += BLOCK_FRAMES as u64,
            }

            if let Some(input)=&guest {input.host_mic(&mut pcm,origin+audio_cursor as f64/48000.);}
            let cue = if preview { None } else {
                handle.listen.try_lock().ok().and_then(|v| v.clone())
            };
            let mut headphones = [0.;BLOCK_SAMPLES];
            #[cfg(debug_assertions)]
            stems.fill(0,audio_cursor,&mut pcm);
            raw_mic.copy_from_slice(&pcm);
            let mut voices = [0.; 2];
            let microphones = &project.mfm_direction.microphones;
            if direct {
                if let Some(i) = microphones.iter().position(|id| id == "microphone") {
                    voices[i] = director.input(i, &raw_mic, gain);
                }
            }
            rack.channel(&project.channel_fx,"microphone",&mut pcm,cue.as_deref(),&mut headphones);
            mic_delays.process("microphone", &mut pcm, gain == 0.);
            let mut voice_peak = 0.0_f32;
            for sample in &mut pcm {
                microphone_peak = microphone_peak.max(sample.abs());
                *sample = (*sample * gain).clamp(-1., 1.);
                voice_peak = voice_peak.max(sample.abs());
            }
            voice_meter.observe(voice_peak);
            for (source, input) in &mut inputs {
                if project
                    .inputs
                    .get(source)
                    .is_none_or(|b| b.kind != "microphone")
                {
                    continue;
                }
                movie_pcm.fill(0.);
                let gain = project
                    .lanes
                    .iter()
                    .find(|l| &l.source == source)
                    .map_or(0., |l| if l.muted { 0. } else { l.gain });
                let _ = input
                    .audio
                    .mix(input.shared.fence, audio_cursor, &mut movie_pcm, 1.);
                if direct {
                    if let Some(i) = microphones.iter().position(|id| id == source) {
                        voices[i] = director.input(i, &movie_pcm, gain);
                    }
                }
                if !input_peaks.contains_key(source) {
                    input_peaks.insert(source.clone(), 0.);
                }
                rack.channel(&project.channel_fx,source,&mut movie_pcm,cue.as_deref(),&mut headphones);
                mic_delays.process(source, &mut movie_pcm, gain == 0.);
                mix_metered_channel(&mut pcm, &movie_pcm, gain, input_peaks.get_mut(source).unwrap());
            }
            let host_level = if measure_speakers && guest.is_some() {
                crate::speaker_split::rms(&pcm)
            } else {
                0.
            };
            // Retain just this block until the media and DJ mix is complete.
            let mic_bus = if measure_resonance { Some(pcm) } else { None };
            if state.playing {
                for ((source, worker), peak) in [
                    ("movie", movie.as_ref()),
                    ("take", take.as_ref().filter(|_| take_bound)),
                ].into_iter().zip(&mut movie_peaks) {
                    movie_pcm.fill(0.);
                    #[cfg(debug_assertions)]
                    let stem = worker.is_none() && stems.fill(if source == "movie" {1} else {2}, audio_cursor, &mut movie_pcm);
                    #[cfg(not(debug_assertions))]
                    let stem = false;
                    if !stem && worker.is_none() {continue;}
                    let gain = project
                        .lanes
                        .iter()
                        .find(|l| l.source == source)
                        .map_or(1., |l| if l.muted { 0. } else { l.gain });
                    if let Some(worker) = worker {
                        let _ = worker.audio.mix(movie_fence(generation),audio_cursor,&mut movie_pcm,1.);
                    }
                    if seq.players.iter().any(|p| p.source == source && p.envelopes.contains_key(&producer_production_contract::EnvelopeParameter::Gain)) {
                        let start = OutputInstant(Counter(audio_cursor.max(0) as u64 * 1_000_000_000 / 48000));
                        let content = transport.position(start)?;
                        for (i, frame) in movie_pcm.chunks_exact_mut(2).enumerate() {
                            let time = content.checked_add(Time::new(i as i64, 48000)?)?;
                            let level = seq.players.iter().filter(|p| p.source == source)
                                .find_map(|p| p.controls_at(time).ok().flatten()).map_or(0., |c| c.gain as f32);
                            frame[0] *= level;
                            frame[1] *= level;
                        }
                    }
                    rack.channel(&project.channel_fx,source,&mut movie_pcm,cue.as_deref(),&mut headphones);
                    mix_metered_channel(&mut pcm, &movie_pcm, gain, peak);
                }
            }
            let mic_peak = native.shared.mic_peak.load(Ordering::Relaxed) as f32 / 1000. * gain;
            let audio_at = origin + audio_cursor as f64 / 48000.;
            browser_guest_pcm.fill(0.);
            let monkey_on_air = guest.is_none() && handle.monkey.mix(&mut browser_guest_pcm);
            let discord_on_air = discord_slots.iter().any(Option::is_some);
            if discord_on_air {
                crate::discord::mix(&mut browser_guest_pcm, discord_slots.map(|slot| slot.is_some()), audio_at);
            }
            let browser_audio = (monkey_on_air || discord_on_air).then_some(&browser_guest_pcm);
            #[cfg(debug_assertions)]
            let monitor_music = if let Some((track, frame)) = backing.filter(|_| state.playing && !transport.is_paused()) {
                let listen = track.listen && cue.is_none();
                let sample = (transport.unbounded_position(sample_time)?.as_f64() * 48_000.).round() as i64;
                let host_sample = ((sample_time.0.0 as u128 * 48_000 + 500_000_000) / 1_000_000_000) as i64;
                track.mix(frame, sample - (host_sample - audio_cursor), transport.duration,
                    music_contiguous, &mut pcm, listen.then_some(&mut headphones[..])) && listen
            } else { false };
            #[cfg(not(debug_assertions))]
            let monitor_music = false;
            handle.studio_audio.mix_program(&mut pcm, mic_peak, cue.is_some() || monitor_music);
            if let Some(mics) = &mic_bus {
                resonance_meter.observe(voice_peak, mics, &pcm);
            }
            let guest_host = direct.then(|| microphones.iter().position(|id| id == "rtc-guest")).flatten();
            let guest_level = guest.as_ref().map(|input| {
                if let Some(index) = guest_host {
                    movie_pcm.fill(0.);
                    let level = input.mix(&mut movie_pcm, measure_speakers);
                    voices[index] = director.input(index, &movie_pcm, 1.);
                    for (mixed, sample) in pcm.iter_mut().zip(movie_pcm.iter()) {
                        *mixed = (*mixed + sample).clamp(-1., 1.);
                    }
                    level
                } else { input.mix(&mut pcm, measure_speakers) }
            });
            if let Some(samples) = browser_audio {
                for (program, guest) in pcm.iter_mut().zip(samples) {
                    *program = (*program + guest).clamp(-1., 1.);
                }
            }
            if direct { director.observe(voices); }
            if measure_speakers {
                speaker_focus.observe(host_level, guest_level);
            }
            if review_overlay { crate::aic_layout::mix_review(&mut pcm, audio_at); }
            if let Some(item) = &edit_output {
                item.audio(audio_cursor, &mut pcm);
            }
            mix::peak(&mut program_peak,&pcm);
            if let Some(id) = cue.as_deref() {
                handle.studio_audio.listen(if id == "@program" {&pcm} else {&headphones});
            } else if monitor_music {
                handle.studio_audio.listen(&headphones);
            }
            native.audio(&pcm, &raw_mic, audio_at);
            audio_cursor += BLOCK_FRAMES as i64;
        }
        if render_due {
            let start = Instant::now();
            seq.evaluate_into(position, &mut samples)
                .map_err(|_| anyhow!("Frame evaluation failed"))?;
            let live = if preview {
                handle.media.lock().unwrap().clone()
            } else {
                Some(native.shared.clone())
            };
            let mut frames = [
                live.as_ref().and_then(|s| s.frame(0)),
                live.as_ref().and_then(|s| s.frame(1)),
                presentations[0].frame(
                    generation,
                    source_times[2],
                    movie.as_ref().and_then(|m| m.latest()),
                    Instant::now(),
                ),
                presentations[1].frame(
                    generation,
                    take_bound.then_some(source_times[3]).flatten(),
                    take.as_ref()
                        .filter(|_| take_bound)
                        .and_then(|m| m.latest()),
                    Instant::now(),
                ),
                None,
                None,
                None,
                None,
            ];
            let mut active = [false; 8];
            active[..4].copy_from_slice(&source_times.map(|t| t.is_some()));
            for (source, input) in &inputs {
                if let Some(binding) = project.inputs.get(source).filter(|b| b.kind == "camera") {
                    let slot = binding.slot as usize;
                    frames[slot] = input.frame();
                    active[slot] = active_source_time(seq, source, position)?.is_some();
                }
            }
            if preview {
                if let Some(live) = &live {
                    for i in 4..8 {
                        frames[i] = live.extra_frames[i - 4]
                            .try_lock()
                            .ok()
                            .and_then(|f| f.clone());
                    }
                    for (source, binding) in &project.inputs {
                        if binding.kind == "camera" {
                            active[binding.slot as usize] =
                                active_source_time(seq, source, position)?.is_some();
                        }
                    }
                }
            } else {
                for i in 4..8 {
                    if let Ok(mut slot) = native.shared.extra_frames[i - 4].try_lock() {
                        *slot = frames[i].clone();
                    }
                }
            }
            take_frame_ready = frames[3].is_some();
            state.movie_playback.loaded = movie.is_some();
            state.movie_playback.frame_ready = frames[2].is_some();
            if movie.is_some() && source_times[2].is_some() && frames[2].is_none() {
                state.movie_playback.missing_presentations += 1;
            }
            if let Some(f) = &frames[2] {
                if let Ok(mut slot) = native.shared.frames[2].try_lock() {
                    if slot.as_ref().is_none_or(|p| !Arc::ptr_eq(p, f)) {
                        native.shared.counts[2].fetch_add(1, Ordering::Relaxed);
                        *slot = Some(f.clone());
                    }
                }
            }
            let guest_slot = guest.as_ref().and_then(|_| project.rtc_video_slot());
            if let (Some(slot), Some(guest)) = (guest_slot, &guest) {
                frames[slot] = guest.frame();
                active[slot] = true;
            }
            if !preview && guest.is_none() {
                if let Some((slot, frame)) = project.rtc_video_slot().zip(handle.monkey.frame()) {
                    frames[slot] = Some(frame);
                    active[slot] = true;
                }
            }
            if discord_slots.iter().any(Option::is_some) {
                for (slot, frame) in discord_slots.into_iter().zip(crate::discord::frames(host)) {
                    if let Some(slot) = slot {
                        if frame.is_some() {
                            frames[slot] = frame;
                            active[slot] = true;
                        }
                    }
                }
            }
            if editor && (visuals.at(position).has_guest_slot(0) || visuals.at(position).has_guest_slot(1)) {
                if let Some(slot) = project.rtc_video_slot() {
                    frames[slot] = handle.rtc_feed.try_lock().ok().and_then(|feed| feed.as_ref().and_then(|guest| guest.frame()));
                    active[slot] = true;
                }
            }
            #[cfg(debug_assertions)]
            let monitored = if rehearsal.is_empty() { [false; 8] }
                else { handle.monitor_taps.rehearsal_slots(&project) };
            #[cfg(debug_assertions)]
            for (slot, worker, duration) in &rehearsal {
                if frames[*slot].is_none() && (active[*slot] || monitored[*slot]) {
                    let elapsed = host - origin;
                    worker.request(elapsed.rem_euclid(*duration), 1 + (elapsed / duration) as u64);
                    frames[*slot] = worker.latest().map(|picture| picture.frame);
                }
            }
            if !preview && !editor { handle.monitor_taps.sample(&project, &frames); }
            (state.set_motion_position, state.set_motion_playing) =
                set_motion.sample(host, position.as_f64(), state.playing);
            let chart_target = if handle.ipo_line_chart.load(Ordering::Relaxed) { 1. } else { 0. };
            let delta = (host - chart_tick).max(0.) as f32;
            let speaker_share = if preview {
                f32::from_bits(handle.speaker_share.load(Ordering::Relaxed))
            } else if measure_speakers {
                let share = speaker_focus.advance(delta);
                handle.speaker_share.store(share.to_bits(), Ordering::Relaxed);
                share
            } else {
                speaker_focus = crate::speaker_split::Focus::default();
                let center = crate::speaker_split::CENTER;
                handle.speaker_share.store(center.to_bits(), Ordering::Relaxed);
                center
            };
            let step = (delta / 0.85).min(1.);
            chart_tick = host;
            chart_mix += (chart_target - chart_mix).clamp(-step, step);
            let headline_target = f32::from(project.production.sets.get(&project.scene)
                .is_some_and(crate::headline::visible));
            let step = (delta / 0.20).min(1.);
            headline_opacity += (headline_target - headline_opacity).clamp(-step, step);
            let host_zoom = f32::from_bits(handle.host_zoom.load(Ordering::Relaxed));
            let screen_zoom = f32::from_bits(handle.screen_zoom.load(Ordering::Relaxed));
            let screen_pan = handle.screen_pan();
            let quiz_answer = handle.quiz_answer.load(Ordering::Relaxed) as f32;
            let camera_wave = handle.camera_border_wave.load(Ordering::Relaxed);
            if layout_blend.as_ref().is_some_and(|b| b.phase(host) >= 1.) {
                layout_blend = None;
            }
            let phase = reversible_layout.as_ref().map(|blend| blend.phase(host));
            if reversible_layout.as_ref().zip(phase).is_some_and(|(blend, phase)| blend.done(phase)) {
                reversible_layout = None;
            }
            state.active_host_shot = if eligible { director.selected } else { None };
            let directed_visuals = state.active_host_shot.and_then(|i| visuals.host_shots[i].as_ref());
            let frame_visuals = reversible_layout.as_ref().map(|blend| &blend.visuals)
                .or(directed_visuals).unwrap_or_else(|| visuals.at(position));
            let scene = frame_visuals.motion_scene.as_ref().filter(|_| edit_output.is_none());
            let mic_enabled = !preview && scene.is_some() && project.lanes.iter()
                .any(|l| l.source == "microphone" && !l.muted && l.gain > 0.);
            let voice = voice_meter.advance(scene, delta, mic_enabled);
            let resonance_audio: [f32; 4] = resonance_meter.levels(
                !preview && edit_output.is_none() && frame_visuals.resonance.is_some(),
            );
            let stage=frame_visuals.resonance.filter(|_|edit_output.is_none()).map(|base|{
                use std::hash::{Hash,Hasher};
                let mut shot=std::collections::hash_map::DefaultHasher::new();
                frame_visuals.pair.landscape.hash(&mut shot);
                project.playing_segment.hash(&mut shot);
                let present=project.guest_video_slots().into_iter().flatten().any(|i|frames[i].is_some());
                stage_director.frame(stage_controls.unwrap_or(base),delta,resonance_audio,
                    handle.stage_pulse.load(Ordering::Relaxed),shot.finish(),present).on_transport(state.set_motion_position)
            });
            state.motion_response = stage.map_or(voice, |s|s.response());
            let live_time = (host - origin).max(0.);
            frame_visuals.update_cue_readiness(&project.scene, &frames, active, &mut state.cue_media_status);
            let mfm = project.scene == "my-first-million";
            if mfm {
                if let Ok(current) = handle.framing.try_read() {
                    if !Arc::ptr_eq(&framing, &current) { framing = current.clone(); }
                }
            }
            if let Ok(current) = handle.camera_framing.try_read() {
                if !Arc::ptr_eq(&camera_framing, &current) { camera_framing = current.clone(); }
            }
            let music = handle.studio_audio.dj_visual.bands();
            let mut dj_title = None;
            if !preview { transforms.begin(&handle.live_sources, &project.active_scene, revision); }
            let live_layers = !preview && edit_output.is_none();
            let input_grades = live_layers.then(|| transforms.input_grades(&project));
            let previous_position = scene_mix.as_mut()
                .filter(|mix| live_layers && mix.active(host, revision))
                .and_then(|mix| mix.evaluate(sample_time));
            if previous_position.is_none() { scene_mix = None; }
            if let Some(mix) = &mut scene_mix {
                mix.edits.begin(&handle.live_sources, &mix.project.active_scene, mix.previous);
                mix.output.dj_title = None;
            }
            let camera_track = editorial_clock.as_ref().map(|clock| &clock.cameras)
                .or_else(|| (live_layers && project.rendering_show).then_some(&cue_track.cameras));
            let progress = reversible_layout.as_ref().map(|b| b.graph_progress(host))
                .or_else(|| layout_blend.as_ref().map(|b| b.phase(host))).unwrap_or(1.);
            let motion_time = frame_visuals.motion_badge.as_ref()
                .and_then(|t| t.geometry_seconds(state.set_motion_position)).unwrap_or(state.set_motion_position);
            let (camera, sampled) = set_camera.sample(&project, &frame_visuals.pair, revision, host,
                live_time, motion_time, progress, camera_track, position.as_f64(),
                live_layers.then_some(&handle.camera_preview));
            state.sampled_camera = sampled.map(|pose| (revision, pose));
            let (stage_look, timed_stage) = stage_frame.sample(&project, &frame_visuals.pair, revision, host,
                camera_track, position.as_f64(), live_layers.then_some(&handle.stage_preview));
            state.sampled_stage = timed_stage.map(|look| (revision, look));
            // Keep all operator framing, fallback guests, envelopes, grades
            // and terminal graph uniforms on the same path for both sides.
            let paint = |i: usize, size: OutputSize, frames: &[Option<Arc<Frame>>; 8],
                         project: &RoomProject, plan: &Plan, frame_visuals: &crate::visuals::Visuals,
                         samples: &[Option<producer_production_core::compile::Sample>], position: Time,
                         motion_position: f64, blend: Option<&crate::visuals::LayoutBlend>,
                         graph_progress: Option<f32>, headline_opacity: f32, camera: Option<model::SetCamera>,
                         stage_look: Option<model::StageLook>,
                         stack: &crate::live_sources::Stack, transforms: &mut crate::live_sources::FrameEdits,
                         layers: &mut Vec<platform::Draw>, dj_title: &mut Option<Arc<platform::TextCache>>| {
                let layout = frame_visuals.pair.ids()[i];
                let seq = &plan.sequences["main"];
                let mfm = project.scene == "my-first-million";
                let camera_zoom = camera_framing.get(&project.scene).and_then(|layouts| layouts.get(&frame_visuals.pair.vertical));
                let resting_layouts = project.production.sets.get(&project.scene)
                    .map(|set| &set.reversible_layout_transitions);
                frame_visuals.draw_transition(
                    plan,
                    samples,
                    i,
                    size,
                    frames,
                    active,
                    host - origin,
                    position.as_f64(),
                    motion_position,
                    camera_wave,
                    layers,
                    blend.map(|b|(b,b.phase(host))),
                    graph_progress,
                    speaker_share,
                    if mfm { framing.get(layout).copied().unwrap_or([100; 3]) } else { [100; 3] },
                    camera_zoom, cue_visibility.get(&project.scene), live_layers.then_some(&mut *transforms),
                    camera, stage_look,
                );
                if live_layers && project.scene == "room-scene" && project.mounted_set.is_none() && !project.rendering_show {
                    stack.compose(i, size, frames, &active, transforms, layers);
                }
                for draw in layers.iter_mut().filter(|d| d.kind == 5) {
                    draw.opacity = headline_opacity * headline_opacity * (3. - 2. * headline_opacity);
                    draw.surface[0] = quiz_answer;
                    draw.surface[3] = host_zoom;
                    draw.surface[2] = chart_mix;
                    draw.surface[1] = screen_zoom;
                    // Terminal graph draws carry uniform values in place of texture coordinates.
                    draw.uv[..2].copy_from_slice(&screen_pan);
                    draw.material=music;
                    #[cfg(debug_assertions)]
                    if let Some((track, first)) = backing {
                        if track.frame(project) == Some(first) {
                            draw.color_to[3] = (first + 1) as f32;
                            draw.accent[2] = position.as_f64() as f32;
                        }
                    }
                }
                let suppress_guest_fallback = resting_layouts.is_some_and(|layouts|
                    layouts.values().any(|target| target == layout));
                if let Some(slot) = guest_slot.filter(|_| !frame_visuals.places_guest && !suppress_guest_fallback) {
                    let height = 0.8 * size.width as f32 * 9. / (16. * size.height as f32);
                    let mut draw = platform::Draw::solid([0.1,(1.-height)/2.,0.8,height],[1.;4]);
                    draw.metrics = [0.,0.8*size.width as f32,height*size.height as f32,0.];
                    draw.kind = 1;
                    draw.reserved = 1; // Fit the decoded guest inside this program slot.
                    draw.source = slot as u32;
                    if let Some(frame) = frames[slot].as_ref().filter(|_| live_layers) {
                        // The normal fallback is fit in Metal. Resolve the same
                        // box here so a guest can also be cropped or stretched.
                        draw.reserved = 0;
                        crate::visuals::fit_source(&mut draw, Some(producer_production_contract::Fit::Contain), frame.width, frame.height, size);
                        transforms.apply(i, size, &frame_visuals.guest_path[i], frame.width as f32 / frame.height.max(1) as f32, &mut draw);
                    }
                    layers.push(draw);
                }
                for (slot, source) in [(2, "movie"), (3, "take")] {
                    if let Some(clip) = seq.players.iter().filter(|p| p.source == source && !p.envelopes.is_empty())
                        .find_map(|p| p.controls_at(position).ok().flatten()) {
                        for draw in layers.iter_mut().filter(|d| d.kind == 1 && d.source == slot) {
                            draw.opacity *= clip.opacity as f32;
                            let [r, g, b] = clip.color_gain;
                            draw.clip_grade = [(r-1.) as f32, (g-1.) as f32, (b-1.) as f32, (clip.saturation-1.) as f32];
                        }
                    }
                }
                if dj_title.is_none() && layers.iter().any(|d|d.kind==2 && d.source==u32::MAX){
                    *dj_title=handle.studio_audio.dj_visual.label();
                }
                if review_overlay {
                    if let Some(panel) = crate::aic_layout::review_panel(project, layout) {
                        let (w, h) = (size.width as f64, size.height as f64);
                        let rect = [(panel.x/w) as f32, (panel.y/h) as f32, (panel.width/w) as f32, (panel.height/h) as f32];
                        let mut overlay = platform::Draw::solid(rect, [0.02, 0.025, 0.03, 0.78]);
                        overlay.kind = 6; // Transient post over the final composed grid.
                        overlay.metrics = [8., panel.width as f32, panel.height as f32, 0.];
                        layers.push(overlay);
                    }
                }
            };
            let audience_member = if edit_output.is_none() { handle.audience.texture(&project.scene) } else { None };
            for (i, size) in [project.canvas.landscape, project.canvas.vertical].into_iter().enumerate() {
                if let (Some(old), Some(at)) = (&mut scene_mix, previous_position) {
                    let motion = old.motion.sample(host, at.as_f64(), !old.transport.is_paused()).0;
                    paint(i, size, &frames, &old.project, &old.plan, &old.output.visuals, &old.samples,
                        at, motion, old.layout.as_ref(), old.reversible.as_ref().map(|b| b.graph_progress(host)),
                        old.opacity, old.project.set_camera_override(&old.project.scene, &old.output.visuals.pair),
                        old.project.stage_look(&old.project.scene, &old.output.visuals.pair),
                        &old.stack, &mut old.edits, &mut old.output.draws[i], &mut old.output.dj_title);
                }
                paint(i, size, &frames, &project, &plan, frame_visuals, &samples,
                    position, state.set_motion_position, layout_blend.as_ref(),
                    reversible_layout.as_ref().map(|b| b.graph_progress(host)), headline_opacity, camera, stage_look,
                    &stack, &mut transforms, &mut draws[i], &mut dj_title);
                take_draws[i] = draws[i]
                    .iter()
                    .filter(|d| d.kind == 1 && d.source == 3)
                    .count();
                if let Some(item) = &edit_output {
                    item.picture(i, size, &mut frames, &mut draws[i]);
                    dj_title = None;
                }
                if program_clock.is_some() { continue; }
                if native.target.render_world(
                    i,
                    size.width,
                    size.height,
                    &draws[i],
                    &frames,
                    &frame_visuals.text,
                    dj_title.as_deref(),
                    input_grades.as_ref(),
                    host,
                    revision,
                    scene_mix.as_ref().map(|old| &old.output),
                    frame_visuals.motion_badge.as_ref().filter(|_| edit_output.is_none()).map(|t| (t,state.set_motion_position)),
                    scene.map(|scene| crate::render_graph::procedural::Sample {
                        scene, live: live_time, timeline: state.set_motion_position, voice,
                    }).map(crate::platform::World::Undertow).or_else(||stage.map(crate::platform::World::Resonance)),
                    audience_member.as_deref(),
                ) {
                    state.render_frames += 1;
                } else {
                    state.refused_frames += 1;
                }
            }
            if !preview { transforms.publish(&handle.live_sources); }
            if let Some(clock) = &program_clock {
                let (sent,refused) = clock.publish(crate::program_clock::Scene {
                    audience_member,
                    live_time, voice, resonance:stage,
                    set_time: edit_output.is_none().then_some(state.set_motion_position),
                    outgoing: scene_mix.as_ref().map(|old| old.output.clone()),
                    frames, draws: draws.clone(), dj_title, input_grades, sizes:[project.canvas.landscape,project.canvas.vertical],
                    visuals:frame_visuals.clone(), revision, guest_slot:guest_slot.filter(|_| edit_output.is_none()),
                });
                state.render_frames += sent;
                state.refused_frames += refused;
            }
            if !preview && project.rendering_show {
                if let Ok(mut slot) = handle.show_frame.try_lock() {
                    *slot = Some((revision, state.position));
                }
                if let Ok(mut latest) = stats.try_lock() {
                    latest.clock_revision = revision;
                    latest.sampled_camera = state.sampled_camera;
                    latest.sampled_stage = state.sampled_stage;
                    latest.position = state.position;
                    latest.playing = state.playing;
                    latest.finished_show_revision = state.finished_show_revision;
                }
            }
            frame_times[times_index] = start.elapsed().as_secs_f64() * 1000.;
            times_index = (times_index + 1) % frame_times.len();
            times_len = (times_len + 1).min(frame_times.len());
            // Keep a fixed output cadence. Resetting after work adds submission
            // time to every frame and turns a nominal 30 fps into ~27 fps.
            // Skip missed deadlines instead of rendering a catch-up burst.
            let finished = Instant::now();
            next_render += render_interval;
            if next_render <= finished {
                state.skipped_render_deadlines += 1 + (finished.duration_since(next_render).as_nanos() / render_interval.as_nanos()) as u64;
                let remainder =
                    finished.duration_since(next_render).as_nanos() % render_interval.as_nanos();
                next_render = finished + render_interval - Duration::from_nanos(remainder as u64);
            }
            #[cfg(debug_assertions)]
            if let Some(trace) = native.shared.frame_trace.as_ref().filter(|_| !preview && program_clock.is_none()) {
                trace.tick(platform::frame_trace::Tick {
                    pts: host, revision, position: state.position,
                    motion: state.set_motion_position, camera: sampled.or(camera),
                    skipped: state.skipped_render_deadlines, refused: state.refused_frames,
                    cpu_ms: finished.duration_since(start).as_secs_f64() * 1000.,
                    playing: project.rendering_show && state.playing && position < transport.duration,
                    show: project.playing_segment.as_ref().map(|pair| pair.0.clone()),
                });
            }
        }
        if last_snapshot.elapsed() >= Duration::from_millis(100) {
            input_peaks.retain(|source, _| inputs.contains_key(source));
            state.program_peak = std::mem::take(&mut program_peak);
            state.mixer_peaks.clone_from(&input_peaks);
            for peak in input_peaks.values_mut() {
                *peak = 0.;
            }
            state.mixer_peaks.insert("microphone".into(), std::mem::take(&mut microphone_peak));
            for (source, peak) in ["movie", "take"].into_iter().zip(&mut movie_peaks) {
                state.mixer_peaks.insert(source.into(), std::mem::take(peak));
            }
            // Sample the video draws actually included in each composition at
            // diagnostics cadence. A live input counter alone cannot show this.
            state.video_draw_slot_masks = std::array::from_fn(|i| draws[i].iter()
                .filter(|draw| draw.kind == 1 && draw.source < 8)
                .fold(0, |mask, draw| mask | (1 << draw.source)));
            state.input_status.clear();
            for (source, input) in &inputs {
                let mic = project
                    .inputs
                    .get(source)
                    .is_some_and(|b| b.kind == "microphone");
                state.input_status.insert(
                    source.clone(),
                    InputStatus {
                        frames: if mic {
                            input.shared.audio_frames.load(Ordering::Relaxed)
                        } else {
                            input.shared.count.load(Ordering::Relaxed)
                        },
                        peak: input.shared.mic_peak.load(Ordering::Relaxed) as f32 / 1000.,
                        age_ms: captured_frame_age_ms(input.frame().map(|f| f.at)),
                        dropped: input.shared.audio_dropped.load(Ordering::Relaxed),
                        message: input
                            .shared
                            .status
                            .try_lock()
                            .map(|s| s.clone())
                            .unwrap_or_default(),
                    },
                );
            }
            for i in 0..3 {
                state.source_frames[i] = native.shared.counts[i].load(Ordering::Relaxed);
                state.frame_age_ms[i] = captured_frame_age_ms(native.shared.frame(i).map(|f| f.at));
            }
            for i in 0..2 {
                state.output_frames[i] = native.shared.counts[i + 3].load(Ordering::Relaxed);
            }
            state.audio_frames = native.shared.audio_frames.load(Ordering::Relaxed);
            state.audio_dropped = native.shared.audio_dropped.load(Ordering::Relaxed);
            state.audio_diagnostics = native.shared.audio_diagnostics();
            state.audio_diagnostics.mix_contended_blocks = mic_mix_contended;
            state.audio_diagnostics.mix_missing_frames = mic_mix_missing;
            state.audio_diagnostics.clock_skipped_frames = clock_skipped;
            state.microphone_peak = native.shared.mic_peak.load(Ordering::Relaxed) as f32 / 1000.;
            state.microphone_ready = native.shared.mic_ready();
            if let Some(movie) = &movie {
                let f = movie.latest();
                state.movie_playback.requested = source_times[2].unwrap_or(-1.);
                state.movie_playback.decoded_at = f.as_ref().map_or(-1., |f| f.at);
                state.movie_playback.decode_age_ms = f
                    .as_ref()
                    .map_or(-1., |f| f.published.elapsed().as_secs_f64() * 1000.);
                state.movie_playback.decoded_frames = movie.decoded.load(Ordering::Relaxed);
                state.movie_playback.decode_misses = movie.missed.load(Ordering::Relaxed);
            }
            if let Some(take) = &take {
                state.take_playback["decodedFrames"] = take.decoded.load(Ordering::Relaxed).into();
                state.take_playback["frameReady"] = take_frame_ready.into();
                state.take_playback["draws"] = serde_json::json!(take_draws);
                state.take_playback["generation"] = generation.into();
                if let Ok(error) = take.error.try_lock() {
                    state.take_playback["error"] = serde_json::json!(*error);
                }
            }
            state.take = native.shared.recorder.snapshot();
            if let Some(e) = &state.take.error {
                state.error = Some(e.clone());
            }
            state.captured_camera_id = native.captured_camera_id();
            state.native_status = std::array::from_fn(|i| native.shared.status([0, 1, 3, 8, 9][i]));
            if times_len > 0 {
                let mut sorted = frame_times[..times_len].to_vec();
                sorted.sort_by(f64::total_cmp);
                state.cpu_p99_ms = sorted[(sorted.len() * 99 / 100).min(sorted.len() - 1)];
            }
            if let Ok(mut dest) = stats.try_lock() {
                *dest = state.clone();
            }
            last_snapshot = Instant::now();
        }
        // Wake for whichever comes first. A fixed audio poll alone can
        // shift a 30 Hz video sample by almost five milliseconds.
        let poll = Duration::from_millis(5).saturating_sub(tick.elapsed());
        let wait = poll.min(next_render.saturating_duration_since(Instant::now()));
        if !wait.is_zero() {
            std::thread::sleep(wait);
        }
    }
    for (_, input) in inputs {
        let _ = retire_tx.send(input);
    }
    drop(retire_tx);
    if recording {
        native.stop_record();
    }
    let deadline = Instant::now() + Duration::from_secs(4);
    while native.shared.recorder.snapshot().busy() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}
/// A show can author camera timing but let an operator fill a role with a
/// different studio input. Only supply missing video timing for that role.
/// Explicit cuts (including gaps) and the sequence's audio remain authoritative.
fn video_source_time(
    project: &RoomProject,
    sequence: &producer_production_core::compile::SequencePlan,
    source: &str,
    position: Time,
    follows_role: bool,
) -> Result<Option<f64>> {
    use producer_production_contract::Source;
    let authored = active_source_time(sequence, source, position)?;
    if authored.is_some() || !follows_role || !project.rendering_show
        || sequence.players.iter().any(|p| p.source == source)
    {
        return Ok(authored);
    }
    Ok(match project.production.sources.get(source) {
        Some(Source::Live { .. }) => Some(0.),
        Some(Source::Player { asset }) => project.production.assets.get(asset)
            .and_then(|a| a.available.as_ref())
            .filter(|range| range.duration.as_f64() > 0.)
            .map(|range| range.start.as_f64() + position.as_f64().rem_euclid(range.duration.as_f64())),
        _ => None,
    })
}

fn active_source_time(
    sequence: &producer_production_core::compile::SequencePlan,
    source: &str,
    position: Time,
) -> Result<Option<f64>> {
    for player in sequence.players.iter().filter(|p| p.source == source) {
        let time = player.media_seconds(position).map_err(|_| {
            anyhow!("Source time mapping failed for {source}; not a disconnected source")
        })?;
        if time.is_some() {
            return Ok(time);
        }
    }
    Ok(None)
}

#[cfg(test)]
mod playback_tests {
    use super::*;

    #[test]
    fn desk_save_waits_for_a_pause_but_bounds_continuous_switches() {
        let mut save = DeskSave::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        assert!(!save.due(at(5_000)));
        save.changed(start);
        save.changed(at(220));
        assert!(!save.due(at(459)));
        assert!(save.due(at(460)));
        for ms in (300..1_000).step_by(60) {
            save.changed(at(ms));
        }
        assert!(!save.due(at(999)));
        assert!(save.due(at(1_000)));
        save.retry(at(1_000));
        save.changed(at(1_100));
        assert!(!save.due(at(5_999)));
        assert!(save.due(at(6_000)));
    }

    #[test]
    fn guest_video_follows_the_selected_input_without_filling_authored_gaps() -> Result<()> {
        let mut room = RoomProject::demo();
        room.enter_segment("native-show", "teaching")?;
        let program = room.live_set()?;
        let plan = program.compile()?;
        let mut seq = (*plan.sequences["main"]).clone();
        let movie = |seq: &producer_production_core::compile::SequencePlan, at| video_source_time(&program, seq, "movie", Time::seconds(at), true);
        assert!(seq.players.iter().any(|p| p.source == "movie"));
        assert_eq!(movie(&seq, 30)?, None, "End of the authored insert stays clear");
        seq.players.retain(|p| p.source != "movie" && p.source != "screen");
        assert_eq!(movie(&seq, 2)?, Some(2.));
        assert_eq!(movie(&seq, 14)?, Some(2.), "Loop the 12 second studio clip");
        assert_eq!(video_source_time(&program, &seq, "screen", Time::ZERO, true)?, Some(0.));
        assert_eq!(video_source_time(&program, &seq, "movie", Time::ZERO, false)?, None);
        assert_eq!(video_source_time(&room, &seq, "movie", Time::ZERO, true)?, None);
        assert_eq!(active_source_time(&seq, "movie", Time::seconds(2))?, None);
        Ok(())
    }

    #[test]
    fn camera_frame_age_distinguishes_fresh_stale_and_missing_frames() {
        let now = platform::host_time();
        assert_eq!(captured_frame_age_ms(Some(now + 1.)), 0.);
        assert!(captured_frame_age_ms(Some(now - 2.)) >= 2000.);
        assert_eq!(captured_frame_age_ms(None), -1.);
        assert_eq!(captured_frame_age_ms(Some(f64::NAN)), -1.);
    }

    #[test]
    fn restored_set_camera_demand_matches_both_program_layouts() -> Result<()> {
        use std::collections::BTreeMap;
        let mut room = RoomProject::demo();
        let mut set = crate::studio_presets::classic()?.set;
        let pair = SetLayoutPair { landscape: "landscape".into(), vertical: "vertical".into() };
        let host = "camera";
        let second = "camera-2";
        // Saved portrait and landscape layouts can bind different studio inputs.
        fn replace(node: &mut producer_production_contract::Node, from: &str, to: &str) {
            if let producer_production_contract::Content::Source { source, .. } = &mut node.content {
                if source == from { *source = to.into(); }
            }
            for child in &mut node.children { replace(child, from, to); }
        }
        replace(&mut set.layouts.get_mut("vertical").unwrap().root, host, second);
        room.production.sets.insert("classic".into(), set);
        room.mount_set(Some("classic".into()), Some(pair.clone()))?;
        let mut lane = room.lanes.iter().find(|l| l.source == host).unwrap().clone();
        lane.source = second.into();
        room.lanes.push(lane);
        room.inputs.insert(second.into(), model::InputBinding { kind:"camera".into(), device:"external".into(), slot:4 });
        let expected = BTreeMap::from([(host.into(), String::new()), (second.into(), "external".into())]);
        assert_eq!(program_camera_bindings(&room, &pair), expected);
        let opening = SetLayoutPair { landscape:"opening-landscape".into(), vertical:"opening-vertical".into() };
        assert!(program_camera_bindings(&room, &opening).is_empty());
        room.lanes.retain(|l| l.source != second);
        assert_eq!(program_camera_bindings(&room, &pair).len(), 1);
        room.mount_set(None, None)?;
        assert!(program_camera_bindings(&room, &pair).is_empty());
        Ok(())
    }

    #[test]
    fn authored_take_confirms_both_native_outputs_and_recovers_from_a_missing_orientation() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut room = RoomProject::demo();
        let id = "pair-proof";
        let looks: Vec<_> = ["first","second"].iter().map(|name| serde_json::json!({
            "id":name,"layers":[{"id":"back","content":{"kind":"group"},
            "landscape":[0,0,1,1],"vertical":[0,0,1,1]}]
        })).collect();
        let design = serde_json::json!({"op":"authorSet","id":id,"looks":looks});
        crate::authored_set::prepare(&room, design)?.install(&mut room)?;
        let pair = |name: &str| SetLayoutPair {landscape:format!("{name}-landscape"),vertical:format!("{name}-vertical")};
        persist(root.path(), &room)?;
        let handle = start(root.path().to_path_buf(), false)?;
        struct Worker(Arc<Handle>);
        impl Drop for Worker {
            fn drop(&mut self) {
                self.0.closed.store(true, Ordering::Release);
                let deadline = Instant::now() + Duration::from_secs(5);
                while !self.0.done.load(Ordering::Acquire) && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        }
        let _worker = Worker(handle.clone());
        let request = |name: &str| RoomCommand::SetMount {id:Some(id.into()),layout:Some(pair(name))};
        let initial = handle.request(request("first"))?;
        anyhow::ensure!(initial["ok"] == true, "{initial}");
        let receipt = &initial["state"]["authoredPairReceipt"];
        assert_eq!(receipt["sourceHash"], room.authored_designs[id].verified_revision(id, &room.production.sets[id])?);
        assert!(receipt["firstFrameAt"]["landscape"].as_f64().unwrap() > 0.);
        assert!(receipt["firstFrameAt"]["vertical"].as_f64().unwrap() > 0.);
        let revision = receipt["programRevision"].as_u64().unwrap();
        let media = handle.media.lock().unwrap().clone().unwrap();
        let vertical = media.frames[4].lock().unwrap();
        let other = handle.clone();
        let request = request("second");
        let rejected = std::thread::spawn(move || other.request(request));
        // Hold just the vertical monitor callback until adoption and rollback have both run.
        for wanted in ["second","first"] {
            let deadline = Instant::now() + Duration::from_secs(8);
            while handle.program.lock().unwrap().output_layout_pair() != pair(wanted) {
                anyhow::ensure!(Instant::now() < deadline, "Missing program transition to {wanted}");
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        drop(vertical);
        let rejected = rejected.join().unwrap()?;
        assert_eq!(rejected["ok"], false);
        assert!(rejected["error"].as_str().unwrap().contains("restored previous program"));
        let stored:RoomProject = serde_json::from_slice(&fs::read(root.path().join("room.json"))?)?;
        assert_eq!(stored.mounted_layout, Some(pair("first")));
        let snapshot = handle.snapshot();
        assert!(snapshot.authored_pair_receipt.is_none());
        assert_eq!(snapshot.program_revision, revision + 2);
        assert!(completed_pair(&handle, snapshot.program_revision).is_ok());
        Ok(())
    }

    #[test]
    fn flythrough_holds_the_displayed_frame_and_resumes_independently_of_transport() {
        let mut clock = SetMotionClock::default();
        assert_eq!(clock.sample(10., 7., true), (7., true));
        clock.set_playing(false, 10.05, 7., true);
        // The program timeline can wrap while the billboard is held.
        assert_eq!(clock.sample(40., 1., true), (7., false));
        clock.set_playing(false, 40., 7., true);
        clock.set_playing(true, 50., 7., false);
        assert_eq!(clock.sample(50., 1., false), (7., true));
        clock.set_playing(true, 51., 8., false);
        assert_eq!(clock.sample(52., 1., false), (9., true));
        clock.set_playing(false, 52.02, 9., false);
        assert_eq!(clock.sample(55., 1., false), (9., false));
    }

    #[test]
    fn native_republish_at_audio_sample_position_survives_nanosecond_clock() {
        let start = OutputInstant(Counter(0));
        let mut transport = Transport::new(model::time(30.).unwrap(), start)
            .unwrap()
            .with_host_timebase(48000)
            .unwrap();
        transport.seek(Time::new(1, 48000).unwrap(), start).unwrap();
        transport.play(start).unwrap();
        for ns in [1, 1001, 33333333, 987654321, 1_234_567_891] {
            let host = OutputInstant(Counter(ns));
            let at = transport.position(host).unwrap();
            transport.seek(at, host).unwrap();
            transport.pause("operator", host).unwrap();
            transport.resume("operator", host).unwrap();
            transport.play(host).unwrap();
        }
    }
    #[test]
    fn stale_terminal_progress_cannot_clear_a_new_recording_or_replace_its_head() {
        let mut current = crate::recording::Progress {
            session: 2,
            phase: "starting".into(),
            ..Default::default()
        };
        let mut recording = true;
        for phase in ["saved", "failed"] {
            merge_recording_progress(
                &mut current,
                &mut recording,
                &crate::recording::Progress {
                    session: 1,
                    phase: phase.into(),
                    ..Default::default()
                },
            );
            assert!(recording);
            assert_eq!(current.session, 2);
            assert_eq!(current.phase, "starting");
        }
        merge_recording_progress(
            &mut current,
            &mut recording,
            &crate::recording::Progress {
                session: 2,
                phase: "failed".into(),
                ..Default::default()
            },
        );
        assert!(!recording);
        assert_eq!(current.phase, "failed");
    }

    #[test]
    fn later_cut_resolves_its_source_time_without_holding_across_the_gap() {
        let mut room = RoomProject::demo();
        room.bind_take(
            &"a".repeat(64),
            producer_production_contract::Range {
                start: model::time(0.3).unwrap(),
                duration: model::time(10.).unwrap(),
            },
            Some((0., 1., 1.)),
        )
        .unwrap();
        let sequence = room.production.sequences.get_mut("main").unwrap();
        let mut cut = sequence.placements.last().unwrap().clone();
        cut.id = "take-cut-2".into();
        cut.range.start = Time::seconds(6);
        cut.source_in = Time::seconds(3);
        sequence.placements.push(cut);
        let plan = room.compile().unwrap();
        let sequence = &plan.sequences["main"];
        for (position, expected) in [
            (0., Some(1.)),
            (1., None),
            (5., None),
            (6.2, Some(3.2)),
            (7., None),
        ] {
            assert_eq!(
                active_source_time(sequence, "take", model::time(position).unwrap()).unwrap(),
                expected,
            );
        }
    }
}
