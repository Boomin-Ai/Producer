// The studio browser owns a reference while Chromium can call back. Each studio owns a
// separate session, including its on-air permission and its short audio queue.
use crate::platform::{self, Frame};
use std::{
    collections::VecDeque,
    ffi::{c_char, c_void},
    ptr::NonNull,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub enum Phase {
    #[default]
    Closed,
    LobbyLoading,
    Ready,
    Starting,
    Leaving,
    Waiting,
    Preview,
    Taking,
    OnAir,
    Skipping,
    SkipFailed,
    NoPicture,
    CameraOff,
    Unavailable,
}

#[repr(i32)]
#[derive(Clone, Copy, PartialEq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    Take = 1,
    Off = 2,
    Next = 3,
    Start = 4,
    Quit = 5,
}

#[derive(Default)]
struct Media {
    phase: Phase,
    id: u32,
    pulse: Option<Instant>,
    frame: Option<Arc<Frame>>,
    changed: Option<Instant>,
    audio: VecDeque<i16>,
    heard: Option<Instant>,
    program_muted: bool,
}
impl Media {
    fn reset(&mut self, phase: Phase, id: u32) {
        if self.id != id {
            self.program_muted = false;
        }
        self.phase = phase;
        self.id = id;
        self.changed = Some(Instant::now());
        self.frame = None;
        self.heard = None;
        self.audio.clear();
        self.pulse = Some(Instant::now());
    }
    fn fresh(&self) -> bool {
        self.pulse
            .is_some_and(|t| t.elapsed() < Duration::from_secs(2))
    }
    fn receiving(&self, id: u32) -> bool {
        self.id == id
            && id != 0
            && self.fresh()
            && matches!(self.phase, Phase::Taking | Phase::OnAir)
    }

    fn set_program_muted(&mut self, id: u32, muted: bool) {
        if self.receiving(id) && self.program_muted != muted {
            self.program_muted = muted;
            self.audio.clear();
        }
    }
}
#[derive(Default)]
pub struct Session(Mutex<Media>);

