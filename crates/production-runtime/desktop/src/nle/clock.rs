//! One private transport clock for audio and every visible video output.
//! Never charge source probing, decoder startup or device startup to the edit.
use std::{
    sync::{
        atomic::{AtomicU64, AtomicUsize, Ordering},
        OnceLock,
    },
    time::{Duration, Instant},
};

const WAITING: u64 = u64::MAX;
const RATE: u64 = 48_000;

pub(super) struct Transport {
    pending: AtomicUsize,
    sound: bool,
    samples: AtomicU64,
    decoded: [AtomicU64; 2],
    free_run: OnceLock<(u64, Instant)>,
    display_epoch: OnceLock<Instant>,
    display_nanos: AtomicU64,
}

impl Transport {
    pub(super) fn new(views: usize, sound: bool) -> Self {
        Self {
            pending: AtomicUsize::new(views),
            sound,
            samples: AtomicU64::new(WAITING),
            decoded: [const { AtomicU64::new(WAITING) }; 2],
            free_run: OnceLock::new(),
            display_epoch: OnceLock::new(),
            display_nanos: AtomicU64::new(WAITING),
        }
    }
    pub(super) fn picture_ready(&self) {
        if self.pending.fetch_sub(1, Ordering::AcqRel) == 1 && !self.sound {
            self.detach_audio();
        }
    }
    // Each generation has its own epoch. A stopped or replaced playhead
    // can never hold up the next request. Only the paired presenter writes.
    pub(super) fn presented_pair(&self, now: Instant) {
        let base = self.display_epoch.get_or_init(|| now);
        self.display_nanos.store(now.saturating_duration_since(*base).as_nanos() as u64, Ordering::Release);
    }

    pub(super) fn since_pair(&self, now: Instant) -> Option<Duration> {
        let ns = self.display_nanos.load(Ordering::Acquire);
        if ns == WAITING { return None; }
        Some(now.saturating_duration_since(*self.display_epoch.get()? + Duration::from_nanos(ns)))
    }

    pub(super) fn primed(&self) -> bool {
        self.pending.load(Ordering::Acquire) == 0
    }
    // Motion can prepare hundreds of caption frames before a decoder opens.
    // Keep that work outside the audio device's startup deadline. The first
    // decoded pictures wait for sample zero, so this never consumes edit time.
    pub(super) fn wait_for_pictures(&self, active: impl Fn() -> bool, budget: Duration) -> bool {
        let started = Instant::now();
        while active() {
            if self.primed() {
                return true;
            }
            if started.elapsed() >= budget {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        false
    }
    pub(super) fn picture(&self, index: usize, offset: u64) {
        self.decoded[index].store(offset, Ordering::Release);
        if offset == 0 {
            self.picture_ready();
        }
    }
    // On a picture stall, allow at most 40 ms past the current frame's
    // end, plus one 10 ms packet. Normal playback can still keep all eight
    // device slots in use as the next picture arrives ahead of its deadline.
    pub(super) fn can_queue(&self, submitted: u64, fps: u32) -> bool {
        if !self.primed() {
            return false;
        }
        let slowest = self
            .decoded
            .iter()
            .map(|f| f.load(Ordering::Acquire))
            .min()
            .unwrap();
        slowest == WAITING || submitted < (slowest + 1) * RATE / u64::from(fps) + RATE / 25
    }
    pub(super) fn audio(&self, sample: u64) {
        self.samples.store(sample, Ordering::Release);
    }
    // Silent edits, audio EOF rounding and device failure continue from the
    // last actual sample. If audio failed before preroll, wait for video.
    pub(super) fn detach_audio(&self) {
        let samples = self.samples.load(Ordering::Acquire);
        self.free_run
            .get_or_init(|| (if samples == WAITING { 0 } else { samples }, Instant::now()));
    }
    // Clock samples may reach the endpoint before the device finishes
    // draining. Don't dispose that queue or advance to another edit early.
    pub(super) fn drained(&self) -> bool {
        !self.sound || self.free_run.get().is_some()
    }
    pub(super) fn frame(&self, fps: u32) -> Option<u64> {
        if !self.primed() {
            return None;
        }
        if let Some((base, at)) = self.free_run.get() {
            let elapsed = at.elapsed().as_nanos() * u128::from(RATE) / 1_000_000_000;
            return Some((base + elapsed as u64) * u64::from(fps) / RATE);
        }
        let samples = self.samples.load(Ordering::Acquire);
        (samples != WAITING).then(|| samples * u64::from(fps) / RATE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn motion_preroll_waits_for_both_views_before_opening_audio() {
        let clock = Transport::new(2, true);
        clock.picture(0, 0);
        assert!(!clock.wait_for_pictures(|| true, Duration::ZERO));
        assert_eq!(clock.frame(30), None);
        std::thread::scope(|scope| {
            scope.spawn(|| clock.picture(1, 0));
            assert!(clock.wait_for_pictures(|| true, Duration::from_secs(2)));
        });
        assert_eq!(clock.frame(30), None);
        assert!(clock.can_queue(0, 30));
        clock.audio(0);
        assert_eq!(clock.frame(30), Some(0));
    }
    #[test]
    fn canceled_motion_never_starts_audio_even_if_picture_arrives() {
        let clock = Transport::new(1, true);
        assert!(!clock.wait_for_pictures(|| false, Duration::from_secs(1)));
        clock.picture(1, 0);
        assert!(!clock.wait_for_pictures(|| false, Duration::ZERO));
        assert!(clock.wait_for_pictures(|| true, Duration::ZERO));
        assert_eq!(clock.frame(30), None);
    }
    #[test]
    fn both_pictures_and_audio_must_prime_before_advancing() {
        let clock = Transport::new(2, true);
        clock.picture_ready();
        assert!(!clock.primed());
        clock.picture_ready();
        assert!(clock.primed());
        assert_eq!(clock.frame(30), None);
        clock.audio(0);
        assert_eq!(clock.frame(30), Some(0));
        clock.audio(3199);
        assert_eq!(clock.frame(30), Some(1));
        clock.audio(3200);
        assert_eq!(clock.frame(30), Some(2));
        clock.audio(48_000 * 7);
        assert_eq!(clock.frame(24), Some(168));
        assert!(!clock.drained());
        clock.detach_audio();
        assert!(clock.drained());
        assert!(clock.frame(24).unwrap() >= 168);
    }
    #[test]
    fn slow_second_monitor_bounds_audio_lead_and_recovers() {
        let clock = Transport::new(2, true);
        clock.picture(0, 0);
        assert!(!clock.can_queue(0, 30));
        clock.picture(1, 0);
        assert!(clock.can_queue(6 * 480, 30));
        assert!(!clock.can_queue(8 * 480, 30));
        assert!(clock.can_queue(48_000, 1)); // one long frame
        clock.picture(0, 45);
        assert!(!clock.can_queue(7_200, 30));
        clock.picture(1, 43);
        assert!(clock.can_queue(7_200, 30));
        let single = Transport::new(1, true);
        single.picture(1, 0);
        single.picture(1, 30);
        assert!(single.can_queue(48_000, 30));
    }
    #[test]
    fn silent_edits_start_only_when_all_views_are_primed() {
        let clock = Transport::new(2, false);
        clock.picture_ready();
        assert_eq!(clock.frame(60), None);
        clock.picture_ready();
        assert!(clock.frame(60).is_some());
    }
}
