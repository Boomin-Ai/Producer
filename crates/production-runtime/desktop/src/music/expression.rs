//! Dynamics for a sustained note. The default path is bit transparent. On a
//! swell, darken the onset as well as changing gain. Recover the full harmonic
//! spectrum before key-up so the voice's own release decays naturally.
pub(super) struct Swell {
    depth: f32,
    rise: f32,
    body: f32,
    pole: f32,
}

impl Swell {
    pub(super) fn new(depth: f32, seconds: f32, rate: f32) -> Self {
        // Preserve the attack of grace notes and very short drum hits.
        let length = ((seconds - 0.06) / 0.18).clamp(0., 1.);
        Self {
            depth: depth * length,
            rise: (seconds * 0.88).max(0.001).recip(),
            body: 0.,
            pole: 1. - (-std::f32::consts::TAU * 680. / rate).exp(),
        }
    }

    #[inline]
    pub(super) fn apply(&mut self, sample: f32, elapsed: f32) -> f32 {
        if self.depth == 0. || elapsed * self.rise >= 1. {
            return sample;
        }
        let u = elapsed * self.rise;
        let ease = u * u * (3. - 2. * u);
        let shade = self.depth * (1. - ease);
        self.body += self.pole * (sample - self.body);
        // About 21 dB of headroom for a full swell, with zero slope at the ends.
        let gain = (1. - 0.7 * shade).powi(2);
        gain * (sample + 0.85 * shade * (self.body - sample))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Part;

    #[test]
    fn bypass_short_notes_and_boundaries() {
        for (amount, seconds) in [(0., 3.), (1., 0.05)] {
            let mut s = Swell::new(amount, seconds, 48000.);
            for x in [-0.6, 0., 0.7] {
                assert_eq!(x, s.apply(x, 0.03));
            }
        }
        let mut s = Swell::new(1., 1., 48000.);
        assert_eq!(s.apply(-0.7, 0.89), -0.7);
        let mut part = Part::starter("strings", 90.);
        for invalid in [1.1, -0.1, f32::NAN] {
            part.swell = invalid;
            assert!(part.validate().is_err());
        }
    }

    #[test]
    fn higher_partials_open_with_level_and_duration_scales() {
        for seconds in [0.4, 4.] {
            let mut s = Swell::new(1., seconds, 48000.);
            let mut slow = Swell::new(1., seconds, 48000.);
            let mut last = 0.;
            for i in 0..2000 {
                let t = seconds * i as f32 / 2000.;
                let gain = slow.apply(1., t);
                let edge = s.apply(if i % 2 == 0 { 1. } else { -1. }, t).abs();
                assert!(gain >= last && gain <= 1.);
                if i == 200 { assert!(edge < 0.4 * gain && gain < 0.16); }
                last = gain;
            }
            assert_eq!(last, 1.);
        }
    }
}
