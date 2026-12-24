//! Factory sounds are recipes, never references stored in a project.
//! Instantiate one into an ordinary Part, or dress an existing performance.
use super::{Note, Part};
use anyhow::{ensure, Result};
use serde::Serialize;

#[derive(Serialize)]
pub struct Preset {
    pub family: &'static str,
    pub id: &'static str,
    pub name: &'static str,
    pub instrument: &'static str,
    pub phrase: &'static str,
    pub wave: &'static str,
    #[serde(skip)]
    settings: Settings,
}

struct Settings {
    notes: &'static [Event],
    register: i16,
    filter: [f32; 4],
    envelope: [f32; 4],
    space: [f32; 3],
    shape: [f32; 4],
}

impl Preset {
    /// Apply the designed tone and its ambience without disturbing the user's
    /// performance, tuning, title, channel level, balance or dynamics.
    pub fn apply(&self, p: &mut Part) {
        let s = &self.settings;
        p.instrument = self.instrument.into();
        p.wave = self.wave.into();
        [p.cutoff, p.resonance, p.harshness, p.detune] = s.filter;
        [p.attack, p.decay, p.sustain, p.release] = s.envelope;
        [p.width, p.space, p.delay] = s.space;
        p.touch = 1.;
        p.swell = s.shape[0];
    }

    pub fn matches(&self, p: &Part) -> bool {
        let s = &self.settings;
        p.instrument == self.instrument
            && p.wave == self.wave
            && [p.cutoff, p.resonance, p.harshness, p.detune] == s.filter
            && [p.attack, p.decay, p.sustain, p.release] == s.envelope
            && [p.width, p.space, p.delay] == s.space
            && p.touch == 1.
            && p.swell == s.shape[0]
    }

    /// Part and sequence are independent. Register and transposition belong
    /// to the new notes, never to the channel's pitch adjustment.
    pub fn part(&self, bpm: f32, transpose: i16) -> Result<Part> {
        ensure!(
            (-24..=24).contains(&transpose),
            "Transpose by up to 24 semitones"
        );
        let s = &self.settings;
        let mut p = Part {
            name: self.name.into(),
            bpm,
            beats: 8.,
            gain: s.shape[1],
            punch: s.shape[2],
            compression: s.shape[3],
            notes: s
                .notes
                .iter()
                .map(|&(step, key, length, velocity)| Note {
                    beat: step * 0.25,
                    key: (key + s.register + transpose) as f32,
                    length: length * 0.25,
                    velocity: velocity as f32 / 100.,
                    ..Note::default()
                })
                .collect(),
            ..Part::default()
        };
        self.apply(&mut p);
        p.validate()?;
        Ok(p)
    }
}

pub fn get(id: &str) -> Option<&'static Preset> {
    BANK.iter().find(|p| p.id == id)
}

pub fn families() -> impl Iterator<Item = &'static [Preset]> {
    BANK.chunk_by(|a, b| a.family == b.family)
}

