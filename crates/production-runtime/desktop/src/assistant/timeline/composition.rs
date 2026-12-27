//! The model authors data in the same format as the Inspector. Only the
//! isolated artwork of a newly proposed scene may be sampled without a
//! footage grant. This renderer has no session, paths or clip inputs.
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use editorial::Title;
use image::codecs::jpeg::JpegEncoder;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Mutex,
};

pub(crate) const GUIDE: &str = r##"For custom art or effects on a timeline, compose original editable Producer Motion layers. This is local procedural drawing, separate from Set image generation. Use an operation like {"op":"title","value":{"id":"sunrise","kind":"title","text":"Daybreak","start":0,"duration":90,"x":0.5,"y":0.5,"size":0.1,"background":false,"style":{"motion":{"design":"composition","composition":{"seed":7,"layers":[{"id":"sun","kind":"disc","color":"#F77335","size":0.19,"width":1,"keys":[{"property":"y","at":0,"value":0.8,"easing":"ease"},{"property":"y","at":89,"value":0.36}]}]}}}}}. Text names the scene in the timeline only. Compositions render behind typography. Use 1–16 layers back to front, unique short ids. Omit defaults. X and y normalized to viewport (-1..2), size relative to short side, angle degrees ±3600, color/accent #RRGGBB, width/detail/opacity 0..1, speed -10..10, size 0..4. Defaults x/y 0.5, size 1, width 0.5, speed 1, angle 0, opacity 1, detail 0.5. Transparent until a fill or sky. fill is a color-to-accent gradient. sky gives stardust/nebula, set speed 0 for a cacheable sky. particle dust, flare light (size 0.02), trail one luminous orbiting star with dust tail (size radius 0.3–0.44, width orbital aspect 0.5, angle orbital phase, speed revolutions/sec, set speed 0 to key angle, accent white, 180 degrees apart for a pair), burst expanding light (key size from 0.02 to 0.8 and opacity to hide before impact). disc/box size radius or half width and width aspect, ring width thickness detail fraction, grain texture opacity around 0.06. ridge/waves y baseline, size spatial scale, width height, detail roughness, speed drift, color foreground, accent highlight. waves.x controls reflection. turbine draws machined steel (size radius 0.43, width bore 0.22, detail tooth density 0.6, speed 0.12 turns/sec). mercury is a chrome wipe (key width 0 to 1 for coverage, size 1, angle direction, detail ripple, speed drift). Both use color for metal and accent for reflected light. For a speaker use size 0.43, width for tilt in radians, angle for roll, color #FF1457 and accent #E0EEFF. Key detail from 1 on each kick to 0 at rest. Add filaments (width 0 for a ring to 1 for a wave) and embers (match speaker tilt) as separate layers. For a planet use horizon with width for sun elevation, detail for atmospheric heat, color for the hot rim and accent for night scattering. Keep focal subjects inside both aspect ratios. Key numeric properties with at in local frames (0 through duration minus one, 64 keys per layer, linear/ease/hold). For synchronization use speechCues or inspected transcript timelineStart minus the composition start. For small changes to existing art use motionEdits with operations [] to preserve all unrelated values. Always preview a composition draft with motionFrame set to one ABSOLUTE timeline frame in that proposed scene. This returns generated artwork in both layouts, with no underlying footage. If correct, call submit_timeline with projectId, timelineId, expected, previewRef returned by preview_timeline and operations [] to reuse it exactly. To revise, preview a fresh batch.

For actual 3D camera moves, include a world and optional inputs alongside composition in style.motion. Keep at least one ordinary background layer (sky or fill). Example world: {"cinematic":true,"objects":[{"id":"orbit","mesh":"torus","position":[0,0,0],"rotation":[18,34,5],"scale":[1,1,1],"color":[0.92,0.56,0.19],"roughness":0.16,"metallic":0.8,"tube":0.05,"engraving":[96,3]}],"camera":[{"seconds":0,"eye":[1,0,5],"target":[0,0,0],"fov":48},{"seconds":3,"eye":[0,1,4],"target":[0,0,0],"fov":45}],"lightDirection":[-0.7,0.45,0.35],"lightColor":[1.2,1,0.9],"ambient":[0.1,0.13,0.18]}. Keep objects concise, max 64. Sphere radius or torus major radius 1. Panel and disc span -1..1 in XY. Rotation XYZ degrees. RGB, roughness and metallic 0..1 (roughness minimum 0.02), emission 0..2. Use 2–32 camera keys in local seconds increasing from zero. Supply portraitCamera for independent vertical framing. For a video screen put inputs:["video-asset-id"] in motion using an existing visual asset ID, and input:0 on a panel scaled [1.778,1,1] for 16:9. Up to two inputs. Motion artwork previews show blank screen surfaces for privacy. Only an approved frame review includes actual footage. To change objects or camera replace the complete title, preserving unrelated layers."##;

