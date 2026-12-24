//! Native authored sets. Optional typed editorial Motion artwork travels in the saved design.
pub(crate) mod motion;
mod materials;
mod scene;
mod legacy_controller;
pub(crate) mod package;
mod revision;
use crate::model::RoomProject;
use anyhow::{ensure, Context, Result};
use producer_production_contract::{
    Asset, AssetKind, Content, Layout, Node, Orientation, Ratio, Rect, Role, Set, Source, SurfaceStyle,
};
use producer_production_core::commands::{Command, Operation};
pub(crate) use revision::{prepare, Prepared, SavedDesign, EDIT_GUIDE};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

pub const GUIDE: &str = r##"For a new standalone set, submit_set takes an authorSet candidate {op:"authorSet",id:"set-name",looks:[...],materials:{...}}. Name the set with id; use title text in its layouts. The command has no title property. Each look {id:"duo",layers:[...],material:"light"} becomes a named landscape and vertical pair. Supply exactly the requested number of distinct looks. For a new visual design, inspect mode:"overview" in preview_set to judge the full sequence and both orientations together. Inspect one crop or a second moment to resolve a visible problem. Give each look a distinct purpose and carry an identifiable event through the cut. Each layer {id,landscape:[x,y,width,height],vertical:[x,y,width,height],content,style?} uses fractions of its output (positive size, fully inside canvas). For a square slot add aspect:{width:1,height:1}. Native fits that pixel ratio centered inside each frame and attaches materials to the resulting edges. Layer order is back to front. content is native Node Content, e.g. {"kind":"source","source":"camera","fit":"cover"}, {"kind":"source","source":"rtc-guest","fit":"cover"}, {"kind":"group"}, or {"kind":"text","value":"LIVE"}. Text defaults to the room system font; supply font for an explicit asset digest. Define repeated SurfaceStyles once in the set-level styles dictionary, e.g. styles:{headline:{text:{...}}}, then give each matching layer styleRef:"headline". Use a local style for a one-off. Common forms are {fill:{kind:"solid",ink:{color:"#RRGGBB",opacity:1}}} and {text:{fontSize:36,weight:600,align:"left",ink:{color:"#RRGGBB",opacity:1}}}. Use the authorSet guide directly. The document commands schema describes the lower-level playback contract. Stable IDs begin with a lowercase ASCII letter, then lowercase ASCII letters, digits or hyphens, at most 64 characters. constructor and prototype are reserved. Keep look IDs to 54 characters so the generated -landscape suffix fits. Use guest-accent, never guestAccent. Give each visual role a stable layer ID. materials maps names to native material objects or raw WGSL fragment bodies. Native forms: {kind:"emissivePath",from:{layer,anchor},to:{layer,anchor},widthPx,color,highlight,motion}; {kind:"perimeter",layer,widthPx,color,highlight,motion}; {kind:"refraction",layer,displacementPx,wavelengthPx,motion}; {kind:"dimensionalDisplay",sources:["camera"],scene:<GeometryScene>,clock?} draws the lit video geometry behind the look layers, use transparent overlays. Colors are #RRGGBB, widthPx 0.25..64, displacementPx 0..64, wavelengthPx 4..2048; motion:{periodSeconds:0.1..600,phaseTurns?:0..1,clock?:"live"|"timeline"}. Paths connect anchors declared on each layer, e.g. attachments:{exit:{landscape:[1,0.5],vertical:[0.5,1]}} in local normalized coordinates. For a moving frame flare prefer the typed perimeter material. Reuse its period, phase and clock across looks for a synchronized cycle. Optional set fields layoutTransitionMs (1..5000) and reversibleLooks (animated look ID mapped to resting look ID) carry partial progress through interrupted changes. For dimensionalDisplay with clock:"layout", geometry camera keys at seconds 0 and 1 define the two endpoints. Refraction samples actual video in the named source layer; layers above the material remain clear. Choose materials to suit the brief. A look's optional material samples its ordered layers via textureSampleLevel(input0,linear_sampler,uv,0.). Return vec4<f32>. frame.info.xy = output pixels; frame.info.z = shared live seconds. No loops or extra functions. Custom WGSL is limited to 8,192 bytes and 512 compiled expressions. Reuse the typed effects when they fit. Avoid WGSL reserved identifiers such as loop. Materials can be shared between looks. Use purposeful motion, art-direct the two orientations independently, and preserve visible sources when shading. The installed TikTok review adapter can add public profile lookup, paged post grids and on-program video/audio playback to any look. Declare tiktokReview:{version:1,layouts:{"duo-landscape":{grid:{x:100,y:160,width:1200,height:750}},"duo-vertical":{grid:{x:30,y:550,width:1020,height:938}}},actions:["loadProfile","pageGrid","playPost","clearGrid"]}. Use pixels in each generated layout's canvas. An optional player rectangle alongside grid overrides the default tile-area playback bounds. Omit actions to enable all. Optional cameraRoles:{presenter:{label:"Presenter",paths:["stage/close-up","stage/presenter"],adjustableZoom:true,followCamera:true}} links source layers across looks and adds per-layout camera zoom. Paths start at stage for authorSet. For a set-wide overlay use globalCues:[{id:"schedule",label:"Show schedule",layers:[...]}]. Each cue layer uses the same landscape and vertical bounds, content and styles as a look layer. Producer prepares it hidden on every look and creates Show/Clear in Global. Optional controller:{fields:{caption:{label:"Caption",input:{kind:"text",default:"Hello"},bindings:[{path:"headline",property:"text"}]},size:{label:"Size",input:{kind:"slider",min:12,max:120,default:48},bindings:[{path:"headline",property:"fontSize"}]}},sections:[{id:"editorial",label:"Editorial",controls:["caption","size"]}]}. Each section is an accordion. Section order and its controls array determine placement. Bind paths relative to layout roots; fontSize requires an explicit text style. Use editAuthoredSet change {op:"controller",value:<controller>} to rearrange, add or rename sections and fields, preserving stable field IDs and unrelated design. Inspect the authored manifest for the existing controller. For shared 2D, procedural and geometry objects use scene:{version:1,clock:"timeline",objects,views}. Views are keyed by look id and select output by object id. Inspect an existing authored scene before changing it."##;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Design {
    op: String,
    id: String,
    looks: Vec<Look>,
    #[serde(default)]
    scene: Option<scene::Scene>,
    #[serde(default)]
    carousel: Option<producer_production_contract::Carousel>,
    #[serde(default, rename="cameraHotkeys")]
    camera_hotkeys: BTreeMap<String, producer_production_contract::CameraHotkey>,
    #[serde(default, rename = "motionBadge")]
    motion_badge: Option<motion::Track>,
    #[serde(default, rename = "motionScene")]
    motion_scene: Option<crate::render_graph::procedural::Scene>,
    #[serde(default)]
    resonance: Option<crate::render_graph::resonance::Controls>,
    #[serde(default, rename = "globalCues")]
    global_cues: Vec<GlobalCue>,
    #[serde(default)]
    controller: producer_production_contract::SetController,
    #[serde(default, rename = "cameraRoles")]
    camera_roles: BTreeMap<String, producer_production_contract::camera_roles::CameraRole>,
    #[serde(default, rename = "tiktokReview")]
    tiktok_review: Option<producer_production_contract::capability::TikTokReview>,
    #[serde(default)]
    styles: BTreeMap<String, SurfaceStyle>,
    #[serde(default)]
    materials: BTreeMap<String, materials::Material>,
    #[serde(default, rename = "layoutTransitionMs")]
    layout_transition_ms: Option<u16>,
    #[serde(default, rename = "reversibleLooks")]
    reversible_looks: BTreeMap<String, String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GlobalCue {
    id: String,
    label: String,
    layers: Vec<Layer>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Look {
    id: String,
    layers: Vec<Layer>,
    material: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Layer {
    id: String,
    landscape: [f64; 4],
    vertical: [f64; 4],
    content: Content,
    style: Option<SurfaceStyle>,
    #[serde(rename = "styleRef")]
    style_ref: Option<String>,
    aspect: Option<Ratio>,
    #[serde(default)]
    attachments: BTreeMap<String, materials::Attachment>,
}
fn rect(v: [f64; 4], w: u32, h: u32) -> Result<Rect> {
    let [x, y, width, height] = v;
    ensure!(
        x >= 0.
            && y >= 0.
            && width > 0.
            && height > 0.
            && x + width <= 1.0000001
            && y + height <= 1.0000001,
        "rectangle must fit within normalized canvas"
    );
    Ok(Rect {
        x: x * f64::from(w),
        y: y * f64::from(h),
        width: width * f64::from(w),
        height: height * f64::from(h),
    })
}
fn prepare_layers(layers: &mut [Layer], id: &str, canvas: &crate::model::CanvasSettings,
    styles: &BTreeMap<String, SurfaceStyle>, styles_used: &mut BTreeSet<String>) -> Result<()> {
    for layer in layers {
        if let Some(name) = &layer.style_ref {
            ensure!(layer.style.is_none(), "{}/{} specifies both style and styleRef", id, layer.id);
            let style = styles.get(name)
                .with_context(|| format!("{}/{} references missing style '{name}'", id, layer.id))?;
            layer.style = Some(style.clone());
            styles_used.insert(name.clone());
        }
        materials::validate_attachments(layer)?;
        if let Some(aspect) = layer.aspect {
            ensure!(producer_production_contract::layout::ratio_valid(aspect), "{}/{} aspect dimensions must be in 1..=65536", id, layer.id);
            for (name, bounds, size) in [
                ("landscape", &mut layer.landscape, canvas.landscape),
                ("vertical", &mut layer.vertical, canvas.vertical),
            ] {
                let allocation = rect(*bounds, size.width, size.height)
                    .with_context(|| format!("{}-{name}/{}", id, layer.id))?;
                let (w, h) = producer_production_core::layout::contained_dimensions(allocation.width, allocation.height, aspect);
                let cw = f64::from(size.width);
                let ch = f64::from(size.height);
                *bounds = [(allocation.x + (allocation.width - w) * 0.5) / cw,
                           (allocation.y + (allocation.height - h) * 0.5) / ch, w / cw, h / ch];
            }
        }
    }
    Ok(())
}

fn layer_node(layer: &Layer, orientation: Orientation, width: u32, height: u32) -> Result<Node> {
    let coords = match orientation { Orientation::Landscape => layer.landscape, Orientation::Vertical => layer.vertical };
    Ok(Node { id: layer.id.clone(), content: layer.content.clone(), style: layer.style.clone(),
        frame: Some(rect(coords, width, height).with_context(|| format!("Invalid bounds for {}", layer.id))?),
        placement: None, flow: Default::default(), children: Vec::new(), bindings: Vec::new() })
}

fn normalize_fonts(project: &RoomProject, payload: &mut serde_json::Value, system_fonts: &mut BTreeMap<String, String>) -> Result<()> {
    // Keep explicit playback font identities while saving the original authoring shorthand.

    for look in payload.as_object_mut().context("Expected a set design")?.iter_mut()
        .filter(|(key, _)| key.as_str() == "looks" || key.as_str() == "globalCues")
        .flat_map(|(_, looks)| looks.as_array_mut().into_iter().flatten()) {
        for layer in look.get_mut("layers").and_then(|v| v.as_array_mut()).into_iter().flatten() {
            let Some(content) = layer.get_mut("content").and_then(|v| v.as_object_mut()) else { continue };
            if content.get("kind").and_then(|v| v.as_str()) != Some("text") {
                continue;
            }
            if !content.contains_key("font") {
                let font = match project.production.assets.get("system-font") {
                    Some(asset) => {
                        ensure!(asset.kind == AssetKind::Font && crate::visuals::is_system_font(&asset.hash),
                            "The system-font asset conflicts with the native system font");
                        asset.hash.as_str()
                    }
                    None => crate::visuals::DEFAULT_SYSTEM_FONT,
                };
                content.insert("font".into(), serde_json::Value::String(font.into()));
            }
            let Some(font) = content.get("font").and_then(|v| v.as_str()).filter(|font| crate::visuals::is_system_font(font)) else { continue };
            if project.production.assets.values().any(|a| a.kind == AssetKind::Font && a.hash == font) {
                continue;
            }
            let id = if font == crate::visuals::DEFAULT_SYSTEM_FONT && !project.production.assets.contains_key("system-font") {
                "system-font".to_owned()
            } else {
                format!("native-font-{}", &font[..12])
            };
            ensure!(!project.production.assets.contains_key(&id), "Asset '{id}' conflicts with the native font descriptor");
            system_fonts.insert(id, font.to_owned());
        }
    }
    Ok(())
}

fn lower_global_cue(canvas: &crate::model::CanvasSettings, set: &mut Set, cue: &mut GlobalCue,
    styles: &BTreeMap<String, SurfaceStyle>, styles_used: &mut BTreeSet<String>, guest: &mut bool) -> Result<()> {
    use producer_production_contract::{Action, Binding, Control, ControlScope, Expr, Property, Value};
    ensure!(producer_production_contract::validate::valid_id(&cue.id) && !cue.label.trim().is_empty(),
        "Global cues require a stable ID and a label");
    ensure!(!cue.layers.is_empty() && cue.layers.len() <= 63, "A global cue needs 1 to 63 layers");
    let updating = crate::global_cues::declares(set, &cue.id);
    ensure!(!set.actions.contains_key(&cue.id) || updating, "Action {} already exists", cue.id);
    ensure!(set.controls.iter().all(|c| c.id != cue.id || updating && c.action == cue.id), "Control ID already in use");
    if updating {
        for c in &mut set.controls { if c.action == cue.id { c.label.clone_from(&cue.label); } }
    }
    prepare_layers(&mut cue.layers, &cue.id, canvas, styles, styles_used)?;
    set.actions.insert(cue.id.clone(), vec![Action::EmitCue { cue: cue.id.clone() }]);
    if !updating { set.controls.push(Control { id: cue.id.clone(), label: cue.label.clone(), action: cue.id.clone(),
        scope: ControlScope::EntireSet, compact: false, equal_width: false, primary: false }); }
    for layout in set.layouts.values_mut() {
        let children = &mut layout.root.children;
        let full = rect([0., 0., 1., 1.], layout.width, layout.height)?;
        let pos = children.iter().position(|n| n.id == "show-cues").unwrap_or(children.len());
        if pos == children.len() {
            let mut container: Node = serde_json::from_value(serde_json::json!({"id":"show-cues","content":{"kind":"group"}}))?;
            container.frame = Some(full);
            children.push(container);
        }
        let container = &mut children[pos];
        ensure!(matches!(container.content, Content::Group), "The show-cues node must be a group");
        let mut group: Node = serde_json::from_value(serde_json::json!({"id":cue.id,"content":{"kind":"group"}}))?;
        group.frame = Some(full);
        group.bindings.push(Binding { property: Property::Visibility, expression: Expr::Literal { value: Value::Bool(false) } });
        for layer in &cue.layers {
            *guest |= matches!(&layer.content, Content::Source{source,..} if source=="rtc-guest");
            group.children.push(layer_node(layer, layout.orientation, layout.width, layout.height)?);
        }
        if let Some(old) = container.children.iter_mut().find(|n| n.id == cue.id) {
            ensure!(updating, "Cue node ID already in use");
            *old = group;
        } else { container.children.push(group); }
    }
    Ok(())
}

fn dependencies(project: &RoomProject, system_fonts: BTreeMap<String, String>, guest: bool) -> Result<Vec<Operation>> {
    let mut operations = Vec::new();
    for (id, hash) in system_fonts {
        operations.push(Operation::AddAsset {
            id,
            value: Asset { hash, kind: AssetKind::Font, available: None },
        });
    }
    if guest {
        match project.production.sources.get("rtc-guest") {
            None => operations.push(Operation::AddSource {
                id: "rtc-guest".into(),
                value: Source::Live { role: Role::Guest },
            }),
            Some(Source::Live { role: Role::Guest }) => (),
            Some(_) => anyhow::bail!("rtc-guest is already assigned to another role"),
        }
    }
    Ok(operations)
}

fn lower(
    project: &RoomProject,
    canvas: &crate::model::CanvasSettings,
    mut payload: serde_json::Value,
    replace: bool,
) -> Result<Command> {
    let mut system_fonts = BTreeMap::new();
    normalize_fonts(project, &mut payload, &mut system_fonts)?;
    let mut design: Design = serde_json::from_value(payload).context("Invalid authorSet design")?;
    ensure!(
        design.op == "authorSet" && project.production.sets.contains_key(&design.id) == replace,
        "Set ID does not match the design operation"
    );
    ensure!(
        (1..=16).contains(&design.looks.len()),
        "Author 1 to 16 layout pairs"
    );
    if let Some(settings) = design.resonance {
        ensure!(design.motion_scene.is_none(),"Only one procedural background can be mounted");
        settings.validate()?;
    }
    if let Some(scene) = &design.motion_scene { scene.validate()?; }
    if let Some(track) = &design.motion_badge {
        track.validate()?;
        track.validate_stage(&design)?;
        if let Some(look)=track.hero_look.as_ref() {
            ensure!(design.looks.iter().any(|l|l.id==*look),"Unknown Motion hero look");
        }
        if let Some(look) = track.full_look.as_ref() {
            ensure!(design.looks.iter().any(|l| l.id == *look), "Unknown full-canvas Motion look");
        }
    }
    let mut set: Set =
        serde_json::from_value(serde_json::json!({"layouts":{},"canvasFit":"contain"}))?;
    if let Some(scene) = &design.scene {
        scene.validate(&design.looks)?;
    }
    set.carousel = design.carousel;
    set.camera_hotkeys = design.camera_hotkeys;
    set.controller = design.controller;
    set.camera_roles = design.camera_roles;
    set.tiktok_review = design.tiktok_review;
    set.layout_transition_ms = design.layout_transition_ms;
    for (animated, resting) in &design.reversible_looks {
        for view in ["landscape", "vertical"] {
            set.reversible_layout_transitions
                .insert(format!("{animated}-{view}"), format!("{resting}-{view}"));
        }
    }
    let mut guest = false;
    let mut materials_used = BTreeSet::new();
    let mut styles_used = BTreeSet::new();
    for name in design.styles.keys() {
        ensure!(producer_production_contract::validate::valid_id(name), "Invalid shared style ID '{name}'");
    }
    for look in &mut design.looks {
        ensure!(
            look.layers.len() <= 63,
            "{} supports at most 63 layers",
            look.id
        );
        prepare_layers(&mut look.layers, &look.id, canvas, &design.styles, &mut styles_used)?;
        let material = look
            .material
            .as_ref()
            .map(|name| {
                materials_used.insert(name);
                design
                    .materials
                    .get(name)
                    .with_context(|| format!("{} references missing material {name}", look.id))
            })
            .transpose()?;
        if let Some(material) = material {
            material.validate_source_roles(project)?;
        }
        let mut shared_graph: Option<String> = None;
        for (suffix, orientation, size) in [
            (
                "landscape",
                Orientation::Landscape,
                canvas.landscape,
            ),
            ("vertical", Orientation::Vertical, canvas.vertical),
        ] {
            let id = format!("{}-{suffix}", look.id);
            ensure!(!set.layouts.contains_key(&id), "Duplicate layout {id}");
            let mut root: Node = serde_json::from_value(
                serde_json::json!({"id":"stage","content":{"kind":"group"}}),
            )?;
            root.frame = Some(rect([0., 0., 1., 1.], size.width, size.height)?);
            for layer in &look.layers {
                guest |= matches!(&layer.content, Content::Source{source,..} if source=="rtc-guest");
                root.children.push(layer_node(layer, orientation, size.width, size.height)
                    .with_context(|| format!("{id}/{}", layer.id))?);
            }
            let graph = if let Some(material) = material {
                guest |= material.needs_guest();
                Some(material.graph(look, orientation, [size.width, size.height])
                    .with_context(|| format!("{id}/material/{}", look.material.as_deref().unwrap()))?)
            } else if let Some(scene) = &design.scene {
                scene.graph(look, orientation)?
            } else {
                None
            };
            if let Some(graph) = graph {
                guest |= graph.passes.iter().any(|p| p.inputs().iter().any(|input|
                    matches!(input,producer_production_contract::GraphInput::Source{id} if id=="rtc-guest")));
                let graph_id = match &shared_graph {
                    Some(key) if set.graphs.get(key) == Some(&graph) => key.clone(),
                    _ => {
                        set.graphs.insert(id.clone(), graph);
                        shared_graph = Some(id.clone());
                        id.clone()
                    }
                };
                set.output_graphs.insert(id.clone(), graph_id);
            }
            set.layouts.insert(
                id,
                Layout {
                    orientation,
                    width: size.width,
                    height: size.height,
                    root,
                },
            );
        }
    }
    for cue in &mut design.global_cues {
        ensure!(!set.actions.contains_key(&cue.id), "Duplicate cue {}", cue.id);
        lower_global_cue(canvas, &mut set, cue, &design.styles, &mut styles_used, &mut guest)?;
    }
    ensure!(
        materials_used.len() == design.materials.len(),
        "Remove unassigned materials"
    );
    for name in design.styles.keys() {
        ensure!(styles_used.contains(name), "Shared style '{name}' needs a layer reference");
    }
    let mut operations = dependencies(project, system_fonts, guest)?;
    let set = set.with_output_graphs();
    operations.push(if replace {
        Operation::ReplaceSet {
            id: design.id,
            value: set,
        }
    } else {
        Operation::AddSet {
            id: design.id,
            value: set,
        }
    });
    Ok(Command::Transaction { operations })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn omitted_text_font_bootstraps_a_fresh_room_without_overwriting_a_collision() {
        let design = json!({"op":"authorSet","id":"opening","looks":[{"id":"title","layers":[{
            "id":"name","landscape":[0,0,1,1],"vertical":[0,0,1,1],"content":{"kind":"text","value":"On air"}}]}]});
        let mut room = RoomProject::demo();
        let mut empty = room.clone();
        *empty.production = producer_production_contract::Document::empty("empty", "Empty");
        let command = lower(&empty, &empty.canvas, design.clone(), false).unwrap();
        let applied = producer_production_core::commands::apply(&empty.production, &command).unwrap();
        assert_eq!(applied.assets.len(), 1);
        assert_eq!(applied.assets["system-font"].hash, crate::visuals::DEFAULT_SYSTEM_FONT);

        room.production.assets.remove("system-font");
        let mut clash = room.clone();
        let image = Asset { hash: "f".repeat(64), kind: AssetKind::Image, available: None };
        clash.production.assets.insert("system-font".into(), image.clone());
        assert!(prepare(&clash, design.clone()).is_err());
        assert_eq!(&clash.production.assets["system-font"], &image);
        prepare(&room, design).unwrap().install(&mut room).unwrap();
        let asset = &room.production.assets["system-font"];
        assert_eq!(asset.kind, AssetKind::Font);
        for view in room.production.sets["opening"].layouts.values() {
            assert!(matches!(&view.root.children[0].content, Content::Text { font, .. } if font == &asset.hash));
        }
    }

    #[test]
    fn square_slots_fit_both_canvases_and_retain_the_authored_envelope() {
        let mut room = RoomProject::demo();
        let design = json!({"op":"authorSet","id":"square-test","looks":[{"id":"host",
            "layers":[{"id":"picture","aspect":{"width":1,"height":1},"landscape":[0,0,1,1],
            "vertical":[0,0,1,1],"content":{"kind":"source","source":"camera","fit":"cover"}}]}]});
        let mut bad = design.clone();
        bad["looks"][0]["layers"][0]["aspect"]["height"] = json!(0);
        assert!(prepare(&room, bad).is_err());
        prepare(&room, design).unwrap().install(&mut room).unwrap();
        for layout in room.production.sets["square-test"].layouts.values() {
            let frame = layout.root.children[0].frame.as_ref().unwrap();
            assert!((frame.width-frame.height).abs()<1e-6);
            assert!((2.*frame.x+frame.width-f64::from(layout.width)).abs()<1e-6);
            assert!((2.*frame.y+frame.height-f64::from(layout.height)).abs()<1e-6);
        }
        assert_eq!(room.authored_designs["square-test"].inspect("authoredLook","host")["layers"][0]["vertical"], json!([0,0,1,1]));
    }

    #[test]
    fn three_looks_are_six_authored_views_with_independent_sources() {
        let mut room = RoomProject::demo();
        let layer = |id: &str, source: &str| json!({"id":id,"content":{"kind":"source","source":source,"fit":"cover"},"landscape":[0,0,0.5,1],"vertical":[0,0,1,0.5]});
        let host = layer("host", "camera");
        let design = json!({"op":"authorSet","id":"signal-room","materials":{"rim":"return textureSampleLevel(input0, linear_sampler, uv, 0.);"},"looks":[
            {"id":"opening","layers":[{"id":"back","landscape":[0,0,1,1],"vertical":[0,0,1,1],"content":{"kind":"group"}}]},
            {"id":"solo","material":"rim","layers":[host.clone()]},
            {"id":"duo","material":"rim","layers":[host,layer("guest","rtc-guest")]}
        ]});
        let mut invalid = design.clone();
        invalid["looks"][1]["layers"][0]["vertical"] = json!([0, 0, 0, 1]);
        assert!(prepare(&room, invalid)
            .err()
            .unwrap()
            .to_string()
            .contains("solo-vertical/host"));
        prepare(&room, design.clone())
            .unwrap()
            .install(&mut room)
            .unwrap();
        assert!(prepare(&room, design).is_err());
        assert_eq!(room.production.sets["signal-room"].layouts.len(), 6);
        let pairs = room.set_layout_choices("signal-room");
        assert_eq!(pairs.len(), 3);
        for choice in pairs {
            room.mount_set(Some("signal-room".into()), Some(choice.pair.clone()))
                .unwrap();
            let live = room.live_set().unwrap();
            assert_eq!(live.output_layout_pair(), choice.pair);
            live.compile().unwrap();
        }
    }
}
