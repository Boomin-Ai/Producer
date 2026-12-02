use crate::platform::{self, Frame};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde::Deserialize;
use std::{
    collections::{HashMap, VecDeque},
    ffi::{c_char, c_void},
    ptr::NonNull,
    sync::{mpsc, Arc, LazyLock, Mutex},
    time::{Duration, Instant},
};

const ROSTER_AGE: Duration = Duration::from_millis(1800);
const FRAME_AGE: f64 = 3.;
const MAX_STAGED: usize = 2;
const AUDIO_RATE: f64 = 48_000.;
const AUDIO_BLOCKS_PER_PACKET: usize = 6;
const AUDIO_HISTORY: usize = 16;
const VIDEO_HISTORY: usize = 5;
// Leave room for the 15 Hz Chromium poll and JPEG decode. Both lanes consume
// captured media at this offset from their Program presentation timestamp.
const PLAYOUT_DELAY: f64 = 0.160;
const MAX_TRANSPORT_AGE: f64 = 0.300;
// The 15 Hz bridge samples one picture per poll. Place each transition near
// the middle of its sample interval, using media already in the buffer.
const VIDEO_LOOKAHEAD: f64 = 1. / 30.;

#[derive(Default)]
struct AudioQueue(VecDeque<AudioChunk>);

struct AudioChunk {
    start: i64,
    samples: Vec<i16>,
}

impl AudioChunk {
    fn end(&self) -> i64 {
        self.start + self.samples.len() as i64
    }
}

impl AudioQueue {
    fn push(&mut self, mut chunk: AudioChunk) {
        if let Some(last) = self.0.back() {
            if chunk.end() <= last.end() {
                return;
            }
            // Arrival timestamps can round a few samples differently across
            // blocks. Preserve continuity across small clock corrections.
            let gap = chunk.start - last.end();
            if gap.abs() <= (AUDIO_RATE * 0.008) as i64 {
                chunk.start = last.end();
            }
        }
        if self.0.len() == AUDIO_HISTORY {
            self.0.pop_front();
        }
        self.0.push_back(chunk);
    }

    fn mix(&mut self, stereo: &mut [f32], start: i64, gain: f32) {
        let end = start + (stereo.len() / 2) as i64;
        let mut cursor = start;
        while let Some(chunk) = self.0.front() {
            let first = cursor.max(chunk.start);
            if first >= end {
                break;
            }
            let until = end.min(chunk.end());
            if until > first {
                let input = &chunk.samples[(first - chunk.start) as usize..(until - chunk.start) as usize];
                let output = &mut stereo[(first - start) as usize * 2..(until - start) as usize * 2];
                for (frame, sample) in output.chunks_exact_mut(2).zip(input) {
                    let sample = f32::from(*sample) * gain / 32768.;
                    frame[0] = (frame[0] + sample).clamp(-1., 1.);
                    frame[1] = (frame[1] + sample).clamp(-1., 1.);
                }
                cursor = until;
            }
            if chunk.end() > end {
                break;
            }
            self.0.pop_front();
        }
    }
}

#[derive(Clone, Debug, Deserialize, serde::Serialize, PartialEq, Eq)]
pub struct Camera {
    pub id: u32,
    pub name: String,
    pub audio: bool,
}

#[derive(Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct Roster {
    pub open: bool,
    pub scope: String,
    pub cameras: Vec<Camera>,
    pub staged: [Option<u32>; MAX_STAGED],
    pub program_muted: [bool; MAX_STAGED],
}

#[derive(Default)]
struct BrowserGuests {
    tab: i32,
    roster: Roster,
    seen: Option<Instant>,
    revision: u64,
    clock_offset: Option<f64>,
    frames: HashMap<u32, VecDeque<Arc<Frame>>>,
    audio: HashMap<u32, AudioQueue>,
}

impl BrowserGuests {
    fn fresh(&self) -> bool {
        self.seen.is_some_and(|seen| seen.elapsed() < ROSTER_AGE)
    }

    fn on_stage(&self) -> bool {
        self.roster.staged.iter().any(Option::is_some)
    }