pub(super) fn tools(parameters: &mut Value, preview: bool) {
    let props = &mut parameters["properties"];
    if preview {
        props["motionFrame"] = json!({"type":"integer","minimum":0,"description":"Absolute timeline frame of a new or changed composition. Inspect this isolated illustration in both layouts, no footage."});
    } else {
        props["previewRef"] = json!({"type":"string","description":"Submit the most recent checked Motion draft exactly. Include the same projectId, timelineId, expected and operations [] only."});
    }
    props["motionEdits"] = json!({"type":"array","maxItems":64,
    "description":"Change fields on existing composition layers in the current edit or a duplicate. With at, upsert a numeric key at a local frame. Omit at for static properties. No full replacement of the same title.",
    "items":{"type":"object","additionalProperties":false,
        "required":["titleId","layerId","property","value"],
        "properties":{
            "titleId":{"type":"string"},"layerId":{"type":"string"},
            "property":{"type":"string","enum":["x","y","size","width","opacity","detail","speed","angle","color","accent"]},
            "value":{"anyOf":[{"type":"number"},{"type":"string","pattern":"^#[0-9a-fA-F]{6}$"}]},
            "at":{"type":"integer","minimum":0},"easing":{"type":"string","enum":["linear","ease","hold"]}
        }
    }});
}

// Project already visible caption onsets. This does not fetch media
// transcripts or guess timing for untimed text.
pub(super) fn cues(titles: &[Title]) -> Value {
    Value::Array(titles.iter().filter_map(|t|{
        let m=t.style.motion.as_ref()?;
        if m.design!="spoken" || m.beats.is_empty(){return None}
        Some(json!({"titleId":t.id,"timelineStarts":m.beats.iter().map(|start|t.start+start).collect::<Vec<_>>()}))
    }).collect())
}

#[derive(Default)]
pub(super) struct Review {
    attempts: AtomicUsize,
    latest: Mutex<Option<(String, Value)>>,
    #[cfg(any(debug_assertions, test))]
    pub(super) images: AtomicUsize,
}

impl Review {
    pub(super) fn resolve(&self, mut request: Value) -> Result<Value> {
        let obj = request
            .as_object_mut()
            .context("Expected a timeline request")?;
        let Some(key) = obj
            .remove("previewRef")
            .filter(|k| !k.is_null() && k.as_str() != Some(""))
        else {
            return Ok(request);
        };
        let lock = self.latest.lock().unwrap();
        let (_, args) = lock
            .as_ref()
            .filter(|(id, _)| key.as_str() == Some(id.as_str()))
            .context("Unknown or expired Motion preview. Inspect the latest previewRef.")?;
        ensure!(obj.len()==4 && obj.get("operations")==Some(&json!([])) && ["expected","projectId","timelineId"].iter().all(|field|obj.get(*field)==args.get(*field)),
          "Use previewRef with the same projectId, timelineId, expected and operations [] only. Preview a new batch to change the proposal.");
        Ok(args.clone())
    }

    pub(super) fn remember(&self, args: Value) -> String {
        let key = uuid::Uuid::new_v4().to_string();
        *self.latest.lock().unwrap() = Some((key.clone(), args));
        key
    }

    pub(super) fn swatches(
        &self,
        title: &Title,
        fps: u32,
        frame: u64,
        active: &impl Fn() -> bool,
    ) -> Result<Vec<Value>> {
        ensure!(
            self.attempts.fetch_add(1, Ordering::Relaxed) < 3,
            "Motion inspection budget reached"
        );
        let mut parts = Vec::new();
        for portrait in [false, true] {
            ensure!(active(), "Request stopped");
            let rgba = crate::nle::motion_swatch(title, fps, frame - title.start, portrait)?;
            // Flatten transparent areas on a neutral backing. No pixels from
            // the room, timeline media, other titles or UI enter the image.
            let rgb = image::RgbImage::from_fn(rgba.width(), rgba.height(), |x, y| {
                let [r, g, b, a] = rgba.get_pixel(x, y).0;
                let a = u32::from(a);
                image::Rgb(
                    [r, g, b].map(|v| ((u32::from(v) * a + 26 * (255 - a) + 127) / 255) as u8),
                )
            });
            let mut jpg = Vec::new();
            JpegEncoder::new_with_quality(&mut jpg, 84).encode_image(&rgb)?;
            ensure!(jpg.len() <= 200_000, "Motion swatch too large");
            let motion = title.style.motion.as_ref();
            let tag = json!({
                "illustrationOnly":true, "background":"neutral gray", "titleId":title.id,
                "timelineFrame":frame, "portrait":portrait,
                "geometry":motion.is_some_and(|m|m.world.is_some()),
                "blankMediaInputs":motion.map_or(0,|m|m.inputs.len())
            });
            parts.push(json!({"type":"input_text","text":tag.to_string()}));
            parts.push(json!({"type":"input_image","detail":"low","image_url":format!("data:image/jpeg;base64,{}",STANDARD.encode(jpg))}));
        }
        #[cfg(any(debug_assertions, test))]
        self.images.fetch_add(parts.len() / 2, Ordering::Relaxed);
        Ok(parts)
    }
}

