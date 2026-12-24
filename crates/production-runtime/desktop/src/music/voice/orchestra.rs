//! Acoustic ensembles and pitched percussion. One table per section note, built
//! from its sounding pitch and body resonances. Players share the body spectrum
//! but have independent bow entries, tuning, bow speed and vibrato.
use super::super::Swell;
use super::{Envelope, Filter, Note, Part, TAU};
const N: usize = 1024;

#[derive(Clone, Copy)]
pub(super) enum Color {
    Violin,
    Viola,
    Cello,
    Horn,
    Trumpet,
    Piccolo,
    Clarinet,
    Harp,
    Pizz,
    Glock,
    Timpani,
    Suspended,
}
use Color::*;
impl Color {
    pub(super) fn identify(name: &str) -> Option<Self> {
        Some(match name {
            "violin" => Violin,
            "viola" => Viola,
            "cello" => Cello,
            "horn" => Horn,
            "trumpet" => Trumpet,
            "piccolo" => Piccolo,
            "clarinet" => Clarinet,
            "harp" => Harp,
            "pizz" => Pizz,
            "glock" => Glock,
            "timpani" => Timpani,
            "suspended" => Suspended,
            _ => return None,
        })
    }
    fn spectrum(self, h: f32, f: f32, bright: f32) -> f32 {
        let peak = |center: f32, width: f32| 1. / (1. + ((f - center) / width).powi(2));
        let weight = match self {
            Violin | Viola | Cello => {
                let scale = match self {
                    Cello => 0.47,
                    Viola => 0.81,
                    _ => 1.,
                };
                let body = 0.58
                    + 1.5 * peak(460. * scale, 150. * scale)
                    + 0.82 * peak(910. * scale, 250. * scale)
                    + (1.1 + bright * 2.3) * peak(2780. * scale.sqrt(), 650.);
                body * h.powf(-1.13 + 0.24 * bright)
            }
            Horn | Trumpet => {
                let s = if matches!(self, Horn) { 0.57 } else { 1. };
                let edge = (910. + 1950. * bright) * s;
                (0.7 + 1.1 * peak(1200. * s, 600. * s)) / (h.sqrt() * (1. + (f / edge).powi(3)))
            }
            Clarinet => {
                if h as u32 % 2 == 0 {
                    0.18 * bright / h.sqrt()
                } else {
                    h.powf(-1.22) * (1. + peak(1390., 400.))
                }
            }
            Piccolo => h.powf(-2.6 + bright * 0.82) * (1. + 0.42 * peak(2520., 620.)),
            _ => 0.,
        };
        weight / (1. + (f / (5700. + bright * 4300.)).powi(4))
    }
    fn table(self, f: f32, max_hz: f32, bright: f32, seed: &mut u32) -> [f32; N + 1] {
        let mut table = [0.; N + 1];
        let mut energy = 0.;
        for j in 1..=72 {
            let h = j as f32;
            if h * max_hz > 21200. {
                break;
            }
            let w = self.spectrum(h, h * f, bright) * (1. + 0.12 * rand(seed));
            let (s, c) = (TAU * h / N as f32).sin_cos();
            let (mut x, mut y) = (rand(seed) * TAU).sin_cos();
            for a in &mut table[..N] {
                *a += w * x;
                (x, y) = (c * x + s * y, c * y - s * x);
            }
            energy += w * w;
        }
        let norm = 0.50 / energy.max(0.00001).sqrt();
        for a in &mut table[..N] {
            *a *= norm
        }
        table[N] = table[0];
        table
    }
}

fn rand(seed: &mut u32) -> f32 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 17;
    *seed ^= *seed << 5;
    *seed as i32 as f32 / 2147483648.
}
#[derive(Default, Clone, Copy)]
struct Player {
    phase: f32,
    step: f32,
    angle: f32,
    speed: f32,
    depth: f32,
    entry: f32,
}
#[derive(Default, Clone, Copy)]
struct Mode {
    phase: f32,
    step: f32,
    gain: f32,
    decay: f32,
}

