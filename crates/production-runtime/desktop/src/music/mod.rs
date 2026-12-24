//! The score is the source. Schedule every event from beat zero, never from a
//! rounded previous beat. PCM can then be sought and mixed by the normal NLE.
mod dynamics;
pub mod presets;
mod expression;
use expression::Swell;
mod voice;
use anyhow::{ensure, Result};
pub use dynamics::master;
use serde::{Deserialize, Serialize};
pub const RATE: usize = 48_000;
pub const INSTRUMENTS: &[&str] = &[
    "kick", "snare", "clap", "hat", "open_hat", "tom", "crash", "808", "bass", "lead", "pad",
    "keys", "piano", "pluck", "strings", "brass", "bell", "guitar", "organ", "flute", "noise",
    "violin", "viola", "cello", "horn", "trumpet", "piccolo",
    "clarinet", "harp", "pizz", "glock", "timpani", "suspended",
];
pub fn root_key(name: &str) -> f32 {
    match name {
        "kick" => 36.,
        "snare" => 38.,
        "clap" => 39.,
        "hat" => 42.,
        "open_hat" => 46.,
        "tom" => 45.,
        "crash" => 49.,
        "808" => 33.,
        "bass" => 40.,
        "bell" | "flute" | "violin" => 72.,
        "piccolo" | "glock" => 84.,
        "timpani" => 38.,
        "cello" => 48.,
        _ => 60.,
    }
}
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Note {
    pub beat: f32,
    pub length: f32,
    pub key: f32,
    pub velocity: f32,
    pub slide: f32,
    #[serde(skip)]
    pub seconds: f32,
    #[serde(skip)]
    pub seed: u32,
}
impl Default for Note {
    fn default() -> Self {
        Self {
            beat: 0.,
            length: 0.5,
            key: 60.,
            velocity: 0.8,
            slide: 0.,
            seconds: 0.,
            seed: 0,
        }
    }
}
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Part {
    pub name: String,
    pub instrument: String,
    pub wave: String,
    pub bpm: f32,
    pub beats: f32,
    pub pitch: f32,
    pub attack: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
    pub cutoff: f32,
    pub resonance: f32,
    pub harshness: f32,
    pub detune: f32,
    pub gain: f32,
    pub pan: f32,
    pub delay: f32,
    pub space: f32,
    #[serde(skip_serializing_if = "zero")]
    pub touch: f32,
    /// Per-voice crescendo depth. Each note has its own clock, even under a chord.
    #[serde(skip_serializing_if = "zero")]
    pub swell: f32,
    #[serde(skip_serializing_if = "zero")]
    pub low_cut: f32,
    #[serde(skip_serializing_if = "zero")]
    pub punch: f32,
    #[serde(skip_serializing_if = "zero")]
    pub compression: f32,
    #[serde(skip_serializing_if = "zero")]
    pub width: f32,
    pub notes: Vec<Note>,
}
fn zero(v: &f32) -> bool {
    *v == 0.0
}
impl Default for Part {
    fn default() -> Self {
        Self {
            name: "Keys".into(),
            instrument: "keys".into(),
            wave: "auto".into(),
            bpm: 120.,
            beats: 8.,
            pitch: 0.,
            attack: -1.,
            decay: -1.,
            sustain: -1.,
            release: -1.,
            cutoff: 18000.,
            resonance: 0.1,
            harshness: 0.08,
            detune: 0.12,
            gain: 0.62,
            pan: 0.,
            delay: 0.,
            space: 0.,
            touch: 0.,
            swell: 0.,
            low_cut: 0.,
            punch: 0.,
            compression: 0.,
            width: 0.,
            notes: vec![],
        }
    }
}
impl Part {
    pub fn starter(name: &str, bpm: f32) -> Self {
        let key = root_key(name);
        let pattern: &[(f32, f32)] = match name {
            "kick" => &[
                (0., 0.),
                (1.75, 0.),
                (2.5, 0.),
                (4., 0.),
                (5.5, 0.),
                (6.75, 0.),
            ],
            "snare" | "clap" => &[(1., 0.), (3., 0.), (5., 0.), (7., 0.)],
            "hat" => &[
                (0., 0.),
                (0.5, 0.),
                (1., 0.),
                (1.5, 0.),
                (2., 0.),
                (2.5, 0.),
                (3., 0.),
                (3.5, 0.),
                (4., 0.),
                (4.5, 0.),
                (5., 0.),
                (5.5, 0.),
                (6., 0.),
                (6.5, 0.),
                (7., 0.),
                (7.5, 0.),
            ],
            "open_hat" | "crash" | "noise" | "tom" => &[(0., 0.), (3.5, 0.), (6., 0.)],
            "bass" | "808" => &[
                (0., 0.),
                (1.75, 0.),
                (2.5, 7.),
                (4., 5.),
                (5.5, 3.),
                (6.75, 7.),
            ],
            _ => &[
                (0., 0.),
                (0.5, 3.),
                (1.5, 7.),
                (2.5, 10.),
                (4., 5.),
                (5., 3.),
                (6., 7.),
                (6.75, 0.),
            ],
        };
        let notes = pattern
            .iter()
            .map(|&(beat, d)| Note {
                beat,
                key: key + d,
                length: if name == "hat" { 0.125 } else { 0.68 },
                velocity: if beat.fract() == 0. { 0.9 } else { 0.66 },
                ..Note::default()
            })
            .collect();
        Self {
            touch: 0.65,
            name: name.replace('_', " "),
            instrument: name.into(),
            bpm,
            notes,
            ..Self::default()
        }
    }
    pub fn validate(&self) -> Result<()> {
        ensure!(
            INSTRUMENTS.contains(&self.instrument.as_str())
                && matches!(
                    self.wave.as_str(),
                    "auto" | "sine" | "triangle" | "saw" | "square" | "pulse"
                ),
            "Unknown instrument or waveform"
        );
        ensure!(
            !self.name.trim().is_empty()
                && self.name.len() <= 128
                && !self.name.chars().any(char::is_control),
            "Invalid instrument name"
        );
        ensure!(
            (30.0..=300.).contains(&self.bpm)
                && (0.125..=512.).contains(&self.beats)
                && self.beats * 60. / self.bpm <= 120.,
            "Use 30–300 BPM and parts up to two minutes"
        );
        ensure!(
            [
                self.resonance,
                self.harshness,
                self.detune,
                self.gain,
                self.delay,
                self.space,
                self.touch,
                self.swell,
                self.width,
                self.compression,
                self.punch
            ]
            .iter()
            .all(|x| (0.0..=1.).contains(x))
                && (0.0..=500.).contains(&self.low_cut)
                && self.pan.abs() <= 1.
                && self.pitch.abs() <= 24.
                && (40.0..=20000.).contains(&self.cutoff),
            "Invalid sound or mix control"
        );
        ensure!(
            [self.attack, self.decay, self.release]
                .iter()
                .all(|&x| x == -1. || (0.0..=2.).contains(&x))
                && (self.sustain == -1. || (0.0..=1.).contains(&self.sustain)),
            "Invalid envelope"
        );
        ensure!(self.notes.len() <= 2048, "Limit each part to 2048 notes");
        let mut work = 0.;
        for n in &self.notes {
            ensure!(
                (0.0..self.beats).contains(&n.beat)
                    && (0.001..=512.).contains(&n.length)
                    && (0.0..=127.).contains(&n.key)
                    && (0.0..=1.).contains(&n.velocity)
                    && n.slide.abs() <= 24.,
                "Invalid note"
            );
            work += n.length.min(self.beats - n.beat) * 60. / self.bpm;
        }
        ensure!(work <= 900., "Too many overlapping notes");
        Ok(())
    }
    pub fn sample(&self, beat: f32) -> usize {
        (beat as f64 * (60 * RATE) as f64 / self.bpm as f64).round() as usize
    }
    pub fn frame(&self, beat: f32, fps: u32) -> u64 {
        (self.sample(beat) as u64 * fps as u64 + RATE as u64 / 2) / RATE as u64
    }
    pub fn render(&self) -> Result<Vec<u8>> {
        self.validate()?;
        let size = self.sample(self.beats);
        let mut dry = vec![0f32; size];
        for note in &self.notes {
            let mut n = note.clone();
            n.seconds = n.length * 60. / self.bpm;
            n.seed = n.beat.to_bits().rotate_left(9) ^ n.key.to_bits();
            voice::synth(self, &n, RATE as u32, &mut dry[self.sample(n.beat)..]);
        }
        let mut wav = Vec::with_capacity(44 + size * 4);
        let bytes = (size * 4) as u32;
        wav.extend(b"RIFF");
        wav.extend((36 + bytes).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        for v in [16, 0x20001, RATE as u32, (RATE * 4) as u32, 0x100004] {
            wav.extend(v.to_le_bytes())
        }
        wav.extend(b"data");
        wav.extend(bytes.to_le_bytes());
        let pan = (self.pan + 1.) * std::f32::consts::FRAC_PI_4;
        let gain = [pan.cos() * self.gain, pan.sin() * self.gain];
        let mut echo = vec![0f32; self.sample(0.75)];
        // Four incommensurate lines, damped orthogonal feedback and stereo taps.
        let mut lines = [1493, 1877, 2203, 2539].map(|len| vec![0f32; len]);
        let mut damp = [0f32; 4];
        let mut channel = dynamics::Channel::new(self);
        // Unequal taps add stereo early reflections without changing the mono sum.
        let mut history = [0f32; 1024];
        for (i, x) in dry.into_iter().enumerate() {
            let x = channel.process(x, self);
            history[i % 1024] = x;
            let side = self.width
                * 0.27
                * (history[(i + 1024 - 613) % 1024] - history[(i + 1024 - 947) % 1024]);
            let len = echo.len();
            let tap = echo[i % len];
            echo[i % len] = x + tap * 0.39;
            let direct = x + tap * self.delay;
            if self.space > 0. {
                for j in 0..4 {
                    let line = &lines[j];
                    damp[j] += 0.52 * (line[i % line.len()] - damp[j]);
                }
                let sum = damp.iter().sum::<f32>() * 0.5;
                for j in 0..4 {
                    let len = lines[j].len();
                    lines[j][i % len] = direct + 0.77 * (sum - damp[j]);
                }
            }
            let fade = ((size - i - 1) as f32 / 480.).min(1.);
            for j in 0..2 {
                let wet = (damp[j] + damp[j + 2]) * 0.43 * self.space;
                let spread = side * gain[0].min(gain[1]).max(0.);
                let sample =
                    ((direct + wet) * gain[j] + if j == 0 { spread } else { -spread }) * fade;
                ensure!(sample.is_finite(), "Unstable voice");
                // Leave mix headroom. Soft knee only on unusually dense chords.
                let level = sample * 0.78;
                let level = if level.abs() > 0.8 {
                    level.signum() * (0.8 + 0.19 * ((level.abs() - 0.8) / 0.19).tanh())
                } else {
                    level
                };
                wav.extend(((level * 32767.).round() as i16).to_le_bytes());
            }
        }
        Ok(wav)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sample_and_frame_clocks_never_accumulate_error() {
        let p = Part::starter("hat", 104.);
        assert_eq!(p.sample(64.), 1_772_308);
        for fps in [24, 25, 30, 50, 60] {
            for index in 0..1024 {
                let beat = index as f32 * 0.125;
                let exact = beat as f64 * 60. * fps as f64 / 104.;
                assert!((p.frame(beat, fps) as f64 - exact).abs() <= 0.501);
            }
        }
    }
    #[test]
    fn every_patch_produces_repeatable_random_access_pcm() {
        for name in INSTRUMENTS {
            let mut p = Part::starter(name, 120.);
            p.beats = 0.5;
            p.notes.truncate(1);
            p.notes[0].beat = 0.125;
            for wave in ["auto", "sine", "saw", "triangle", "square", "pulse"] {
                p.wave = wave.into();
                let buf = p.render().unwrap();
                assert_eq!(buf.len(), 44 + 12000 * 4);
                assert_eq!(buf, p.render().unwrap());
                assert!(buf[44..44 + 3000 * 4].iter().all(|b| *b == 0));
                assert!(buf[44..].iter().any(|b| *b != 0), "{name} {wave}");
            }
        }
    }
    #[test]
    fn bad_scores_are_rejected_before_allocating() {
        let mut p = Part::starter("piano", 0.);
        assert!(p.render().is_err());
        p.bpm = 120.;
        p.notes[0].key = f32::NAN;
        assert!(p.render().is_err());
        p.notes[0].key = 60.;
        p.beats = f32::INFINITY;
        assert!(p.render().is_err());
    }
}
