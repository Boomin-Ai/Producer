//! Native scene dynamics. Positions are world-space pivots, impulses are N·s,
//! application points are world-axis lever arms relative to the body center.
use super::{valid_id, Id, MeshInstance};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Dynamics {
    pub version: u8,
    pub duration: f32,
    pub bodies: Vec<Body>,
    pub impulses: Vec<Impulse>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all="camelCase")]
pub struct Body {
    pub id: Id,
    pub objects: Vec<Id>,
    pub shape: String,
    pub dimensions: [f32;3],
    pub position: [f32;3],
    pub velocity: [f32;3],
    pub angular_velocity: [f32;3],
    pub mass: f32,
    pub restitution: f32,
    pub friction: f32,
    pub gravity: f32,
    pub drag: f32,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Impulse {
    pub time: f32,
    pub target: Id,
    pub impulse: [f32;3],
    pub point: [f32;3],
}
fn bounded(v:[f32;3]) -> bool {
    v.iter().all(|x| x.abs() <= 1000.)
}
impl Dynamics {
    pub fn valid(&self, objects:&[MeshInstance]) -> bool {
        let mut ids=BTreeSet::new();
        let mut links=BTreeSet::new();
        self.version==1 && (0.01..=60.).contains(&self.duration)
            && (1..=32).contains(&self.bodies.len()) && self.impulses.len()<=256
            && self.bodies.iter().all(|b| {
                valid_id(&b.id) && ids.insert(&b.id)
                    && !b.objects.is_empty() && b.objects.len()<=objects.len()
                    && b.objects.iter().all(|id| links.insert(id) && objects.iter().any(|o| &o.id == id && !matches!(&o.mesh,super::Mesh::StreamClip{..})))
                    && bounded(b.position) && bounded(b.velocity) && bounded(b.angular_velocity)
                    && (0.0..=1.).contains(&b.friction) && (0.0..=1.).contains(&b.restitution)
                    && (0.0..=100.).contains(&b.gravity) && (0.0..=100.).contains(&b.drag)
                    && (b.mass==0. || (0.001..=10000.).contains(&b.mass))
                    && bounded(b.dimensions)
                    && match b.shape.as_str() {
                        "sphere" => b.dimensions[0]>=0.005 && b.dimensions==[b.dimensions[0];3],
                        "box" => b.mass==0. && b.dimensions.iter().all(|v|*v>=0.005),
                        "plane" => b.mass==0. && b.dimensions.iter().any(|v|v.abs()>0.00001),
                        _ => false,
                    }
            })
            && self.impulses.iter().all(|e| {
                (0.0..=self.duration).contains(&e.time) && bounded(e.impulse) && bounded(e.point)
                    && self.bodies.iter().any(|b|b.id==e.target && b.mass>0.)
            })
    }
}
