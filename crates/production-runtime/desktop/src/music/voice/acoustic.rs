//! A note owns its resonators and its section of players. No global clock,
//! cached samples, or noise shared between notes.
use super::{saw, sine, Filter, Part, Voice, PI};

#[derive(Clone, Copy, Default)]
struct Mode {
    ratio: f32,
    amplitude: f32,
    decay: f32,
    phase: f32,
}

impl Mode {
    fn new(ratio: f32, gain: f32, seconds: f32, dt: f32, phase: f32) -> Self {
        Self {
            ratio,
            amplitude: gain,
            decay: (-dt / seconds).exp(),
            phase,
        }
    }

    fn sample(&mut self, inc: f32) -> f32 {
        if self.amplitude.abs() < 0.000001 {
            return 0.;
        }
        // Integrate each partial during slides. Fade it out before
        // Nyquist rather than allowing folded harmonics.
        let step = self.ratio * inc;
        let value = self.amplitude * sine(self.phase) * ((0.48 - step) * 8.).clamp(0., 1.);
        self.phase = (self.phase + step).fract();
        self.amplitude *= self.decay;
        value
    }
}

struct Resonators {
    modes: [Mode; 20],
    drive: f32,
    body: Filter,
    cavity: Filter,
    cabinet: Filter,
    finger: Filter,
    piano: bool,
    strike: f32,
}

impl Resonators {
    fn new(p: &Part, voice: Voice, hz: f32, rate: f32, hand: f32, velocity: f32) -> Self {
        let piano = matches!(voice, Voice::Piano);
        let pluck = matches!(voice, Voice::Pluck);
        let mut modes = [Mode::default(); 20];
        let dt = rate.recip();
        let high = (hz / 440.).clamp(0.07, 6.);
        let bite = velocity * velocity;
        let drive = ((p.harshness - 0.08) * 1.8).clamp(0., 1.);
        let edge = (0.16 + bite * 0.76 + p.harshness * 1.15).min(1.45);
        let position = if piano {
            0.118 + 0.005 * hand
        } else if pluck {
            0.078 + 0.019 * hand
        } else {
            0.22 - 0.108 * drive + 0.016 * hand
        };
        let stiffness = if piano {
            0.000095 + 0.00021 * high.powf(1.55)
        } else {
            0.000023
        };
        for (j, mode) in modes[..14].iter_mut().enumerate() {
            let n = (j + 1) as f32;
            // Stiff strings stretch upper partials. Normalize so the first
            // partial stays at concert pitch, including on high keys.
            let ratio = n * (1. + stiffness * (n * n - 1.)).sqrt();
            let excite = (PI * position * n).sin() / (PI * position * n);
            let thickness = 1. / (1. + ((n - 1.) / (1.2 + edge * 4.7)).powi(2));
            let gain = if piano {
                let main = if j == 0 {
                    0.48
                } else {
                    0.47 * edge.sqrt() / n.powf(0.39)
                };
                main * excite * thickness
            } else {
                let strength = 0.7 / n.powf(0.7 - 0.49 * drive);
                strength * excite * (0.78 + 0.22 * thickness)
            };
            // Two decay rates. Bright, short-lived modes leave a warmer
            // soundboard and quieter coupled strings ringing behind them.
            let loss = if piano {
                0.42 + 0.30 * high + 0.047 * n * n
            } else if pluck {
                1.2 + 0.16 * n * n
            } else {
                0.54 + 0.17 * high + 0.031 * n * n
            };
            let phase = 0.012 * n * hand + if piano { 0.12 * n } else { 0.22 };
            *mode = Mode::new(ratio, gain, loss.recip(), dt, phase);
        }
        for i in 0..6 {
            let n = i / 2;
            let sign = if i % 2 == 0 { 1. } else { -1. };
            let detune = sign * (0.00022 + 0.0038 * p.detune) * (1. + 0.14 * hand * sign);
            let gain = modes[n].amplitude * if piano { 0.38 } else { 0.13 };
            let duration = if piano {
                4.2 / (1. + 0.5 * high + n as f32 * 0.7)
            } else {
                1.48
            };
            modes[14 + i] = Mode::new(
                modes[n].ratio * (1. + detune),
                gain,
                duration,
                dt,
                modes[n].phase + 0.017 * sign,
            );
        }
        Self {
            modes,
            drive,
            piano,
            cavity: Filter::new(if piano { 147. } else { 104. }, rate, 0.79),
            body: Filter::new(if piano { 505. } else { 212. }, rate, 0.66),
            cabinet: Filter::new(3980. - drive * 1180., rate, 0.34),
            finger: Filter::new(
                if piano {
                    690. + 2600. * bite
                } else {
                    3300. + hand * 690.
                },
                rate,
                0.44,
            ),
            strike: 0.08 + bite * 0.31,
        }
    }
    fn sample(&mut self, inc: f32, noise: f32, click: f32, snap: f32) -> f32 {
        let sum = self.modes.iter_mut().map(|m| m.sample(inc)).sum::<f32>();
        let knock = noise * self.strike * (click + 0.14 * snap);
        let sound = sum + self.finger.process(knock).1;
        let body = self.body.process(sound + knock).1;
        let air = self.cavity.process(sound + 2.4 * knock).1;
        if self.piano {
            0.75 * sound + 0.22 * body + 0.15 * air
        } else {
            // Blend a bright open string with saturated pickup and a dark
            // speaker cabinet. Drive is controlled continuously by harshness.
            let wood = sound + 0.33 * body + 0.19 * air;
            if self.drive == 0. {
                return wood;
            }
            let amp = ((sound - 0.28 * body) * (1. + 8. * self.drive)).tanh();
            let speaker = self.cabinet.process(amp).0;
            wood + self.drive * (speaker * 0.69 - wood)
        }
    }
}

