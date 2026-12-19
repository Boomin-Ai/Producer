//! Resonance follows the 48 kHz program clock. Each update covers one 10 ms
//! stereo block. Both video outputs read the same envelopes, even on a slow frame.

#[derive(Default)]
pub(super) struct Meter {
    // Two cascaded low-pass stages per channel. Separating left and right
    // keeps a wide stereo bass sound from cancelling in the meter.
    low: [[f32; 2]; 2],
    bass_average: f32,
    refractory: u8,
    levels: [f32; 4],
}

impl Meter {
    pub(super) fn observe<const N: usize>(
        &mut self,
        voice_peak: f32,
        mics: &[f32; N],
        program: &[f32; N],
    ) {
        let mut bass_power = 0.;
        let mut music_power = 0.;
        for (before, after) in mics.chunks_exact(2).zip(program.chunks_exact(2)) {
            for (i, [first, second]) in self.low.iter_mut().enumerate() {
                // Only the audible contribution of movies, takes, decks and pads.
                // All mic lanes were already mixed, guests have yet to be added.
                let sample = after[i] - before[i];
                let sample = if sample.is_finite() { sample } else { 0. };
                music_power += sample * sample;
                // 1 - exp(-2π * 190 / 48000), combined cutoff near 122 Hz.
                *first += 0.02456 * (sample - *first);
                *second += 0.02456 * (*first - *second);
                bass_power += *second * *second;
            }
        }
        let bass = (bass_power / N as f32).sqrt();
        let music = (music_power / N as f32).sqrt();
        let [voice_level, bass_level, music_level, beat] = &mut self.levels;
        let voice_db = 20. * voice_peak.max(1e-6).log10();
        follow(voice_level, (voice_db + 48.) / 40., 0.40, 0.065);
        follow(bass_level, bass * 5.0, 0.52, 0.095);
        follow(music_level, music * 3.5, 0.28, 0.055);

        // Trigger on a bass onset above the recent level, never on a timer.
        // The 150 ms refractory period keeps a ringing kick from double firing.
        let onset = bass - 1.55 * self.bass_average;
        let rate = if bass > self.bass_average { 0.18 } else { 0.05 };
        self.bass_average += rate * (bass - self.bass_average);
        self.refractory = self.refractory.saturating_sub(1);
        if self.refractory == 0 && onset > 0.012 && bass > 0.15 * music {
            *beat = (0.25 + onset * 7.5).min(1.);
            self.refractory = 15;
        } else {
            follow(beat, 0., 1., 0.12);
        }
    }

    /// Voice, bass, full-band music and beat, in shader uniform order.
    pub(super) fn levels(&mut self, enabled: bool) -> [f32; 4] {
        if !enabled {
            *self = Self::default();
        }
        self.levels
    }
}

fn follow(value: &mut f32, target: f32, attack: f32, release: f32) {
    let target = target.clamp(0., 1.);
    let rate = if target > *value { attack } else { release };
    *value += rate * (target - *value);
    if *value < 0.0002 {
        *value = 0.;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SILENCE: [f32; 960] = [0.; 960];

    fn tone(hz: f32, block: usize) -> [f32; 960] {
        std::array::from_fn(|i| {
            let t = (block * 480 + i / 2) as f32 / 48_000.;
            let v = 0.18 * (std::f32::consts::TAU * hz * t).sin();
            if i % 2 == 0 {
                v
            } else {
                -v
            }
        })
    }

    #[test]
    fn microphones_drive_only_voice_and_release_to_silence() {
        let mut meter = Meter::default();
        for block in 0..10 {
            let mic = tone(80., block);
            meter.observe(0.18, &mic, &mic);
            if block == 0 {
                assert!((0.25..0.4).contains(&meter.levels(true)[0]));
            }
        }
        let [voice, bass, music, beat] = meter.levels(true);
        assert!(voice > 0.75);
        assert_eq!([bass, music, beat], [0.; 3]);
        meter.observe(0., &SILENCE, &SILENCE);
        let releasing = meter.levels(true)[0];
        assert!(releasing > 0. && releasing < voice);
        for _ in 0..180 {
            meter.observe(0., &SILENCE, &SILENCE);
        }
        assert_eq!(meter.levels(true), [0.; 4]);
    }

    #[test]
    fn music_tracks_both_tones_but_bass_rejects_treble_and_mic() {
        let mut low = Meter::default();
        let mut high = Meter::default();
        for block in 0..20 {
            let mic = tone(60., block);
            let mut treble = tone(2400., block);
            for (sample, m) in treble.iter_mut().zip(mic) {
                *sample += m;
            }
            low.observe(0., &SILENCE, &tone(80., block));
            high.observe(0.18, &mic, &treble);
        }
        let [voice, bass, music, _] = low.levels(true);
        assert_eq!(voice, 0.);
        assert!(bass > 0.45 && music > 0.4);
        let [voice, bass, other, beat] = high.levels(true);
        assert!(voice > 0.75 && bass < 0.01 && (music - other).abs() < 0.02);
        assert_eq!(beat, 0.);
    }

    #[test]
    fn sustained_bass_triggers_once_then_rearms_after_silence() {
        let mut meter = Meter::default();
        for _ in 0..2 {
            meter.observe(0., &SILENCE, &tone(80., 0));
            let mut previous = meter.levels(true)[3];
            assert!(previous > 0.6);
            for block in 1..100 {
                meter.observe(0., &SILENCE, &tone(80., block));
                let beat = meter.levels(true)[3];
                assert!(beat <= previous);
                previous = beat;
            }
            assert_eq!(previous, 0.);
            for _ in 0..180 {
                meter.observe(0., &SILENCE, &SILENCE);
            }
            assert_eq!(meter.levels(true), [0.; 4]);
        }
    }

    #[test]
    fn each_kick_triggers_over_continuous_music() {
        let mut meter = Meter::default();
        // Four beats at 120 BPM over a sustained treble note.
        let mut onsets = Vec::new();
        for block in 0..200 {
            let mut mix = tone(2400., block);
            if block % 50 < 8 {
                for (sample, kick) in mix.iter_mut().zip(tone(65., block)) {
                    *sample += kick;
                }
            }
            let previous = meter.levels(true)[3];
            meter.observe(0., &SILENCE, &mix);
            if meter.levels(true)[3] > previous {
                onsets.push(block);
            }
        }
        assert_eq!(onsets, [0, 50, 100, 150]);
    }

    #[test]
    fn levels_are_bounded_and_leaving_the_set_resets_all_history() {
        let mut meter = Meter::default();
        for _ in 0..10 {
            meter.observe(1., &[-1.; 960], &[1.; 960]);
            assert!(meter.levels(true).iter().all(|v| (0. ..=1.).contains(v)));
        }
        assert_eq!(meter.levels(false), [0.; 4]);
        meter.observe(0., &SILENCE, &SILENCE);
        assert_eq!(meter.levels(true), [0.; 4]);
        meter.observe(0., &SILENCE, &tone(80., 0));
        assert!(meter.levels(true)[3] > 0.6);
    }
}
