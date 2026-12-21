//! Bounded, immutable draw lists. Deserialization happens on a design change,
//! never on the video thread. The GPU consumes four float4s per emitter.
use super::*;
use anyhow::Context;
use serde::{Deserializer, Serializer};

#[derive(Debug, Clone, Copy, PartialEq)]
struct Packed<T, const N: usize> {
    items: [T; N],
    len: usize,
}
impl<T: Default + Copy, const N: usize> Default for Packed<T, N> {
    fn default() -> Self {
        Self {
            items: [T::default(); N],
            len: 0,
        }
    }
}
impl<T, const N: usize> Packed<T, N> {
    fn slice(&self) -> &[T] {
        &self.items[..self.len]
    }
}
impl<T: Serialize, const N: usize> Serialize for Packed<T, N> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.slice().serialize(s)
    }
}
impl<'de, T: Deserialize<'de> + Default + Copy, const N: usize> Deserialize<'de> for Packed<T, N> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let values = Vec::<T>::deserialize(d)?;
        if values.len() > N {
            return Err(serde::de::Error::custom("Too many world elements"));
        }
        let mut result = Self::default();
        result.len = values.len();
        result.items[..values.len()].copy_from_slice(&values);
        Ok(result)
    }
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Default)]
#[serde(deny_unknown_fields)]
struct Key {
    time: f32,
    x: f32,
    y: f32,
    z: f32,
    fov: f32,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Default)]