    fn stage_changed(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.frames.retain(|id, _| self.roster.staged.contains(&Some(*id)));
        self.audio.retain(|id, _| self.roster.staged.contains(&Some(*id)));
        for (staged, muted) in self.roster.staged.iter().zip(&mut self.roster.program_muted) {
            if staged.is_none() {
                *muted = false;
            }
        }
    }

    fn set_program_muted(&mut self, scope: &str, id: u32, muted: bool) {
        if self.roster.scope != scope {
            return;
        }
        if let Some(slot) = self.roster.staged.iter().position(|staged| *staged == Some(id)) {
            if self.roster.program_muted[slot] != muted {
                self.roster.program_muted[slot] = muted;
                self.audio.remove(&id);
            }
        }
    }

    fn audible_slots(&self, visible: [bool; MAX_STAGED]) -> [bool; MAX_STAGED] {
        std::array::from_fn(|slot| {
            visible[slot] && self.roster.staged[slot].is_some() && !self.roster.program_muted[slot]
        })
    }

    fn reset(&mut self, tab: i32) {
        let revision = self.revision.wrapping_add(1);
        *self = Self {
            tab,
            revision,
            roster: Roster { open: tab != 0, ..Roster::default() },
            ..Self::default()
        };
    }

    fn matches_capture(&self, tab: i32, scope: &str, revision: u64) -> bool {
        tab == self.tab && revision == self.revision && scope == self.roster.scope && self.fresh()
    }
}

static GUESTS: LazyLock<Mutex<BrowserGuests>> = LazyLock::new(Mutex::default);

pub fn roster() -> Roster {
    let mut guests = GUESTS.lock().unwrap();
    if !guests.fresh() && !guests.on_stage() && guests.seen.is_some() {
        let tab = guests.tab;
        guests.reset(tab);
    }
    guests.roster.clone()
}

pub fn stage(scope: &str, id: u32, enabled: bool, slots: [bool; MAX_STAGED]) {
    let mut guests = GUESTS.lock().unwrap();
    if (enabled && !guests.fresh()) || guests.roster.scope != scope {
        return;
    }
    let roster = &mut guests.roster;
    if enabled {
        if roster.staged.contains(&Some(id))
            || !roster.cameras.iter().any(|camera| camera.id == id)
        {
            return;
        }
        let Some(slot) = (0..MAX_STAGED).find(|index| slots[*index] && roster.staged[*index].is_none()) else { return };
        roster.staged[slot] = Some(id);
    } else {
        let Some(slot) = roster.staged.iter_mut().find(|staged| **staged == Some(id)) else { return };
        *slot = None;
    }
    guests.stage_changed();
}

pub fn on_stage() -> bool {
    GUESTS.lock().is_ok_and(|guests| guests.on_stage())
}

pub fn set_program_muted(scope: &str, id: u32, muted: bool) {
    GUESTS.lock().unwrap().set_program_muted(scope, id, muted);
}

pub fn clear_stage() {
    let mut guests = GUESTS.lock().unwrap();
    if guests.roster.staged.iter().any(Option::is_some) {
        guests.roster.staged.fill(None);
        guests.stage_changed();
    }
}

pub fn frames(presentation_at: f64) -> [Option<Arc<Frame>>; MAX_STAGED] {
    let Ok(guests) = GUESTS.lock() else { return [None, None] };
    let sample_at = presentation_at - PLAYOUT_DELAY + VIDEO_LOOKAHEAD;
    guests.roster.staged.map(|id| {
        let history = guests.frames.get(&id?)?;
        history.iter().rev()
            .find(|frame| frame.at <= sample_at && presentation_at - frame.at < FRAME_AGE)
            .cloned()
    })
}

pub fn video_ready() -> [bool; MAX_STAGED] {
    frames(platform::host_time()).map(|frame| frame.is_some())
}

