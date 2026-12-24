//! One additive, mono voice. All oscillator, filter and random state is local to
//! the note, so rendering a passage again does not depend on earlier renders.
mod acoustic;
mod orchestra;
use super::{Note, Part};
use std::f32::consts::{PI, TAU};

#[derive(Clone, Copy)]
enum Voice {
    Kick,
    Snare,
    Clap,
    Hat,
    Crash,
    Tom,
    Sub,
    Bass,
    Lead,
    Pad,
    Keys,
    Piano,
    Pluck,
    Strings,
    Brass,
    Bell,
    Guitar,
    Organ,
    Flute,
    Noise,
}

struct Envelope {
    attack: f32,
    decay: f32,
    sustain: f32,
    release: f32,
}

fn patch(p: &Part, key: f32) -> (Voice, f32, Envelope) {
    use Voice::*;
    // The drum heads have their own tuning at the standard percussion keys.
    // Other instruments track concert pitch, including the sustained 808.
    let hz = 440.0 * 2.0_f32.powf((key + p.pitch - 69.0) / 12.0);
    let drum = |root, center: f32| center * 2.0_f32.powf((key + p.pitch - root) / 12.0);
    let (voice, freq, a, d, s, r) = match p.instrument.as_str() {
        "kick" => (Kick, drum(36.0, 52.0), 0.0004, 0.59, 0.0, 0.37),
        "snare" => (Snare, drum(38.0, 185.0), 0.0006, 0.40, 0.0, 0.29),
        "clap" => (Clap, drum(39.0, 1140.0), 0.0003, 0.36, 0.0, 0.31),
        "hat" => (Hat, drum(42.0, 3840.0), 0.0002, 0.108, 0.0, 0.06),
        "open_hat" => (Hat, drum(46.0, 3660.0), 0.0005, 0.74, 0.0, 0.54),
        "crash" => (Crash, drum(49.0, 2300.0), 0.003, 2.7, 0.0, 1.92),
        "tom" => (Tom, drum(45.0, 119.0), 0.0008, 0.74, 0.0, 0.44),
        "808" => (Sub, hz, 0.002, 1.35, 0.56, 0.32),
        "bass" => (Bass, hz, 0.004, 0.34, 0.69, 0.12),
        "pad" => (Pad, hz, 0.28, 1.2, 0.8, 1.68),
        "keys" => (Keys, hz, 0.005, 1.58, 0.21, 0.49),
        "piano" => (Piano, hz, 0.002, 2.9, 0.085, 0.36),
        "pluck" => (Pluck, hz, 0.001, 0.63, 0.0, 0.34),
        "strings" => (Strings, hz, 0.118, 0.65, 0.88, 0.84),
        "brass" => (Brass, hz, 0.042, 0.41, 0.72, 0.19),
        "bell" => (Bell, hz, 0.002, 3.2, 0.0, 1.71),
        "guitar" => (Guitar, hz, 0.003, 1.84, 0.055, 0.28),
        "organ" => (Organ, hz, 0.007, 0.12, 0.93, 0.095),
        "flute" => (Flute, hz, 0.069, 0.39, 0.87, 0.25),
        "noise" => (Noise, hz, 0.012, 0.58, 0.65, 0.45),
        "violin" => (Lead, hz, 0.059, 0.64, 0.92, 0.38),
        "viola" => (Lead, hz, 0.073, 0.65, 0.9, 0.37),
        "cello" => (Lead, hz, 0.075, 0.68, 0.88, 0.42),
        "horn" => (Lead, hz, 0.049, 0.51, 0.84, 0.35),
        "trumpet" => (Lead, hz, 0.025, 0.43, 0.81, 0.3),
        "piccolo" => (Lead, hz, 0.017, 0.26, 0.79, 0.18),
        "clarinet" => (Lead, hz, 0.019, 0.44, 0.8, 0.19),
        "harp" => (Lead, hz, 0.0015, 1.8, 0.52, 0.59),
        "pizz" => (Lead, hz, 0.002, 0.75, 0.26, 0.24),
        "glock" => (Lead, hz, 0.0008, 1.9, 0.36, 0.76),
        "timpani" => (Lead, hz, 0.003, 1.6, 0.33, 0.61),
        "suspended" => (Lead, hz, 0.43, 0.7, 0.69, 0.85),
        _ => (Lead, hz, 0.009, 0.29, 0.71, 0.21),
    };
    let setting = |x: f32, default| if x >= 0.0 { x } else { default };
    // A held piano key now decays inside the resonator. Keep a little
    // more of its aftersound unless the score explicitly specifies sustain.
    let s = if p.wave == "auto" && matches!(voice, Piano) {
        s + 0.22 * p.touch
    } else {
        s
    };
    let env = Envelope {
        attack: setting(p.attack, a).max(0.0002),
        decay: setting(p.decay, d).max(0.001),
        sustain: setting(p.sustain, s).min(1.0),
        release: setting(p.release, r).clamp(0.004, 2.0),
    };
    (voice, freq, env)
}