pub(super) fn render(
    c: Color,
    p: &Part,
    n: &Note,
    hz: f32,
    e: Envelope,
    out: &mut [f32],
    rate: f32,
) {
    let mut seed = (n.seed ^ 0x923df113).max(1);
    let end = n.seconds + e.release;
    let count = out.len().min((end * rate).round() as usize);
    if count == 0 || hz >= rate * 0.46 {
        return;
    }
    let dt = 1. / rate;
    let vel = n.velocity;
    let bright = (0.55 + 0.63 * p.harshness + p.touch * (vel - 0.68) * 0.94).clamp(0.03, 1.2);
    let mut filter = Filter::new(p.cutoff, rate, p.resonance);
    // Raising bow pressure or striking harder excites the upper partials.
    // A high shelf before the channel filter leaves the fundamental in place.
    let mut body = 0.;
    let pole = 1. - (-TAU * 3390. / rate).exp();
    let brilliance = (p.harshness - 0.1).max(0.) * 4.1;
    let mut bow = Filter::new(
        match c {
            Timpani => 400.,
            Suspended => (hz * 27.).clamp(400., 18000.),
            _ => 3200.,
        },
        rate,
        0.4,
    );
    let mut swell = Swell::new(p.swell, n.seconds, rate);
    let (num, depth, friction) = match c {
        Violin => (9, 0.0104, 0.044),
        Viola => (7, 0.0087, 0.043),
        Cello => (5, 0.0078, 0.040),
        Horn => (4, 0.0025, 0.023),
        Trumpet => (3, 0.0038, 0.032),
        Clarinet => (1, 0.0026, 0.033),
        Piccolo => (1, 0.0062, 0.058),
        _ => (0, 0., 0.),
    };
    let mut players = [Player::default(); 9];
    let mut table = [0.; N + 1];
    let mut modes = [Mode::default(); 16];
    let mut used = 0;
    let max_hz = hz * 2f32.powf(n.slide.max(0.) / 12.) * 1.035;
    if num > 0 {
        table = c.table(hz, max_hz, bright, &mut seed);
        for (i, a) in players[..num].iter_mut().enumerate() {
            let offset = if num > 1 {
                (i as f32 / (num - 1) as f32 - 0.5) * 2.
            } else {
                0.
            };
            a.entry = if i == 0 {
                0.
            } else {
                (rand(&mut seed) + 1.) * 0.011 * p.touch
            };
            a.phase = (0.5 + 0.499 * rand(&mut seed)) * N as f32;
            a.step = hz * dt * N as f32 * (1. + offset * (0.001 + p.detune * 0.014));
            a.angle = rand(&mut seed) * TAU;
            a.speed = TAU * dt * (5.46 + rand(&mut seed) * 0.82);
            a.depth = depth * (0.35 + 0.65 * p.touch) * (1. + rand(&mut seed) * 0.24);
        }
    } else {
        for (i, m) in modes.iter_mut().enumerate() {
            let h = i as f32 + 1.;
            // Inharmonic bar and membrane modes. Plucked strings have a comb
            // of nodal nulls at the contact point and frequency-dependent losses.
            let (ratio, gain, tau) = match c {
                Glock => match i {
                    0 => (1., 0.67, 1.16),
                    1 => (2.71, 0.19, 0.27),
                    2 => (5.19, 0.095, 0.12),
                    3 => (8.43, 0.065, 0.064),
                    _ => break,
                },
                Timpani => {
                    let Some(&ratio) = [1., 1.50, 1.99, 2.45, 2.86, 3.52, 4.29, 6.3].get(i) else {
                        break;
                    };
                    (ratio, 0.58 / h.powf(1.18), 0.94 / h.sqrt())
                }
                Harp | Pizz => {
                    let harp = matches!(c, Harp);
                    let point = if harp { 0.217 } else { 0.335 };
                    (
                        h * (1. + h * h * 0.000043).sqrt(),
                        0.86 * (point * h * std::f32::consts::PI).sin()
                            / h.powf(1.54 - 0.32 * bright),
                        (if harp { 1.38 } else { 0.29 }) * (330. / hz).powf(0.29) / h.powf(0.83),
                    )
                }
                _ => break,
            };
            if ratio * max_hz >= rate * 0.46 {
                break;
            }
            m.phase = rand(&mut seed) * 0.1;
            m.step = TAU * hz * dt * ratio * (1. + 0.003 * p.detune * rand(&mut seed));
            m.gain = gain;
            m.decay = (-dt / tau).exp();
            used += 1;
        }
    }
    let norm = 1. / (num.max(1) as f32).sqrt();
    let mut bend = 1.;
    let glide = 2f64.powf((n.slide * dt / (12. * n.seconds)) as f64);
    let snap = (-dt / 0.022).exp();
    let mut onset = 1.;
    let mut drift = 0.;
    for (i, dst) in out[..count].iter_mut().enumerate() {
        let t = i as f32 * dt;
        let t0 = t.min(n.seconds);
        let gate = if t0 < e.attack {
            t0 / e.attack
        } else {
            e.sustain + (1. - e.sustain) * (1. - (t0 - e.attack) / e.decay).max(0.).powi(3)
        };
        let amp = vel
            * gate
            * ((end - t) / e.release).min(1.).powi(2)
            * (((count - 1 - i) as f32 * dt) / 0.003).min(1.);
        let noise = rand(&mut seed);
        drift += 0.0015 * (noise - drift);
        let (_, band, high) = bow.process(noise);
        let mut val = 0.;
        if num > 0 {
            let vib = (t * 5.3).min(1.);
            for a in &mut players[..num] {
                let idx = a.phase as usize;
                let sample = table[idx] + (table[idx + 1] - table[idx]) * (a.phase - idx as f32);
                let expression = a.angle.sin();
                val +=
                    sample * (1. + 0.073 * vib * expression) * ((t - a.entry) * 280.).clamp(0., 1.);
                a.angle += a.speed;
                a.phase += a.step
                    * bend as f32
                    * (1. + vib * a.depth * expression + p.touch * (0.017 * drift - 0.012 * onset));
                if a.phase >= N as f32 {
                    a.phase %= N as f32;
                }
            }
            val = norm * val + friction * band * (1. + onset * 2.3);
        } else if matches!(c, Suspended) {
            val = 0.65 * band + 0.25 * high;
        } else {
            let strike = if matches!(c, Timpani) { 0.13 } else { 0.006 };
            for m in &mut modes[..used] {
                val += m.phase.sin() * m.gain;
                m.phase += m.step * bend as f32 * (1. + strike * onset);
                if m.phase >= TAU {
                    m.phase -= TAU
                }
                m.gain *= m.decay;
            }
            val += 0.14 * band * onset * bright;
        }
        body += pole * (val - body);
        let (low, _, _) = filter.process(val + (val - body) * brilliance);
        let voiced = low * (1. + p.harshness.min(0.14) * 1.7);
        *dst += amp * swell.apply(voiced / (1. + 0.37 * voiced.abs()), t);
        onset *= snap;
        if t < n.seconds {
            bend *= glide;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn orchestra_is_repeatable_and_responds_to_touch() {
        for name in crate::INSTRUMENTS
            .iter()
            .filter(|s| Color::identify(s).is_some())
        {
            let mut p = Part::starter(name, 120.);
            p.beats = 0.5;
            p.notes = vec![Note {
                key: crate::root_key(name),
                length: 0.3,
                velocity: 0.89,
                ..Default::default()
            }];
            let take = p.render().unwrap();
            assert_eq!(p.render().unwrap(), take);
            let energy = |v: &[u8]| {
                v[44..]
                    .chunks_exact(2)
                    .map(|b| (i16::from_le_bytes([b[0], b[1]]) as f64).powi(2))
                    .sum::<f64>()
            };
            p.notes[0].velocity = 0.27;
            assert!(energy(&take) > 3. * energy(&p.render().unwrap()), "{name}");
            p.notes[0].key = 118.;
            p.notes[0].slide = 24.;
            p.render().unwrap();
        }
    }
}
