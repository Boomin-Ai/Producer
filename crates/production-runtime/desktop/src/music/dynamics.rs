//! Per-instrument dynamics. Stateful processing lives only for a single render.
//! The dry signal is never delayed. This keeps the first sample on the score.
use super::{Part, RATE};
fn coefficient(t: f32) -> f32 {
    1.0 - (-1.0 / (RATE as f32 * t)).exp()
}

#[derive(Default)]
struct Follower(f32);
impl Follower {
    fn track(&mut self, x: f32, attack: f32, release: f32) -> f32 {
        self.0 += (x - self.0) * if x > self.0 { attack } else { release };
        self.0
    }
}

pub(super) struct Channel {
    cut: f32,
    dc: [f32; 2],
    quick: Follower,
    body: Follower,
    attack: f32,
    decay: f32,
    slow: f32,
    release: f32,
}
impl Channel {
    pub(super) fn new(p: &Part) -> Self {
        Self {
            cut: 1.0 - (-std::f32::consts::TAU * p.low_cut / RATE as f32).exp(),
            dc: [0.; 2],
            quick: Follower::default(),
            body: Follower::default(),
            attack: coefficient(0.0009),
            decay: coefficient(0.022),
            slow: coefficient(0.012),
            release: coefficient(0.105),
        }
    }
    pub(super) fn process(&mut self, mut x: f32, p: &Part) -> f32 {
        if self.cut > 0. {
            for state in &mut self.dc {
                *state += self.cut * (x - *state);
                x -= *state;
            }
        }
        if p.punch == 0. && p.compression == 0. {
            return x;
        }
        let peak = self.quick.track(x.abs(), self.attack, self.decay);
        let bed = self.body.track(x.abs(), self.slow, self.release);
        let transient = ((peak - bed) / (peak + 0.018)).clamp(0., 1.);
        // Parallel compression with a soft knee. Quiet tails retain their dynamic range.
        let compressed = 1.54 / (1.0 + (bed / 0.155).powi(2)).powf(0.3333);
        x * (1.0 + p.punch * transient) * (1.0 + p.compression * (compressed - 1.0))
    }
}

// Stereo-linked bus compression followed by a 5 ms lookahead limiter. We
// process a detached mix in place, so frame zero and the last tail stay put.
pub fn master(frames: &mut [[f32; 2]], drive_db: f32) -> anyhow::Result<f32> {
    use std::collections::VecDeque;
    anyhow::ensure!(
        (-12.0..=18.).contains(&drive_db),
        "Master gain must be -12 to +18 dB"
    );
    let gain = 10f32.powf(drive_db / 20.);
    let mut rms = Follower::default();
    let attack = coefficient(0.024);
    let relax = coefficient(0.16);
    let mut dc = [0.; 2];
    let mut side = 0.;
    let remove = coefficient(1. / (std::f32::consts::TAU * 15.));
    let mono = coefficient(1. / (std::f32::consts::TAU * 90.));
    for pair in frames.iter_mut() {
        for (x, y) in pair.iter_mut().zip(&mut dc) {
            anyhow::ensure!(x.is_finite() && x.abs() <= 1024., "Invalid input level");
            *y += remove * (*x - *y);
            *x = (*x - *y) * gain;
        }
        side += mono * (0.5 * (pair[0] - pair[1]) - side);
        pair[0] -= side;
        pair[1] += side;
        let power = 0.5 * (pair[0] * pair[0] + pair[1] * pair[1]);
        let bed = rms.track(power, attack, relax);
        let glue = (1. + bed / 0.067).powf(-0.18);
        pair[0] *= glue;
        pair[1] *= glue;
    }
    const LOOK: usize = RATE / 200;
    const CEILING: f32 = 0.84;
    let mut peaks: VecDeque<(usize, f32)> = VecDeque::new();
    let mut hold = 1f32;
    let mut history = [1f32; LOOK];
    let mut total = LOOK as f64;
    let recover = coefficient(0.082);
    let mut minimum = 1f32;
    for i in 0..frames.len() + LOOK - 1 {
        let v = frames.get(i).map_or(0., |p| p[0].abs().max(p[1].abs()));
        while peaks.back().is_some_and(|&(_, p)| p <= v) {
            peaks.pop_back();
        }
        peaks.push_back((i, v));
        if peaks[0].0 + LOOK <= i {
            peaks.pop_front();
        }
        let target = CEILING / peaks[0].1.max(CEILING);
        hold = (hold + (1. - hold) * recover).min(target);
        total += hold as f64 - history[i % LOOK] as f64;
        history[i % LOOK] = hold;
        if i + 1 >= LOOK {
            let g = (total / LOOK as f64) as f32;
            minimum = minimum.min(g);
            for s in &mut frames[i + 1 - LOOK] {
                *s *= g;
            }
        }
    }
    Ok(-20. * minimum.log10())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn limiter_catches_first_and_last_samples_without_latency() {
        let mut f = vec![[0., 0.]; 3001];
        for n in [0, 700, 3000] {
            f[n] = [5., 5.]
        }
        let reduction = master(&mut f, 8.).unwrap();
        assert!(reduction > 10.);
        assert!(f.iter().all(|p| p[0].abs() <= 0.84001 && p[0] == p[1]));
        for n in [0, 700, 3000] {
            assert!(f[n][0] > 0.7);
        }
        assert!(master(&mut [[f32::NAN, 0.]], 0.).is_err());
        let mut quiet = vec![[0., 0.]; 1];
        master(&mut quiet, 0.).unwrap();
        assert_eq!(quiet, [[0., 0.]]);
    }
    #[test]
    fn drum_roll_stays_sample_locked() {
        let mut p = Part::starter("snare", 96.);
        p.punch = 0.37;
        p.compression = 0.3;
        p.low_cut = 98.;
        p.width = 0.25;
        p.notes.truncate(1);
        p.notes[0].beat = 0.125;
        p.beats = 1.;
        let buf = p.render().unwrap();
        let i = p.sample(0.125) * 4 + 44;
        assert!(buf[44..i].iter().all(|&x| x == 0));
        assert!(buf[i..i + 32].iter().any(|&x| x != 0));
        assert_eq!(buf, p.render().unwrap());
        p.touch = 0.;
        assert_ne!(buf, p.render().unwrap());
        p.width = f32::NAN;
        assert!(p.render().is_err());
    }
}
