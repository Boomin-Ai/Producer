//! Native authoring source saved alongside the independently playable set.
use super::lower;
use crate::model::RoomProject;
use anyhow::{bail, ensure, Context, Result};
use producer_production_contract::Set;
use producer_production_core::commands::{Command, Operation};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::sync::Arc;

pub const EDIT_GUIDE: &str = r#"Edit a shared scene property with {op:"sceneProperty",object,property,value}, adding look for a single view. Replace one object with {op:"sceneObject",object,value}. Use change {op:"tiktokReview",value:<adapter declaration or null>} to configure review actions and placement on any set. For any set, add or update one global overlay with {op:"globalCue",value:{id,label,layers:[...]}}. For authored sets use {op:"globalCues",value:[...]} to replace the cue list, preserving other cues from the manifest. For a selected authoredDesign, edit its stable IDs using submit_set with candidate {op:"editAuthoredSet",id,changes:[...]}. To add a layer to a blank or existing look use {op:"addLayer",look,value:<authorSet layer>}. For any set, use changes {op:"controller",value:{fields,sections}} to define an operator panel. Use {op:"cameraRoles",value:<cameraRoles>} to edit shared camera inputs and per-layout zoom support. Read the authorSet guide for field and binding shapes. For a reorder use {op:"moveControl",field,section,index} or {op:"moveSection",section,index}. Index is zero-based in the destination after removal. To shift a layer use {op:"translate",look,layer,vertical:[dx,dy]} or landscape, in fractions of the output. Native preserves the size, the other view and attached path endpoints. For exact new bounds use {op:"frame",look,layer,vertical:[x,y,width,height]}. For an unambiguous numeric request whose targets are in the manifest, submit the scoped edit directly. Producer renders every look for operator review. Use private image inspection when judging a visual choice. Coordinates are normalized. To constrain a slot to a pixel ratio use {op:"aspect",look,layer,value:{width:1,height:1}} or value:null to release it. For text/image/source replace content with {op:"content",look,layer,value}; for one local style use {op:"style",look,layer,value}; to change all uses of a named style use {op:"sharedStyle",style:"headline",value:<SurfaceStyle>}. To edit a named attachment use {op:"anchor",look,layer,anchor,vertical:[u,v]} or landscape. For one typed material control use {op:"materialParam",material,param:"motion.periodSeconds",value:5}; for a custom WGSL replacement use {op:"material",material,value}. Inspect authoredLook, authoredStyle or authoredMaterial by id for details. If compiled and authored revisions diverged, offer to continue with the compiled set or recover the saved source in a separate set. For requested recovery use {op:"recoverAuthoredSet",from:"old-id",id:"unused-id"} and review the rebuilt copy."#;

fn authored_set_hash(set: &Set) -> Result<String> {
    if set.tiktok_review.is_none() { return hash(set); }
    let mut design = set.clone();
    crate::aic_layout::strip_review_grids(&mut design);
    hash(&design)
}

