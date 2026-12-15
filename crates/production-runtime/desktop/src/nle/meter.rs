//! Stereo peaks of the private post-mix PCM. Keep the envelope on the
//! AudioQueue media clock, independent of screen refresh and reader preroll.
use std::{
    collections::VecDeque,
    sync::atomic::{AtomicU32, Ordering},
};

#[derive(Default)]
pub(in crate::nle) struct Meter {
    level: [AtomicU32; 2],
    peak: [AtomicU32; 2],
    discontinuities: AtomicU32,
}

impl Meter {
    pub(in crate::nle) fn reanchors(&self) -> u32 {
        self.discontinuities.load(Ordering::Relaxed)
    }

    #[cfg(target_os = "macos")]
    pub(super) fn reanchored(&self) {
        self.discontinuities.fetch_add(1, Ordering::Relaxed);
    }

    pub(in crate::nle) fn read(&self) -> ([f32; 2], [f32; 2]) {
        let db = |v: &AtomicU32| {
            let amplitude = v.load(Ordering::Relaxed) as f32 / 32767.;
            (amplitude.log10() * 20.).clamp(-60., 0.)
        };
        (self.level.each_ref().map(db), self.peak.each_ref().map(db))
    }

    pub(in crate::nle) fn reset(&self) {
        for peak in &self.peak {
            peak.store(0, Ordering::Relaxed);
        }
    }

    fn publish(&self, levels: [u32; 2]) {
        for (channel, value) in levels.into_iter().enumerate() {
            // Fast attack and ~20 dB/s decay at the mixer's 10 ms cadence.
            let previous = self.level[channel].load(Ordering::Relaxed);
            self.level[channel].store(value.max(previous * 977 / 1000), Ordering::Relaxed);
            self.peak[channel].fetch_max(value, Ordering::Relaxed);
        }
    }
}

#[derive(Default)]
pub(in crate::nle) struct Envelope {
    through: u64,
    pending: VecDeque<(u64, [u32; 2])>,
}

impl Envelope {
    pub(in crate::nle) fn submit(&mut self, pcm: &[u8]) {
        let mut peaks = [0u32; 2];
        for frame in pcm.chunks_exact(4) {
            for (channel, sample) in frame.chunks_exact(2).enumerate() {
                let amplitude = i16::from_le_bytes([sample[0], sample[1]]).unsigned_abs();
                peaks[channel] = peaks[channel].max(u32::from(amplitude));
            }
        }
        self.through += pcm.len() as u64 / 4;
        // 8 device slots plus slack for timestamp jitter and route changes.
        if self.pending.len() >= 32 {
            self.pending.pop_front();
        }
        self.pending.push_back((self.through, peaks));
    }

    pub(in crate::nle) fn played(&mut self, samples: u64, meter: &Meter) {
        while self.pending.front().is_some_and(|(end, _)| *end <= samples) {
            let (_, levels) = self.pending.pop_front().unwrap();
            meter.publish(levels);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stereo_peaks_wait_for_device_and_hold_until_reset() {
        let meter = Meter::default();
        let mut envelope = Envelope::default();
        envelope.submit(&[0, 64, 0, 128, 0, 1, 0, 3]);
        envelope.submit(&[0, 0, 0, 0]);
        envelope.played(1, &meter);
        assert_eq!(meter.read(), ([-60.; 2], [-60.; 2]));
        envelope.played(2, &meter);
        let (levels, peak) = meter.read();
        assert_eq!(levels, peak);
        assert!((peak[0] + 6.0203).abs() < 0.001);
        assert_eq!(peak[1], 0.);
        envelope.played(3, &meter);
        let (levels, held) = meter.read();
        assert_eq!(held, peak);
        assert!(levels[1] < 0.);
        meter.reset();
        assert_eq!(meter.read(), (levels, [-60.; 2]));
    }
}