#[cfg(windows)]
#[path="monkey_windows.rs"]
mod windows;
#[cfg(windows)]
pub use windows::{nr_browser_collapse,nr_chromium_guest_monitor_enabled,nr_chromium_set_guest_monitor};
#[cfg(windows)]
use windows::*;
#[cfg(not(windows))]
extern "C" {
    fn nr_monkey_open(context: *const c_void, script: *const c_char, monkey: bool);
    fn nr_browser_end(context: *const c_void);
    pub fn nr_browser_collapse();
    pub fn nr_chromium_guest_monitor_enabled() -> bool;
    pub fn nr_chromium_set_guest_monitor(enabled: bool);
    fn nr_browser_visible(context: *const c_void) -> bool;
    fn nr_monkey_action(context: *const c_void, action: i32, id: u32);
    fn nr_monkey_remembered() -> bool;
    fn nr_monkey_close(context: *const c_void);
}
impl Session {
    #[cfg(windows)]
    pub(crate) fn open_discord(self:&Arc<Self>)->anyhow::Result<()>{windows::open_discord(self)}
    pub fn remembered(&self) -> bool {
        unsafe { nr_monkey_remembered() }
    }
    pub fn open(self: &Arc<Self>) {
        self.open_browser(true);
    }
    pub fn open_browser(self: &Arc<Self>, monkey: bool) {
        unsafe {
            nr_monkey_open(
                Arc::into_raw(self.clone()).cast(),
                concat!(include_str!("../native/monkey.js"), "\0")
                    .as_ptr()
                    .cast(),
                monkey,
            );
        }
    }
    pub fn browser_visible(&self) -> bool {
        unsafe { nr_browser_visible((self as *const Self).cast()) }
    }
    pub fn end_browser(&self) {
        unsafe { nr_browser_end((self as *const Self).cast()); }
    }
    pub fn close(&self) {
        if self.status().0 == Phase::Closed {
            return;
        }
        self.0.lock().unwrap().reset(Phase::Closed, 0);
        unsafe {
            nr_monkey_close((self as *const Self).cast());
        }
    }
    pub fn status(&self) -> (Phase, u32, bool) {
        let mut m = self.0.lock().unwrap();
        if m.id != 0 && !m.fresh() {
            m.reset(Phase::Waiting, 0);
        }
        let lost_picture = m.phase == Phase::OnAir
            && m.frame
                .as_ref()
                .is_none_or(|f| platform::host_time() - f.at > 2.);
        if lost_picture
            || m.phase == Phase::Taking
                && m.changed
                    .is_some_and(|t| t.elapsed() > Duration::from_secs(4))
        {
            let id = m.id;
            m.reset(Phase::NoPicture, id);
            unsafe {
                nr_monkey_action((self as *const Self).cast(), Action::Off as i32, id);
            }
        }
        (
            m.phase,
            m.id,
            m.heard
                .is_some_and(|t| t.elapsed() < Duration::from_secs(1)),
        )
    }
    pub fn control(&self, action: Action, expected: u32) { self.try_control(action, expected); }
    pub fn try_control(&self, action: Action, expected: u32) -> bool {
        let mut m = self.0.lock().unwrap();
        if !matches!(action, Action::Start | Action::Quit)
            && (expected == 0 || m.id != expected || !m.fresh())
        {
            return false;
        }
        let phase = match (action, m.phase) {
            (Action::Start, Phase::Ready) => Phase::Starting,
            (Action::Quit, Phase::Waiting | Phase::Skipping | Phase::SkipFailed | Phase::Taking
                | Phase::OnAir | Phase::Preview | Phase::NoPicture | Phase::CameraOff) => Phase::Leaving,
            (Action::Take, Phase::Preview | Phase::SkipFailed | Phase::NoPicture) => Phase::Taking,
            (Action::Off, Phase::OnAir | Phase::Taking) => Phase::Preview,
            (
                Action::Next,
                Phase::OnAir
                | Phase::Preview
                | Phase::SkipFailed
                | Phase::NoPicture
                | Phase::CameraOff
                | Phase::Taking,
            ) => Phase::Skipping,
            _ => return false,
        };
        m.reset(phase, if action == Action::Quit { 0 } else { expected });
        drop(m);
        unsafe {
            nr_monkey_action((self as *const Self).cast(), action as i32, expected);
        }
        true
    }
    pub fn frame(&self) -> Option<Arc<Frame>> {
        let m = self.0.try_lock().ok()?;
        if m.phase != Phase::OnAir || !m.fresh() {
            return None;
        }
        m.frame
            .as_ref()
            .filter(|f| platform::host_time() - f.at < 1.)
            .cloned()
    }
    pub fn program_muted(&self, id: u32) -> bool {
        let media = self.0.lock().unwrap();
        media.receiving(id) && media.program_muted
    }
    pub fn set_program_muted(&self, id: u32, muted: bool) {
        self.0.lock().unwrap().set_program_muted(id, muted);
    }
    pub fn mix(&self, stereo: &mut [f32]) -> bool {
        let Ok(mut m) = self.0.try_lock() else { return false };
        if m.program_muted || m.phase != Phase::OnAir
            || !m.fresh()
            || m.frame
                .as_ref()
                .is_none_or(|f| platform::host_time() - f.at >= 1.)
        {
            m.audio.clear();
            return false;
        }
        for frame in stereo.chunks_exact_mut(2) {
            let Some(sample) = m.audio.pop_front() else {
                break;
            };
            let sample = f32::from(sample) / 32768.;
            for channel in frame {
                *channel = (*channel + sample).clamp(-1., 1.);
            }
        }
        true
    }
}
#[no_mangle]
unsafe extern "C" fn nr_monkey_release(ctx: *const Session) {
    drop(Arc::from_raw(ctx));
}

#[no_mangle]
unsafe extern "C" fn nr_monkey_state(ctx: &Session, event: i32, id: u32) {
    let mut m = ctx.0.lock().unwrap();
    if event == 10 && m.phase == Phase::Closed {
        m.reset(Phase::LobbyLoading, 0);
        return;
    }
    if event == 0 {
        m.reset(Phase::Closed, 0);
        return;
    }
    if m.phase == Phase::Closed {
        return;
    }
    // Ignore the departing match until the page confirms the lobby or starts navigating.
    if m.phase == Phase::Leaving && !matches!((event, id), (1, 0) | (4 | 7 | 9, _)) {
        return;
    }
    match event {
        7 => m.reset(Phase::Ready, 0),
        8 => m.reset(Phase::Waiting, 0),
        9 if matches!(m.phase, Phase::Starting | Phase::Leaving) => m.reset(Phase::Unavailable, 0),
        1 => m.reset(
            if id == 0 {
                Phase::LobbyLoading
            } else {
                Phase::Preview
            },
            id,
        ),
        2 if m.id == id && m.fresh() => {
            m.pulse = Some(Instant::now());
        }
        // Resume from a suspended web process in preview even for the same track.
        2 if (m.id == 0 || m.id == id) && id != 0 => m.reset(Phase::Preview, id),
        3 if m.id == id && m.phase == Phase::Skipping => m.reset(Phase::SkipFailed, id),
        4 => m.reset(Phase::Unavailable, 0),
        6 if id != 0 => m.reset(Phase::CameraOff, id),
        5 if m.id == id && m.phase == Phase::Taking => m.reset(Phase::Preview, id),
        _ => {}
    }
}
#[no_mangle]
extern "C" fn nr_monkey_on_stage(ctx: &Session) -> bool {
    ctx.0.lock().is_ok_and(|m| m.receiving(m.id))
}

