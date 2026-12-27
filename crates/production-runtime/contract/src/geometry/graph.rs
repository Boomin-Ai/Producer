//! A bounded, seekable scalar graph shared by geometry passes and editorial titles.
//! Nodes are in dependency order. A signal may drive many properties, but each
//! property has exactly one writer. Nothing depends on the previous frame.
use super::{valid_id, Id, MeshInstance};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SceneGraph {
    pub version: u8,
    pub duration: f32,
    #[serde(default)]
    pub looping: bool,
    pub nodes: Vec<Node>,
    pub bindings: Vec<Binding>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, tag = "op", rename_all = "camelCase")]
pub enum Node {
    Time {
        id: Id,
    },
    Sine {
        id: Id,
        cycles: f32,
        #[serde(default)]
        phase: f32,
    },
    Keys {
        id: Id,
        keys: Vec<Key>,
        #[serde(default)]
        curve: Curve,
    },
    Multiply {
        id: Id,
        a: Id,
        b: Id,
    },
    Add {
        id: Id,
        a: Id,
        b: Id,
    },
    Invert {
        id: Id,
        a: Id,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Key {
    pub seconds: f32,
    pub value: f32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum Curve {
    #[default]
    Linear,
    Smooth,
    Hold,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub signal: Id,
    /// Omit for scene lighting. Object properties always require a stable id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<Id>,
    pub property: Property,
    pub from: f32,
    pub to: f32,
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum Property {
    X,
    Y,
    Z,
    ScaleX,
    ScaleY,
    ScaleZ,
    RotateX,
    RotateY,
    RotateZ,
    Red,
    Green,
    Blue,
    Roughness,
    Metallic,
    Emission,
    Tube,
    LightRed,
    LightGreen,
    LightBlue,
    AmbientRed,
    AmbientGreen,
    AmbientBlue,
}

impl Property {
    pub fn limits(self) -> (bool, f32, f32) {
        use Property::*;
        match self {
            X | Y | Z => (true, -1000., 1000.),
            ScaleX | ScaleY | ScaleZ => (true, 0.001, 1000.),
            RotateX | RotateY | RotateZ => (true, -3600., 3600.),
            Red | Green | Blue | Metallic => (true, 0., 1.),
            Roughness => (true, 0.02, 1.),
            Emission => (true, 0., 2.),
            Tube => (true, 0.001, 0.8),
            LightRed | LightGreen | LightBlue => (false, 0., 4.),
            AmbientRed | AmbientGreen | AmbientBlue => (false, 0., 1.),
        }
    }
}

impl SceneGraph {
    pub fn valid(&self, objects: &[MeshInstance]) -> bool {
        if self.version != 1
            || !(0.01..=600.).contains(&self.duration)
            || !(1..=128).contains(&self.nodes.len())
            || !(1..=512).contains(&self.bindings.len())
        {
            return false;
        }
        let mut ids = BTreeSet::new();
        for n in &self.nodes {
            let (id, valid) = match n {
                Node::Time { id } => (id, true),
                Node::Sine { id, cycles, phase } => (
                    id,
                    (0.0..=4096.).contains(cycles) && (-1.0..=1.).contains(phase),
                ),
                Node::Keys { id, keys, .. } => (
                    id,
                    (2..=128).contains(&keys.len())
                        && keys.windows(2).all(|p| p[0].seconds < p[1].seconds)
                        && keys.iter().all(|k| {
                            (0.0..=self.duration).contains(&k.seconds)
                                && (0.0..=1.).contains(&k.value)
                        }),
                ),
                Node::Add { id, a, b } | Node::Multiply { id, a, b } => {
                    (id, ids.contains(a) && ids.contains(b))
                }
                Node::Invert { id, a } => (id, ids.contains(a)),
            };
            if !valid || !valid_id(id) || !ids.insert(id) {
                return false;
            }
        }
        let mut writers = BTreeSet::new();
        self.bindings.iter().all(|b| {
            let (object, lo, hi) = b.property.limits();
            object == b.target.is_some()
                && ids.contains(&b.signal)
                && b.target
                    .as_ref()
                    .is_none_or(|id| objects.iter().any(|o| &o.id == id && !matches!(&o.mesh,super::Mesh::StreamClip{..})))
                && (lo..=hi).contains(&b.from)
                && (lo..=hi).contains(&b.to)
                && writers.insert((&b.target, b.property))
        })
    }
}