pub fn mix(stereo: &mut [f32], slots: [bool; MAX_STAGED], presentation_at: f64) {
    let Ok(mut guests) = GUESTS.try_lock() else { return };
    if !guests.fresh() {
        guests.audio.clear();
        return;
    }
    let staged = guests.roster.staged;
    let audible = guests.audible_slots(slots);
    let gain = if audible.iter().filter(|&&slot| slot).count() == 2 {
        0.707
    } else {
        1.
    };
    let start = ((presentation_at - PLAYOUT_DELAY) * AUDIO_RATE).round() as i64;
    for (id, audible) in staged.into_iter().zip(audible) {
        let Some(id) = id else { continue };
        if !audible {
            guests.audio.remove(&id);
            continue;
        }
        let Some(queue) = guests.audio.get_mut(&id) else { continue };
        queue.mix(stereo, start, gain);
    }
}

#[derive(Deserialize)]
struct Evaluation {
    result: EvaluationResult,
}

#[derive(Deserialize)]
struct EvaluationResult {
    value: Packet,
}

#[derive(Deserialize)]
struct Packet {
    revision: u64,
    scope: String,
    rows: Vec<Camera>,
    pictures: Vec<Media>,
    voices: Vec<Voice>,
    #[serde(rename = "sentAt")]
    sent_at: f64,
}

#[derive(Deserialize)]
struct Media {
    id: u32,
    #[serde(flatten)]
    sample: TimedData,
}

#[derive(Deserialize)]
struct Voice {
    id: u32,
    blocks: Vec<TimedData>,
}

#[derive(Deserialize)]
struct TimedData {
    at: f64,
    data: String,
}

fn host_capture_time(page_ms: f64, sent_ms: f64, offset: f64, received: f64) -> Option<f64> {
    let page_age = (sent_ms - page_ms) / 1000.;
    let at = (page_ms.min(sent_ms) / 1000. + offset).min(received);
    ((-0.008..=MAX_TRANSPORT_AGE).contains(&page_age) && received - at <= MAX_TRANSPORT_AGE)
        .then_some(at)
}

struct Picture {
    tab: i32,
    scope: String,
    revision: u64,
    id: u32,
    at: f64,
    jpeg: String,
}

#[cfg(not(windows))]
extern "C" {
    fn nr_browser_decode_frame(data: *const u8, len: usize, width: *mut usize, height: *mut usize) -> *mut c_void;
}

struct PictureDecoder {
    pending: Arc<Mutex<[Option<Picture>; MAX_STAGED]>>,
    ready: mpsc::SyncSender<()>,
}

static PICTURES: LazyLock<Option<PictureDecoder>> = LazyLock::new(|| {
    let pending: Arc<Mutex<[Option<Picture>; MAX_STAGED]>> = Arc::default();
    let worker = pending.clone();
    let (sender, receiver) = mpsc::sync_channel::<()>(1);
    std::thread::Builder::new().name("discord-video".into()).spawn(move || {
        while receiver.recv().is_ok() {
            let pictures = std::mem::take(&mut *worker.lock().unwrap());
            for picture in pictures.into_iter().flatten() {
                if platform::host_time() - picture.at > MAX_TRANSPORT_AGE {
                    continue;
                }
                let Ok(jpeg) = STANDARD.decode(picture.jpeg) else { continue };
                #[cfg(windows)]
                let frame = {
                    let mut decoder=image::ImageReader::with_format(std::io::Cursor::new(jpeg),image::ImageFormat::Jpeg);
                    let mut limits=image::Limits::default();
                    limits.max_image_width=Some(1920);
                    limits.max_image_height=Some(1080);
                    decoder.limits(limits);
                    let Ok(image)=decoder.decode() else {continue};
                    let mut pixels=image.into_rgba8();
                    let (w,h)=pixels.dimensions();
                    for px in pixels.chunks_exact_mut(4){px.swap(0,2);}
                    let Some(mut frame)=Frame::guest(&pixels,w as usize,h as usize) else {continue};
                    frame.at=picture.at;
                    Arc::new(frame)
                };
                #[cfg(not(windows))]
                let frame = {
                let (mut width, mut height) = (0, 0);
                let ptr = unsafe { nr_browser_decode_frame(jpeg.as_ptr(), jpeg.len(), &mut width, &mut height) };
                let Some(ptr) = NonNull::new(ptr) else { continue };
                Arc::new(Frame { ptr, width, height, generation: 0, at: picture.at })
                };
                let mut guests = GUESTS.lock().unwrap();
                if guests.matches_capture(picture.tab, &picture.scope, picture.revision) {
                    let history = guests.frames.entry(picture.id).or_default();
                    if history.back().is_some_and(|prior| prior.at >= frame.at) {
                        continue;
                    }
                    if history.len() == VIDEO_HISTORY {
                        history.pop_front();
                    }
                    history.push_back(frame);
                }
            }
        }
    }).ok()?;
    Some(PictureDecoder { pending, ready: sender })
});