#[no_mangle]
unsafe extern "C" fn nr_monkey_wants_media(ctx: &Session, id: u32) -> bool {
    ctx.0.lock().unwrap().receiving(id)
}
#[cfg(not(windows))]
#[no_mangle]
unsafe extern "C" fn nr_monkey_video(
    ctx: &Session,
    id: u32,
    owned_pixel: *mut c_void,
    width: usize,
    height: usize,
) {
    let Some(ptr) = NonNull::new(owned_pixel) else {
        return;
    };
    let frame = Arc::new(Frame {
        ptr,
        width,
        height,
        generation: 0,
        at: platform::host_time(),
    });
    let mut m = ctx.0.lock().unwrap();
    if m.receiving(id) {
        m.frame = Some(frame);
        m.phase = Phase::OnAir;
    }
}
#[no_mangle]
unsafe extern "C" fn nr_monkey_audio(ctx: &Session, id: u32, bytes: *const u8, count: usize) {
    if count != 4096 || bytes.is_null() {
        return;
    }
    let mut m = ctx.0.lock().unwrap();
    if m.phase != Phase::OnAir || !m.receiving(id) {
        return;
    }
    m.heard = Some(Instant::now());
    if m.program_muted {
        return;
    }
    let samples = std::slice::from_raw_parts(bytes, count)
        .chunks_exact(2)
        .map(|b| i16::from_le_bytes([b[0], b[1]]));
    if m.audio.len() > 8192 {
        m.audio.clear();
    }
    m.audio.extend(samples);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn program_mute_is_scoped_to_the_current_match() {
        let mut media = Media::default();
        media.reset(Phase::Taking, 17);
        media.audio.push_back(8);
        media.set_program_muted(19, true);
        assert!(!media.program_muted);
        assert_eq!(media.audio.len(), 1);
        media.set_program_muted(17, true);
        assert!(media.program_muted);
        assert!(media.audio.is_empty());
        media.reset(Phase::Preview, 19);
        assert!(!media.program_muted);
    }
    #[test]
    fn switching_matches_revokes_picture_and_audio_before_next_take() {
        let session = Session::default();
        session.0.lock().unwrap().reset(Phase::Taking, 17);
        unsafe {
            nr_monkey_state(&session, 1, 19);
        }
        assert!(!unsafe { nr_monkey_wants_media(&session, 17) });
        assert!(!unsafe { nr_monkey_wants_media(&session, 19) });
        assert_eq!(session.status(), (Phase::Preview, 19, false));
        session.0.lock().unwrap().reset(Phase::Skipping, 19);
        unsafe {
            nr_monkey_state(&session, 3, 19);
        }
        assert_eq!(session.status().0, Phase::SkipFailed);
        assert!(!unsafe { nr_monkey_wants_media(&session, 19) });
    }
    #[test]
    fn quit_returns_to_start_when_the_signed_in_lobby_is_ready() {
        let session = Session::default();
        session.0.lock().unwrap().reset(Phase::LobbyLoading, 0);
        session.control(Action::Start, 0);
        assert_eq!(session.status().0, Phase::LobbyLoading);
        unsafe { nr_monkey_state(&session, 7, 0) };
        session.control(Action::Start, 0);
        assert_eq!(session.status().0, Phase::Starting);
        unsafe { nr_monkey_state(&session, 8, 0) };
        session.control(Action::Quit, 0);
        assert_eq!(session.status().0, Phase::Leaving);
        unsafe { nr_monkey_state(&session, 7, 0) };
        session.control(Action::Start, 0);
        unsafe { nr_monkey_state(&session, 1, 42) };
        session.control(Action::Take, 42);
        session.control(Action::Quit, 42);
        unsafe {
            nr_monkey_state(&session, 2, 42);
            nr_monkey_state(&session, 1, 42);
            assert!(!nr_monkey_wants_media(&session, 42));
            assert_eq!(session.status().0, Phase::Leaving);
            nr_monkey_state(&session, 7, 0);
        }
        assert_eq!(session.status(), (Phase::Ready, 0, false));
    }

    #[test]
    fn a_suspended_page_returns_backstage() {
        let session = Session::default();
        {
            let mut m = session.0.lock().unwrap();
            m.reset(Phase::OnAir, 3);
            m.pulse = Some(Instant::now() - Duration::from_secs(5));
            m.audio.push_back(123);
        }
        unsafe {
            nr_monkey_state(&session, 2, 3);
        }
        assert_eq!(session.status().0, Phase::Preview);
        assert!(session.0.lock().unwrap().audio.is_empty());
    }
}
