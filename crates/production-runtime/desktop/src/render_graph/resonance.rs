//! A live kinetic stage. One transport and one envelope feed both camera rigs.
mod world;
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Controls {
    #[serde(skip_serializing_if = "Option::is_none")]
    world: Option<world::World>,
    palette: u8,
    camera: u8,
    roughness: f32,
    light: f32,
    haze: f32,
    reflection: f32,
    motion: f32,
    speed: f32,
    voice: f32,
    bass: f32,
    music: f32,
    depth: f32,
    event: f32,
}
impl Default for Controls {
    fn default() -> Self {
        Self {
            world: None,
            palette: 0,
            camera: 0,
            roughness: 0.28,
            light: 1.,
            haze: 1.,
            reflection: 1.,
            motion: 1.,
            speed: 1.,
            voice: 1.,
            bass: 1.,
            music: 1.,
            depth: 0.65,
            event: 1.,
        }
    }
}
impl Controls {
    pub(crate) fn validate(&self) -> Result<()> {
        if let Some(w) = self.world {
            w.validate()?;
        }
        ensure!(
            self.palette <= 3 && self.camera <= 3,
            "Unknown finish or camera move"
        );
        for (n, v, lo, hi) in [
            ("roughness", self.roughness, 0.05, 1.),
            ("light", self.light, 0.2, 2.),
            ("haze", self.haze, 0., 2.),
            ("reflection", self.reflection, 0., 1.5),
            ("motion", self.motion, 0., 2.),
            ("speed", self.speed, 0.1, 2.),
            ("voice", self.voice, 0., 3.),
            ("bass", self.bass, 0., 3.),
            ("music", self.music, 0., 3.),
            ("depth", self.depth, 0., 1.),
            ("event", self.event, 0., 2.),
        ] {
            ensure!((lo..=hi).contains(&v), "{n} must be between {lo} and {hi}");
        }
        Ok(())
    }
    pub(crate) fn edit(self, key: &str, value: f64) -> Result<Self> {
        ensure!(value.is_finite(), "Expected a finite control value");
        if key == "reset" {
            return Ok(Self {
                world: self.world,
                ..Self::default()
            });
        }
        let mut obj = serde_json::to_value(self)?;
        if let Some(field) = key.strip_prefix("layer.") {
            world::edit(&mut obj, field, value)?;
            let next: Self = serde_json::from_value(obj)?;
            next.validate()?;
            return Ok(next);
        }
        ensure!(obj.get(key).is_some(), "Unknown stage parameter");
        obj[key] = if matches!(key, "camera" | "palette") {
            ensure!(
                (0.0..=3.0).contains(&value) && value.fract() == 0.,
                "Use a preset index"
            );
            (value as u8).into()
        } else {
            value.into()
        };
        let updated: Self = serde_json::from_value(obj)?;
        updated.validate()?;
        Ok(updated)
    }
    pub(crate) fn still(self, t: f64, v: f32) -> Frame {
        Frame {
            settings: self,
            time: t as f32,
            audio: [v, 0., 0., 0.],
            pulse: 0.,
            guest: 0.,
            cue: 0.,
        }
    }
}
#[derive(Clone, Copy)]
pub(crate) struct Frame {
    settings: Controls,
    time: f32,
    audio: [f32; 4],
    pulse: f32,
    guest: f32,
    cue: f32,
}
impl Frame {
    pub(crate) fn on_transport(mut self, seconds: f64) -> Self {
        if self.settings.world.is_some_and(|w| w.follows_transport()) {
            self.time = (seconds.max(0.) * f64::from(self.settings.speed)) as f32;
        }
        self
    }
    pub(crate) fn response(self) -> f32 {
        (self.audio[0] * self.settings.voice).clamp(0., 1.)
    }
    pub(crate) fn uniforms(self, w: u32, h: u32) -> super::procedural::Uniforms {
        let mut u = [[0.; 4]; 36];
        let c = self.settings;
        let t = self.time;
        let portrait = h > w;
        let voice = self.response();
        let [_, bass, music, beat] = self.audio;
        let accent = (self.pulse * c.event).clamp(0., 1.);
        let d = c.depth;
        let a = t * 0.37;
        let yaw = if portrait { 0.65 } else { 1. };
        let (x, y, z) = match c.camera {
            0 => (
                0.36 * (a * 0.67).sin(),
                0.16 * a.sin(),
                0.21 * (a * 0.61).cos(),
            ),
            1 => (
                0.13 * a.cos(),
                0.08 * a.sin(),
                0.42 * (a * 1.18).cos() - 0.06,
            ),
            2 => (1.12 * a.sin(), 0.32 * (a * 2.).sin(), 0.36 * a.cos()),
            _ => (0., 0., 0.),
        };
        // Shared cue impulse. The rig eases back into the selected continuous move.
        let kick = if c.camera == 3 {
            0.
        } else {
            self.cue * c.event.min(1.)
        };
        let (gold, led) = match c.palette {
            1 => ([0.84, 0.91, 1.], [0.58, 0.79, 1.]),
            2 => ([1., 0.41, 0.32], [1., 0.06, 0.19]),
            3 => ([0.63, 0.47, 1.], [0.89, 0.22, 1.]),
            _ => ([1., 0.56, 0.22], [0.07, 0.84, 0.8]),
        };
        u[0] = [t, voice, w as f32, h as f32];
        u[1] = [
            (bass * c.bass).min(1.),
            (music * c.music).min(1.),
            (beat * c.bass).min(1.),
            accent,
        ];
        u[2] = [
            yaw * d * (x + kick * 0.7),
            y * d,
            5. + d * (z + 0.46 * kick),
            50.,
        ];
        u[3] = [0., 0., 0., c.light];
        u[4] = [gold[0], gold[1], gold[2], c.roughness];
        u[5] = [led[0], led[1], led[2], c.motion];
        u[6] = [1., c.haze, c.reflection, self.guest * c.event.min(1.)];
        if let Some(world) = c.world {
            world.write(&mut u, self.cue * c.event, yaw);
        }
        u
    }
}