#[no_mangle]
extern "C" fn nr_discord_capture_script() -> *const c_char {
    concat!(include_str!("../native/discord.js"), "\0").as_ptr().cast()
}

#[no_mangle]
pub(crate) extern "C" fn nr_discord_select_tab(tab: i32) {
    let mut guests = GUESTS.lock().unwrap();
    if tab != guests.tab && !guests.on_stage() {
        guests.reset(tab);
    }
}

#[no_mangle]
pub(crate) extern "C" fn nr_discord_tab_on_stage(tab: i32) -> bool {
    GUESTS.lock().is_ok_and(|guests| tab == guests.tab && guests.on_stage())
}

#[no_mangle]
pub(crate) extern "C" fn nr_discord_close_tab(tab: i32) {
    let mut guests = GUESTS.lock().unwrap();
    if tab == guests.tab {
        guests.reset(0);
    }
}

/// Write a JSON argument array for the next evaluation in the selected tab.
#[no_mangle]
pub(crate) unsafe extern "C" fn nr_discord_capture_selection(tab: i32, data: *mut u8, capacity: usize) -> usize {
    let guests = GUESTS.lock().unwrap();
    if tab != guests.tab || data.is_null() {
        return 0;
    }
    let selected: Vec<_> = guests.roster.staged.iter().flatten().copied().collect();
    let Ok(json) = serde_json::to_vec(&(guests.revision, selected)) else { return 0 };
    if json.len() > capacity {
        return 0;
    }
    std::ptr::copy_nonoverlapping(json.as_ptr(), data, json.len());
    json.len()
}