// Sixteenth-note onset, MIDI pitch, sixteenth-note duration, velocity percent.
// Fractional onsets provide small pushes and strummed chords. The phrases
// share two measures in D minor (Dm9, Bbmaj7, Gm9, A7sus to A7).
type Event = (f32, i16, f32, u8);
#[rustfmt::skip]
mod patterns {
    use super::Event;
    pub const BROKEN: &[Event] = &[
        (0.,38,7.,64),(0.13,57,6.,58),(1.91,65,4.,67),(4.,69,3.8,78),(6.1,76,1.7,62),
        (8.,34,7.,70),(8.15,53,6.,61),(9.97,62,5.,54),(12.1,69,3.,70),(14.,65,1.6,54),
        (16.,43,7.,63),(18.,58,5.2,58),(19.91,65,3.,70),(22.08,69,1.8,63),
        (24.,45,6.7,71),(24.11,55,6.5,62),(26.,62,1.9,69),(28.,61,2.9,64),(30.12,64,1.2,46),
    ];
    pub const VELVET: &[Event] = &[
        (0.,50,6.5,59),(0.08,57,6.4,49),(0.14,64,6.3,56),(0.22,65,6.2,67),
        (8.03,46,5.,53),(8.14,57,4.95,57),(8.18,62,4.9,65),(8.27,65,4.8,50),
        (14.,69,1.5,54),(16.,43,6.,63),(16.08,53,5.9,57),(16.17,58,5.8,62),(16.24,62,5.8,70),
        (24.,45,6.5,60),(24.13,55,6.5,56),(24.16,62,3.2,60),(24.22,64,6.,55),(28.14,61,2.5,50),
    ];
    pub const PULSE: &[Event] = &[
        (0.,50,2.,74),(0.06,65,2.,75),(3.13,57,1.7,54),(6.,64,1.5,63),
        (8.1,46,4.,70),(8.15,62,3.,58),(11.2,57,2.,68),(13.99,65,1.4,52),
        (16.,43,3.,79),(16.06,58,2.,71),(19.,62,1.8,60),(22.,65,1.2,63),
        (24.09,45,4.,72),(24.17,64,2.,63),(27.,55,3.,67),(28.,61,2.,62),(30.1,57,1.,50),
    ];
    pub const SUSPENSION: &[Event] = &[
        (0.,57,15.5,52),(0.17,65,15.,56),(0.37,62,21.8,67),
        (16.,58,7.5,74),(16.14,65,7.3,58),(24.,55,6.1,76),(24.08,64,6.,66),
        (24.17,62,3.7,75),(28.,61,2.2,69),
    ];
    pub const BOW: &[Event] = &[
        (0.,50,7.7,54),(8.,46,7.8,66),(16.,43,7.7,82),(24.,45,6.6,90),
    ];
    pub const RISE: &[Event] = &[
        (0.,65,10.,46),(10.,69,4.,55),(14.,70,6.,62),(20.,74,3.9,80),
        (24.,76,4.,90),(28.,73,2.3,69),
    ];
    pub const ANSWER: &[Event] = &[
        (2.05,69,3.1,58),(5.79,65,1.,62),(6.94,64,1.,54),(8.,62,5.8,68),
        (16.11,65,2.8,61),(19.,67,2.,71),(21.,69,1.9,81),(24.,64,3.5,61),(28.,61,2.2,47),
    ];
    pub const SPICCATO: &[Event] = &[
        (0.,50,1.5,73),(2.,57,0.9,48),(4.,62,1.,59),(6.,65,1.1,68),
        (8.,46,1.6,76),(10.,53,0.9,56),(12.,57,1.,66),(14.,62,1.1,72),
        (16.,43,1.3,81),(18.,50,0.9,55),(20.,55,1.1,69),(22.,58,1.1,76),
        (24.,45,1.7,87),(26.,52,0.9,55),(28.,55,1.2,71),(30.,61,1.1,85),
    ];
    pub const PEDAL: &[Event] = &[(0.,26,7.66,79),(8.,34,7.42,71),(16.,31,7.42,91),(24.,33,6.83,84)];
    pub const BREAKS: &[Event] = &[
        (0.,26,5.15,85),(6.,38,1.4,63),(8.,34,4.5,80),(13.88,34,1.2,65),
        (16.,31,4.7,92),(22.,31,1.45,70),(24.,33,3.3,85),(27.82,45,0.9,66),(29.,33,1.9,74),
    ];
    pub const POWER: &[Event] = &[
        (0.,50,3.,88),(0.05,57,3.,79),(3.89,50,1.,60),(6.,50,1.2,73),
        (8.,46,4.,76),(8.04,53,4.,66),(14.,46,1.,63),
        (16.,43,2.4,88),(16.07,50,2.4,75),(19.,43,1.4,67),(22.,43,1.5,76),
        (24.,45,4.8,90),(24.05,52,4.8,84),(28.92,45,1.5,68),
    ];
    pub const SWEEP: &[Event] = &[
        (0.,50,6.6,72),(0.16,57,6.,58),(0.32,62,6.1,63),(0.47,65,5.7,58),
        (8.,46,7.,76),(8.11,53,6.1,59),(8.21,58,6.1,69),(8.33,62,6.,66),
        (16.,43,7.,81),(16.15,50,6.,61),(16.34,58,6.,69),(16.48,62,6.,70),
        (24.,45,5.7,84),(24.14,52,5.6,68),(24.26,55,5.5,71),(24.39,61,5.5,76),
    ];
    pub const KICK: &[Event] = &[(0.,36,3.,90),(6.,36,1.5,62),(8.,36,3.,78),(16.,36,4.,93),(22.,36,1.5,74),(27.92,36,2.5,85)];
    pub const BACKBEAT: &[Event] = &[(4.06,38,2.8,76),(11.98,38,2.8,86),(18.08,38,0.9,29),(20.04,38,3.,83),(27.95,38,3.,94)];
    pub const ROLL: &[Event] = &[
        (0.,43,3.,62),(7.,48,1.8,44),(8.,43,4.,74),(16.,43,3.,80),(20.,48,1.5,49),
        (22.,48,1.5,56),(24.,50,1.7,63),(26.,50,1.3,73),(27.,48,1.,79),(28.,43,3.,97),
    ];
    pub const AIR: &[Event] = &[(0.,49,7.,59),(14.,49,1.87,36),(16.,49,12.,85)];
    pub const LIFT: &[Event] = &[(0.,60,13.9,54),(16.,60,12.,82)];
    pub const TICKS: &[Event] = &[
        (0.,42,0.76,58),(2.13,42,0.7,38),(4.,42,0.9,67),(6.12,42,0.72,43),
        (8.,42,0.7,58),(10.14,42,0.75,46),(12.,42,0.73,69),(15.,42,0.51,39),
        (16.,42,0.8,72),(18.1,42,0.7,46),(20.,42,1.,77),(22.1,42,0.6,55),
        (24.,42,0.7,63),(26.14,42,0.7,50),(28.,42,1.,75),(30.2,42,0.6,43),
    ];
}

