//! One set of curves drives FFmpeg's streaming filters and the sampled
//! libass text path. Every input frame is relative to the current picture,
//! so seeking and starting playback midway through a motion agree.
use producer_production_contract::editorial::Animation;

#[derive(Clone, Copy)]
enum Wave {
    // One at the outside edge, zero inside the clip.
    Edge {
        end: Option<u64>,
        frames: u64,
        rebound: bool,
    },
    Sine(u64),
    Pulse(u64),
    Turn(u64),
}

impl Wave {
    fn value(self, at: u64) -> f64 {
        use std::f64::consts::{PI, TAU};
        match self {
            Self::Edge {
                end,
                frames,
                rebound,
            } => {
                let elapsed = end.map_or(at, |last| last.saturating_sub(at));
                if elapsed >= frames {
                    return 0.;
                }
                let x = PI * elapsed as f64 / frames as f64;
                if rebound {
                    x.sin()
                } else {
                    (1. + x.cos()) * 0.5
                }
            }
            Self::Sine(n) => (TAU * (at % n) as f64 / n as f64).sin(),
            Self::Pulse(n) => (1. - (TAU * (at % n) as f64 / n as f64).cos()) * 0.5,
            Self::Turn(n) => (at % n) as f64 / n as f64,
        }
    }
    fn expression(self, at: &str) -> String {
        match self {
            Self::Edge {
                end,
                frames,
                rebound,
            } => {
                let elapsed = end.map_or_else(|| at.to_owned(), |last| format!("{last}-({at})"));
                let x = format!("PI*clip(({elapsed})/{frames},0,1)");
                if rebound {
                    format!("sin({x})")
                } else {
                    format!("(1+cos({x}))/2")
                }
            }
            Self::Sine(n) => format!("sin(2*PI*mod({at},{n})/{n})"),
            Self::Pulse(n) => format!("(1-cos(2*PI*mod({at},{n})/{n}))/2"),
            Self::Turn(n) => format!("mod({at},{n})/{n}"),
        }
    }
}

#[derive(Default)]
pub(crate) struct Axis(Vec<(Wave, f64)>);
impl Axis {
    fn add(&mut self, wave: Wave, amount: f64) {
        self.0.push((wave, amount));
    }
    pub(super) fn active(&self) -> bool {
        !self.0.is_empty()
    }
    pub(crate) fn value(&self, at: u64) -> f64 {
        self.0
            .iter()
            .map(|(wave, amount)| wave.value(at) * amount)
            .sum()
    }
    pub(super) fn expression(&self, at: &str) -> String {
        // Interpolate numbers only. Preset identifiers never enter the graph.
        let mut s = "(0".to_owned();
        for (wave, amount) in &self.0 {
            s += &format!("+({amount})*({})", wave.expression(at));
        }
        s.push(')');
        s
    }
}
#[derive(Default)]
pub(crate) struct Plan {
    pub x: Axis,
    pub y: Axis,
    pub width: Axis,
    pub height: Axis,
    pub angle: Axis,
    pub opacity: Axis,
}
impl Plan {
    fn zoom(&mut self, wave: Wave, amount: f64) {
        self.width.add(wave, amount);
        self.height.add(wave, amount);
    }

    pub(crate) fn new(a: &Animation, duration: u64) -> Self {
        let mut p = Self::default();
        let (i, o) = a.edge_frames(duration);
        for (slot, frames, end) in [
            (&a.enter, i, None),
            (&a.exit, o, Some(duration.saturating_sub(1))),
        ] {
            let Some(m) = slot.as_ref().filter(|_| frames > 0) else {
                continue;
            };
            let ramp = Wave::Edge {
                end,
                frames,
                rebound: false,
            };
            let bounce = Wave::Edge {
                end,
                frames,
                rebound: true,
            };
            match m.kind.as_str() {
                "left" => p.x.add(ramp, -1.),
                "right" => p.x.add(ramp, 1.),
                "up" => p.y.add(ramp, -1.),
                "down" => p.y.add(ramp, 1.),
                "zoomIn" => p.zoom(ramp, -0.45),
                "zoomOut" => p.zoom(ramp, 0.45),
                "pop" => {
                    p.zoom(ramp, -0.72);
                    p.zoom(bounce, 0.25);
                }
                "spin" => p.angle.add(ramp, if end.is_none() { -300. } else { 300. }),
                "flip" => p.width.add(ramp, -0.98),
                "swing" => {
                    p.angle.add(ramp, -34.);
                    p.angle.add(bounce, 15.);
                }
                "squash" => {
                    p.width.add(ramp, 0.32);
                    p.height.add(ramp, -0.90);
                }
                "drop" | "rise" => {
                    let dir = if m.kind == "drop" { -1. } else { 1. };
                    p.y.add(ramp, dir * 0.33);
                    p.y.add(bounce, -dir * 0.10);
                }
                _ => {}
            }
            // Also hide the outermost frame when a partial slide or
            // oversized object otherwise remains visible at the edge.
            p.opacity.add(ramp, -1.);
        }
        if let Some(m) = a.repeat.as_ref().filter(|m| m.frames >= 3) {
            let n = m.frames;
            match m.kind.as_str() {
                "pulse" => p.zoom(Wave::Pulse(n), 0.12),
                "breathe" => p.zoom(Wave::Pulse(n), 0.04),
                "float" => p.y.add(Wave::Sine(n), -0.035),
                "swing" => p.angle.add(Wave::Sine(n), 10.),
                "spin" => p.angle.add(Wave::Turn(n), 360.),
                "blink" => p.opacity.add(Wave::Pulse(n), -1.),
                _ => {}
            }
        }
        p
    }

    pub(super) fn resizes(&self) -> bool {
        self.width.active() || self.height.active()
    }
    pub(super) fn moves(&self) -> bool {
        self.resizes() || self.x.active() || self.y.active()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use producer_production_contract::editorial::Motion;

    #[test]
    fn every_edge_returns_to_neutral_and_every_loop_repeats() {
        let motion = |kind: &str| {
            Some(Motion {
                kind: kind.to_string(),
                frames: 12,
            })
        };
        for name in Animation::EDGES {
            let plan = Plan::new(
                &Animation {
                    enter: motion(name),
                    exit: motion(name),
                    repeat: None,
                },
                37,
            );
            assert_eq!(plan.opacity.value(0), -1.);
            assert_eq!(plan.opacity.value(36), -1.);
            for axis in [
                &plan.x,
                &plan.y,
                &plan.width,
                &plan.height,
                &plan.angle,
                &plan.opacity,
            ] {
                for t in 12..=24 {
                    assert_eq!(axis.value(t), 0., "{name} failed at {t}");
                }
            }
            assert!((plan.opacity.value(6) + 0.5).abs() < 1e-10);
        }
        for name in Animation::LOOPS {
            let plan = Plan::new(
                &Animation {
                    repeat: motion(name),
                    ..Default::default()
                },
                60,
            );
            let mut any = false;
            for axis in [
                &plan.x,
                &plan.y,
                &plan.width,
                &plan.height,
                &plan.angle,
                &plan.opacity,
            ] {
                assert_eq!(axis.value(0), 0.);
                for t in 0..12 {
                    assert_eq!(axis.value(t), axis.value(t + 12));
                    any |= axis.value(t).abs() > 0.01;
                }
            }
            assert!(any, "loop {name} must animate the image");
        }
    }
}