struct Player {
    phase: f32,
    rate: f32,
    drift: f32,
    start: f32,
    pitch: f32,
}

struct Section {
    players: [Player; 5],
    body: Filter,
    bridge: Filter,
    rasp: Filter,
    air: Filter,
    brass: bool,
    energy: f32,
    spread: f32,
}

impl Section {
    fn new(p: &Part, brass: bool, hz: f32, rate: f32, hand: f32, velocity: f32) -> Self {
        let spread = p.detune;
        let energy = (0.2 + 0.72 * velocity * velocity + 0.55 * p.harshness).min(1.);
        let players = std::array::from_fn(|i| {
            let v = (i as f32 - 2.) * 0.5;
            Player {
                phase: (0.42 + 0.33 * hand + 0.31 * i as f32).fract(),
                rate: 5.16 + v * 0.72 + 0.18 * hand,
                drift: 0.36 * i as f32 + hand * 0.44,
                start: v.abs() * spread * 0.046,
                pitch: 1. + (v + 0.07 * hand) * (0.0006 + 0.011 * spread),
            }
        });
        let register = (hz / 330.).sqrt().clamp(0.56, 1.2);
        Self {
            players,
            energy,
            brass,
            spread,
            body: Filter::new(if brass { 580. } else { 470. * register }, rate, 0.65),
            bridge: Filter::new(if brass { 1540. } else { 2480. * register }, rate, 0.60),
            rasp: Filter::new(3890. * register, rate, 0.44),
            air: Filter::new(
                if brass {
                    1400. + energy * 3200.
                } else {
                    2400. + energy * 4400.
                },
                rate,
                0.05,
            ),
        }
    }
    fn sample(&mut self, t: f32, inc: f32, noise: f32, snap: f32, shine: f32, level: f32) -> f32 {
        let mut wave = 0.;
        let mut tone = 0.;
        for player in &mut self.players {
            let flutter = player.drift + t * player.rate;
            let movement = (1. - shine) * (sine(flutter) + 0.24 * sine(flutter * 0.46));
            let vibrato = if self.brass { 0.0018 } else { 0.0046 };
            let step = (inc * player.pitch * (1. + movement * vibrato)).min(0.47);
            let weight = (if player.start == 0. {
                1.
            } else {
                ((t - player.start) * 68.).clamp(0., 1.)
            }) * (1. + 0.058 * movement);
            wave -= weight * saw(player.phase, step);
            tone += weight * sine(player.phase);
            player.phase = (player.phase + step).fract();
        }
        let pressure = self.energy * level * (1. - 0.5 * snap);
        let scrape = self.rasp.process(noise).1;
        let section = if self.brass {
            let core = 0.27 * tone + 0.13 * wave;
            (core * (1. + 1.87 * pressure)).tanh()
                + 0.17 * pressure * wave
                + (0.04 + 0.13 * snap) * scrape
        } else {
            // Independently drifting bows through shared body resonances.
            (0.24 + pressure * 0.125) * wave
                + (0.1 - 0.06 * pressure) * tone
                + (0.055 + 0.18 * snap + 0.036 * self.spread) * scrape
        };
        let body = self.body.process(section).1;
        let bridge = self.bridge.process(section).1;
        self.air
            .process(0.71 * section + 0.27 * body + (0.11 + 0.26 * pressure) * bridge)
            .0
    }
}

pub(super) struct Excitation {
    pub inc: f32,
    pub noise: f32,
    pub click: f32,
    pub snap: f32,
    pub t: f32,
    pub shine: f32,
    pub level: f32,
}

enum Instrument {
    Resonators(Resonators),
    Section(Section),
}

pub(super) struct Model(Instrument);

impl Model {
    pub(super) fn new(
        p: &Part,
        voice: Voice,
        hz: f32,
        rate: f32,
        hand: f32,
        velocity: f32,
    ) -> Option<Self> {
        if p.wave != "auto" || p.touch <= 0. {
            return None;
        }
        let model = match voice {
            Voice::Piano | Voice::Guitar | Voice::Pluck => {
                Instrument::Resonators(Resonators::new(p, voice, hz, rate, hand, velocity))
            }
            Voice::Strings | Voice::Brass => Instrument::Section(Section::new(
                p,
                matches!(voice, Voice::Brass),
                hz,
                rate,
                hand,
                velocity,
            )),
            _ => return None,
        };
        Some(Self(model))
    }

    pub(super) fn sample(&mut self, source: Excitation) -> f32 {
        let Excitation {
            inc,
            noise,
            click,
            snap,
            t,
            shine,
            level,
        } = source;
        match &mut self.0 {
            Instrument::Resonators(r) => r.sample(inc, noise, click, snap),
            Instrument::Section(s) => s.sample(t, inc, noise, snap, shine, level),
        }
    }
}
