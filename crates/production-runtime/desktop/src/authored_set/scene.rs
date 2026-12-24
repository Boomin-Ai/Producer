//! Scene source lives in SavedDesign. Resolve both views at revision time.
//! No string expansion, dependency walk or property lookup on the frame thread.
use anyhow::{bail, ensure, Context, Result};
use producer_production_contract::{
    geometry::GeometryScene, validate::valid_id, GraphClock, GraphInput, GraphPass, GraphProfile,
    Orientation, RenderGraph,
};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Scene {
    version: u8,
    #[serde(default)]
    clock: GraphClock,
    objects: BTreeMap<String, Object>,
    views: BTreeMap<String, View>,
}

/// A sourceLayer follows the live source selected for a layout node. Resolve
/// it once when lowering, retaining native source size and crop coordinates.
#[derive(Deserialize)]
#[serde(untagged)]
enum SceneInput {
    Direct(GraphInput),
    Linked(LayerInput),
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
enum LayerInput {
    SourceLayer { id: String },
}

impl SceneInput {
    fn resolve(&self, look: &super::Look) -> Result<GraphInput> {
        match self {
            Self::Direct(input) => Ok(input.clone()),
            Self::Linked(LayerInput::SourceLayer { id }) => {
                let mut layers = look.layers.iter().filter(|layer| layer.id == *id);
                let Some(producer_production_contract::Content::Source { source, .. })
                    = layers.next().map(|layer| &layer.content)
                else { bail!("Missing source layer {}/{id}", look.id) };
                ensure!(layers.next().is_none(), "Ambiguous source layer {}/{id}", look.id);
                Ok(GraphInput::Source { id: source.clone() })
            }
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct View {
    output: String,
    // Route a shared surface to a different camera, layer group or object.
    #[serde(default)]
    inputs: BTreeMap<String, Vec<SceneInput>>,
    #[serde(default)]
    overrides: BTreeMap<String, Property>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Object {
    #[serde(default)]
    properties: BTreeMap<String, Property>,
    #[serde(default)]
    inputs: Vec<SceneInput>,
    render: Render,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
enum Render {
    // A transform or shared material can drive multiple surfaces without
    // consuming a texture or issuing its own draw.
    Parameters,
    Surface {
        shader: String,
        #[serde(default)]
        params: Vec<String>,
        #[serde(default)]
        fields: [Option<String>; 4],
    },
    Geometry {
        scene: Box<GeometryScene>,
        #[serde(default)]
        vertical: BTreeMap<String, Framing>,
    },
}

// Recompose physical surfaces for the second aperture. Identity, assets,
// lighting, inputs and animation stay on the same set. Applied once on save.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Framing {
    position: Option<[f32; 3]>,
    rotation: Option<[f32; 3]>,
    scale: Option<[f32; 3]>,
    #[serde(rename = "textureAspect")]
    texture_aspect: Option<f32>,
}

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Property {
    Pair {
        landscape: Literal,
        vertical: Literal,
    },
    Shared(Literal),
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Literal {
    Flag(bool),
    Scalar(f32),
    Vector(Vec<f32>),
}

impl Literal {
    fn width(&self) -> Result<usize> {
        match self {
            Self::Flag(_) => Ok(0),
            Self::Scalar(n) if n.is_finite() => Ok(1),
            Self::Vector(v) if (2..=4).contains(&v.len()) && v.iter().all(|x| x.is_finite()) => {
                Ok(v.len())
            }
            _ => bail!("Expected a finite float, bool or 2–4 vector"),
        }
    }
    fn wgsl(&self) -> String {
        // Parentheses also make adjacent '-' tokens safe for negative values.
        match self {
            Self::Flag(b) => b.to_string(),
            Self::Scalar(n) => format!("({n:?})"),
            Self::Vector(v) => format!(
                "vec{}<f32>({})",
                v.len(),
                v.iter()
                    .map(|n| format!("{n:?}"))
                    .collect::<Vec<_>>()
                    .join(",")
            ),
        }
    }
}

impl Property {
    fn width(&self) -> Result<usize> {
        match self {
            Self::Shared(v) => v.width(),
            Self::Pair {
                landscape,
                vertical,
            } => {
                let w = landscape.width()?;
                ensure!(
                    w == vertical.width()?,
                    "Both outputs must use the same property type"
                );
                Ok(w)
            }
        }
    }
    fn for_view(&self, orientation: Orientation) -> &Literal {
        match self {
            Self::Shared(v) => v,
            Self::Pair {
                landscape,
                vertical,
            } => {
                if orientation == Orientation::Vertical {
                    vertical
                } else {
                    landscape
                }
            }
        }
    }
}

impl Scene {
    fn property(&self, path: &str) -> Result<&Property> {
        let (id, name) = path.split_once('.').context("Expected object.property")?;
        ensure!(
            valid_id(id) && valid_id(name),
            "Invalid scene property {path}"
        );
        self.objects
            .get(id)
            .and_then(|o| o.properties.get(name))
            .with_context(|| format!("Unknown scene property {path}"))
    }

    pub(super) fn validate(&self, looks: &[super::Look]) -> Result<()> {
        ensure!(
            self.version == 1 && (1..=128).contains(&self.objects.len()) && !self.views.is_empty(),
            "Expected scene version 1, 1–128 objects and at least one view"
        );
        for (id, obj) in &self.objects {
            ensure!(
                valid_id(id) && obj.properties.len() <= 64 && obj.inputs.len() <= 2,
                "Invalid scene object {id}"
            );
            for (name, prop) in &obj.properties {
                ensure!(valid_id(name), "Invalid property {id}.{name}");
                prop.width().with_context(|| format!("{id}.{name}"))?;
            }
            match &obj.render {
                Render::Parameters => {
                    ensure!(obj.inputs.is_empty(), "Parameters cannot receive textures")
                }
                Render::Surface {
                    shader,
                    params,
                    fields,
                } => {
                    ensure!(
                        params.len() <= 4
                            && !shader.trim().is_empty()
                            && shader.len() <= 16384
                            && fields.iter().flatten().all(|f| valid_id(f)),
                        "Invalid surface {id}"
                    );
                    for p in params {
                        ensure!(self.property(p)?.width()? == 1, "Expected a scalar at {p}");
                    }
                }
                Render::Geometry { .. } => (),
            }
        }
        for (name, view) in &self.views {
            ensure!(
                valid_id(name) && looks.iter().any(|l| l.id == *name && l.material.is_none()),
                "View {name} needs a matching look without a second material"
            );
            ensure!(
                self.objects
                    .get(&view.output)
                    .is_some_and(|o| !matches!(o.render, Render::Parameters)),
                "View {name} needs a renderable output"
            );
            for (path, prop) in &view.overrides {
                ensure!(
                    self.property(path)?.width()? == prop.width()?,
                    "Invalid override {path}"
                );
            }
            for (id, inputs) in &view.inputs {
                ensure!(
                    self.objects
                        .get(id)
                        .is_some_and(|o| !matches!(o.render, Render::Parameters))
                        && inputs.len() <= 2,
                    "Invalid view wiring {name}/{id}"
                );
            }
        }
        Ok(())
    }

    pub(super) fn graph(
        &self,
        look: &super::Look,
        orientation: Orientation,
    ) -> Result<Option<RenderGraph>> {
        let name = &look.id;
        let Some(view) = self.views.get(name) else {
            return Ok(None);
        };
        let mut compiler = Compiler {
            scene: self,
            look,
            view,
            orientation,
            visiting: BTreeSet::new(),
            passes: vec![],
            used: BTreeSet::new(),
        };
        compiler
            .emit(&view.output)
            .with_context(|| format!("Scene view {name}"))?;
        for key in view.inputs.keys() {
            ensure!(
                compiler.used.contains(key),
                "Unused input override {name}/{key}"
            );
        }
        let geometry = compiler
            .passes
            .iter()
            .any(|p| matches!(p, GraphPass::Geometry { .. }));
        Ok(Some(RenderGraph {
            profile: if geometry {
                GraphProfile::Geometry
            } else {
                GraphProfile::V1
            },
            clock: self.clock,
            passes: compiler.passes,
        }))
    }
}

struct Compiler<'a> {
    scene: &'a Scene,
    look: &'a super::Look,
    view: &'a View,
    orientation: Orientation,
    visiting: BTreeSet<String>,
    used: BTreeSet<String>,
    passes: Vec<GraphPass>,
}

impl Compiler<'_> {
    fn value(&self, path: &str) -> Result<&Literal> {
        let prop = match self.view.overrides.get(path) {
            Some(v) => v,
            None => self.scene.property(path)?,
        };
        Ok(prop.for_view(self.orientation))
    }
    fn expand(&self, mut source: &str) -> Result<String> {
        let mut body = String::new();
        while let Some((prefix, tail)) = source.split_once("{{") {
            let (path, rest) = tail
                .split_once("}}")
                .context("Open scene property reference")?;
            body.push_str(prefix);
            body.push_str(&self.value(path)?.wgsl());
            ensure!(body.len() <= 8192, "Oversized expanded surface");
            source = rest;
        }
        body.push_str(source);
        // Adjacent closing braces also end nested WGSL control-flow blocks.
        ensure!(body.len() <= 8192, "Oversized expanded surface");
        Ok(body)
    }
    fn emit(&mut self, id: &str) -> Result<()> {
        if self.used.contains(id) {
            return Ok(());
        }
        ensure!(self.visiting.insert(id.into()), "Scene cycle through {id}");
        ensure!(
            self.visiting.len() + self.passes.len() <= 8,
            "View exceeds eight passes at {id}"
        );
        let object = self
            .scene
            .objects
            .get(id)
            .with_context(|| format!("Missing object {id}"))?;
        let inputs = self.view.inputs.get(id).unwrap_or(&object.inputs).iter()
            .map(|input| input.resolve(self.look)).collect::<Result<Vec<_>>>()?;
        for input in &inputs {
            if let GraphInput::Pass { id: producer } = input {
                self.emit(producer)?;
            }
        }
        let pass = match &object.render {
            Render::Parameters => bail!("Parameter group {id} has no image"),
            Render::Surface {
                shader,
                params: names,
                fields,
            } => {
                let mut params = [0.; 4];
                ensure!(names.len() <= params.len(), "Too many parameters on {id}");
                for (slot, name) in names.iter().enumerate() {
                    let Literal::Scalar(n) = self.value(name)? else {
                        bail!("Expected scalar {name}")
                    };
                    params[slot] = *n;
                }
                GraphPass::Fragment {
                    id: id.into(),
                    inputs,
                    params,
                    fields: fields.clone(),
                    shader: self
                        .expand(shader)
                        .with_context(|| format!("Surface {id}"))?,
                }
            }
            Render::Geometry { scene, vertical } => {
                let mut scene = (**scene).clone();
                if self.orientation == Orientation::Vertical {
                    for (name, patch) in vertical {
                        let item = scene
                            .objects
                            .iter_mut()
                            .find(|o| o.id == *name)
                            .with_context(|| format!("Unknown vertical object {id}.{name}"))?;
                        if let Some(v) = patch.position {
                            item.position = v;
                        }
                        if let Some(v) = patch.scale {
                            item.scale = v;
                        }
                        if let Some(v) = patch.rotation {
                            item.rotation = v;
                        }
                        if let Some(v) = patch.texture_aspect {
                            item.texture_aspect = Some(v);
                        }
                    }
                }
                ensure!(scene.valid(inputs.len()), "Invalid geometry {id}");
                GraphPass::Geometry {
                    id: id.into(),
                    inputs,
                    scene,
                }
            }
        };
        self.visiting.remove(id);
        self.used.insert(id.into());
        self.passes.push(pass);
        Ok(())
    }
}

pub(super) fn check_change(old: &serde_json::Value, new: &serde_json::Value) -> Result<()> {
    let a: Property = serde_json::from_value(old.clone())?;
    let b: Property = serde_json::from_value(new.clone())?;
    ensure!(a.width()? == b.width()?, "Scene property type changed");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn source() -> Value {
        json!({
            "version":1,"clock":"timeline",
            "objects":{
                "rig":{"render":{"kind":"parameters"},"properties":{
                    "amount":0.5, "origin":{"landscape":[1,2],"vertical":[3,4]}, "enabled":true
                }},
                "probe":{"render":{"kind":"surface","params":["rig.amount"],
                    "shader":"if {{rig.enabled}} { if (uv.x < 0.0) {return vec4<f32>(0.0);}} return vec4<f32>({{rig.origin}},frame.params.x,1.0);"}},
                "first":{"render":{"kind":"surface","shader":"return textureSampleLevel(input0,linear_sampler,uv,0.);"},
                    "inputs":[{"kind":"pass","id":"probe"}]},
                "second":{"render":{"kind":"surface","shader":"return textureSampleLevel(input0,linear_sampler,uv,0.);"}},
                "finish":{"render":{"kind":"surface","shader":"return textureSampleLevel(input0,linear_sampler,uv,0.)+textureSampleLevel(input1,linear_sampler,uv,0.);"},
                    "inputs":[{"kind":"pass","id":"first"},{"kind":"pass","id":"second"}]}
            },
            "views":{"stage":{"output":"finish",
                "inputs":{"second":[{"kind":"pass","id":"probe"}]},
                "overrides":{"rig.amount":{"landscape":0.75,"vertical":0.25}}
            }}
        })
    }

    fn compile(value: Value, orientation: Orientation) -> Result<RenderGraph> {
        let scene: Scene = serde_json::from_value(value)?;
        let looks =
            serde_json::from_value::<Vec<super::super::Look>>(json!([{"id":"stage","layers":[]}]))?;
        scene.validate(&looks)?;
        scene.graph(&looks[0], orientation)?.context("Missing stage")
    }

    #[test]
    fn paired_views_share_dependencies_and_keep_nested_wgsl_blocks() {
        for (orientation, amount, origin) in [
            (Orientation::Landscape, 0.75, "vec2<f32>(1.0,2.0)"),
            (Orientation::Vertical, 0.25, "vec2<f32>(3.0,4.0)"),
        ] {
            let graph = compile(source(), orientation).unwrap();
            assert_eq!(graph.profile, GraphProfile::V1);
            assert_eq!(graph.clock, GraphClock::Timeline);
            let ids: Vec<_> = graph
                .passes
                .iter()
                .map(|p| match p {
                    GraphPass::Fragment { id, .. } => id.as_str(),
                    _ => panic!("Expected a surface"),
                })
                .collect();
            assert_eq!(ids, ["probe", "first", "second", "finish"]);
            let GraphPass::Fragment { shader, params, .. } = &graph.passes[0] else {
                unreachable!()
            };
            assert!(shader.contains("if true") && shader.contains(";}} return"));
            assert!(shader.contains(origin) && !shader.contains("{{"));
            assert_eq!(params, &[amount, 0., 0., 0.]);
            for p in &graph.passes[1..3] {
                assert!(matches!(p.inputs(), [GraphInput::Pass { id }] if id=="probe"));
            }
        }
    }

    #[test]
    fn cycles_missing_images_and_unused_rewiring_are_rejected() {
        let mut cyclic = source();
        cyclic["views"]["stage"]["inputs"]["probe"] = json!([{"kind":"pass","id":"finish"}]);
        let error = compile(cyclic, Orientation::Landscape).unwrap_err();
        assert!(format!("{error:#}").contains("Scene cycle"));
        for bad in ["missing", "rig"] {
            let mut scene = source();
            scene["objects"]["first"]["inputs"][0]["id"] = json!(bad);
            assert!(compile(scene, Orientation::Vertical).is_err());
        }
        let mut unused = source();
        unused["views"]["stage"]["output"] = json!("first");
        assert!(compile(unused, Orientation::Landscape).is_err());
    }

    #[test]
    fn property_edits_and_view_overrides_preserve_literal_types() {
        assert!(check_change(&json!([1, 2]), &json!({"landscape":[3,4],"vertical":[5,6]})).is_ok());
        for bad in [
            json!(true),
            json!([1, 2, 3]),
            json!([1]),
            json!([]),
            json!([1, 2, 3, 4, 5]),
            json!({"landscape":[1,2],"vertical":1}),
            json!("vec2<f32>(1,2)"),
        ] {
            assert!(check_change(&json!([1, 2]), &bad).is_err());
        }
        assert!(Literal::Scalar(f32::INFINITY).width().is_err());
        assert!(Literal::Vector(vec![0., f32::NAN]).width().is_err());
        for (path, value) in [
            ("/views/stage/overrides", json!({"rig.amount":true})),
            ("/views/stage/overrides", json!({"rig.missing":0.5})),
            ("/objects/probe/render/params", json!(["rig.origin"])),
            ("/objects/probe/render/params", json!(vec!["rig.amount"; 5])),
            (
                "/objects/probe/render/shader",
                json!("return {{rig.missing}};"),
            ),
            (
                "/objects/probe/render/shader",
                json!("return {{rig.amount;"),
            ),
            ("/objects/probe/render/shader", json!(" ")),
            (
                "/objects/probe/render/shader",
                json!("{{rig.origin}}".repeat(550)),
            ),
        ] {
            let mut scene = source();
            *scene.pointer_mut(path).unwrap() = value;
            assert!(compile(scene, Orientation::Landscape).is_err(), "{path}");
        }
    }

    #[test]
    fn vertical_mount_is_precompiled_and_checked() -> Result<()> {
        let mut doc = json!({"version":1,"clock":"timeline","objects":{"stage":{
            "render":{"kind":"geometry","scene":{
                "objects":[{"mesh":"panel","id":"host","position":[0,0,0],"rotation":[0,0,0],
                "scale":[2,1,1],"color":[0,0,0],"roughness":0.5,"metallic":0}],
                "camera":[{"seconds":0,"eye":[0,0,3],"target":[0,0,0],"fov":50},
                {"seconds":4,"eye":[0,0,3],"target":[0,0,0],"fov":50}],
                "ambient":[0.2,0.2,0.2],"lightColor":[1,1,1],"lightDirection":[0,1,0]
            },"vertical":{"host":{"scale":[1,2,1]}}}
        }},"views":{"stage":{"output":"stage"}}});
        for (orientation, w) in [(Orientation::Landscape, 2.), (Orientation::Vertical, 1.)] {
            let graph = compile(doc.clone(), orientation)?;
            let GraphPass::Geometry { scene, .. } = &graph.passes[0] else {
                panic!("expected geometry")
            };
            assert_eq!(scene.objects[0].scale[0], w);
        }
        for invalid in [
            json!({"guest":{"position":[1,1,1]}}),
            json!({"host":{"scale":[0,1,1]}}),
        ] {
            doc["objects"]["stage"]["render"]["vertical"] = invalid;
            assert!(compile(doc.clone(), Orientation::Vertical).is_err());
        }
        Ok(())
    }
}