fn hash<T: Serialize>(value: &T) -> Result<String> {
    Ok(format!("{:x}", Sha256::digest(serde_json::to_vec(value)?)))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SavedDesign {
    version: u32,
    pub(super) source: Value,
    pub(super) source_hash: String,
    set_hash: String,
}

impl SavedDesign {
    pub(super) fn new(source: Value, set: &Set) -> Result<Self> {
        Ok(Self {
            version: 1,
            source_hash: hash(&source)?,
            set_hash: authored_set_hash(set)?,
            source,
        })
    }

    pub(super) fn verify(&self, id: &str, set: &Set) -> Result<()> {
        ensure!(
            self.version == 1,
            "Unsupported authored design version {}",
            self.version
        );
        ensure!(
            self.source["id"] == id && self.source_hash == hash(&self.source)?,
            "Saved design {id} differs from its recorded revision"
        );
        ensure!(self.set_hash == authored_set_hash(set)?,
            "Compiled set {id} changed independently of the saved design. Restore its matching revision or continue editing the compiled set.");
        Ok(())
    }

    pub(crate) fn verified_revision(&self, id: &str, set: &Set) -> Result<&str> {
        self.verify(id, set)?;
        Ok(&self.source_hash)
    }

    /// Mirror keyboard-only edits when the authored and compiled versions match.
    pub(crate) fn with_camera_hotkeys(&self, id: &str, before: &Set, after: &Set) -> Result<Option<Self>> {
        if before.camera_hotkeys == after.camera_hotkeys || self.verify(id, before).is_err() {
            return Ok(None);
        }
        let mut expected = before.clone();
        expected.camera_hotkeys.clone_from(&after.camera_hotkeys);
        if &expected != after {
            return Ok(None);
        }
        let mut source = self.source.clone();
        source["cameraHotkeys"] = json!(after.camera_hotkeys);
        Ok(Some(Self::new(source, after)?))
    }

    /// Refresh an export copy's authored camera defaults after its original revision has been verified.
    pub(crate) fn with_camera_roles(&self, set: &Set) -> Result<Self> {
        let mut source = self.source.clone();
        source["cameraRoles"] = json!(set.camera_roles);
        Self::new(source, set)
    }

    pub(crate) fn renamed(&self, id: &str) -> Result<Self> {
        ensure!(self.version == 1, "Unsupported authored design version {}", self.version);
        ensure!(
            self.source_hash == hash(&self.source)?,
            "Saved design differs from its recorded revision"
        );
        let mut copy = self.clone();
        copy.source["id"] = json!(id);
        copy.source_hash = hash(&copy.source)?;
        Ok(copy)
    }

    // A studio binding changes the source on every layout node with this stable path.
    // Mirror that native operation in the authored source so a later edit keeps the device.
    /// View wiring takes precedence over a shared object's defaults. Only
    /// explicit sourceLayer links follow a stage role, never a matching device ID.
    pub(crate) fn source_layer(&self, look: &str, pass: &str, index: usize) -> Option<&str> {
        let scene = self.source.get("scene")?;
        let view = scene.get("views")?.get(look)?;
        let inputs = view.get("inputs").and_then(|items| items.get(pass))
            .or_else(|| scene.get("objects")?.get(pass)?.get("inputs"))?;
        let input = inputs.get(index)?;
        if input["kind"] == "sourceLayer" { input["id"].as_str() } else { None }
    }

    pub(crate) fn sync_layer_inputs(&self, after: &mut Set) -> Result<()> {
        use producer_production_contract::{Content, GraphInput, GraphPass};
        if self.source.get("scene").is_none() { return Ok(()) }
        for (layout, graph) in &after.output_graphs {
            let Some(look) = layout.strip_suffix("-landscape")
                .or_else(|| layout.strip_suffix("-vertical")) else { continue };
            let Some(target) = after.graphs.get_mut(graph) else { continue };
            for pass in &mut target.passes {
                let (GraphPass::Fragment { id, inputs, .. } | GraphPass::Geometry { id, inputs, .. }) = pass else { continue };
                for (index, input) in inputs.iter_mut().enumerate() {
                    let Some(layer) = self.source_layer(look, id, index) else { continue };
                    let node = after.layouts.get(layout).and_then(|l|
                        l.root.children.iter().find(|n| n.id == layer));
                    let Some(Content::Source { source, .. }) = node.map(|n| &n.content)
                        else { bail!("Missing source layer {look}/{layer}") };
                    let GraphInput::Source { id: slot } = input
                        else { bail!("Invalid source input {look}/{id}") };
                    slot.clone_from(source);
                }
            }
        }
        Ok(())
    }

    pub(crate) fn rebound(
        &self,
        id: &str,
        before: &Set,
        after: &Set,
        key: &str,
        src: &str,
    ) -> Result<Option<Self>> {
        if self.verify(id, before).is_err() {
            return Ok(None);
        }
        let mut source = self.source.clone();
        let parts: Vec<_> = key.split('/').collect();
        match parts.as_slice() {
            ["node", "stage", layer_id] => {
                for look in source["looks"]
                    .as_array_mut()
                    .context("Missing design looks")?
                {
                    for layer in look["layers"]
                        .as_array_mut()
                        .context("Missing design layers")?
                    {
                        let same_role = key.strip_prefix("node/").and_then(|path| before.camera_role_for_path(path))
                            .is_some_and(|(_, role)| layer["id"].as_str().is_some_and(|id| role.paths.contains(&format!("stage/{id}"))));
                        if (layer["id"] == *layer_id || same_role) && layer["content"]["kind"] == "source" {
                            layer["content"]["source"] = json!(src);
                        }
                    }
                }
            }
            ["graph", graph, "display", index] => {
                let looks = source["looks"].as_array().context("Missing design looks")?;
                // A single dimensional display consumes the same source list in both orientations.
                let Some((index_of_look, look)) = looks.iter().enumerate().find(|(_, l)| {
                    l["id"].as_str().is_some_and(|name| {
                        ["landscape", "vertical"].iter().all(|suffix| {
                            before
                                .output_graphs
                                .get(&format!("{name}-{suffix}"))
                                .is_some_and(|key| key == graph)
                        })
                    })
                }) else {
                    return Ok(None);
                };
                let name = look["material"]
                    .as_str()
                    .context("Missing display material")?
                    .to_owned();
                let shared = looks.iter().filter(|l| l["material"] == name).count() > 1;
                let mut material = source["materials"][&name].clone();
                if material["kind"] != "dimensionalDisplay" {
                    return Ok(None);
                }
                let slot = index.parse::<usize>()?;
                *material["sources"]
                    .get_mut(slot)
                    .context("Missing display input")? = json!(src);
                if shared {
                    let key = (1..)
                        .map(|n| format!("display-binding-{n}"))
                        .find(|k| source["materials"].get(k).is_none())
                        .unwrap();
                    source["materials"][&key] = material;
                    source["looks"][index_of_look]["material"] = json!(key);
                } else {
                    source["materials"][&name] = material;
                }
            }
            _ => return Ok(None),
        }
        Ok(Some(Self::new(source, after)?))
    }

    pub(crate) fn manifest(&self, id: &str, set: &Set) -> Value {
        if let Err(error) = self.verify(id, set) {
            return json!({"id":id,"error":error.to_string(),"recovery":"recoverAuthoredSet rebuilds a separate copy with an unused set ID"});
        }
        let looks = self.source["looks"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|look| {
                let layers = look["layers"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|l| {
                        let mut entry = json!({"id":l["id"],"kind":l["content"]["kind"]});
                        if let Some(role) = l["content"].get("source") {
                            entry["source"] = role.clone();
                        }
                        if let Some(name) = l.get("styleRef") { entry["styleRef"] = name.clone(); }
                        entry
                    })
                    .collect::<Vec<_>>();
                json!({"id":look["id"],"layers":layers,"material":look["material"]})
            })
            .collect::<Vec<_>>();
        let materials = self.source["materials"].as_object().into_iter().flatten().map(|(name,v)| {
            let properties = v.as_object().map(|m| m.keys().collect::<Vec<_>>());
            let mut entry = json!({"id":name,"kind":v.get("kind").and_then(Value::as_str).unwrap_or("wgsl"),"fields":properties});
            // A small dependency list lets a director move a window while seeing
            // which light paths will automatically follow it.
            for key in ["from", "to", "layer", "motion"] {
                if let Some(binding) = v.get(key) {
                    entry[key] = binding.clone();
                }
            }
            entry
        }).collect::<Vec<_>>();
        let mut manifest = json!({"id":id,"version":self.version,"revision":self.source_hash,"looks":looks,"materials":materials});
        if let Some(review) = &set.tiktok_review { manifest["tiktokReview"] = json!(review); }
        if let Some(cues) = self.source.get("globalCues") { manifest["globalCues"] = cues.clone(); }
        manifest["controller"] = json!(set.controller);
        manifest["cameraRoles"] = json!(set.camera_roles);
        if !set.camera_hotkeys.is_empty() { manifest["cameraHotkeys"] = json!(set.camera_hotkeys); }
        if let Some(carousel) = &set.carousel { manifest["carousel"] = json!(carousel); }
        if self.source.get("styles").is_some() { manifest["styles"] = self.inspect("authoredStyle", ""); }
        manifest
    }

    pub(crate) fn inspect(&self, section: &str, id: &str) -> Value {
        if section == "authoredLook" {
            let mut looks = self.source["looks"].as_array().into_iter().flatten();
            if id.is_empty() { return json!(looks.map(|look| &look["id"]).collect::<Vec<_>>()); }
            return looks.find(|look| look["id"] == id).cloned().unwrap_or(Value::Null);
        }
        let entries = match section {
            "authoredMaterial" => &self.source["materials"],
            "authoredStyle" => &self.source["styles"],
            _ => return Value::Null,
        };
        if id.is_empty() { json!(entries.as_object().into_iter().flat_map(|o| o.keys()).collect::<Vec<_>>()) }
        else { entries[id].clone() }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Edit {
    op: String,
    id: String,
    changes: Vec<Change>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
enum Change {
    SceneProperty { object: String, property: String, value: Value, look: Option<String> },
    SceneObject { object: String, value: Value },
    AddLayer { look: String, value: Value },
    MoveSection { section: String, index: usize },
    MoveControl { field: String, section: String, index: usize },
    GlobalCue { value: Value },
    GlobalCues { value: Vec<Value> },
    Controller { value: producer_production_contract::SetController },
    #[serde(rename = "tiktokReview")]
    TikTokReview { value: Option<producer_production_contract::capability::TikTokReview> },
    CameraRoles { value: std::collections::BTreeMap<String, producer_production_contract::camera_roles::CameraRole> },
    Translate {
        look: String,
        layer: String,
        landscape: Option<[f64; 2]>,
        vertical: Option<[f64; 2]>,
    },
    Frame {
        look: String,
        layer: String,
        landscape: Option<[f64; 4]>,
        vertical: Option<[f64; 4]>,
    },
    Aspect {
        look: String,
        layer: String,
        value: Value,
    },
    Anchor {
        look: String,
        layer: String,
        anchor: String,
        landscape: Option<[f64; 2]>,
        vertical: Option<[f64; 2]>,
    },
    Content {
        look: String,
        layer: String,
        value: Value,
    },
    Style {
        look: String,
        layer: String,
        value: Value,
    },
    SharedStyle {
        style: String,
        value: Value,
    },
    MaterialParam {
        material: String,
        param: String,
        value: Value,
    },
    Material {
        material: String,
        value: Value,
    },
}

fn layer_mut<'a>(source: &'a mut Value, look_id: &str, layer_id: &str) -> Result<&'a mut Value> {
    let look = source["looks"]
        .as_array_mut()
        .context("Missing looks")?
        .iter_mut()
        .find(|look| look["id"] == look_id)
        .with_context(|| format!("Unknown look '{look_id}'"))?;
    look["layers"]
        .as_array_mut()
        .context("Missing layers")?
        .iter_mut()
        .find(|l| l["id"] == layer_id)
        .with_context(|| format!("Unknown layer '{look_id}/{layer_id}'"))
}

fn apply_change(source: &mut Value, change: Change) -> Result<()> {
    match change {
        Change::SceneProperty { object, property, value, look } => {
            let scene = source.get_mut("scene").context("No authored scene")?;
            let original = scene["objects"][&object]["properties"].get(&property)
                .with_context(||format!("No scene property {object}.{property}"))?;
            super::scene::check_change(original, &value)?;
            if let Some(name)=look {
                let view=scene["views"].get_mut(&name).context("No such view")?;
                view["overrides"][format!("{object}.{property}")]=value;
            } else {
                scene["objects"][object]["properties"][property]=value;
            }
        }
        Change::SceneObject { object, value } => {
            *source["scene"]["objects"].get_mut(&object).context("No such scene object")?=value;
        }
        Change::AddLayer { look, value } => {
            let target = source["looks"].as_array_mut().and_then(|looks| looks.iter_mut().find(|l| l["id"] == look))
                .context("Unknown destination look")?;
            target["layers"].as_array_mut().context("Missing layers")?.push(value);
        }
        Change::MoveSection { section, index } => {
            let sections = source["controller"]["sections"].as_array_mut().context("Missing controller sections")?;
            let old = sections.iter().position(|s| s["id"] == section).context("Unknown controller section")?;
            ensure!(index < sections.len(), "Section index outside controller");
            let moved = sections.remove(old);
            sections.insert(index, moved);
        }
        Change::MoveControl { field, section, index } => {
            let mut panel: producer_production_contract::SetController = serde_json::from_value(source["controller"].clone())?;
            ensure!(panel.fields.contains_key(&field), "Unknown field {field}");
            for group in &mut panel.sections { group.controls.retain(|id| id != &field); }
            let group = panel.sections.iter_mut().find(|s| s.id == section).context("Unknown destination section")?;
            ensure!(index <= group.controls.len(), "Field index outside destination section");
            group.controls.insert(index, field);
            source["controller"] = json!(panel);
        }
        Change::TikTokReview { value } => source["tiktokReview"] = serde_json::to_value(value)?,
        Change::GlobalCue { value } => {
            let id = value["id"].as_str().context("Missing global cue ID")?;
            let list = source.as_object_mut().context("Expected set")?.entry("globalCues")
                .or_insert_with(|| json!([])).as_array_mut().context("Expected global cues array")?;
            if let Some(old) = list.iter_mut().find(|cue| cue["id"] == id) { *old = value; }
            else { list.push(value); }
        }
        Change::GlobalCues { value } => source["globalCues"] = Value::Array(value),
        Change::Controller { value } => source["controller"] = serde_json::to_value(value)?,
        Change::CameraRoles { value } => source["cameraRoles"] = serde_json::to_value(value)?,
        Change::Translate { look, layer, landscape, vertical } => {
            ensure!(landscape.is_some() || vertical.is_some(), "Supply a landscape or vertical displacement");
            let target = layer_mut(source, &look, &layer)?;
            for (view, delta) in [("landscape", landscape), ("vertical", vertical)] {
                if let Some(delta) = delta {
                    for (axis, offset) in delta.into_iter().enumerate() {
                        if offset != 0.0 {
                            let origin = target[view][axis].as_f64().context("Missing frame origin")?;
                            let shifted = serde_json::Number::from_f64(origin + offset)
                                .context("Frame displacement must be finite")?;
                            target[view][axis] = Value::Number(shifted);
                        }
                    }
                }
            }
        }
        Change::Frame {
            look,
            layer,
            landscape,
            vertical,
        } => {
            ensure!(
                landscape.is_some() || vertical.is_some(),
                "Supply landscape or vertical bounds"
            );
            let target = layer_mut(source, &look, &layer)?;
            if let Some(frame) = landscape {
                target["landscape"] = json!(frame);
            }
            if let Some(frame) = vertical {
                target["vertical"] = json!(frame);
            }
        }
        Change::Aspect { look, layer, value } => {
            let layer = layer_mut(source, &look, &layer)?;
            if value.is_null() {
                layer.as_object_mut().context("Expected design layer")?.remove("aspect");
            } else {
                let ratio: producer_production_contract::Ratio = serde_json::from_value(value)?;
                ensure!(producer_production_contract::layout::ratio_valid(ratio), "Aspect dimensions must be in 1..=65536");
                layer["aspect"] = serde_json::to_value(ratio)?;
            }
        }
        Change::Anchor {
            look,
            layer,
            anchor,
            landscape,
            vertical,
        } => {
            ensure!(
                landscape.is_some() || vertical.is_some(),
                "Supply landscape or vertical anchor coordinates"
            );
            let target = layer_mut(source, &look, &layer)?["attachments"]
                .get_mut(&anchor)
                .with_context(|| format!("Unknown attachment '{look}/{layer}.{anchor}'"))?;
            if let Some(value) = landscape {
                target["landscape"] = json!(value);
            }
            if let Some(value) = vertical {
                target["vertical"] = json!(value);
            }
        }
        Change::Content { look, layer, value } => {
            layer_mut(source, &look, &layer)?["content"] = value
        }
        Change::Style { look, layer, value } => {
            let target = layer_mut(source, &look, &layer)?.as_object_mut().context("Expected design layer")?;
            let detached = target.remove("styleRef");
            target.insert("style".to_owned(), value);
            if let Some(name) = detached.and_then(|v| v.as_str().map(str::to_owned)) {
                let in_use = source["looks"].as_array().into_iter().flatten()
                    .flat_map(|look| look["layers"].as_array().into_iter().flatten())
                    .any(|layer| layer["styleRef"] == name);
                if !in_use {
                    source["styles"].as_object_mut().context("Missing shared styles")?.remove(&name);
                }
            }
        }
        Change::SharedStyle { style, value } => {
            *source["styles"].get_mut(&style)
                .with_context(|| format!("Unknown shared style '{style}'"))? = value;
        }
        Change::Material { material, value } => {
            *source["materials"]
                .get_mut(&material)
                .with_context(|| format!("Unknown material '{material}'"))? = value;
        }
        Change::MaterialParam {
            material,
            param,
            value,
        } => {
            let mut object = source["materials"]
                .get_mut(&material)
                .and_then(Value::as_object_mut)
                .with_context(|| format!("'{material}' must be a typed material"))?;
            ensure!(param != "kind", "Replace the material to change its kind");
            // Lowering deserializes the complete material and checks names, types and domains.
            let mut parts = param.split('.').peekable();
            while let Some(field) = parts.next() {
                ensure!(!field.is_empty(), "Material parameter has an empty field");
                if parts.peek().is_none() {
                    object.insert(field.to_owned(), value);
                    break;
                }
                object = object
                    .get_mut(field)
                    .and_then(Value::as_object_mut)
                    .with_context(|| format!("Unknown parameter '{material}.{param}'"))?;
            }
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
pub struct Prepared {
    id: String,
    expected_source: Option<String>,
    expected_compiled: Option<String>,
    source: Option<Arc<SavedDesign>>,
    transaction: Command,
}

impl Prepared {
    pub(crate) fn id(&self) -> &str {
        &self.id
    }

    pub(crate) fn install(&self, project: &mut RoomProject) -> Result<()> {
        if let Some(expected) = &self.expected_compiled {
            let current = project.production.sets.get(&self.id).context("Set was removed")?;
            ensure!(hash(current)? == *expected && !project.authored_designs.contains_key(&self.id), "Set changed after review");
        } else if let Some(expected) = &self.expected_source {
            let current = project
                .authored_designs
                .get(&self.id)
                .context("Authored set was removed")?;
            current.verify(
                &self.id,
                project
                    .production
                    .sets
                    .get(&self.id)
                    .context("Set was removed")?,
            )?;
            ensure!(
                &current.source_hash == expected,
                "Design changed after review"
            );
        } else {
            ensure!(
                !project.production.sets.contains_key(&self.id),
                "Set already exists"
            );
        }
        project.command(self.transaction.clone())?;
        if let Some(source) = &self.source { project.authored_designs.insert(self.id.clone(), source.clone()); }
        Ok(())
    }
}

pub(crate) fn prepare(project: &RoomProject, payload: Value) -> Result<Prepared> {
    let origin = match payload["op"].as_str() {
        Some("editAuthoredSet") => payload["id"].as_str(),
        Some("recoverAuthoredSet") => payload["from"].as_str(),
        _ => None,
    };
    let saved = origin.and_then(|id| project.production.sets.get(id));
    prepare_for_canvas(project, payload, saved)
}

// Font sizes, outlines and shader measurements are in design pixels. Retain
// the original layout dimensions when a room runs at a lower playback size.
pub(super) fn prepare_for_canvas(
    project: &RoomProject,
    payload: Value,
    authored: Option<&Set>,
) -> Result<Prepared> {
    let (source, expected_source) = match payload["op"].as_str() {
        Some("authorSet") => (payload, None),
        Some("recoverAuthoredSet") => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Recovery { from: String, id: String }
            let mut fields = payload;
            fields.as_object_mut().context("Expected recovery command")?.remove("op");
            let recovery: Recovery = serde_json::from_value(fields)?;
            ensure!(recovery.id != recovery.from && !project.production.sets.contains_key(&recovery.id),
                    "Choose an unused ID for the recovered set");
            let saved = project.authored_designs.get(&recovery.from).context("Set has no saved design")?;
            ensure!(saved.source["id"] == recovery.from, "Stored source belongs to a different set");
            (saved.renamed(&recovery.id)?.source, None)
        }
        Some("editAuthoredSet") => {
            let edit: Edit = serde_json::from_value(payload).context("Invalid editAuthoredSet")?;
            ensure!(
                edit.op == "editAuthoredSet" && (1..=128).contains(&edit.changes.len()),
                "Supply 1 to 128 design changes"
            );
            if !project.authored_designs.contains_key(&edit.id) {
                let original = project.production.sets.get(&edit.id).context("Missing compiled set")?;
                let mut source = json!({"controller": original.controller, "cameraRoles": original.camera_roles, "tiktokReview": original.tiktok_review});
                for change in edit.changes {
                    ensure!(matches!(change, Change::GlobalCue { .. } | Change::TikTokReview { .. } | Change::CameraRoles { .. } | Change::Controller { .. } | Change::MoveSection { .. } | Change::MoveControl { .. }), "This set supports global cue, controller, camera role and TikTok review edits through editAuthoredSet");
                    apply_change(&mut source, change)?;
                }
                let mut set = original.clone();
                let review = serde_json::from_value(source["tiktokReview"].take())?;
                if set.tiktok_review != review {
                    crate::aic_layout::strip_review_grids(&mut set);
                    set.tiktok_review = review;
                }
                if let Some(review) = &set.tiktok_review { review.check(&set).map_err(anyhow::Error::msg)?; }
                set.camera_roles = serde_json::from_value(source["cameraRoles"].take())?;
                set.check_camera_roles().map_err(anyhow::Error::msg)?;
                set.controller = serde_json::from_value(source["controller"].take())?;
                set.controller.check(&set).map_err(anyhow::Error::msg)?;
                let mut fonts = Default::default();
                let mut guest = false;
                super::normalize_fonts(project, &mut source, &mut fonts)?;
                for raw in source["globalCues"].as_array().into_iter().flatten() {
                    let mut cue = serde_json::from_value(raw.clone())?;
                    super::lower_global_cue(&project.canvas, &mut set, &mut cue, &Default::default(), &mut Default::default(), &mut guest)?;
                }
                let mut operations = super::dependencies(project, fonts, guest)?;
                operations.push(Operation::ReplaceSet { id: edit.id.clone(), value: set });
                return Ok(Prepared { id: edit.id, expected_compiled: Some(hash(original)?), expected_source: None,
                    source: None, transaction: Command::Transaction { operations } });
            }
            let old = project
                .authored_designs
                .get(&edit.id)
                .context("Set has no editable native design")?;
            old.verify(
                &edit.id,
                project
                    .production
                    .sets
                    .get(&edit.id)
                    .context("Missing compiled set")?,
            )?;
            let mut source = old.source.clone();
            for (index, change) in edit.changes.into_iter().enumerate() {
                apply_change(&mut source, change)
                    .with_context(|| format!("Design edit {}", index + 1))?;
            }
            (source, Some(old.source_hash.clone()))
        }
        _ => bail!("Unknown authored set operation"),
    };
    let id = source["id"]
        .as_str()
        .context("Missing design id")?
        .to_owned();
    let mut canvas = project.canvas.clone();
    if let Some(set) = authored {
        for layout in set.layouts.values() {
            let size = producer_native_media::boundary::OutputSize {
                width: layout.width,
                height: layout.height,
            }.validate()?;
            match layout.orientation {
                producer_production_contract::Orientation::Landscape => canvas.landscape = size,
                producer_production_contract::Orientation::Vertical => canvas.vertical = size,
            }
        }
    }
    let transaction = lower(project, &canvas, source.clone(), expected_source.is_some())?;
    let Command::Transaction { operations } = &transaction else {
        unreachable!("lowering returns a set transaction")
    };
    let compiled = match operations.last() {
        Some(Operation::AddSet { value, .. } | Operation::ReplaceSet { value, .. }) => value,
        _ => unreachable!("set transaction ends with its compiled set"),
    };
    let record = Arc::new(SavedDesign::new(source, compiled)?);
    Ok(Prepared {
        id,
        expected_source,
        expected_compiled: None,
        source: Some(record),
        transaction,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room_with_design() -> RoomProject {
        let mut room = RoomProject::demo();
        let create = json!({"op":"authorSet","id":"native-edit","materials":{"ink":"return textureSampleLevel(input0, linear_sampler, uv, 0.);"},"looks":[
            {"id":"opening","layers":[{"id":"ground","content":{"kind":"group"},"vertical":[0,0,1,1],"landscape":[0,0,1,1]}]},
            {"id":"duo","material":"ink","layers":[{"id":"speaker","content":{"kind":"source","source":"camera","fit":"cover"},"vertical":[0.076543219876543,0.1,0.8,0.4],"landscape":[0.1,0.2,0.8,0.6]}]}
        ]});
        prepare(&room, create).unwrap().install(&mut room).unwrap();
        room
    }

    #[test]
    fn edits_and_recovery_keep_the_design_canvas_when_playback_is_resized() {
        let mut room = room_with_design();
        let id = "native-edit";
        let original = room.production.sets[id].layouts.clone();
        let wide = &original["opening-landscape"];
        let tall = &original["opening-vertical"];
        room.canvas.landscape.width = wide.width / 2;
        room.canvas.landscape.height = wide.height / 2;
        room.canvas.vertical.width = tall.width / 2;
        room.canvas.vertical.height = tall.height / 2;
        let edit = json!({"op":"editAuthoredSet","id":id,"changes":[
            {"op":"cameraRoles","value":{}}
        ]});
        prepare(&room, edit).unwrap().install(&mut room).unwrap();
        assert_eq!(room.production.sets[id].layouts, original);
        let recover = json!({"op":"recoverAuthoredSet","from":id,"id":"copy"});
        prepare(&room, recover).unwrap().install(&mut room).unwrap();
        assert_eq!(room.production.sets["copy"].layouts, original);
        assert_eq!(room.canvas.landscape.width, wide.width / 2);
        assert_eq!(room.canvas.vertical.height, tall.height / 2);
    }

    #[test]
    fn camera_hotkeys_survive_native_edit_save_and_design_rebuild() {
        let room = room_with_design();
        let id = "native-edit";
        let mut draft = room.production.sets[id].clone();
        assert!(draft.camera_hotkeys.is_empty());
        draft.camera_hotkeys = serde_json::from_value(json!({"left":"lookLeft","w":"flyForward"})).unwrap();
        let edited = crate::engine::set_edit_project(&room, id, &draft).unwrap();
        let saved = &edited.authored_designs[id];
        saved.verify(id, &edited.production.sets[id]).unwrap();
        let mut fresh = RoomProject::demo();
        prepare(&fresh, saved.source.clone()).unwrap().install(&mut fresh).unwrap();
        assert_eq!(fresh.production.sets[id].camera_hotkeys, draft.camera_hotkeys);
        draft.camera_hotkeys.insert("cmd".into(), producer_production_contract::CameraHotkey::Reset);
        assert!(crate::engine::set_edit_project(&room, id, &draft).is_err());
        draft.camera_hotkeys.remove("cmd");
        draft.camera_hotkeys.insert("z".into(), producer_production_contract::CameraHotkey::FlyForward);
        assert!(crate::engine::set_edit_project(&room, id, &draft).is_err());
    }

    #[test]
    fn scene_source_layers_follow_stage_selection_and_respect_direct_overrides() -> Result<()> {
        use producer_production_contract::GraphInput;
        let mut room = RoomProject::demo();
        let id = "linked-source-test";
        let layer = |name: &str, source: &str| json!({
            "id":name, "landscape":[0,0,1,1], "vertical":[0,0,1,1],
            "content":{"kind":"source","source":source,"fit":"cover"}
        });
        let look = |name: &str| json!({"id":name,"layers":[layer("host","camera"),layer("desktop","screen")]});
        let design = json!({
            "op":"authorSet","id":id,"looks":[look("demo"),look("fixed")],
            "cameraRoles":{"presenter":{"label":"Presenter","paths":["stage/host"],"followCamera":true}},
            "scene":{"version":1,"clock":"timeline",
                "objects":{"split":{
                    "render":{"kind":"surface","shader":"return textureSampleLevel(input0,linear_sampler,uv,0.)+textureSampleLevel(input1,linear_sampler,uv,0.);"},
                    "inputs":[{"kind":"sourceLayer","id":"host"},{"kind":"sourceLayer","id":"desktop"}]
                }},
                "views":{
                    "demo":{"output":"split"},
                    "fixed":{"output":"split","inputs":{"split":[
                        {"kind":"source","id":"camera"},{"kind":"sourceLayer","id":"desktop"}
                    ]}}
                }
            }
        });
        let mut bad = design.clone();
        bad["scene"]["objects"]["split"]["inputs"][0]["id"] = json!("missing");
        assert!(prepare(&room, bad).is_err());
        prepare(&room, design)?.install(&mut room)?;
        let before = &room.production.sets[id];
        let pair = crate::model::SetLayoutPair { landscape:"demo-landscape".into(), vertical:"demo-vertical".into() };
        let slots = crate::set_slots::for_pair(&room, before, &pair);
        assert_eq!(slots.len(), 2);
        assert!(slots.iter().all(|s| s.key.starts_with("node/stage/")));
        assert_eq!(crate::set_slots::for_layout(&room, before, "fixed-landscape").len(), 3);
        let mut after = before.clone();
        for layout in after.layouts.values_mut() {
            before.camera_roles["presenter"].assign(&mut layout.root, "screen");
        }
        let saved = &room.authored_designs[id];
        saved.sync_layer_inputs(&mut after)?;
        let host = saved.rebound(id, before, &after, "node/stage/host", "screen")?.unwrap();
        // The two slots now share a device. Editing just one must keep the
        // other slot and the explicit per-look override independent.
        let mut switched = after.clone();
        crate::set_slots::assign(&mut switched, "node/stage/desktop", "camera");
        host.sync_layer_inputs(&mut switched)?;
        for suffix in ["landscape", "vertical"] {
            for (look, first) in [("demo","screen"), ("fixed","camera")] {
                let graph = &switched.output_graphs[&format!("{look}-{suffix}")];
                let inputs = switched.graphs[graph].passes[0].inputs();
                assert!(matches!(&inputs[0],GraphInput::Source{id} if id == first));
                assert!(matches!(&inputs[1],GraphInput::Source{id} if id == "camera"));
            }
        }
        let changed = host.rebound(id, &after, &switched, "node/stage/desktop", "camera")?.unwrap();
        let mut reopened = RoomProject::demo();
        prepare(&reopened, changed.source)?.install(&mut reopened)?;
        assert_eq!(reopened.production.sets[id], switched);
        Ok(())
    }

    #[test]
    fn camera_roles_bind_across_looks_and_zoom_persists_per_set_and_layout() {
        let mut room = room_with_design();
        let id = "native-edit";
        let pair = crate::model::SetLayoutPair { landscape: "duo-landscape".into(), vertical: "duo-vertical".into() };
        let role = json!({"presenter":{"label":"Presenter","paths":["stage/speaker","stage/closeup"],"adjustableZoom":true,"followCamera":true}});
        let layer = json!({"id":"closeup","content":{"kind":"source","source":"camera","fit":"cover"},"landscape":[0,0,1,1],"vertical":[0,0,1,1]});
        let edit = json!({"op":"editAuthoredSet","id":id,"changes":[{"op":"addLayer","look":"opening","value":layer},{"op":"cameraRoles","value":role}]});
        prepare(&room, edit).unwrap().install(&mut room).unwrap();
        let before = &room.production.sets[id];
        let mut after = before.clone();
        let presenter = &before.camera_roles["presenter"];
        for layout in after.layouts.values_mut() { presenter.assign(&mut layout.root, "screen"); }
        assert!(after.layouts.values().all(|l| presenter.source_in(&l.root) == Some("screen")));
        let saved = room.authored_designs[id].rebound(id, before, &after, "node/stage/speaker", "screen").unwrap().unwrap();
        for look in saved.source["looks"].as_array().unwrap() {
            assert!(look["layers"].as_array().unwrap().iter().filter(|l| l["content"]["kind"] == "source").all(|l| l["content"]["source"] == "screen"));
        }
        assert!(room.set_camera_zoom(id, &pair, "presenter", 160).unwrap());
        assert!(!room.set_camera_zoom(id, &pair, "presenter", 160).unwrap());
        let mut restored: RoomProject = serde_json::from_slice(&serde_json::to_vec(&room).unwrap()).unwrap();
        assert_eq!(restored.camera_framing[id][&pair.vertical]["presenter"],160);
        assert_eq!(restored.camera_framing[id].len(), 1);
        let mut exported = restored.production.sets[id].clone();
        restored.export_camera_framing(id, &mut exported);
        assert_eq!(exported.camera_roles["presenter"].default_zoom(&pair.vertical),160);
        assert_eq!(restored.production.sets[id].camera_roles["presenter"].default_zoom(&pair.vertical),100);
        assert!(exported.check_camera_roles().is_ok());
        let record = restored.authored_designs[id].with_camera_roles(&exported).unwrap();
        record.verify(id, &exported).unwrap();
        let mut fresh = RoomProject::demo();
        prepare(&fresh, record.source).unwrap().install(&mut fresh).unwrap();
        assert_eq!(fresh.production.sets[id].camera_roles["presenter"].default_zoom(&pair.vertical),160);
        assert!(fresh.set_camera_zoom(id, &pair, "presenter", 100).unwrap());
        assert!(fresh.set_camera_zoom(id, &pair, "presenter", 160).unwrap());
        assert!(fresh.camera_framing.is_empty());
        assert!(restored.set_camera_zoom("studio", &pair, "presenter", 180).is_err());
        assert!(restored.set_camera_zoom(id, &pair, "presenter", 301).is_err());
        assert!(restored.set_camera_zoom(id, &pair, "presenter", 100).unwrap());
        assert!(restored.camera_framing.is_empty());
    }

    #[test]
    fn tiktok_review_follows_authored_layouts_and_survives_generated_grid() {
        use crate::aic_layout::{review_action, review_panel_for, review_placement, REVIEW_GRID};
        use producer_production_contract::capability::ReviewAction;

        let mut room = room_with_design();
        let id = "native-edit";
        let grid = json!({"x":20,"y":30,"width":300,"height":200});
        let player = json!({"x":7,"y":11,"width":280,"height":220});
        let adapter = json!({"version":1,"actions":["loadProfile","playPost"],"layouts":{
            "duo-landscape":{"grid":grid,"player":player},
            "duo-vertical":{"grid":grid}}});
        let edit = |value: Value| json!({"op":"editAuthoredSet","id":id,
            "changes":[{"op":"tiktokReview","value":value}]});
        prepare(&room,edit(adapter.clone())).unwrap().install(&mut room).unwrap();
        let set = room.production.sets.get_mut(id).unwrap();
        assert!(review_action(id,set,ReviewAction::PlayPost));
        assert!(!review_action(id,set,ReviewAction::ClearGrid));
        assert!(review_placement(id,set,"opening-landscape").is_none());
        let overlay = json!({"id":REVIEW_GRID,"frame":grid,"content":{"kind":"group"},"children":[
            {"id":"review-grid-owner","content":{"kind":"group"}},
            {"id":"review-grid-range","content":{"kind":"group"}},
            {"id":"review-grid-cover-0-123","frame":{"x":10,"y":10,"width":20,"height":40},"content":{"kind":"group"}}]});
        for name in ["duo-vertical","duo-landscape"] {
            set.layouts.get_mut(name).unwrap().root.children.push(serde_json::from_value(overlay.clone()).unwrap());
        }
        let set = &room.production.sets[id];
        let landscape = &set.layouts["duo-landscape"];
        assert_eq!(review_panel_for(&room,id,"duo-landscape").unwrap(),
            room.canvas.transform(set,landscape).rect(serde_json::from_value(player).unwrap()));
        assert!(review_panel_for(&room,id,"duo-vertical").is_some());
        assert!(room.authored_designs[id].verified_revision(id,set).is_ok());
        let mut invalid = adapter.clone();
        invalid["version"] = json!(2);
        assert!(prepare(&room,edit(invalid)).and_then(|p| p.install(&mut room)).is_err());
        let mut invalid = adapter;
        invalid["layouts"]["duo-vertical"]["grid"]["height"] = json!(50_000);
        assert!(prepare(&room,edit(invalid)).and_then(|p| p.install(&mut room)).is_err());
        prepare(&room,edit(Value::Null)).unwrap().install(&mut room).unwrap();
        assert!(room.production.sets[id].tiktok_review.is_none());
        assert!(review_panel_for(&room,id,"duo-landscape").is_none());
    }

    #[test]
    fn controller_moves_preserve_live_values_across_both_outputs_and_legacy_sets() {
        use producer_production_contract::Value as FieldValue;
        let mut room = RoomProject::demo();
        let id = "demo-not-aic";
        let blank = json!({"op":"authorSet","id":id,"looks":[{"id":"opening","layers":[]}]});
        prepare(&room, blank).unwrap().install(&mut room).unwrap();
        let panel = json!({"fields":{
            "caption":{"label":"Caption","input":{"kind":"text","default":"Before"},"bindings":[{"path":"caption","property":"text"}]},
            "scale":{"label":"Size","input":{"kind":"slider","min":24,"max":120,"default":64},"bindings":[{"path":"caption","property":"fontSize"}]}
        },"sections":[{"id":"editorial","label":"Editorial","controls":["caption","scale"]},{"id":"type","label":"Typography","controls":[]}]});
        let layer = json!({"id":"caption","landscape":[0.1,0.1,0.8,0.3],"vertical":[0.1,0.4,0.8,0.2],
            "content":{"kind":"text","value":"Before"},"style":{"text":{"fontSize":64,"weight":700,"align":"center","ink":{"color":"#FFFFFF","opacity":1}}}});
        let edit = |changes| json!({"op":"editAuthoredSet","id":id,"changes":changes});
        prepare(&room,edit(json!([{"op":"addLayer","look":"opening","value":layer},{"op":"controller","value":panel}]))).unwrap().install(&mut room).unwrap();
        room.mount_set(Some(id.into()), None).unwrap();
        room.controller_values.insert(id.into(), [("caption".into(),FieldValue::Text("After".into())),("scale".into(),FieldValue::Number(88.))].into());
        for legacy in [false,true] {
            if legacy { room.authored_designs.remove(id); }
            let old = room.production.sets[id].clone();
            let moves = json!([{"op":"moveControl","field":"scale","section":"type","index":0},{"op":"moveSection","section":"type","index":0}]);
            let prepared = prepare(&room,edit(moves)).unwrap();
            prepared.install(&mut room).unwrap();
            let set = &room.production.sets[id];
            assert_eq!(old.layouts, set.layouts);
            assert_eq!(set.controller.sections[0].controls, ["scale"]);
            let plan = room.live_set().unwrap().compile().unwrap();
            let matching: Vec<_> = plan.nodes.iter().filter(|n| n.path.starts_with("sets/demo-not-aic/") && n.path.ends_with("/caption")).collect();
            assert_eq!(matching.len(),2);
            for node in matching {
                assert_eq!(node.text.as_deref(),Some("After"));
                assert_eq!(node.style.as_ref().unwrap().text.as_ref().unwrap().font_size,88.);
            }
            let invalid = edit(json!([{"op":"moveControl","field":"scale","section":"missing","index":0}]));
            assert!(prepare(&room, invalid).is_err());
        }
    }
    fn movement(id: &str, y: f64) -> Value {
        json!({"op":"editAuthoredSet","id":id,"changes":[{"op":"frame","look":"duo","layer":"speaker","vertical":[0.1,y,0.8,0.4]}]})
    }

    #[test]
    fn relative_edits_preserve_framing_and_reject_out_of_bounds_or_repeated_approval() {
        let mut room = room_with_design();
        let id = "native-edit";
        let before = room.authored_designs[id].source.clone();
        let manifest = room.authored_designs[id].manifest(id, &room.production.sets[id]);
        assert_eq!(manifest["looks"][1]["layers"][0]["source"], "camera");
        let translate = |dy: f64| json!({"op":"editAuthoredSet","id":id,"changes":[
            {"op":"translate","look":"duo","layer":"speaker","vertical":[0,dy]}]});
        assert!(prepare(&room, translate(1.0)).is_err());
        let edit = prepare(&room, translate(-0.02)).unwrap();
        edit.install(&mut room).unwrap();
        assert!(edit.install(&mut room).is_err());
        let mut expected = before;
        expected["looks"][1]["layers"][0]["vertical"][1] = json!(0.1_f64 - 0.02);
        assert_eq!(room.authored_designs[id].source, expected);
    }

    #[test]
    fn authored_revision_survives_disk_and_only_changes_the_requested_orientation() {
        let room = room_with_design();
        let tmp = tempfile::tempdir().unwrap();
        crate::engine::persist(tmp.path(), &room).unwrap();
        let mut restored: RoomProject =
            serde_json::from_slice(&std::fs::read(tmp.path().join("room.json")).unwrap()).unwrap();
        let before = restored.production.sets["native-edit"].clone();
        let candidate = prepare(&restored, movement("native-edit", 0.36)).unwrap();
        let stale = prepare(&restored, movement("native-edit", 0.37)).unwrap();
        candidate.install(&mut restored).unwrap();
        let after = &restored.production.sets["native-edit"];
        assert_eq!(before.graphs, after.graphs);
        for layout in ["opening-landscape", "opening-vertical", "duo-landscape"] {
            assert_eq!(before.layouts[layout], after.layouts[layout]);
        }
        assert_ne!(
            before.layouts["duo-vertical"],
            after.layouts["duo-vertical"]
        );
        assert!(stale.install(&mut restored).is_err());
        assert!(prepare(&restored, movement("native-edit", 1.)).is_err());
        let mut bad = movement("native-edit", 0.32);
        bad["changes"][0]["layer"] = json!("missing");
        assert!(format!("{:#}", prepare(&restored, bad).unwrap_err()).contains("duo/missing"));
        let saved = &restored.authored_designs["native-edit"];
        saved
            .verify("native-edit", &restored.production.sets["native-edit"])
            .unwrap();
        let mut diverged = restored.clone();
        diverged
            .production
            .sets
            .get_mut("native-edit")
            .unwrap()
            .theme
            .insert("ink".into(), "#FFFFFF".into());
        assert!(prepare(&diverged, movement("native-edit", 0.2)).is_err());
        let raw = diverged.production.sets["native-edit"].clone();
        let recover = json!({"op":"recoverAuthoredSet","from":"native-edit","id":"restored"});
        let draft = prepare(&diverged, recover.clone()).unwrap();
        draft.install(&mut diverged).unwrap();
        assert_eq!(diverged.production.sets["native-edit"], raw);
        assert_eq!(diverged.production.sets["restored"], restored.production.sets["native-edit"]);
        assert!(prepare(&diverged, recover).is_err());
        assert!(prepare(&diverged, movement("restored", 0.2)).is_ok());
    }

    #[test]
    fn compact_styles_and_implicit_fonts_round_trip_and_edit_by_scope() {
        use producer_production_contract::{Asset, AssetKind};
        let mut room = RoomProject::demo();
        let explicit_hash = "d".repeat(64);
        room.production.assets.insert("explicit-font".into(),
            Asset { hash: explicit_hash.clone(), kind: AssetKind::Font, available: None });
        let id = "style-proof";
        let style = json!({"text":{"fontSize":40,"weight":600,"align":"left",
                                  "ink":{"color":"#123456","opacity":1}}});
        let headline = json!({"id":"headline","landscape":[0,0,1,0.5],"vertical":[0,0,1,0.5],
                              "content":{"kind":"text","value":"Story"},"styleRef":"heading"});
        let second = json!({"id":"credit","landscape":[0,0.5,1,0.2],"vertical":[0,0.5,1,0.2],
                            "content":{"kind":"text","value":"Independent","font":explicit_hash}});
        let design = json!({"op":"authorSet","id":id,"styles":{"heading":style},"looks":[
            {"id":"opening","layers":[headline,second]},{"id":"host","layers":[headline,second]}]});
        let mut inline = design.clone();
        inline.as_object_mut().unwrap().remove("styles");
        for look in inline["looks"].as_array_mut().unwrap() {
            let l = &mut look["layers"][0];
            l.as_object_mut().unwrap().remove("styleRef");
            l["style"] = style.clone();
            l["content"]["font"] = json!(room.production.assets["system-font"].hash);
        }
        let mut original = room.clone();
        prepare(&original, inline).unwrap().install(&mut original).unwrap();
        prepare(&room, design.clone()).unwrap().install(&mut room).unwrap();
        let mut room: RoomProject = serde_json::from_slice(&serde_json::to_vec(&room).unwrap()).unwrap();
        let before = &original.production.sets[id];
        assert_eq!(&room.production.sets[id], before);
        let saved = &room.authored_designs[id];
        saved.verify(id, before).unwrap();
        assert_eq!(saved.source, design);
        assert_eq!(saved.inspect("authoredStyle", ""), json!(["heading"]));
        assert_eq!(saved.inspect("authoredStyle", "heading"), style);
        assert_eq!(saved.inspect("authoredStyle", "missing"), Value::Null);
        let manifest = saved.manifest(id, before);
        assert_eq!(manifest["looks"][1]["layers"][0]["styleRef"], "heading");
        assert_eq!(manifest["styles"], json!(["heading"]));
        assert!(!manifest.to_string().contains("#123456"));

        let mut updated = style.clone();
        updated["text"]["ink"]["color"] = json!("#654321");
        let edit = |change| json!({"op":"editAuthoredSet","id":id,"changes":[change]});
        assert!(prepare(&room, edit(json!({"op":"sharedStyle","style":"typo","value":style}))).is_err());
        prepare(&room, edit(json!({"op":"sharedStyle","style":"heading","value":updated})))
            .unwrap().install(&mut room).unwrap();
        for (name, layout) in &room.production.sets[id].layouts {
            let old = &before.layouts[name].root.children;
            assert_eq!(layout.root.children[0].content, old[0].content);
            assert_eq!(layout.root.children[1], old[1]);
            assert_eq!(serde_json::to_value(&layout.root.children[0].style).unwrap()["text"]["ink"]["color"], "#654321");
        }
        for extra in [json!({"styleRef":"unknown"}), json!({"style":style})] {
            let mut bad = design.clone();
            bad["looks"][0]["layers"][0].as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            assert!(prepare(&RoomProject::demo(), bad).is_err());
        }
        prepare(&room, edit(json!({"op":"style","look":"opening","layer":"headline","value":style})))
            .unwrap().install(&mut room).unwrap();
        assert!(room.authored_designs[id].source["looks"][0]["layers"][0].get("styleRef").is_none());
        assert_eq!(room.authored_designs[id].source["looks"][1]["layers"][0]["styleRef"], "heading");
    }

    #[test]
    fn binding_and_cloning_keep_independently_editable_sources() {
        let mut room = room_with_design();
        let id = "native-edit";
        let before = room.production.sets[id].clone();
        let mut bound = before.clone();
        crate::set_slots::assign(&mut bound, "node/stage/speaker", "screen");
        let changed = room.authored_designs[id]
            .rebound(id, &before, &bound, "node/stage/speaker", "screen")
            .unwrap()
            .unwrap();
        room.production.sets.insert(id.into(), bound.clone());
        room.authored_designs.insert(id.into(), Arc::new(changed));
        let copy = "native-edit-copy";
        room.production.sets.insert(copy.into(), bound);
        room.authored_designs.insert(
            copy.into(),
            Arc::new(room.authored_designs[id].renamed(copy).unwrap()),
        );
        prepare(&room, movement(copy, 0.3))
            .unwrap()
            .install(&mut room)
            .unwrap();
        assert_ne!(
            room.authored_designs[id].source_hash,
            room.authored_designs[copy].source_hash
        );
        for set in [id, copy] {
            assert_eq!(
                crate::set_slots::bindings(&room.production.sets[set])["node/stage/speaker"],
                "screen"
            );
        }
    }
}