// Polynomial correction on either side of the discontinuity. Pulse waves
// need a correction at each edge, including the edge at the duty cycle.
fn blep(x: f32, step: f32) -> f32 {
    if x < step {
        -(1.0 - x / step).powi(2)
    } else if x > 1.0 - step {
        (1.0 - (1.0 - x) / step).powi(2)
    } else {
        0.0
    }
}

fn saw(x: f32, step: f32) -> f32 {
    let t = x.fract();
    2.0 * t - 1.0 - blep(t, step)
}

fn pulse(x: f32, step: f32, width: f32) -> f32 {
    saw(x + 1.0 - width, step) - saw(x, step)
}

fn sine(x: f32) -> f32 {
    (TAU * x).sin()
}

// Trapezoidal state-variable filter. The damping limits the resonance peak.
struct Filter {
    g: f32,
    damping: f32,
    norm: f32,
    band: f32,
    low: f32,
}

impl Filter {
    fn new(hz: f32, rate: f32, resonance: f32) -> Self {
        let g = (PI * (hz / rate).clamp(0.0001, 0.46)).tan();
        let damping = 1.42 - 1.17 * resonance.clamp(0.0, 1.0);
        let norm = 1.0 / (1.0 + g * (damping + g));
        Self {
            g,
            damping,
            norm,
            band: 0.0,
            low: 0.0,
        }
    }

    fn process(&mut self, x: f32) -> (f32, f32, f32) {
        let band = self.norm * (self.band + self.g * (x - self.low));
        let low = self.low + self.g * band;
        self.band = 2.0 * band - self.band;
        self.low = 2.0 * low - self.low;
        (low, band, x - self.damping * band - low)
    }
}