#[no_mangle]
pub(crate) unsafe extern "C" fn nr_discord_capture_result(tab: i32, bytes: *const u8, len: usize) -> bool {
    let received = platform::host_time();
    if bytes.is_null() || len == 0 || len > 786_432 {
        return false;
    }
    let Ok(Evaluation { result: EvaluationResult { value: mut packet } }) =
        serde_json::from_slice(std::slice::from_raw_parts(bytes, len))
    else { return false };
    if packet.scope.is_empty() || packet.scope.len() > 120 || packet.rows.len() > 8
        || packet.pictures.len() > MAX_STAGED || packet.voices.len() > MAX_STAGED
        || !packet.sent_at.is_finite() || packet.sent_at < 0.
    {
        return false;
    }
    packet.rows.retain_mut(|row| {
        row.name = row.name.chars().filter(|c| !c.is_control()).take(64).collect();
        row.id > 0 && !row.name.is_empty()
    });
    let mut guests = GUESTS.lock().unwrap();
    if tab != guests.tab || guests.revision != packet.revision {
        return true;
    }
    if guests.roster.scope != packet.scope {
        guests.roster.scope = packet.scope.clone();
        guests.roster.staged.fill(None);
        guests.clock_offset = None;
        guests.stage_changed();
    }
    // Browser and native clocks have the same rate. The earliest receipt
    // bounds the offset without mistaking a slow DevTools reply for old media.
    let estimate = received - packet.sent_at / 1000.;
    let offset = guests.clock_offset.map_or(estimate, |previous| previous.min(estimate));
    guests.clock_offset = Some(offset);
    guests.seen = Some(Instant::now());
    guests.roster.cameras = packet.rows;
    let prior = guests.roster.staged;
    guests.roster.staged = prior.map(|id| id.filter(|id| guests.roster.cameras.iter().any(|camera| camera.id == *id)));
    if guests.roster.staged != prior {
        guests.stage_changed();
    }
    if guests.revision != packet.revision || !guests.roster.staged.iter().any(Option::is_some) {
        return true;
    }
    let staged = guests.roster.staged;
    drop(guests);
    let capture_time = |at| host_capture_time(at, packet.sent_at, offset, received);
    let mut audio = Vec::new();
    for voice in packet.voices {
        if !staged.contains(&Some(voice.id)) || voice.blocks.len() > AUDIO_BLOCKS_PER_PACKET {
            continue;
        }
        for block in voice.blocks {
            if block.data.is_empty() || block.data.len() > 2_800 {
                continue;
            }
            let Some(at) = capture_time(block.at) else { continue };
            let Ok(bytes) = STANDARD.decode(block.data) else { continue };
            if bytes.len() != 2048 {
                continue;
            }
            let samples = bytes.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
            audio.push((voice.id, AudioChunk { start: (at * AUDIO_RATE).round() as i64, samples }));
        }
    }
    if !audio.is_empty() {
        let mut guests = GUESTS.lock().unwrap();
        if guests.matches_capture(tab, &packet.scope, packet.revision) {
            let unmuted = guests.audible_slots([true; MAX_STAGED]);
            let staged = guests.roster.staged;
            for (id, block) in audio {
                if staged.iter().zip(unmuted).any(|(slot, audible)| *slot == Some(id) && audible) {
                    guests.audio.entry(id).or_default().push(block);
                }
            }
        }
    }
    if let Some(decoder) = &*PICTURES {
        let mut pending = decoder.pending.lock().unwrap();
        let mut queued = false;
        for picture in packet.pictures {
            let Some(slot) = staged.iter().position(|id| *id == Some(picture.id)) else { continue };
            let Some(at) = capture_time(picture.sample.at) else { continue };
            if !picture.sample.data.is_empty() && picture.sample.data.len() <= 350_000 {
                pending[slot] = Some(Picture {
                    tab, scope: packet.scope.clone(), revision: packet.revision, id: picture.id, at,
                    jpeg: picture.sample.data,
                });
                queued = true;
            }
        }
        drop(pending);
        if queued {
            let _ = decoder.ready.try_send(());
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_keeps_its_time_when_a_packet_is_late_or_missing() {
        let block = |start, value| AudioChunk { start, samples: vec![value; 480] };
        let mut queue = AudioQueue::default();
        queue.push(block(1000, 8192));
        queue.push(block(1000, 32767));
        queue.push(block(2000, 16384));
        let mut mix = [0.; 3000];
        queue.mix(&mut mix, 900, 1.);
        assert_eq!(&mix[..200], &[0.; 200]);
        assert_eq!(&mix[200..1160], &[0.25; 960]);
        assert_eq!(&mix[1160..2200], &[0.; 1040]);
        assert_eq!(&mix[2200..], &[0.5; 800]);
    }

    #[test]
    fn decoding_uses_capture_time_and_rejects_stale_packets() {
        assert_eq!(host_capture_time(900., 1000., 10., 11.04), Some(10.9));
        assert_eq!(host_capture_time(500., 1000., 10., 11.04), None);
        assert_eq!(host_capture_time(900., 1000., 10., 11.3), None);
    }

    #[test]
    fn program_mute_targets_the_staged_guest_and_clears_audio() {
        let mut guests = BrowserGuests {
            roster: Roster {
                scope: "channel".into(),
                staged: [Some(11), Some(22)],
                ..Roster::default()
            },
            ..BrowserGuests::default()
        };
        guests.audio.entry(11).or_default().push(AudioChunk { start: 0, samples: vec![8192; 480] });
        guests.audio.entry(22).or_default().push(AudioChunk { start: 0, samples: vec![8192; 480] });
        guests.set_program_muted("other channel", 11, true);
        assert_eq!(guests.audible_slots([true, true]), [true, true]);
        guests.set_program_muted("channel", 11, true);
        assert_eq!(guests.audible_slots([true, true]), [false, true]);
        assert!(!guests.audio.contains_key(&11));
        assert!(guests.audio.contains_key(&22));
        guests.roster.staged[0] = None;
        guests.stage_changed();
        guests.roster.staged[0] = Some(33);
        assert_eq!(guests.audible_slots([true, true]), [true, true]);
    }
}