// Registers shift the performance only. For pitched parts these voicings
// stay within an instrument's usable register and across the relative key.
macro_rules! patch {
    ($family:literal, $id:literal, $name:literal, $voice:literal, $phrase:ident, $register:expr,
     $filter:expr, $envelope:expr, $space:expr, $shape:expr $(, $wave:literal)?) => {
        Preset {
            family: $family, id: $id, name: $name, instrument: $voice,
            phrase: stringify!($phrase),
            wave: patch!(@wave $($wave)?),
            settings: Settings {
                notes: patterns::$phrase, register: $register,
                filter: $filter, envelope: $envelope, space: $space, shape: $shape,
            }
        }
    };
    (@wave) => { "auto" };
    (@wave $name:literal) => { $name };
}

// Per row:
//  family, id, display name, voice, phrase, register
//  [cutoff Hz, resonance, drive, detune] [attack s, decay s, sustain, release s]
//  [width, room, delay] [swell, gain, punch, compression] [optional oscillator]
// -1 keeps the native voice's envelope for the specified segment.
#[rustfmt::skip]
pub static BANK: &[Preset] = &[
    patch!("Orchestra", "concert-violin", "First violins", "violin", ANSWER, 10,
        [9700.,0.09,0.08,0.58],[0.059,0.64,0.92,0.38],[0.48,0.39,0.],[0.,0.54,0.02,0.06]),
    patch!("Orchestra", "concert-viola", "Viola section", "viola", SUSPENSION, 0,
        [8300.,0.09,0.08,0.44],[0.073,0.65,0.9,0.37],[0.48,0.39,0.],[0.,0.54,0.02,0.06]),
    patch!("Orchestra", "concert-cello", "Cello section", "cello", BOW, 0,
        [6900.,0.09,0.08,0.41],[0.075,0.68,0.88,0.42],[0.48,0.39,0.],[0.,0.54,0.02,0.06]),
    patch!("Orchestra", "concert-horn", "Concert horns", "horn", BOW, -5,
        [4900.,0.09,0.08,0.29],[0.049,0.51,0.84,0.35],[0.48,0.39,0.],[0.,0.54,0.02,0.06]),
    patch!("Orchestra", "concert-trumpet", "Trumpet choir", "trumpet", SPICCATO, 0,
        [8600.,0.09,0.08,0.24],[0.025,0.43,0.81,0.3],[0.48,0.39,0.],[0.,0.54,0.02,0.06]),
    patch!("Orchestra", "concert-piccolo", "Air piccolo", "piccolo", ANSWER, 18,
        [13800.,0.09,0.08,0.02],[0.017,0.26,0.79,0.18],[0.48,0.39,0.],[0.,0.54,0.02,0.06]),
    patch!("Orchestra", "concert-clarinet", "Solo clarinet", "clarinet", ANSWER, 0,
        [6700.,0.09,0.08,0.04],[0.019,0.44,0.8,0.19],[0.48,0.39,0.],[0.,0.54,0.02,0.06]),
    patch!("Orchestra", "concert-harp", "Concert harp", "harp", BROKEN, 0,
        [13600.,0.09,0.08,0.18],[0.0015,1.8,0.52,0.59],[0.48,0.39,0.],[0.,0.54,0.02,0.06]),
    patch!("Orchestra", "concert-pizz", "Pizzicato section", "pizz", SPICCATO, -5,
        [6800.,0.09,0.08,0.23],[0.002,0.75,0.26,0.24],[0.48,0.39,0.],[0.,0.54,0.02,0.06]),
    patch!("Orchestra", "concert-glock", "Orchestral bells", "glock", RISE, 17,
        [17500.,0.09,0.08,0.14],[0.0008,1.9,0.36,0.76],[0.48,0.39,0.],[0.,0.54,0.02,0.06]),
    patch!("Orchestra", "concert-timpani", "Concert timpani", "timpani", ROLL, -7,
        [1400.,0.09,0.08,0.18],[0.003,1.6,0.33,0.61],[0.48,0.39,0.],[0.,0.54,0.02,0.06]),
    patch!("Orchestra", "concert-suspended", "Suspended cymbal", "suspended", RISE, 0,
        [16700.,0.09,0.08,0.04],[0.43,0.7,0.69,0.85],[0.48,0.39,0.],[0.,0.54,0.02,0.06]),
    patch!("Pianos", "concert-grand", "Concert grand", "piano", BROKEN, 0,
        [8800.,0.08,0.04,0.25],[-1.,-1.,0.106,0.74],[0.33,0.19,0.0],[0.,0.56,0.09,0.08]),
    patch!("Pianos", "felt-upright", "Felt upright", "piano", VELVET, 0,
        [2800.,0.03,0.01,0.11],[0.012,1.75,0.08,0.38],[0.18,0.15,0.0],[0.,0.59,0.,0.09]),
    patch!("Pianos", "bright-grand", "Bright grand", "piano", PULSE, 0,
        [12000.,0.12,0.14,0.4],[0.001,1.9,0.13,0.41],[0.31,0.12,0.],[0.,0.49,0.16,0.12]),
    patch!("Pianos", "saloon", "Saloon upright", "piano", PULSE, 0,
        [7300.,0.24,0.21,0.86],[0.001,1.08,0.055,0.16],[0.18,0.06,0.],[0.,0.45,0.23,0.27]),
    patch!("Pianos", "glass-grand", "Glass grand", "piano", BROKEN, 12,
        [14200.,0.13,0.085,0.34],[0.003,-1.,0.135,1.3],[0.51,0.35,0.14],[0.,0.41,0.05,0.05]),
    patch!("Pianos", "practice-room", "Practice room", "piano", BROKEN, 0,
        [5200.,0.051,0.07,0.31],[0.003,1.29,0.04,0.21],[0.07,0.055,0.],[0.,0.66,0.07,0.17]),
    patch!("Pianos", "midnight-grand", "Midnight grand", "piano", VELVET, -12,
        [4300.,0.1,0.035,0.16],[0.008,1.93,0.12,0.9],[0.34,0.27,0.],[0.,0.43,0.03,0.09]),

    patch!("Electric keys", "stage-keys", "Stage tines", "keys", VELVET, 0,
        [4600.,0.16,0.1,0.16],[0.004,1.56,0.18,0.52],[0.23,0.14,0.],[0.,0.51,0.08,0.14]),
    patch!("Electric keys", "reed-keys", "Reed piano", "keys", PULSE, 0,
        [6800.,0.4,0.32,0.07],[0.002,0.74,0.16,0.16],[0.12,0.08,0.],[0.,0.46,0.22,0.29]),
    patch!("Electric keys", "soft-tines", "Soft tines", "keys", BROKEN, 0,
        [1900.,0.1,0.025,0.28],[0.016,1.94,0.26,0.92],[0.39,0.22,0.15],[0.,0.54,0.,0.08]),
    patch!("Electric keys", "tube-organ", "Tube organ", "organ", SUSPENSION, 0,
        [5100.,0.13,0.41,0.09],[0.009,0.14,0.81,0.085],[0.28,0.22,0.],[0.14,0.33,0.08,0.2]),
    patch!("Electric keys", "cathedral", "Cathedral pipes", "organ", SUSPENSION, -12,
        [6100.,0.12,0.05,0.21],[0.128,1.28,0.94,1.42],[0.59,0.39,0.],[0.47,0.4,0.,0.06]),

    patch!("Strings", "low-strings", "Low strings", "strings", BOW, -12,
        [4200.,0.07,0.095,0.39],[0.085,0.72,0.91,0.45],[0.18,0.19,0.],[0.41,0.59,0.02,0.08]),
    patch!("Strings", "chamber-strings", "Chamber strings", "strings", SUSPENSION, 0,
        [7900.,0.06,0.04,0.46],[0.13,0.67,0.87,0.72],[0.44,0.29,0.],[0.32,0.44,0.,0.04]),
    patch!("Strings", "rising-violins", "Rising violins", "strings", RISE, 12,
        [9300.,0.13,0.045,0.36],[0.19,0.9,0.94,0.63],[0.58,0.33,0.],[0.74,0.56,0.,0.07]),
    patch!("Strings", "solo-cello", "Solo cello", "strings", ANSWER, -12,
        [5600.,0.19,0.14,0.07],[0.071,0.52,0.94,0.26],[0.08,0.14,0.],[0.32,0.64,0.09,0.14]),
    patch!("Strings", "viola-pulse", "Viola spiccato", "strings", SPICCATO, 0,
        [6700.,0.11,0.08,0.24],[0.014,0.19,0.23,0.09],[0.31,0.23,0.],[0.,0.63,0.22,0.11]),
    patch!("Strings", "arc-strings", "Orchestral swell", "strings", SUSPENSION, 0,
        [7100.,0.095,0.095,0.71],[0.51,1.31,0.97,1.06],[0.74,0.34,0.],[0.91,0.42,0.,0.03]),
    patch!("Strings", "pizzicato", "Plucked strings", "pluck", SPICCATO, 0,
        [4600.,0.24,0.065,0.18],[0.001,0.34,0.025,0.18],[0.27,0.24,0.],[0.,0.62,0.11,0.14]),

    patch!("Winds & brass", "round-horns", "Round horns", "brass", BOW, 0,
        [6500.,0.09,0.12,0.28],[0.083,0.77,0.79,0.36],[0.36,0.29,0.],[0.64,0.59,0.09,0.08]),
    patch!("Winds & brass", "muted-brass", "Muted brass", "brass", PULSE, 0,
        [2400.,0.47,0.09,0.12],[0.014,0.24,0.47,0.11],[0.17,0.16,0.],[0.05,0.44,0.18,0.19]),
    patch!("Winds & brass", "low-brass", "Low brass choir", "brass", POWER, -12,
        [4200.,0.17,0.24,0.49],[0.048,0.42,0.75,0.28],[0.31,0.21,0.],[0.27,0.39,0.11,0.08]),
    patch!("Winds & brass", "fanfare", "Fanfare", "brass", RISE, 0,
        [9800.,0.21,0.28,0.31],[0.021,0.45,0.88,0.29],[0.4,0.26,0.],[0.53,0.5,0.14,0.16]),
    patch!("Winds & brass", "silk-flute", "Silk flute", "flute", ANSWER, 12,
        [7500.,0.02,0.015,0.06],[0.052,0.68,0.88,0.31],[0.14,0.25,0.],[0.35,0.55,0.,0.06]),
    patch!("Winds & brass", "alto-flute", "Alto flute", "flute", RISE, 0,
        [4100.,0.12,0.075,0.14],[0.097,1.2,0.74,0.42],[0.24,0.28,0.06],[0.43,0.64,0.04,0.11]),

    patch!("Bass", "deep-sub", "Deep sub", "808", PEDAL, 0,
        [1300.,0.05,0.13,0.],[0.008,1.62,0.82,0.105],[0.,0.,0.],[0.23,0.69,0.02,0.08]),
    patch!("Bass", "pressure-808", "Pressure 808", "808", BREAKS, 0,
        [2200.,0.12,0.39,0.],[0.001,1.18,0.61,0.057],[0.,0.,0.],[0.,0.58,0.23,0.19]),
    patch!("Bass", "floor-shaker", "Floor shaker", "808", PEDAL, 0,
        [510.,0.28,0.29,0.031],[0.029,1.9,0.91,0.14],[0.,0.,0.],[0.76,0.65,0.,0.11]),
    patch!("Bass", "fret-bass", "Finger bass", "bass", BREAKS, 12,
        [3100.,0.15,0.14,0.045],[0.004,0.41,0.69,0.067],[0.03,0.027,0.],[0.,0.58,0.12,0.23]),
    patch!("Bass", "fuzz-bass", "Fuzz bass", "bass", POWER, -12,
        [2650.,0.37,0.81,0.115],[0.002,0.61,0.73,0.12],[0.06,0.04,0.],[0.,0.34,0.17,0.23]),
    patch!("Bass", "analog-bass", "Resonant bass", "bass", BREAKS, 12,
        [590.,0.62,0.29,0.17],[0.009,0.32,0.62,0.082],[0.04,0.,0.],[0.,0.49,0.14,0.26],"saw"),

    patch!("Guitars", "desert-guitar", "Desert guitar", "guitar", SWEEP, 0,
        [8500.,0.12,0.03,0.2],[0.004,1.62,0.084,0.35],[0.25,0.19,0.],[0.,0.47,0.08,0.12]),
    patch!("Guitars", "cedar-guitar", "Cedar fingerstyle", "guitar", BROKEN, 0,
        [4100.,0.02,0.028,0.075],[0.008,1.27,0.069,0.28],[0.17,0.13,0.],[0.,0.61,0.09,0.12]),
    patch!("Guitars", "arena", "Arena distortion", "guitar", POWER, 0,
        [4300.,0.18,0.63,0.3],[0.002,1.12,0.53,0.19],[0.45,0.11,0.],[0.,0.34,0.13,0.29]),
    patch!("Guitars", "palm-mute", "Palm mute", "guitar", POWER, 0,
        [2950.,0.26,0.68,0.125],[0.002,0.19,0.071,0.053],[0.25,0.06,0.],[0.,0.48,0.32,0.28]),
    patch!("Guitars", "wide-fuzz", "Wide fuzz", "guitar", BOW, 0,
        [3850.,0.32,0.95,0.55],[0.043,1.22,0.77,0.35],[0.63,0.17,0.08],[0.16,0.42,0.065,0.39]),
    patch!("Guitars", "glass-slide", "Glass slide", "guitar", ANSWER, 0,
        [6400.,0.09,0.15,0.23],[0.024,1.39,0.34,0.63],[0.36,0.3,0.22],[0.24,0.55,0.,0.12]),

    patch!("Synths", "velvet-lead", "Velvet lead", "lead", ANSWER, 0,
        [2600.,0.26,0.115,0.12],[0.036,0.29,0.77,0.27],[0.23,0.19,0.14],[0.12,0.51,0.05,0.19]),
    patch!("Synths", "acid", "Acid line", "lead", SPICCATO, 0,
        [1600.,0.73,0.41,0.23],[0.002,0.15,0.18,0.064],[0.16,0.11,0.12],[0.,0.39,0.24,0.27],"saw"),
    patch!("Synths", "hard-sync", "Cutting lead", "lead", RISE, 0,
        [6100.,0.32,0.69,0.47],[0.011,0.46,0.67,0.21],[0.44,0.19,0.12],[0.28,0.39,0.06,0.33]),
    patch!("Synths", "tape-pad", "Tape pad", "pad", SUSPENSION, 0,
        [2600.,0.11,0.12,0.37],[0.26,1.48,0.86,1.23],[0.61,0.28,0.11],[0.37,0.42,0.,0.05]),
    patch!("Synths", "aurora", "Aurora pad", "pad", RISE, 12,
        [7100.,0.21,0.105,0.65],[0.37,1.52,0.89,1.41],[0.74,0.4,0.19],[0.6,0.53,0.,0.16]),
    patch!("Synths", "slow-current", "Slow current", "pad", PEDAL, 12,
        [1250.,0.29,0.28,0.37],[0.46,1.68,0.83,0.72],[0.39,0.22,0.],[0.73,0.47,0.,0.11]),
    patch!("Synths", "wire-pluck", "Wire pluck", "pluck", PULSE, 0,
        [4400.,0.42,0.25,0.085],[0.002,0.57,0.025,0.24],[0.38,0.19,0.35],[0.,0.51,0.11,0.17]),

    patch!("Mallets & effects", "vibes", "Soft mallets", "bell", ANSWER, 0,
        [2800.,0.07,0.028,0.12],[0.009,1.62,0.025,0.71],[0.26,0.22,0.],[0.,0.55,0.04,0.09]),
    patch!("Mallets & effects", "towers", "Tower bells", "bell", BOW, -12,
        [5600.,0.14,0.23,0.31],[0.005,-1.,0.09,1.07],[0.51,0.44,0.],[0.,0.47,0.05,0.08]),
    patch!("Mallets & effects", "celeste", "Celeste", "bell", BROKEN, 12,
        [9400.,0.06,0.043,0.26],[0.005,1.12,0.021,0.83],[0.35,0.28,0.13],[0.,0.39,0.05,0.11]),
    patch!("Mallets & effects", "wind-rise", "Filtered wind rise", "noise", LIFT, 0,
        [4900.,0.2,0.05,0.1],[1.44,1.,0.86,0.63],[0.69,0.31,0.04],[0.86,0.3,0.,0.04]),
    patch!("Mallets & effects", "impact", "Wide impact", "noise", AIR, 0,
        [7300.,0.48,0.27,0.2],[0.001,0.52,0.025,0.34],[0.61,0.33,0.12],[0.,0.38,0.19,0.17]),

    patch!("Drums", "concert-toms", "Concert toms", "tom", ROLL, -4,
        [4900.,0.16,0.095,0.08],[0.001,0.86,0.0,0.51],[0.26,0.24,0.],[0.,0.57,0.18,0.14]),
    patch!("Drums", "war-drums", "Low war drums", "tom", ROLL, -10,
        [3100.,0.21,0.22,0.24],[0.001,1.17,0.0,0.57],[0.16,0.22,0.],[0.,0.52,0.16,0.2]),
    patch!("Drums", "studio-kick", "Studio kick", "kick", KICK, 0,
        [8900.,0.12,0.075,0.],[-1.,0.59,0.,0.26],[0.,0.025,0.],[0.,0.7,0.12,0.19]),
    patch!("Drums", "floor-kick", "Floor kick", "kick", KICK, -3,
        [4600.,0.19,0.24,0.],[-1.,0.68,0.,0.36],[0.,0.,0.],[0.,0.62,0.21,0.25]),
    patch!("Drums", "steel-snare", "Steel snare", "snare", BACKBEAT, 0,
        [12800.,0.13,0.22,0.12],[-1.,0.51,0.,0.31],[0.18,0.19,0.],[0.,0.58,0.09,0.18]),
    patch!("Drums", "brushed-snare", "Damped snare", "snare", BACKBEAT, -2,
        [5900.,0.06,0.025,0.12],[0.003,0.29,0.,0.16],[0.12,0.09,0.],[0.,0.51,0.05,0.11]),
    patch!("Drums", "loft-clap", "Loft clap", "clap", BACKBEAT, 1,
        [9900.,0.14,0.14,0.32],[-1.,0.4,0.,0.29],[0.37,0.22,0.06],[0.,0.53,0.09,0.14]),
    patch!("Drums", "closed-hats", "Closed hats", "hat", TICKS, 0,
        [13100.,0.06,0.03,0.12],[-1.,0.097,0.,0.048],[0.18,0.07,0.],[0.,0.4,0.08,0.06]),
    patch!("Drums", "wash", "Cymbal wash", "crash", AIR, 0,
        [15800.,0.04,0.045,0.16],[0.007,-1.,0.,1.49],[0.53,0.27,0.],[0.,0.43,0.04,0.09]),
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn bank_has_unique_sorted_groups_and_valid_playable_phrases() {
        let mut ids = HashSet::new();
        let mut groups = HashSet::new();
        for group in families() {
            assert!(groups.insert(group[0].family));
            for sound in group {
                assert!(ids.insert(sound.id));
                assert!(!crate::INSTRUMENTS.contains(&sound.id));
                for (bpm, offset) in [(30., -24), (96., 0), (300., 24)] {
                    let part = sound.part(bpm, offset).unwrap();
                    assert!(sound.matches(&part));
                    assert_eq!(part.beats, 8.);
                    assert!(!part.notes.is_empty());
                    assert!(part.notes.windows(2).all(|n| n[0].beat <= n[1].beat));
                    assert!(part.notes.iter().all(|n| n.beat + n.length <= part.beats));
                    assert_eq!(
                        BANK.iter()
                            .filter(|candidate| candidate.matches(&part))
                            .count(),
                        1
                    );
                }
            }
        }
        assert!(get("concert-grand").unwrap().part(120., 25).is_err());
        assert!(get("concert-grand").unwrap().part(f32::NAN, 0).is_err());
    }

    #[test]
    fn apply_preserves_the_performance_and_balance() {
        let mut part = Part::starter("piano", 93.);
        part.notes[1].key += 0.35;
        part.notes[0].slide = -2.;
        part.pitch = 3.;
        part.gain = 0.47;
        part.pan = -0.25;
        part.compression = 0.12;
        let original = part.clone();
        let sound = get("chamber-strings").unwrap();
        sound.apply(&mut part);
        assert!(sound.matches(&part));
        assert_eq!(part.notes, original.notes);
        assert_eq!(part.name, original.name);
        assert_eq!(part.bpm, original.bpm);
        assert_eq!(part.beats, original.beats);
        assert_eq!(part.pitch, original.pitch);
        assert_eq!(part.gain, original.gain);
        assert_eq!(part.pan, original.pan);
        assert_eq!(part.compression, original.compression);
        part.cutoff -= 10.;
        assert!(!sound.matches(&part));
    }

    #[test]
    fn every_sound_renders_audible_audio() {
        for preset in BANK {
            let mut part = preset.part(120., 0).unwrap();
            part.notes.truncate(1);
            part.notes[0].beat = 0.;
            part.beats = 2.;
            let pcm = part.render().unwrap();
            let peak = pcm[44..]
                .chunks_exact(2)
                .map(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs())
                .max()
                .unwrap();
            assert!(peak > 16 && peak < 32767, "{} peak {}", preset.id, peak);
        }
    }
}