#[serde(deny_unknown_fields)]
struct Layer {
    kind: u8,
    count: u16,
    seed: u16,
    x: f32,
    y: f32,
    z: f32,
    scale: f32,
    color: [f32; 3],
    roughness: f32,
    spread: f32,
    twist: f32,
    speed: f32,
    glow: f32,
    signal: u8,
    amount: f32,
    #[serde(default)]
    target: u8,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct World {
    #[serde(default)]
    clock: Clock,
    background: [f32; 3],
    layers: Packed<Layer, 7>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    path: Option<Packed<Key, 16>>,
}
#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
enum Clock {
    #[default]
    Live,
    Timeline,
}
impl World {
    pub(super) fn follows_transport(&self) -> bool {
        self.clock == Clock::Timeline
    }
    pub(super) fn validate(&self) -> Result<()> {
        let rgb = |c: [f32; 3]| c.into_iter().all(|v| (0.0..=1.).contains(&v));
        ensure!(
            rgb(self.background) && self.layers.len > 0,
            "Expected RGB background and 1–7 layers"
        );
        for (i, l) in self.layers.slice().iter().enumerate() {
            ensure!(
                (1..=7).contains(&l.kind)
                    && (1..=800).contains(&l.count)
                    && l.seed <= 999
                    && l.signal <= 7
                    && l.target <= 9
                    && rgb(l.color),
                "Invalid world layer {i}"
            );
            for (v, min, max) in [
                (l.x, -6., 6.),
                (l.y, -6., 6.),
                (l.z, -6., 3.),
                (l.scale, 0.02, 5.),
                (l.roughness, 0., 1.),
                (l.spread, 0., 6.),
                (l.twist, -10., 10.),
                (l.speed, -5., 5.),
                (l.glow, 0., 4.),
                (l.amount, 0., 4.),
            ] {
                ensure!(
                    (min..=max).contains(&v),
                    "World layer {i} parameter outside bounds"
                );
            }
        }
        if let Some(p) = self.path {
            ensure!(
                p.len >= 2
                    && p.items[0].time == 0.
                    && p.slice().windows(2).all(|w| w[0].time < w[1].time),
                "Use 2–16 ordered camera keys from zero"
            );
            for k in p.slice() {
                ensure!(
                    (0.0..=600.).contains(&k.time)
                        && k.x.abs() <= 3.
                        && k.y.abs() <= 2.
                        && (3.0..=9.).contains(&k.z)
                        && (35.0..=80.).contains(&k.fov),
                    "Invalid camera key"
                )
            }
        }
        Ok(())
    }
    pub(super) fn write(&self, u: &mut super::super::procedural::Uniforms, cue: f32, yaw: f32) {
        let t = u[0][0];
        if let Some(p) = self.path {
            let keys = p.slice();
            let local = t.rem_euclid(keys[keys.len() - 1].time);
            if let Some(pair) = keys.windows(2).find(|w| local <= w[1].time) {
                let (a, b) = (pair[0], pair[1]);
                let f = (local - a.time) / (b.time - a.time);
                let ease = f * f * (3. - 2. * f);
                let mix = |a: f32, b: f32| a + (b - a) * ease;
                u[2] = [
                    yaw * mix(a.x, b.x),
                    mix(a.y, b.y),
                    mix(a.z, b.z),
                    mix(a.fov, b.fov),
                ];
            }
        }
        let inputs = [
            0., u[0][1], u[1][0], u[1][1], u[1][2], u[1][3], u[6][3], cue,
        ];
        let [r, g, b] = self.background;
        u[7] = [r, g, b, self.layers.len as f32];
        for (i, l) in self.layers.slice().iter().enumerate() {
            let offset = 8 + 4 * i;
            let [r, g, b] = l.color;
            let delta = inputs[l.signal as usize].clamp(0., 1.) * l.amount;
            let adjust = |k, v: f32, lo, hi| {
                if l.target == k {
                    (v + delta).clamp(lo, hi)
                } else {
                    v
                }
            };
            u[offset] = [
                l.kind as f32,
                l.count as f32,
                l.seed as f32,
                adjust(0, 0., 0., 4.),
            ];
            u[offset + 1] = [
                adjust(1, l.x, -6., 6.),
                adjust(2, l.y, -6., 6.),
                adjust(3, l.z, -6., 3.),
                adjust(4, l.scale, 0.02, 5.),
            ];
            u[offset + 2] = [r, g, b, adjust(9, l.roughness, 0., 1.)];
            u[offset + 3] = [
                adjust(5, l.spread, 0., 6.),
                adjust(6, l.twist, -10., 10.),
                adjust(7, l.speed, -5., 5.),
                adjust(8, l.glow, 0., 4.),
            ];
        }
    }
}
pub(super) fn edit(obj: &mut serde_json::Value, key: &str, value: f64) -> Result<()> {
    let (i, k) = key
        .split_once('.')
        .ok_or_else(|| anyhow::anyhow!("Expected layer index and field"))?;
    let layer = obj["world"]["layers"]
        .get_mut(i.parse::<usize>()?)
        .context("Missing world layer")?;
    if let Some(j) = ["red", "green", "blue"].iter().position(|s| *s == k) {
        layer["color"][j] = value.into();
    } else if matches!(k, "kind" | "seed" | "count" | "signal" | "target") {
        ensure!(
            value.fract() == 0. && (0.0..=999.).contains(&value),
            "Expected integer"
        );
        layer[k] = (value as u16).into();
    } else {
        ensure!(
            layer.get(k).is_some_and(|v| v.is_number()),
            "Unknown layer field"
        );
        layer[k] = value.into();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn controls() -> Controls {
        serde_json::from_value(json!({"world":{"background":[0.1,0.03,0.14],"clock":"timeline",
  "layers":[{"kind":4,"count":37,"seed":45,"x":0,"y":0,"z":0,"scale":1,"color":[0.3,0.1,0.5],"roughness":0.3,"spread":1,"twist":0,"speed":1,"glow":1,"signal":1,"target":8,"amount":2}],
  "path":[{"time":0,"x":0,"y":0,"z":5,"fov":50},{"time":4,"x":2,"y":0,"z":5,"fov":40}]}})).unwrap()
    }
    #[test]
    fn world_seek_response_and_validation() {
        let c = controls();
        c.validate().unwrap();
        let f = c.still(83., 0.5).on_transport(2.);
        let a = f.uniforms(1920, 1080);
        let b = f.uniforms(1080, 1920);
        assert_eq!(a[2], [1., 0., 5., 45.]);
        assert_eq!(b[2], [0.65, 0., 5., 45.]);
        assert_eq!(a[11][3], 2.);
        assert_eq!(a[11], b[11]);
        assert_eq!(a[7][3], 1.);
        assert_eq!(
            c.still(1., 0.5).on_transport(6.).uniforms(1920, 1080)[2],
            a[2]
        );
        let d = c
            .edit("layer.0.red", 0.75)
            .unwrap()
            .edit("reset", 1.)
            .unwrap();
        assert_eq!(d.still(0., 0.).uniforms(1920, 1080)[10][0], 0.75);
        for (k, v) in [
            ("count", 801.),
            ("seed", 0.2),
            ("signal", 8.),
            ("green", 1.1),
            ("target", 10.),
        ] {
            assert!(c.edit(&format!("layer.0.{k}"), v).is_err())
        }
        assert!(c.edit("layer.1.x", 1.).is_err());
        let mut obj = serde_json::to_value(c).unwrap();
        let l = obj["world"]["layers"][0].clone();
        obj["world"]["layers"] = json!(vec![l; 8]);
        assert!(serde_json::from_value::<Controls>(obj).is_err());
    }
}
