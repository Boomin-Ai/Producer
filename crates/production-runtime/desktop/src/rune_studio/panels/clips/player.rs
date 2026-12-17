//! A panel-owned player. Its speaker output and Rune surface are independent
//! of program, timeline transport and the DJ/Sound mixer.
use super::*;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(super) use windows::Player;

#[cfg(target_os = "macos")]
use std::ffi::{c_char, c_void, CString};
#[cfg(target_os = "macos")]
use std::ptr::NonNull;

#[cfg(target_os = "macos")]
extern "C" {
    fn nr_clip_preview_open(path: *const c_char, head: i64, tail: i64) -> *mut c_void;
    fn nr_clip_preview_pause(handle: *mut c_void, pause: bool);
    fn nr_clip_preview_poll(handle: *mut c_void, pixel: *mut *mut c_void, ms: *mut i64) -> i32;
    fn nr_clip_preview_close(handle: *mut c_void);
    fn CVPixelBufferGetWidth(pixel: *mut c_void) -> usize;
    fn CVPixelBufferGetHeight(pixel: *mut c_void) -> usize;
}

#[cfg(target_os = "macos")]
pub(super) struct Player {
    handle: NonNull<c_void>,
    key: Selection,
    path: PathBuf,
    pub(super) surface: NativeSurface,
    pub(super) paused: bool,
    pub(super) position: i64,
    seq: u64,
    last_update: Instant,
}

#[cfg(target_os = "macos")]
impl Drop for Player {
    fn drop(&mut self) {
        // SAFETY: open returned one retained handle, owned only by this Player.
        unsafe { nr_clip_preview_close(self.handle.as_ptr()) }
    }
}

#[cfg(target_os = "macos")]
impl Player {
    fn open(key: Selection, path: PathBuf, trim: Trim) -> Option<Self> {
        if !path.is_file() {
            return None;
        }
        let name = CString::new(path.as_os_str().as_encoded_bytes()).ok()?;
        // SAFETY: the URL is copied before the synchronous call returns.
        let handle =
            NonNull::new(unsafe { nr_clip_preview_open(name.as_ptr(), trim.head, trim.tail) })?;
        Some(Self {
            handle,
            key,
            path,
            surface: NativeSurface::new(),
            paused: false,
            position: trim.head,
            seq: 0,
            last_update: Instant::now(),
        })
    }

    fn pause(&mut self) {
        self.paused = !self.paused;
        self.last_update = Instant::now();
        unsafe { nr_clip_preview_pause(self.handle.as_ptr(), self.paused) };
    }

    fn tick(&mut self) -> Result<bool, &'static str> {
        if self.paused {
            return Ok(false);
        }
        let mut pixel = std::ptr::null_mut();
        let old = self.position;
        // SAFETY: poll only writes these two out parameters, transferring
        // a +1 CVPixelBuffer on success. Frame releases it after publish.
        let status =
            unsafe { nr_clip_preview_poll(self.handle.as_ptr(), &mut pixel, &mut self.position) };
        match status {
            1 => return Err(""),
            0 => {}
            _ => return Err("Couldn’t play this clip"),
        }
        if self.position != old {
            self.last_update = Instant::now();
        } else if self.last_update.elapsed().as_secs() >= 8 {
            return Err("Playback stalled · Try again");
        }
        let Some(ptr) = NonNull::new(pixel) else {
            return Ok(old / 100 != self.position / 100);
        };
        let frame = Frame {
            ptr,
            at: self.position as f64 / 1000.,
            generation: 0,
            width: unsafe { CVPixelBufferGetWidth(pixel) },
            height: unsafe { CVPixelBufferGetHeight(pixel) },
        };
        self.seq += 1;
        if !crate::rune_studio::monitor::publish(&self.surface, &frame, self.seq) {
            return Err("Video preview unavailable");
        }
        Ok(true)
    }
}

pub(super) fn toggle(s: &mut Studio, key: Selection) {
    let Some((id, _, file)) = status(s).and_then(|st| selected(st, s.clip_desk.selected)) else {
        return;
    };
    if key != id || file.duration_ms <= 0 {
        return;
    }
    let path = file.path.clone();
    let trim = s.clip_desk.range(key).bounded(file.duration_ms);
    let d = &mut s.clip_desk;
    if let Some(player) = &mut d.player {
        if player.key == key && player.path == path {
            player.pause();
            return;
        }
    }
    d.player = None;
    d.player = Player::open(key, path, trim);
    if d.player.is_none() {
        d.notice = "Couldn’t open clip · Check the original file".into();
    } else if d.pending.is_none() {
        d.notice.clear();
    }
}

pub(super) fn poll(s: &mut Studio) -> bool {
    let Some(player) = &s.clip_desk.player else {
        return false;
    };
    let current = status(s).and_then(|st| selected(st, s.clip_desk.selected));
    if s.page != Page::Studio
        || s.editor.is_some()
        || s.clip_settings
        || !s
            .live
            .as_ref()
            .is_some_and(|l| l.snapshot.project.workspace.panel_mounted(PanelId::Clips))
        || !current.is_some_and(|(k, _, file)| k == player.key && file.path == player.path)
    {
        s.clip_desk.player = None;
        return true;
    }
    let desk = &mut s.clip_desk;
    match desk.player.as_mut().unwrap().tick() {
        Ok(changed) => changed,
        Err(reason) => {
            desk.player = None;
            if !reason.is_empty() {
                desk.notice = reason.into();
            }
            true
        }
    }
}