pub fn synth(p: &Part, n: &Note, sample_rate: u32, output: &mut [f32]) {
    use Voice::*;
    if sample_rate == 0 || n.seconds <= 0.0 || n.velocity <= 0.0 {
        return;
    }
    let (voice, hz, env) = patch(p, n.key);
    if p.wave == "auto" {
        if let Some(color) = orchestra::Color::identify(&p.instrument) {
            return orchestra::render(color, p, n, hz, env, output, sample_rate as f32);
        }
    }
    let rate = sample_rate as f32;
    let dt = rate.recip();
    let duration = n.seconds + env.release;
    let count = ((duration * rate).round() as usize).min(output.len());
    let velocity = n.velocity.min(1.0);
    let harsh = p.harshness.clamp(0.0, 1.0);
    let spread = p.detune.clamp(0.0, 1.0) * 0.014;
    let cutoff = if p.cutoff > 0.0 { p.cutoff } else { 18_000.0 };
    let mut filter = Filter::new(cutoff, rate, p.resonance);
    let mut color = Filter::new(
        match voice {
            Snare => hz * 12.0,
            Clap => hz,
            Hat | Crash => hz * 1.32,
            _ => 2200.0,
        },
        rate,
        0.48,
    );
    let mut seed = n.seed ^ 0xb37a_21d5;
    // Stable strike position per event, independent of render order and scrubbing.
    let mut h = seed.wrapping_mul(0x9e37_79b9);
    h = (h ^ (h >> 16)).wrapping_mul(0x7feb_352d);
    let hand = (h as i32 as f32) / 2147483648.;
    let mut model = acoustic::Model::new(p, voice, hz, rate, hand, velocity);
    let acoustic = model.is_some();
    let touch = if acoustic {
        p.touch * (2. - p.touch)
    } else {
        p.touch
    };
    let auto = p.wave == "auto";
    let mut amp = Filter::new(1600. + 3100. * harsh, rate, 0.32);
    let bite = velocity * velocity;
    let mut shell = Filter::new(hz * 1.81, rate, 0.89);
    let mut wire = Filter::new(5340. + hand * 430., rate, 0.53);
    let mut cycles = 0.0_f64;
    let mut level = 0.0;
    let mut click = 1.0;
    let mut snap = 1.0;
    let mut shine = 1.0;
    let click_step = (-dt / 0.0032).exp();
    let snap_step = (-dt / 0.033).exp();
    let shine_step = (-dt / 0.31).exp();
    let mut step = (hz * dt) as f64;
    let glide = 2.0_f64.powf((n.slide * dt / (12.0 * n.seconds)) as f64);
    let drive = 1.0 + 3.6 * harsh;
    let mut swell = super::Swell::new(p.swell, n.seconds, rate);
    for (i, out) in output[..count].iter_mut().enumerate() {
        let t = i as f32 * dt;
        // Freeze the envelope at key-up, even when released mid-attack.
        if t < n.seconds {
            if t < env.attack {
                level = t / env.attack;
            } else {
                let decay = (1.0 - (t - env.attack) / env.decay).max(0.0);
                level = env.sustain + (1.0 - env.sustain) * decay.powi(3);
                if level == 0.0 {
                    break;
                }
            }
        }
        let release = ((duration - t) / env.release).clamp(0.0, 1.0);
        let fade = ((count - 1 - i) as f32 * dt / 0.003).min(1.0);
        let pitch = match voice {
            Kick => 1.0 + 1.24 * snap + 3.8 * click,
            Tom | Snare => 1.0 + 0.36 * snap + 0.38 * click,
            Sub if auto => 1. + (1.15 - 0.9 * touch) * click + (0.085 - 0.064 * touch) * snap,
            Sub => 1.0 + 1.15 * click + 0.085 * snap,
            Strings if acoustic => 1.0 + 0.001 * (1. - shine) * sine((4.7 + hand * 0.19) * t),
            Strings | Flute | Lead => 1.0 + 0.003 * (1.0 - shine) * sine(5.2 * t),
            Brass => 1.0 - 0.045 * snap,
            _ => 1.0,
        };
        let inc = (step as f32 * pitch).clamp(0.00001, 0.44);
        let x = cycles.fract() as f32;
        // Keep phase continuous through a slide. Roll off individual partials
        // before Nyquist instead of folding them back into high notes.
        let phase = |ratio: f32| (cycles * ratio as f64).fract() as f32;
        let partial = |ratio: f32| {
            let gain = ((0.49 - inc * ratio) * 12.0).clamp(0.0, 1.0);
            gain * sine(phase(ratio))
        };
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let noise = (seed as i32) as f32 * (1.0 / 2147483648.0);
        let bright = (0.4 + 0.6 * velocity) * (0.84 * shine + 0.16 * snap);
        let raw = match p.wave.as_str() {
            _ if acoustic && touch == 1. => 0.,
            "sine" => sine(x),
            "saw" => saw(x, inc),
            "square" => pulse(x, inc, 0.5),
            "pulse" => 0.69 * pulse(x, inc, 0.28),
            "triangle" => 1.0 - 4.0 * (x - 0.5).abs(),
            _ => match voice {
                Kick => sine(x) + 0.23 * snap * partial(2.0) + 0.35 * click * noise,
                Tom => 0.88 * sine(x) + 0.37 * shine * partial(1.56) + 0.34 * snap * noise,
                Snare => {
                    let (_, band, high) = color.process(noise);
                    0.56 * sine(x) * snap.sqrt()
                        + 0.3 * snap * partial(1.74)
                        + 0.78 * band
                        + 0.57 * high
                }
                Clap => {
                    let (_, band, high) = color.process(noise);
                    let bursts = if t < 0.036 {
                        1.0 - (t / 0.012).fract()
                    } else {
                        0.67
                    };
                    bursts * (2.8 * band + 0.48 * high)
                }
                Hat | Crash => {
                    let metal = partial(1.53)
                        + partial(2.26)
                        + partial(2.57)
                        + partial(3.57)
                        + partial(4.4);
                    let (_, band, high) = color.process(noise + 0.16 * metal);
                    0.7 * high + 0.3 * band
                }
                Sub => 0.94 * sine(x) + 0.23 * partial(2.0) * shine + 0.12 * partial(3.0),
                Bass => 0.78 * sine(x) - 0.46 * saw(x, inc) * (0.52 + bright) + 0.15 * partial(2.0),
                Lead => {
                    0.59 * pulse(x, inc, 0.43 + 0.07 * sine(t * 0.8))
                        - 0.47 * saw(phase(1.003), inc)
                        + 0.21 * sine(x)
                }
                Pad | Strings => {
                    let choir = saw(phase(0.995 - spread), inc) + saw(phase(1.004 + spread), inc);
                    if matches!(voice, Pad) {
                        0.55 * sine(x) - 0.28 * choir + 0.16 * partial(2.001)
                    } else {
                        0.46 * saw(x, inc) + 0.35 * choir + 0.07 * noise * snap
                    }
                }
                Keys => {
                    let modulator = partial(2.006) * bright * (0.9 + 1.1 * snap);
                    0.88 * (TAU * x + modulator).sin() + 0.16 * shine * partial(3.99)
                }
                Piano => {
                    0.58 * sine(x)
                        + 0.22 * partial(1.0017)
                        + (0.23 + 0.15 * bright) * partial(2.001)
                        + bright * (0.28 * partial(3.005) + 0.19 * partial(5.023))
                        + 0.12 * click * noise
                }
                Pluck => 0.8 * sine(x) - 0.65 * bright * saw(x, inc) + 0.12 * click * noise,
                Brass => 0.68 * saw(x, inc) - 0.39 * (1.0 - snap) * pulse(x, inc, 0.49),
                Bell => {
                    0.6 * sine(x)
                        + 0.32 * partial(2.71)
                        + 0.19 * partial(4.07)
                        + bright * (0.22 * partial(5.43) + 0.15 * partial(7.94))
                }
                Guitar => {
                    0.73 * sine(x) + 0.32 * partial(2.0) - 0.22 * partial(3.0)
                        + bright * (0.29 * partial(4.004) - 0.16 * partial(6.013))
                        + 0.19 * snap * noise
                }
                Organ => {
                    0.65 * sine(x)
                        + 0.31 * partial(2.0)
                        + 0.28 * partial(3.0)
                        + 0.15 * partial(4.0)
                        + 0.18 * snap * partial(6.0)
                }
                Flute => {
                    0.87 * sine(x)
                        + 0.19 * partial(2.0)
                        + 0.09 * partial(3.0)
                        + (0.16 + 0.45 * snap) * color.process(noise).1
                }
                Noise => noise,
            },
        };
        let raw = if let Some(model) = &mut model {
            let played = model.sample(acoustic::Excitation {
                inc,
                noise,
                click,
                snap,
                t,
                shine,
                level,
            });
            raw + touch * (played - raw)
        } else if touch > 0. {
            // Respond to velocity with spectral and attack changes, not only gain.
            let played = match voice {
                _ if p.wave != "auto" => raw * (0.72 + 0.28 * velocity + 0.19 * bite * snap),
                Snare => {
                    let head = partial(1. + hand * 0.008) * snap.sqrt()
                        + 0.52 * partial(1.68 + hand * 0.027) * snap
                        + 0.25 * partial(2.87) * snap * snap;
                    let wires = wire.process(noise).1;
                    let wood = shell.process(noise).1;
                    0.53 * head
                        + (0.34 + 0.31 * bite) * raw
                        + (0.74 + 0.29 * hand) * wires * (0.55 + 0.45 * shine)
                        + 1.1 * wood
                        + 0.49 * bite * noise * click
                }
                Kick => {
                    0.92 * sine(x)
                        + 0.28 * partial(2.) * snap
                        + bite * (0.24 * partial(3.) * snap + 0.62 * click * wire.process(noise).1)
                }
                Tom => {
                    0.78 * raw
                        + 0.3 * partial(2.14 + hand * 0.035) * shine
                        + 0.32 * bite * click * noise
                }
                Hat | Crash => {
                    (0.84 + 0.14 * hand) * raw
                        + (0.04 + 0.11 * bite)
                            * snap
                            * (partial(1.83 + hand * 0.018) + partial(2.15) + partial(3.12))
                }
                Clap => {
                    raw * (0.73 + 0.24 * bite)
                        + wire.process(noise).1 * (0.44 + 0.16 * hand) * shine
                }
                Sub => {
                    // A stable fundamental below the transient, a second and
                    // third harmonic for playback on smaller speakers.
                    let growl = 0.12 + 0.33 * harsh + bite * 0.21 * shine;
                    0.96 * sine(x)
                        + growl
                            * (0.67 * partial(2.) + 0.4 * partial(3.) + 0.17 * partial(5.) * shine)
                        + 0.07 * bite * snap * partial(4.)
                }
                Bass => {
                    let string = 0.82 * sine(x) + 0.27 * partial(2.) + 0.12 * partial(3.);
                    let pick = (0.3 + bite) * shine * (0.34 * partial(4.) + 0.11 * partial(7.))
                        + 0.2 * click * noise;
                    amp.process(string + pick).0
                }
                Lead | Pad => {
                    let slow = sine((0.78 + hand * 0.08) * t);
                    let ratio = 1.0014 + 0.41 * spread;
                    let choir =
                        saw(phase(ratio), inc * ratio) + saw(phase(2. - ratio), inc * (2. - ratio));
                    let core = 0.55 * sine(x) + 0.17 * partial(2.) + 0.12 * partial(3.);
                    let shape = if matches!(voice, Lead) {
                        0.57 + 0.22 * shine + 0.17 * slow
                    } else {
                        0.29 + 0.17 * slow
                    };
                    amp.process(core - shape * choir * 0.43).0
                }
                Flute => {
                    let breath = color.process(noise).1;
                    let pressure = 0.95 + 0.05 * sine(t * (4.85 + hand * 0.4)) * (1. - shine);
                    pressure
                        * (0.91 * sine(x)
                            + (0.08 + 0.22 * bite) * partial(2.)
                            + 0.09 * bite * partial(3.))
                        + breath * (0.17 + 0.61 * snap)
                }
                Keys => {
                    let tine = partial(3.501 + hand * 0.004)
                        * (0.18 + 1.42 * bite)
                        * (0.52 * shine + 0.48 * snap);
                    0.69 * (TAU * x + tine).sin()
                        + 0.19 * partial(1.002)
                        + 0.1 * partial(2.) * shine
                        + 0.06 * click * noise
                }
                _ => raw * (0.72 + 0.28 * velocity + 0.19 * bite * snap),
            };
            raw + touch * (played - raw)
        } else {
            raw
        };
        // Ensemble spread and piano unisons already live in the model.
        let signal = if !acoustic
            && spread > 0.0
            && !matches!(voice, Pad | Strings | Snare | Clap | Hat | Crash | Noise)
        {
            0.79 * raw + 0.21 * partial(1.0 + spread)
        } else {
            raw
        };
        let low = filter.process(signal).0;
        let driven = drive * low;
        let soft = driven / (1.0 + driven * driven).sqrt();
        let soft = swell.apply(soft, t);
        *out += 0.83 * velocity * level * release * release * fade * soft;
        cycles += inc as f64;
        if t < n.seconds {
            step *= glide;
        }
        click *= click_step;
        snap *= snap_step;
        shine *= shine_step;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RATE;

    fn voice(kind: &str, note: &Note, harshness: f32, detune: f32) -> Vec<f32> {
        let part = Part {
            instrument: kind.into(),
            touch: 1.,
            harshness,
            detune,
            ..Part::default()
        };
        let mut samples = vec![0.; RATE];
        synth(&part, note, RATE as u32, &mut samples);
        samples
    }

    fn note(key: f32) -> Note {
        Note {
            key,
            seconds: 1.,
            seed: 129,
            velocity: 0.85,
            ..Note::default()
        }
    }

    // Frequency-weighted energy, independent of overall gain.
    fn brightness(buf: &[f32]) -> f32 {
        let diff = buf.windows(2).map(|p| (p[1] - p[0]).powi(2)).sum::<f32>();
        let energy = buf.iter().map(|x| x * x).sum::<f32>();
        (diff / energy).sqrt()
    }

    fn amplitude(buf: &[f32], hz: f32) -> f32 {
        let (s, c) = buf.iter().enumerate().fold((0., 0.), |(s, c), (i, x)| {
            let (a, b) = (TAU * hz * i as f32 / RATE as f32).sin_cos();
            (s + x * a, c + x * b)
        });
        2. * s.hypot(c) / buf.len() as f32
    }

    #[test]
    fn piano_has_velocity_timbre_and_damped_treble() {
        let loud = voice("piano", &note(60.), 0.04, 0.25);
        let soft = voice(
            "piano",
            &Note {
                velocity: 0.27,
                ..note(60.)
            },
            0.04,
            0.25,
        );
        let onset = 960..4800;
        let hammer = brightness(&loud[onset.clone()]);
        assert!(hammer > brightness(&soft[onset]) * 1.08);
        assert!(hammer > brightness(&loud[28800..33600]) * 1.07);
    }

    #[test]
    fn sub_holds_its_pitch_below_the_attack() {
        let bass = voice("808", &note(33.), 0.13, 0.);
        let tail = &bass[9600..38400];
        let root = amplitude(tail, 55.);
        assert!(root > 0.20 && root > 5. * amplitude(tail, 110.));
        assert!(amplitude(tail, 110.) > 0.01);
    }

    #[test]
    fn repeated_performance_and_register_extremes_stay_finite() {
        for name in ["strings", "brass", "piano", "guitar", "pluck"] {
            let initial = voice(name, &note(50.), 0.12, 0.37);
            let varied = voice(
                name,
                &Note {
                    seed: 52821,
                    ..note(50.)
                },
                0.12,
                0.37,
            );
            assert_ne!(initial, varied);
            assert_eq!(initial, voice(name, &note(50.), 0.12, 0.37));
            for (key, slide) in [(0., 24.), (127., -24.)] {
                let buf = voice(name, &Note { slide, ..note(key) }, 1., 1.);
                assert!(buf.iter().all(|v| v.is_finite() && v.abs() <= 0.83));
                assert_eq!(buf[0], 0.);
                assert_eq!(buf[RATE - 1], 0.);
            }
        }
    }
}
