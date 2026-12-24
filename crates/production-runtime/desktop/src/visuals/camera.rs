//! The two Program canvases share one world-space camera sample per frame.
use crate::model::{SetCamera, SetLayoutPair};
use std::f32::consts::{PI, TAU};

// Interpolate the orbit so even shots on opposite sides of the target keep a
// nonzero camera distance throughout the move.
fn interpolate(a: SetCamera, b: SetCamera, t: f32) -> SetCamera {
    if t <= 0. || a == b {
        return a;
    }
    if t >= 1. {
        return b;
    }
    let mix = |a: f32, b: f32| a + (b - a) * t;
    let fov = mix(a.fov, b.fov);
    if a.eye == b.eye && a.target == b.target {
        return SetCamera { fov, ..a };
    }
    let orbit = |c: SetCamera| {
        let [x, y, z] = std::array::from_fn(|i| c.eye[i] - c.target[i]);
        let horizontal = x.hypot(z);
        (x.atan2(z), y.atan2(horizontal), horizontal.hypot(y))
    };
    let (yaw, pitch, radius) = orbit(a);
    let (to_yaw, to_pitch, to_radius) = orbit(b);
    let delta = (to_yaw - yaw + PI).rem_euclid(TAU) - PI;
    let (sy, cy) = (yaw + t * delta).sin_cos();
    let (sp, cp) = mix(pitch, to_pitch).sin_cos();
    let radius = mix(radius, to_radius);
    let offset = [cp * sy, sp, cp * cy];
    // A look adjustment rotates on the tripod. Keep the eye fixed while
    // sweeping the target along its arc.
    if a.eye == b.eye {
        return SetCamera {
            eye: a.eye,
            target: std::array::from_fn(|i| a.eye[i] - radius * offset[i]),
            fov,
        };
    }
    let target = std::array::from_fn(|i| mix(a.target[i], b.target[i]));
    SetCamera {
        target,
        eye: std::array::from_fn(|i| target[i] + radius * offset[i]),
        fov,
    }
}

/// Timed moves depend only on Show progress. A seek reproduces the same pose.
pub(crate) fn camera_mix(from: SetCamera, to: SetCamera, progress: f32) -> SetCamera {
    let u = progress.clamp(0., 1.);
    interpolate(from, to, u * u * (3. - 2. * u))
}

/// Filter live control changes only. An authored path or a different layout
/// starts with its own camera, with no residual motion from the previous Set.
#[derive(Default)]
pub(crate) struct CameraSlew(Option<Move>);

struct Move {
    scene: String,
    layout: SetLayoutPair,
    pose: SetCamera,
    goal: SetCamera,
    last: f64,
    settle: f64,
}

impl CameraSlew {
    pub(crate) fn sample(
        &mut self,
        scene: &str,
        layout: &SetLayoutPair,
        camera: Option<SetCamera>,
        host: f64,
    ) -> Option<SetCamera> {
        let Some(goal) = camera else {
            self.0 = None;
            return None;
        };
        let Some(m) = self
            .0
            .as_mut()
            .filter(|m| m.scene == scene && &m.layout == layout && host >= m.last)
        else {
            self.0 = Some(Move {
                scene: scene.into(),
                layout: layout.clone(),
                pose: goal,
                goal,
                last: host,
                settle: host,
            });
            return Some(goal);
        };
        if m.goal != goal {
            m.goal = goal;
            m.settle = host + 0.25;
        }
        if host >= m.settle {
            m.pose = goal;
        } else {
            // Exponential response follows continuous drags without restarting
            // an ease-in on every input event. Each rate covers the same orbit.
            let amount = 1. - (-24. * (host - m.last)).exp();
            m.pose = interpolate(m.pose, goal, amount as f32);
        }
        m.last = host;
        Some(m.pose)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const HOME: SetCamera = SetCamera::WGSL_HOME;
    const REVERSE: SetCamera = SetCamera {
        eye: [2., 0., -5.],
        target: [2., 0., 0.],
        fov: 60.,
    };

    #[test]
    fn timed_orbit_survives_an_opposite_shot_and_seeks() {
        assert_eq!(camera_mix(HOME, REVERSE, -1.), HOME);
        let middle = camera_mix(HOME, REVERSE, 0.5);
        assert_eq!(middle.target, [1., 0., 0.]);
        assert_eq!(middle.fov, 50.);
        assert!(((middle.eye[0] - 1.).abs() - 4.).abs() < 1e-5);
        assert!(middle.eye[2].abs() < 1e-5);
        assert_eq!(camera_mix(HOME, REVERSE, 1.2), REVERSE);
        assert_eq!(camera_mix(HOME, REVERSE, 0.5), middle);
    }

    #[test]
    fn look_in_place_keeps_the_camera_stationary() {
        let side = SetCamera {
            target: [3., 0., 3.],
            ..HOME
        };
        let mid = camera_mix(HOME, side, 0.5);
        assert_eq!(mid.eye, HOME.eye);
        assert!((mid.target[0].hypot(mid.target[2] - 3.) - 3.).abs() < 1e-5);
    }

    #[test]
    fn yaw_takes_the_short_route_across_the_seam() {
        let a = SetCamera {
            eye: [-0.1, 0., -3.],
            ..HOME
        };
        let b = SetCamera {
            eye: [0.1, 0., -3.],
            ..HOME
        };
        assert!(camera_mix(a, b, 0.5).eye[2] < -3.);
    }

    #[test]
    fn live_motion_follows_host_time_and_clears_on_reset_or_cut() {
        let pair = SetLayoutPair::default();
        let mut camera = CameraSlew::default();
        let mut sample = |scene, pose, at| camera.sample(scene, &pair, pose, at);
        assert_eq!(sample("A", Some(HOME), 1.), Some(HOME));
        let next = sample("A", Some(REVERSE), 1.016).unwrap();
        assert!(next.fov > HOME.fov && next.fov < REVERSE.fov);
        assert_eq!(sample("A", Some(REVERSE), 1.016), Some(next));
        assert_eq!(sample("A", Some(REVERSE), 1.27), Some(REVERSE));
        assert_eq!(sample("B", Some(HOME), 1.28), Some(HOME));
        assert_eq!(sample("B", None, 1.29), None);
        assert_eq!(sample("B", Some(REVERSE), 1.30), Some(REVERSE));
    }
}