pub(super) fn is_scene(title: &Title) -> bool {
    title
        .style
        .motion
        .as_ref()
        .is_some_and(|m| m.design == "composition")
}

// Give the model a precise repair target instead of a generic title error.
// The contract remains authoritative on accepted scenes.
pub(super) fn explain_invalid(title: &Title) -> Result<()> {
    let Some(scene) = title.style.motion.as_ref() else {
        return Ok(());
    };
    if scene.design != "composition" || scene.valid_for(title) {
        return Ok(());
    }
    ensure!(
        title.kind == "title" && scene.beats.is_empty(),
        "Use kind title, design composition, and no beats. Put timing on layers."
    );
    if let Some(world) = &scene.world {
        ensure!(scene.inputs.len() <= 2 && world.valid(scene.inputs.len()),
            "Check Motion world lighting, mesh IDs, screen inputs, scales, materials and camera path. Use 1–128 objects and 2–32 keys starting at zero seconds with fov 12–110.");
        ensure!(world.environment.is_none() && world.objects.iter().all(|mesh| matches!(mesh.mesh,
            producer_production_contract::geometry::Mesh::Sphere | producer_production_contract::geometry::Mesh::Torus |
            producer_production_contract::geometry::Mesh::Panel | producer_production_contract::geometry::Mesh::Disc)),
            "Use only sphere, torus, panel or disc and no external environment in a Motion world.");
    } else {
        ensure!(scene.inputs.is_empty(), "Only a Motion world supports screen inputs");
    }
    let drawing = scene
        .composition
        .as_ref()
        .context("Missing style.motion.composition with seed and layers")?;
    ensure!(
        (1..=16).contains(&drawing.layers.len()),
        "Supply 1 to 16 Motion layers"
    );
    let mut ids = std::collections::BTreeSet::new();
    for layer in &drawing.layers {
        let id = &layer.id;
        ensure!(
            ids.insert(id) && !id.is_empty(),
            "Each layer needs a unique id. Check {id}"
        );
        ensure!(
            editorial::MOTION_KINDS.contains(&layer.kind.as_str()),
            "Unknown kind on {id}. Choose from {:?}",
            editorial::MOTION_KINDS
        );
        let mut seen = std::collections::BTreeSet::new();
        for key in &layer.keys {
            ensure!(
                key.at < title.duration,
                "Key on {id} must use a local at frame less than {}",
                title.duration
            );
            ensure!(
                seen.insert((&key.property, key.at)),
                "Duplicate {} key on {id} frame {}",
                key.property,
                key.at
            );
            let (lo, hi) = editorial::MotionLayer::bounds(&key.property)
                .context("Only numeric Motion parameters support keys")?;
            ensure!(
                (lo..=hi).contains(&key.value),
                "{} key on {id} must be within {lo}..{hi}",
                key.property
            );
        }
        let props = serde_json::to_value(layer)?;
        for &name in editorial::MOTION_PROPERTIES {
            if let Some((lo, hi)) = editorial::MotionLayer::bounds(name) {
                ensure!(
                    props[name].as_f64().is_none_or(|v| (lo..=hi).contains(&v)),
                    "{name} on {id} must be within {lo}..{hi}"
                );
            }
        }
    }
    anyhow::bail!("Check layer IDs (1–32 ASCII letters, digits, - or _), colors (#RRGGBB), 64 keys per layer and easing (linear/ease/hold)")
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Change {
    title_id: String,
    layer_id: String,
    property: String,
    value: Value,
    at: Option<u64>,
    easing: Option<String>,
}

// Turn partial layer edits into ordinary, undoable title replacements. Do
// this before Transaction::parse so normal size, key and range checks apply.
pub(super) fn expand(snap: &Snapshot, updates: Value, ops: &mut Vec<Value>) -> Result<()> {
    ensure!(
        updates.as_array().is_some_and(|u| u.len() <= 64),
        "At most 64 Motion edits per batch"
    );
    let mut changed = std::collections::BTreeMap::new();
    for c in serde_json::from_value::<Vec<Change>>(updates)? {
        let original = snap
            .edit
            .titles
            .iter()
            .find(|t| t.id == c.title_id && is_scene(t))
            .context("Inspect the timeline and choose a composition titleId")?;
        let title = changed
            .entry(c.title_id)
            .or_insert_with(|| original.clone());
        let layer = title
            .style
            .motion
            .as_mut()
            .and_then(|m| m.composition.as_mut())
            .and_then(|s| s.layers.iter_mut().find(|l| l.id == c.layer_id))
            .context("Unknown layerId in this composition")?;
        let property = c.property.as_str();
        if let Some(at) = c.at {
            ensure!(
                at < title.duration,
                "Use a local frame before the end of this composition"
            );
            let value = c
                .value
                .as_f64()
                .context("Only numeric controls support keys")?;
            editorial::put_key(&mut layer.keys, property, at, value);
            if let Some(curve) = c.easing {
                let point = layer
                    .keys
                    .iter_mut()
                    .find(|p| p.property == property && p.at == at)
                    .context("Missing key")?;
                point.easing = curve;
            }
            continue;
        }
        ensure!(c.easing.is_none(), "Include a local at frame to set easing");
        ensure!(
            !layer.keys.iter().any(|k| k.property == property),
            "Animated property. Include a local at frame to edit a key."
        );
        if matches!(property, "color" | "accent") {
            let color = c.value.as_str().context("Expected #RRGGBB")?.to_owned();
            if property == "color" {
                layer.color = color
            } else {
                layer.accent = color
            }
            continue;
        }
        let dest = match property {
            "x" => &mut layer.x,
            "y" => &mut layer.y,
            "size" => &mut layer.size,
            "width" => &mut layer.width,
            "opacity" => &mut layer.opacity,
            "speed" => &mut layer.speed,
            "detail" => &mut layer.detail,
            "blur" => &mut layer.blur,
            "angle" => &mut layer.angle,
            _ => anyhow::bail!("Unknown Motion property"),
        };
        *dest = c
            .value
            .as_f64()
            .context("Expected a number for Motion parameter")?;
    }
    for (_, value) in changed {
        ensure!(
            !ops.iter()
                .any(|op| (op["op"] == "title" && op["value"]["id"] == value.id)
                    || (op["op"] == "deleteTitle" && op["id"] == value.id)),
            "Choose either motionEdits or a full title operation per composition"
        );
        ops.push(serde_json::to_value(Op::Title { value })?);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nle::Session;

    fn batch(s: &Session, ops: Value) -> Value {
        json!({"projectId":s.project_id(),"timelineId":s.timeline_id(),"expected":s.edit.revision,"operations":ops})
    }
    fn snapshot(s: &Session) -> Snapshot {
        Snapshot {
            edit: s.edit.clone(),
            playhead: 0,
            selected: None,
        }
    }
    fn scene(s: &Session) -> Value {
        batch(
            s,
            json!([{"op":"title","value":{"id":"illustration","kind":"title","text":"Parallel","start":20,"duration":80,"x":0.5,"y":0.5,"size":0.1,"background":false,
            "style":{"motion":{"design":"composition","composition":{"seed":2,"layers":[
                {"id":"back","kind":"fill","color":"#101630"},
                {"id":"sun","kind":"disc","color":"#FFC881","width":1.0,"size":0.32,"keys":[{"property":"y","at":10,"value":0.62,"easing":"hold"}]}
            ]}}}}}]),
        )
    }
    #[test]
    fn one_turn_motion_previews_keep_identity_and_editable_keys() -> Result<()> {
        let mut s = Session::default();
        let scope = Scope::new(&s, None);
        let snap = snapshot(&s);
        let request = scene(&s);
        let mut parts = vec![];
        let result = scope.preview(&snap, request.clone(), &mut parts, || {
            panic!("No images requested")
        })?;
        assert!(parts.is_empty());
        assert_eq!(result["motionTitles"], json!(["illustration"]));
        let mut use_ref = batch(&s, json!([]));
        use_ref["previewRef"] = result["previewRef"].clone();
        for field in [
            "expected",
            "projectId",
            "timelineId",
            "previewRef",
            "operations",
            "liveRange",
        ] {
            let mut mixed = use_ref.clone();
            mixed[field] = json!("other");
            assert!(scope.submit(&snap, mixed).is_err());
        }
        assert!(Scope::new(&s, None).submit(&snap, use_ref.clone()).is_err());
        let mut p = scope.submit(&snap, use_ref)?.timeline.unwrap();
        assert_eq!(
            p.draft,
            scope.submit(&snap, request)?.timeline.unwrap().draft
        );
        assert!(p.prepare_review(&s) && p.commit(&mut s));
        let original = s.edit.clone();
        let mut edits = batch(&s, json!([]));
        edits["motionEdits"] = json!([
            {"titleId":"illustration","layerId":"sun","property":"color","value":"#FF6010"},
            {"titleId":"illustration","layerId":"sun","property":"y","value":0.49,"at":10},
            {"titleId":"illustration","layerId":"sun","property":"y","value":0.32,"at":75,"easing":"ease"}
        ]);
        let next = Scope::new(&s, None);
        for (field, invalid) in [
            ("titleId", json!("missing")),
            ("layerId", json!("missing")),
            ("property", json!("shader")),
            ("at", json!(80)),
            ("value", json!(45.0)),
            ("at", Value::Null),
        ] {
            let mut test = edits.clone();
            test["motionEdits"][1][field] = invalid;
            assert!(next.submit(&snapshot(&s), test).is_err(), "{field}");
        }
        let mut p = next.submit(&snapshot(&s), edits)?.timeline.unwrap();
        assert_eq!(p.batch.operations.len(), 1);
        assert!(p.prepare_review(&s) && p.commit(&mut s));
        let t = serde_json::to_value(&s.edit.titles[0])?;
        let sun = &t["style"]["motion"]["composition"]["layers"][1];
        assert_eq!(sun["color"], "#FF6010");
        assert_eq!(sun["keys"][0]["easing"], "hold");
        assert_eq!(sun["keys"][0]["value"], 0.49);
        assert_eq!(sun["keys"][1]["at"], 75);
        s.undo();
        assert_eq!(s.edit.titles, original.titles);
        Ok(())
    }
    #[test]
    fn documented_motion_world_is_valid_and_has_no_media() -> Result<()> {
        let example = GUIDE.split_once("Example world: ").unwrap().1.split_once(". Keep objects").unwrap().0;
        let world: producer_production_contract::geometry::GeometryScene = serde_json::from_str(example)?;
        assert!(world.valid(0));
        Ok(())
    }
    #[test]
    fn motion_preview_frame_must_be_inside_proposed_art() {
        let s = Session::default();
        let scope = Scope::new(&s, None);
        for frame in [19, 100] {
            let mut request = scene(&s);
            request["motionFrame"] = json!(frame);
            let mut pictures = vec![];
            assert!(scope
                .preview(&snapshot(&s), request, &mut pictures, || panic!(
                    "Must not render"
                ))
                .is_err());
            assert!(pictures.is_empty());
        }
    }
    #[test]
    fn speech_cues_only_report_existing_word_beats() -> Result<()> {
        let t: Title = serde_json::from_value(
            json!({"id":"closer","text":"and closer","start":308,"duration":20,"style":{"motion":{"design":"spoken","beats":[0,6]}}}),
        )?;
        let mut loose = t.clone();
        loose.style.motion = None;
        assert_eq!(
            cues(&[loose, t]),
            json!([{"titleId":"closer","timelineStarts":[308,314]}])
        );
        Ok(())
    }
    #[test]
    #[ignore = "Needs a Metal device, using only generated art"]
    fn generated_motion_swatches_never_require_source_frames() -> Result<()> {
        let s = Session::default();
        let scope = Scope::new(&s, None);
        let mut request = scene(&s);
        request["motionFrame"] = json!(39);
        let mut pictures = vec![];
        let report = scope.preview(&snapshot(&s), request, &mut pictures, || true)?;
        assert_eq!(report["imageCount"], 0);
        assert_eq!(report["artworkOnly"]["imageCount"], 2);
        assert_eq!(pictures.len(), 4);
        for (i, pair) in pictures.chunks_exact(2).enumerate() {
            let tag: Value = serde_json::from_str(pair[0]["text"].as_str().unwrap())?;
            assert_eq!(tag["illustrationOnly"], true);
            assert_eq!(tag["portrait"], i == 1);
            assert_eq!(tag["timelineFrame"], 39);
            assert!(pair[1]["image_url"]
                .as_str()
                .unwrap()
                .starts_with("data:image/jpeg;base64,"));
        }
        Ok(())
    }
}
