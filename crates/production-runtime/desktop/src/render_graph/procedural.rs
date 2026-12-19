//! A bounded, data-only Motion scene. Evaluate the same clock and envelope for
//! both cameras. No script execution, asset IO or heap allocation per frame.

use anyhow::{Result, ensure};
use serde::Deserialize;
use std::collections::BTreeMap;

pub(crate) const MAX: usize = 16;
pub(crate) type Uniforms = [[f32; 4]; 4 + 2 * MAX];

#[derive(Clone, Copy, Deserialize)]
#[serde(untagged)]
enum Expr {
    Literal(f32),
    Driven(Driver),
}

#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct Driver {
    base: f32,
    #[serde(default)]
    amplitude: f32,
    #[serde(default = "one")]
    period: f32,
    #[serde(default)]
    phase: f32,
    #[serde(default)]
    voice: f32,
}
fn one() -> f32 {
    1.
}
impl Expr {
    fn bounds(self) -> Result<(f32, f32)> {
        let (lo, hi) = match self {
            Self::Literal(n) => (n, n),
            Self::Driven(d) => {
                ensure!(
                    (0.1..=3600.).contains(&d.period)
                        && d.phase.abs() <= 100.
                        && d.voice.is_finite(),
                    "Invalid Motion oscillator"
                );
                (
                    d.base - d.amplitude.abs() + d.voice.min(0.),
                    d.base + d.amplitude.abs() + d.voice.max(0.),
                )
            }
        };
        ensure!(lo.is_finite() && hi.is_finite(), "Non-finite Motion value");
        Ok((lo, hi))
    }
    fn within(self, min: f32, max: f32) -> Result<()> {
        let (a, b) = self.bounds()?;
        ensure!(
            min <= a && b <= max,
            "Motion range {a}..{b} exceeds {min}..{max}"
        );
        Ok(())
    }
    fn sample(self, t: f32, voice: f32) -> f32 {
        match self {
            Self::Literal(n) => n,
            Self::Driven(d) => {
                d.base
                    + d.amplitude * (std::f32::consts::TAU * (t / d.period + d.phase)).sin()
                    + d.voice * voice
            }
        }
    }
}
type Point = [Expr; 3];
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Camera {
    position: Point,
    target: Point,
    fov: Expr,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Placement {
    position: Point,
    radius: Expr,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Mesh {
    Medusa,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Component {
    mesh: Mesh,
    color: [f32; 3],
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Instance {
    id: String,
    component: String,
    #[serde(default)]
    phase: f32,
    landscape: Placement,
    vertical: Placement,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Clock {
    Live,
    Timeline,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct Scene {
    version: u8,
    clock: Clock,
    camera: Camera,
    #[serde(default)]
    portrait_camera: Option<Camera>,
    components: BTreeMap<String, Component>,
    instances: Vec<Instance>,
    speed: f32,
    glow: Expr,
    deform: Expr,
    #[serde(default)]
    microphone: Option<Envelope>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Envelope {
    floor_db: f32,
    full_db: f32,
    attack_ms: f32,
    release_ms: f32,
}

#[derive(Default)]
pub(crate) struct Meter {
    peak: f32,
    value: f32,
}
impl Meter {
    // Only the post-mute, post-gain local mic. Do not retain any PCM.
    pub(crate) fn observe(&mut self, peak: f32) {
        self.peak = self.peak.max(peak);
    }
    pub(crate) fn advance(&mut self, scene: Option<&Scene>, dt: f32, enabled: bool) -> f32 {
        let peak = std::mem::take(&mut self.peak);
        if let Some(e) = scene
            .and_then(|s| s.microphone.as_ref())
            .filter(|_| enabled)
        {
            let db = 20. * peak.max(1e-6).log10();
            let target = ((db - e.floor_db) / (e.full_db - e.floor_db)).clamp(0., 1.);
            let ms = if target > self.value {
                e.attack_ms
            } else {
                e.release_ms
            };
            self.value += (target - self.value) * (1. - (-1000. * dt.max(0.) / ms).exp());
        } else {
            self.value = 0.;
        }
        self.value
    }
}
#[derive(Copy, Clone)]
pub(crate) struct Sample<'a> {
    pub scene: &'a Scene,
    pub live: f64,
    pub timeline: f64,
    pub voice: f32,
}
impl Scene {
    pub(crate) fn validate(&self) -> Result<()> {
        ensure!(
            self.version == 1 && (0.01..=5.).contains(&self.speed),
            "Invalid Motion scene version or speed"
        );
        ensure!(
            (1..=MAX).contains(&self.instances.len()) && (1..=MAX).contains(&self.components.len()),
            "Use 1–16 instances and components"
        );
        self.glow.within(0., 2.)?;
        self.deform.within(0., 2.)?;
        if let Some(e) = &self.microphone {
            ensure!(
                (-96. ..=0.).contains(&e.floor_db)
                    && (e.floor_db + 1. ..=0.).contains(&e.full_db)
                    && [e.attack_ms, e.release_ms]
                        .iter()
                        .all(|v| (1. ..=5000.).contains(v)),
                "Invalid microphone envelope"
            );
        }
        for cam in std::iter::once(&self.camera).chain(self.portrait_camera.iter()) {
            for a in cam.position.iter().chain(cam.target.iter()) {
                a.within(-100., 100.)?;
            }
            cam.fov.within(15., 110.)?;
            ensure!(
                cam.position[2].bounds()?.0 > cam.target[2].bounds()?.1 + 0.01,
                "Camera needs a forward direction"
            );
        }
        for (name, c) in &self.components {
            ensure!(
                !name.is_empty()
                    && name.len() <= 64
                    && c.color.iter().all(|x| (0. ..=1.).contains(x)),
                "Invalid component or color"
            );
        }
        for (i, item) in self.instances.iter().enumerate() {
            ensure!(
                !item.id.is_empty()
                    && item.id.len() <= 64
                    && self.instances[..i].iter().all(|s| s.id != item.id)
                    && self.components.contains_key(&item.component)
                    && item.phase.abs() <= 100.,
                "Invalid Motion instance {}",
                item.id
            );
            for p in [&item.landscape, &item.vertical] {
                for a in p.position {
                    a.within(-100., 100.)?;
                }
                p.radius.within(0.001, 10.)?;
            }
        }
        Ok(())
    }
}
impl Sample<'_> {
    pub(crate) fn uniforms(self, w: u32, h: u32) -> Uniforms {
        let scene = self.scene;
        let t = match scene.clock {
            Clock::Live => self.live,
            Clock::Timeline => self.timeline,
        } as f32
            * scene.speed;
        let v = self.voice.clamp(0., 1.);
        let eval = |e: Expr| e.sample(t, v);
        let cam = if h > w {
            scene.portrait_camera.as_ref().unwrap_or(&scene.camera)
        } else {
            &scene.camera
        };
        let [x, y, z] = cam.position.map(eval);
        let [tx, ty, tz] = cam.target.map(eval);
        let mut out = [[0.; 4]; 4 + 2 * MAX];
        out[0] = [t, v, w as f32, h as f32];
        out[1] = [x, y, z, eval(cam.fov)];
        out[2] = [tx, ty, tz, scene.instances.len() as f32];
        out[3] = [eval(scene.deform), eval(scene.glow), scene.speed, 0.];
        let distance =
            |[a, b, c, _]: [f32; 4]| (a - x) * (tx - x) + (b - y) * (ty - y) + (c - z) * (tz - z);
        for (i, item) in scene.instances.iter().enumerate() {
            let p = if h > w {
                &item.vertical
            } else {
                &item.landscape
            };
            let [a, b, c] = p.position.map(eval);
            let mut j = 4 + 2 * i;
            let xyzr = [a, b, c, eval(p.radius)];
            // Back to front even when a moving camera changes depth order.
            while j > 4 && distance(out[j - 2]) < distance(xyzr) {
                out[j] = out[j - 2];
                out[j + 1] = out[j - 1];
                j -= 2;
            }
            let component = &scene.components[&item.component];
            let Mesh::Medusa = component.mesh;
            let [r, g, b] = component.color;
            out[j] = xyzr;
            out[j + 1] = [r, g, b, item.phase];
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    fn fixture() -> Value {
        json!({
            "version":1,"clock":"live","speed":1,
            "camera":{"position":[0,0,5],"target":[0,0,0],"fov":50},
            "deform":1,"glow":{"base":1,"voice":0.5},
            "microphone":{"floorDb":-50,"fullDb":-20,"attackMs":30,"releaseMs":300},
            "components":{"rose":{"mesh":"medusa","color":[1,0,0]}},
            "instances":[{"id":"lead","component":"rose","landscape":{"position":[{"base":1,"period":4,"amplitude":1},0,0],"radius":1},"vertical":{"position":[0,1,0],"radius":0.5}}]
        })
    }
    fn parse(v: Value) -> Result<Scene> {
        let s: Scene = serde_json::from_value(v)?;
        s.validate()?;
        Ok(s)
    }
    #[test]
    fn motion_scene_matches_clock_projection_and_repeated_instance_depth() {
        let mut v = fixture();
        let mut far = v["instances"][0].clone();
        far["id"] = json!("far");
        far["landscape"]["position"][2] = json!(-4);
        v["instances"].as_array_mut().unwrap().push(far);
        let mut scene = parse(v).unwrap();
        let frame = |scene: &Scene, w, h| {
            Sample {
                scene,
                live: 1.,
                timeline: 0.,
                voice: 0.8,
            }
            .uniforms(w, h)
        };
        let a = frame(&scene, 1920, 1080);
        assert_eq!(a[0], [1., 0.8, 1920., 1080.]);
        assert_eq!(a[2][3], 2.);
        assert_eq!(a[3][1], 1.4);
        assert_eq!(a[4], [2., 0., -4., 1.]);
        assert_eq!(a[6], [2., 0., 0., 1.]);
        assert_eq!(frame(&scene, 1080, 1920)[4], [0., 1., 0., 0.5]);
        scene.clock = Clock::Timeline;
        assert_eq!(frame(&scene, 1920, 1080)[6][0], 1.);
    }
    #[test]
    fn motion_scene_voice_is_gated_and_decays() {
        let scene = parse(fixture()).unwrap();
        let mut m = Meter::default();
        m.observe(0.001);
        assert_eq!(m.advance(Some(&scene), 0.03, true), 0.);
        m.observe(0.2);
        let loud = m.advance(Some(&scene), 0.03, true);
        assert!((0.63..0.64).contains(&loud));
        assert!(m.advance(Some(&scene), 0.3, true) < 0.24);
        m.observe(1.);
        assert_eq!(m.advance(Some(&scene), 0.03, false), 0.);
        assert_eq!(m.advance(Some(&scene), 0.03, true), 0.);
    }
    #[test]
    fn motion_scene_rejects_unbounded_inputs() {
        for (path, value) in [
            ("/glow", json!({"base":1,"period":0})),
            ("/camera/position/2", json!(-1)),
            ("/instances/0/component", json!("missing")),
            (
                "/instances/0/landscape/radius",
                json!({"base":0.3,"amplitude":0.4}),
            ),
            (
                "/instances",
                Value::Array(vec![fixture()["instances"][0].clone(); MAX + 1]),
            ),
            ("/microphone/fullDb", json!(-55)),
            ("/components/rose/mesh", json!("untrusted")),
        ] {
            let mut v = fixture();
            *v.pointer_mut(path).unwrap() = value;
            assert!(parse(v).is_err(), "{path}");
        }
    }
}