#[derive(Default)]
pub(crate) struct Director {
    elapsed: f64,
    last: Option<(u64, u64, bool)>,
    pulse: f32,
    guest: f32,
    cue: f32,
}
impl Director {
    pub(crate) fn frame(
        &mut self,
        c: Controls,
        dt: f32,
        audio: [f32; 4],
        events: u64,
        shot: u64,
        guest: bool,
    ) -> Frame {
        // Integrate speed changes. Editing tempo cannot seek an already-running performance.
        let dt = dt.max(0.);
        self.elapsed += f64::from(dt) * f64::from(c.speed);
        let prev = self.last.replace((events, shot, guest));
        let change = prev.is_some_and(|(_, s, _)| s != shot);
        let hit = prev.is_some_and(|(n, _, g)| n != events || g != guest);
        self.pulse = if change || hit {
            1.
        } else {
            self.pulse * (-dt * 2.25).exp()
        };
        self.cue = if change {
            1.
        } else {
            self.cue * (-dt * 1.85).exp()
        };
        self.guest += ((guest as u8 as f32) - self.guest) * (1. - (-dt * 3.).exp());
        Frame {
            settings: c,
            time: self.elapsed as f32,
            audio,
            pulse: self.pulse,
            guest: self.guest,
            cue: self.cue,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_controls_and_manual_reset() {
        let c = Controls::default();
        for (key, v) in [
            ("light", 3.),
            ("camera", 1.2),
            ("voice", -1.),
            ("speed", f64::NAN),
            ("external", 0.),
        ] {
            assert!(c.edit(key, v).is_err());
        }
        assert_eq!(c.edit("palette", 2.).unwrap().edit("reset", 1.).unwrap(), c);
    }
    #[test]
    fn events_are_edges_and_shared_across_formats() {
        let mut d = Director::default();
        let c = Controls::default();
        let tick = |d: &mut Director, n, s, g| d.frame(c, 0.1, [0.2, 0.36, 0.4, 0.8], n, s, g);
        assert_eq!(tick(&mut d, 0, 2, false).pulse, 0.);
        let f = tick(&mut d, 1, 2, false);
        assert_eq!(f.uniforms(1920, 1080)[1], f.uniforms(1080, 1920)[1]);
        assert_eq!(f.pulse, 1.);
        assert!(tick(&mut d, 1, 2, false).pulse < 1.);
        assert_eq!(tick(&mut d, 1, 3, false).cue, 1.);
        assert!(tick(&mut d, 1, 3, true).guest > 0.);
    }
}
