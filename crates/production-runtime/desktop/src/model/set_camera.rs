//! A Set's camera is independent of camera device framing. Bookmarks and
//! operator overrides belong to the room. The authored render graph stays intact.
use super::{RoomProject, SetLayoutPair};
use anyhow::{ensure, Context, Result};
use producer_production_contract::{CameraHotkey, GraphPass, Set};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetCamera {
    pub eye: [f32; 3],
    pub target: [f32; 3],
    pub fov: f32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum SetCameraAction {
    Orbit { yaw: f32, pitch: f32 },
    Look { yaw: f32, pitch: f32 },
    Truck { right: f32, up: f32 },
    Fly { forward: f32 },
    Dolly { factor: f32 },
    Lens { degrees: f32 },
    Pose { camera: SetCamera },
    Home,
    Save { slot: u8 },
    Recall { slot: u8 },
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameraViews {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    active: Option<SetCamera>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    views: BTreeMap<u8, SetCamera>,
}

/// Set id, then landscape layout id for the paired outputs.
pub type SetCameras = BTreeMap<String, BTreeMap<String, CameraViews>>;

impl SetCamera {
    pub const WGSL_HOME: Self = Self {
        eye: [0., 0., 3.],
        target: [0., 0., 0.],
        fov: 40.,
    };

    fn offset(self) -> [f32; 3] {
        std::array::from_fn(|i| self.eye[i] - self.target[i])
    }

    pub fn distance(self) -> f32 {
        let [x, y, z] = self.offset();
        x.hypot(z).hypot(y)
    }

    pub fn valid(self) -> bool {
        (12. ..=110.).contains(&self.fov)
            && self
                .eye
                .into_iter()
                .chain(self.target)
                .all(|x| (-1000. ..=1000.).contains(&x))
            && self.offset().into_iter().any(|x| x.abs() > 0.001)
    }

    fn turned_axis(self, yaw: f32, pitch: f32) -> [f32; 3] {
        let [x, y, z] = self.offset();
        let (sy, cy) = (x.atan2(z) + yaw.to_radians()).sin_cos();
        let (sp, cp) = (y.atan2(x.hypot(z)).to_degrees() + pitch)
            .clamp(-87., 87.)
            .to_radians()
            .sin_cos();
        [sy * cp, sp, cy * cp]
    }

    // Shorten the ray to the boundary, keeping the requested heading.
    fn endpoint(origin: [f32; 3], ray: [f32; 3]) -> [f32; 3] {
        let mut scale = 1.0_f32;
        for (i, v) in ray.into_iter().enumerate() {
            if v != 0. {
                scale = scale.min((1000. * v.signum() - origin[i]) / v);
            }
        }
        std::array::from_fn(|i| (origin[i] + scale * ray[i]).clamp(-1000., 1000.))
    }

    /// Keyboard travel is in world units. A distant focus point must not
    /// accelerate a truck or keep the eye from reaching the far side of a set.
    pub(crate) fn navigate(self, action: CameraHotkey, units: f32, degrees: f32) -> Self {
        use CameraHotkey::*;
        let [x, y, z] = self.offset();
        let distance = self.distance();
        let yaw = x.atan2(z);
        let delta = match action {
            FlyForward | FlyBack => {
                let step = if action == FlyForward { -units } else { units };
                [x, y, z].map(|v| v * step / distance)
            }
            TruckLeft | TruckRight => {
                let step = if action == TruckRight { units } else { -units };
                [step * yaw.cos(), 0., -step * yaw.sin()]
            }
            Raise | Lower => [0., if action == Raise { units } else { -units }, 0.],
            Reset => return self, // Home restores the authored path in the engine.
            _ => {
                let (yaw, pitch) = match action {
                    LookLeft | OrbitRight => (degrees, 0.),
                    LookRight | OrbitLeft => (-degrees, 0.),
                    LookUp | OrbitDown => (0., -degrees),
                    _ => (0., degrees),
                };
                let axis = self.turned_axis(yaw, pitch);
                let mut next = self;
                if matches!(action, LookLeft | LookRight | LookUp | LookDown) {
                    next.target = Self::endpoint(self.eye, axis.map(|v| -distance * v));
                } else {
                    next.eye = Self::endpoint(self.target, axis.map(|v| distance * v));
                }
                return if next.valid() { next } else { self };
            }
        };
        let eye = std::array::from_fn(|i| (self.eye[i] + delta[i]).clamp(-1000., 1000.));
        let target = Self::endpoint(eye, self.offset().map(|v| -v));
        let next = Self {
            eye,
            target,
            ..self
        };
        if next.valid() {
            next
        } else {
            self
        }
    }

    /// Angles are relative degrees. Truck is in fractions of the visible
    /// height at the target, Fly in world units along the lens axis.
    pub fn moved(self, action: SetCameraAction) -> Option<Self> {
        use SetCameraAction::*;
        let mut next = self;
        let offset @ [x, y, z] = self.offset();
        let distance = self.distance();
        let yaw0 = x.atan2(z);
        let pitch0 = y.atan2(x.hypot(z));
        match action {
            Orbit { yaw, pitch } | Look { yaw, pitch } if yaw.is_finite() && pitch.is_finite() => {
                let axis = self.turned_axis(yaw, pitch);
                if matches!(action, Orbit { .. }) {
                    next.eye = std::array::from_fn(|i| self.target[i] + distance * axis[i]);
                } else {
                    next.target = std::array::from_fn(|i| self.eye[i] - distance * axis[i]);
                }
            }
            Truck { right, up } => {
                let (sy, cy) = yaw0.sin_cos();
                let (sp, cp) = pitch0.sin_cos();
                let height = 2. * distance * (0.5 * self.fov.to_radians()).tan();
                let slide = [
                    cy * right - sy * sp * up,
                    cp * up,
                    -sy * right - cy * sp * up,
                ];
                next.eye = std::array::from_fn(|i| self.eye[i] + height * slide[i]);
                next.target = std::array::from_fn(|i| self.target[i] + height * slide[i]);
            }
            Fly { forward } => {
                let shift = offset.map(|v| forward * v / distance);
                next.eye = std::array::from_fn(|i| self.eye[i] - shift[i]);
                next.target = std::array::from_fn(|i| self.target[i] - shift[i]);
            }
            Dolly { factor } if factor.is_finite() && factor > 0. => {
                let scale = (distance * factor).clamp(0.05, 1000.) / distance;
                next.eye = std::array::from_fn(|i| self.target[i] + offset[i] * scale);
            }
            Lens { degrees } if degrees.is_finite() => {
                next.fov = (self.fov + degrees).clamp(12., 110.)
            }
            Pose { camera } => next = camera,
            _ => return None,
        }
        next.valid().then_some(next)
    }
}

impl SetLayoutPair {
    /// A geometry pass retains its own camera path (including portrait keys)
    /// unless explicitly piloted. A camera-aware fragment has a fixed home.
    fn camera_home(&self, set: &Set) -> Option<(SetCamera, bool)> {
        if !self.exists_in(set) {
            return None;
        }
        let mut fragment = false;
        for graph in self
            .ids()
            .into_iter()
            .filter_map(|id| set.graphs.get(set.output_graphs.get(id)?))
        {
            for pass in &graph.passes {
                match pass {
                    GraphPass::Geometry { scene, .. } => {
                        let k = scene.camera.first()?;
                        return Some((
                            SetCamera {
                                eye: k.eye,
                                target: k.target,
                                fov: k.fov,
                            },
                            true,
                        ));
                    }
                    GraphPass::Fragment { shader, .. } if shader.contains("frame.cameraEye") => {
                        fragment = true
                    }
                    _ => {}
                }
            }
        }
        fragment.then_some((SetCamera::WGSL_HOME, false))
    }

    pub fn supports_set_camera(&self, set: &Set) -> bool {
        self.camera_home(set).is_some()
    }
}

impl RoomProject {
    pub(super) fn validate_set_cameras(&self) -> Result<()> {
        ensure!(
            self.set_cameras
                .values()
                .flat_map(|layouts| layouts.values())
                .all(|views| views.active.is_none_or(SetCamera::valid)
                    && views
                        .views
                        .iter()
                        .all(|(&slot, camera)| slot < 6 && camera.valid())),
            "Invalid Set camera or view slot"
        );
        Ok(())
    }

    fn camera_views(&self, set: &str, layout: &SetLayoutPair) -> Option<&CameraViews> {
        self.set_cameras.get(set)?.get(&layout.landscape)
    }

    pub fn set_camera_view(
        &self,
        set: &str,
        layout: &SetLayoutPair,
        slot: u8,
    ) -> Option<SetCamera> {
        self.camera_views(set, layout)?.views.get(&slot).copied()
    }

    pub fn active_set_camera(&self, set: &str, layout: &SetLayoutPair) -> Option<SetCamera> {
        self.camera_views(set, layout)?.active
    }

    pub fn set_camera(&self, set: &str, layout: &SetLayoutPair) -> Option<SetCamera> {
        let (home, _) = layout.camera_home(self.production.sets.get(set)?)?;
        Some(self.active_set_camera(set, layout).unwrap_or(home))
    }

    pub fn set_camera_override(&self, set: &str, layout: &SetLayoutPair) -> Option<SetCamera> {
        let (home, animated) = layout.camera_home(self.production.sets.get(set)?)?;
        self.active_set_camera(set, layout)
            .or_else(|| (!animated).then_some(home))
    }

    pub fn restore_set_camera(
        &mut self,
        set: &str,
        layout: &SetLayoutPair,
        camera: Option<SetCamera>,
    ) {
        if let Some(camera) = camera {
            self.set_cameras
                .entry(set.into())
                .or_default()
                .entry(layout.landscape.clone())
                .or_default()
                .active = Some(camera);
        } else if let Some(layouts) = self.set_cameras.get_mut(set) {
            if let Some(views) = layouts.get_mut(&layout.landscape) {
                views.active = None;
                if views.views.is_empty() {
                    layouts.remove(&layout.landscape);
                }
            }
            if layouts.is_empty() {
                self.set_cameras.remove(set);
            }
        }
    }

    pub fn move_set_camera_from(
        &mut self,
        set: &str,
        layout: &SetLayoutPair,
        action: SetCameraAction,
        current: SetCamera,
    ) -> Result<bool> {
        use SetCameraAction::*;
        ensure!(
            current.valid() && self.set_camera(set, layout).is_some(),
            "Select a 3D Set layout"
        );
        let next = match action {
            Home => None,
            Save { slot } => {
                ensure!(slot < 6, "Choose a view from 1 to 6");
                let views = self
                    .set_cameras
                    .entry(set.into())
                    .or_default()
                    .entry(layout.landscape.clone())
                    .or_default();
                return Ok(views.views.insert(slot, current) != Some(current));
            }
            Recall { slot } => Some(
                self.set_camera_view(set, layout, slot)
                    .context("Save this view first")?,
            ),
            _ => Some(
                current
                    .moved(action)
                    .context("Camera outside the Set's supported range")?,
            ),
        };
        if self.active_set_camera(set, layout) == next {
            return Ok(false);
        }
        self.restore_set_camera(set, layout, next);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use SetCameraAction::*;

    #[test]
    fn camera_hotkeys_move_in_world_units_and_keep_camera_inside_set() {
        use CameraHotkey::*;
        let far = SetCamera {
            eye: [0., 100., 790.],
            target: [0., 100., -790.],
            fov: 40.,
        };
        let turn = far.navigate(LookRight, 2., 90.);
        assert_eq!(turn.eye, far.eye);
        assert!(turn.valid() && turn.target[0] > 999.);
        for distance in [3., 780.] {
            let camera = SetCamera {
                eye: [0., 100., distance],
                target: [0., 100., 0.],
                fov: 40.,
            };
            assert_eq!(camera.navigate(TruckRight, 2., 1.).eye[0], 2.);
            assert_eq!(camera.navigate(Raise, 2., 1.).eye[1], 102.);
            assert_eq!(camera.navigate(FlyForward, 2., 1.).eye[2], distance - 2.);
            assert!(camera.navigate(LookRight, 2., 1.).target[0] > 0.);
            assert!(camera.navigate(LookUp, 2., 1.).target[1] > 100.);
            assert!(camera.navigate(OrbitLeft, 2., 1.).eye[0] < 0.);
            assert!(camera.navigate(OrbitUp, 2., 1.).eye[1] > 100.);
            let mut moved = camera;
            for _ in 0..500 {
                moved = moved.navigate(FlyForward, 8., 1.);
                assert!(moved.valid());
            }
            assert!(moved.eye[2] < -990.);
        }
    }

    #[test]
    fn set_camera_motion_respects_local_axes_and_lens_limits() {
        let home = SetCamera::WGSL_HOME;
        let side = home
            .moved(Orbit {
                yaw: 90.,
                pitch: 0.,
            })
            .unwrap();
        assert!((side.eye[0] - 3.).abs() < 1e-5);
        assert_eq!(side.target, home.target);
        let shifted = side
            .moved(Truck {
                right: 0.5,
                up: 0.25,
            })
            .unwrap();
        assert!(shifted.eye[1] > 0. && shifted.target[2] < 0.);
        assert!((shifted.distance() - side.distance()).abs() < 1e-5);
        let turn = shifted
            .moved(Look {
                yaw: 45.,
                pitch: 20.,
            })
            .unwrap();
        assert_eq!(turn.eye, shifted.eye);
        assert_ne!(turn.target, shifted.target);
        let fly = home.moved(Fly { forward: 4. }).unwrap();
        assert_eq!(fly.eye, [0., 0., -1.]);
        assert_eq!(fly.target, [0., 0., -4.]);
        let close = home.moved(Dolly { factor: 0.5 }).unwrap();
        assert_eq!(close.distance(), 1.5);
        assert_eq!(close.target, home.target);
        assert_eq!(home.moved(Lens { degrees: -100. }).unwrap().fov, 12.);
        assert_eq!(home.moved(Lens { degrees: 100. }).unwrap().fov, 110.);
        for action in [
            Dolly { factor: 0. },
            Lens { degrees: f32::NAN },
            Orbit {
                yaw: f32::INFINITY,
                pitch: 0.,
            },
            Fly { forward: 5000. },
            Pose {
                camera: SetCamera {
                    target: home.eye,
                    ..home
                },
            },
        ] {
            assert!(home.moved(action).is_none());
        }
    }

    #[test]
    fn set_camera_views_round_trip_without_mutating_authored_geometry() -> Result<()> {
        let mut p = RoomProject::demo();
        let pair = SetLayoutPair::default();
        let home = SetCamera::WGSL_HOME;
        assert!(p.set_camera("studio", &pair).is_none());
        assert!(p
            .move_set_camera_from("studio", &pair, Save { slot: 0 }, home)
            .is_err());
        let set = p.production.sets.get_mut("studio").unwrap();
        set.graphs.insert(
            "world".into(),
            serde_json::from_value(serde_json::json!({
                "profile":"producer.geometry/1",
                "passes":[{"kind":"geometry","id":"world","scene":{
                    "camera":[{"seconds":0,"eye":[0,0,3],"target":[0,0,0],"fov":40},
                              {"seconds":2,"eye":[0,0,4],"target":[0,0,0],"fov":48}],
                    "lightColor":[1,1,1],"ambient":[0.1,0.2,0.3],"lightDirection":[0,0,1],
                    "objects":[{"id":"orb","mesh":"sphere","scale":[1,1,1],"rotation":[0,0,0],
                        "position":[0,0,0],"color":[0.2,0.5,1],"metallic":0.8,"roughness":0.1}]
                }}]
            }))?,
        );
        for id in pair.ids() {
            set.output_graphs.insert(id.into(), "world".into());
        }
        let authored = p.production.clone();
        assert_eq!(p.set_camera("studio", &pair), Some(home));
        assert_eq!(p.set_camera_override("studio", &pair), None);
        let position = home.moved(Fly { forward: 1. }).unwrap();
        p.move_set_camera_from("studio", &pair, Save { slot: 5 }, position)?;
        assert!(p
            .move_set_camera_from("studio", &pair, Save { slot: 6 }, home)
            .is_err());
        assert!(p
            .move_set_camera_from("studio", &pair, Recall { slot: 4 }, home)
            .is_err());
        let mut restored: RoomProject = serde_json::from_slice(&serde_json::to_vec(&p)?)?;
        restored.validate_set_cameras()?;
        restored.move_set_camera_from("studio", &pair, Recall { slot: 5 }, home)?;
        assert_eq!(
            restored.set_camera_override("studio", &pair),
            Some(position)
        );
        restored.move_set_camera_from("studio", &pair, Home, position)?;
        assert_eq!(restored.set_camera_override("studio", &pair), None);
        assert_eq!(restored.set_camera_view("studio", &pair, 5), Some(position));
        assert_eq!(restored.production, authored);
        Ok(())
    }
}
