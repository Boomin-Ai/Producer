//! A composition is edited as one title. Layer selection is local view state,
//! while every gesture previews and commits a revisioned title operation.
use super::*;
use producer_production_contract::editorial::{MotionNode, MotionLayer, MOTION_KINDS, MOTION_PROPERTIES};

#[path = "camera.rs"]
mod camera;

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Camera,
    Layers,
    Layout,
    Animate,
}

#[derive(Default)]
pub(in crate::rune_studio::timeline) struct MotionState {
    pub(in crate::rune_studio::timeline::inspector) layer: Option<String>,
    revealed_layer: Option<String>,
    revealed_key: Option<usize>,
    adding: bool,
    replacing: bool,
    seed_input: Option<TextEdit>,
    pub(super) time_input: Option<(&'static str, u64, TextEdit)>,
    page: Option<Page>,
    shot: Option<(u64, usize)>,
    screen: Option<usize>,
    binding: usize,
    object: usize,
    material_page: usize,
    tint: Option<(bool, TextEdit)>,
    node: usize,
    editing_pose: bool,
    coord: Option<(usize, TextEdit)>,
}

pub(super) fn layers(t: &Title) -> &[MotionLayer] {
    &t.style
        .motion
        .as_ref()
        .unwrap()
        .composition
        .as_ref()
        .unwrap()
        .layers
}

pub(super) fn layers_mut(t: &mut Title) -> &mut Vec<MotionLayer> {
    &mut t
        .style
        .motion
        .as_mut()
        .unwrap()
        .composition
        .as_mut()
        .unwrap()
        .layers
}

pub(in crate::rune_studio::timeline) fn set(layer: &mut MotionLayer, property: &str, at: u64, value: f64) {
    // The default camera has zero mix so opening a scene cannot change its
    // dolly. An explicit offset edit should immediately affect the preview.
    if layer.kind == "flight" && property != "opacity" && layer.opacity == 0.
        && !layer.keys.iter().any(|k| k.property == "opacity") {
        layer.opacity = 1.;
    }
    if layer.keys.iter().any(|k| k.property == property) {
        put_key(&mut layer.keys, property, at, value);
    } else {
        match property {
            "x" => layer.x = value,
            "y" => layer.y = value,
            "size" => layer.size = value,
            "angle" => layer.angle = value,
            "speed" => layer.speed = value,
            "width" => layer.width = value,
            "opacity" => layer.opacity = value,
            "detail" => layer.detail = value,
            "blur" => layer.blur = value,
            _ => {}
        }
    }
}

fn select(s: &mut Studio, id: String) {
    if let Some(state) = s.nle.ui.title.as_mut() {
        state.motion = MotionState {
            layer: Some(id),
            page: Some(Page::Layers),
            ..Default::default()
        };
    }
}

fn name(kind: &str) -> &'static str {
    match kind {
        "fill" => "Gradient",
        "sky" => "Sky",
        "particle" => "Particles",
        "flare" => "Flare",
        "trail" => "Trail",
        "burst" => "Burst",
        "ring" => "Ring",
        "disc" => "Disc",
        "box" => "Box",
        "waves" => "Waves",
        "ridge" => "Ridge",
        "grain" => "Grain",
        "turbine" => "Turbine",
        "mercury" => "Mercury",
        "radial" => "Radial gradient",
        "bounce" => "Bounce",
        "capsule" => "Rounded rectangle",
        "polygon" => "Polygon",
        "ribbon" => "Bézier ribbon",
        "neon" => "Neon stroke",
        "iris" => "Iris mask",
        "prism" => "Conic gradient",
        "haze" => "Soft light",
        "path" => "Vector path",
        "mask" => "Path mask",
        "solid" => "Solid 3D", "clouds" => "Clouds", "flock" => "Flock",
        "skyline" => "Skyline", "rain" => "Rain", "lens" => "Glass lens",
        "lightWheel" => "Wheel",
        "evolution" => "Machine",
        "flight" => "Flight",
        "clock" => "Time",
        "shore" => "Shore",
        "spray" => "Spray",
        "atmosphere" => "Lighting",
        "dolly" => "Camera",
        "speaker" => "Speaker",
        "filaments" => "Filaments",
        "embers" => "Embers",
        "horizon" => "Horizon",
        _ => "Layer",
    }
}

pub(in crate::rune_studio::timeline) fn new_layer(kind: &str) -> MotionLayer {
    if MotionLayer::wheel_properties(kind).is_some() {
        let mut layer = MotionLayer {
            id: kind.into(),
            kind: kind.into(),
            ..Default::default()
        };
        match kind {
            "lightWheel" => {
                layer.color = "#FF6110".into();
                layer.size = 0.5;
                layer.width = 0.047;
                layer.speed = 2.9;
                layer.blur = 0.5;
            }
            "evolution" => {
                layer.detail = 0.;
                layer.color = "#56DBFF".into();
            }
            "flight" => {
                layer.opacity = 0.;
                layer.speed = 0.;
            }
            "shore" => layer.speed = 5.8,
            "atmosphere" => layer.blur = 0.5,
            _ => {}
        }
        return layer;
    }
    let (color, accent) = match kind {
        "speaker" | "embers" => ("#FF0D56", "#E0EDFF"),
        "filaments" => ("#FF0D56", "#6738FF"),
        "horizon" => ("#FF6832", "#503ADA"),
        "skyline" => ("#35789A", "#FFBB67"),
        "rain" => ("#67BDFF", "#B2EAFF"),
        "lens" => ("#105CDF", "#88F1FF"),
        _ => ("#99D7FF", "#FFF3D8"),
    };
    MotionLayer {
        id: kind.into(),
        kind: kind.into(),
        nodes: if matches!(kind,"path"|"mask") {
            [(0.,-1.),(1.,0.),(0.,1.),(-1.,0.)].into_iter()
                .map(|(x,y)|MotionNode{x,y,..Default::default()}).collect()
        } else { vec![] },
        color: color.into(),
        accent: accent.into(),
        y: if matches!(kind, "horizon" | "skyline") { 0.78 } else { 0.5 },
        angle: if kind == "horizon" { -16. } else { 0. },
        size: match kind {
            "speaker" | "embers" => 0.405,
            "filaments" => 0.49,
            "horizon" => 0.69,
            "lens" => 0.21,
            "flare" => 0.025,
            "turbine" => 0.43,
            "neon" | "ribbon" | "prism" | "haze" => 0.28,
            "iris" | "path" | "mask" => 0.38,
            "trail" | "burst" | "ring" | "particle" => 0.32,
            "disc" | "box" | "polygon" | "bounce" | "capsule" => 0.16,
            _ => 1.,
        },
        width: match kind {
            "speaker" | "embers" => 0.18,
            "filaments" => 0.,
            "ring" | "neon" | "path" => 0.04,
            "ribbon" => 0.08,
            "iris" | "prism" => 1.,
            "turbine" => 0.22,
            "disc" => 1.,
            _ => 0.5,
        },
        detail: match kind {
            "speaker" | "filaments" | "embers" => 0.3,
            "horizon" => 0.72,
            "lens" => 0.95,
            "rain" => 0.26,
            "ribbon" | "haze" => 1.,
            "iris" | "mask" => 0.05,
            "path" => 0.,
            _ => 0.5,
        },
        speed: if kind=="solid" {0.} else if matches!(kind, "trail" | "turbine" | "prism") {
            0.12
        } else if matches!(kind, "ribbon" | "neon" | "iris" | "haze") {
            0.
        } else {
            1.
        },
        opacity: if kind == "grain" { 0.22 } else { 1. },
        ..Default::default()
    }
}

#[derive(Clone, Copy)]
enum Change {
    Add(&'static str),
    Replace(&'static str),
    Blend(&'static str),
    Surface(&'static str),
    Form(&'static str),
    LockSpacing,
    Shutter(u16),
    Duplicate,
    Earlier,
    Later,
    Delete,
}

// Keep ids, poses and authored curves stable across a shape swap.
fn replace_kind(layer: &mut MotionLayer, kind: &str) -> bool {
    if !MOTION_KINDS.contains(&kind) || layer.kind == kind
        || MotionLayer::wheel_properties(kind).is_some()
        || MotionLayer::wheel_properties(&layer.kind).is_some()
    {
        return false;
    }
    if matches!(kind,"path"|"mask") {
        if layer.nodes.is_empty() {
            let defaults=new_layer(kind);
            layer.nodes=defaults.nodes;
            layer.width=defaults.width;
            layer.detail=defaults.detail;
        }
    } else {
        layer.nodes.clear();
        layer.pose.clear();
    }
    if kind!="path" {layer.brush=0.;}
    layer.form.clear();
    layer.finish.clear();
    layer.environment.clear();
    layer.invert=false;
    layer.stroke_only=false;
    if matches!(kind,"iris"|"mask") {layer.blend="normal".into();}
    layer.kind = kind.into();
    true
}

fn modify(s: &mut Studio, active: &str, change: Change) {
    let Some(mut t) = titles::selected(s).cloned() else {
        return;
    };
    if t.style
        .motion
        .as_ref()
        .is_none_or(|m| m.composition.is_none())
    {
        return;
    }
    let mesh = t.style.motion.as_ref().unwrap().world.is_some();
    let items = layers_mut(&mut t);
    let Some(i) = items.iter().position(|p| p.id == active) else {
        return;
    };
    let control = MotionLayer::wheel_properties(&items[i].kind).is_some();
    let next = match change {
        Change::Duplicate if control => return,
        Change::Delete if scene_root(&items[i].kind) && has_wheel_parts(items) => return,
        Change::Add(kind) if !can_add(items, kind, mesh) => return,
        Change::Add(root @ ("lightWheel" | "evolution")) => {
            for (index, kind) in MotionLayer::WHEEL_KINDS.into_iter().enumerate() {
                let mut layer = new_layer(if index == 0 { root } else { kind });
                unique_id(&mut layer, items);
                items.insert(index, layer);
            }
            0
        }
        Change::Add(_) | Change::Duplicate if items.len() < 16 => {
            let mut layer = match change {
                Change::Add(kind) => new_layer(kind),
                _ => items[i].clone(),
            };
            unique_id(&mut layer, items);
            items.insert(i + 1, layer);
            i + 1
        }
        Change::LockSpacing => {
            items[i].lock_spacing ^= true;
            i
        }
        Change::Surface(value) if matches!(items[i].kind.as_str(),"solid"|"path") => {
            if items[i].kind=="path" && !value.is_empty() {items[i].stroke_only=false;}
            items[i].finish=value.into();
            i
        }
        Change::Form(value) if items[i].kind=="solid" => {
            items[i].form=value.into();
            i
        }
        Change::Blend(mode) if items[i].blend != mode => {
            items[i].blend = mode.into();
            i
        }
        Change::Shutter(degrees) if items[i].shutter != degrees => {
            items[i].shutter = degrees;
            i
        }
        Change::Replace(kind) => {
            if !replace_kind(&mut items[i], kind) {
                return;
            }
            i
        }
        Change::Earlier if i > 0 => {
            items.swap(i - 1, i);
            i - 1
        }
        Change::Later if i + 1 < items.len() => {
            items.swap(i, i + 1);
            i + 1
        }
        Change::Delete if items.len() > 1 => {
            items.remove(i);
            i.min(items.len() - 1)
        }
        _ => return,
    };
    let next_id = items[next].id.clone();
    let revision = s.nle.edit.revision;
    s.nle.apply(vec![Op::Title { value: t }]);
    if s.nle.edit.revision != revision {
        select(s, next_id);
    }
}

pub(in crate::rune_studio::timeline) fn unique_id(layer: &mut MotionLayer, items: &[MotionLayer]) {
    let mut n = 1;
    while items.iter().any(|a| a.id == layer.id) {
        n += 1;
        layer.id = format!("{}-{n}", layer.kind);
    }
}

fn scene_root(kind: &str) -> bool {
    matches!(kind, "lightWheel" | "evolution")
}

fn has_wheel_parts(items: &[MotionLayer]) -> bool {
    items.iter().any(|l| !scene_root(&l.kind) && MotionLayer::wheel_properties(&l.kind).is_some())
}

fn can_add(items: &[MotionLayer], kind: &str, mesh: bool) -> bool {
    if items.len() >= 16 {
        return false;
    }
    if MotionLayer::wheel_properties(kind).is_none() {
        return true;
    }
    !mesh && !items.iter().any(|l| l.kind == kind) && if scene_root(kind) {
        !items.iter().any(|l| scene_root(&l.kind)) && items.len() + MotionLayer::WHEEL_KINDS.len() <= 16
    } else {
        items.iter().any(|l| scene_root(&l.kind))
    }
}

fn rgb(hex: &str) -> u32 {
    u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(WHITE)
}

// Each physical scene owns one rig. Keep the camera and timing controls together.
fn wheel_picker(items: &[MotionLayer], selected: usize) -> El {
    let layer = &items[selected];
    let mut body = col().w_full().gap(3.);
    let root = if items.iter().any(|l| l.kind=="evolution") { "evolution" } else { "lightWheel" };
    for group in [&[root, "shore", "spray", "atmosphere"][..], &["dolly", "flight", "clock"][..]] {
        let mut line = tabs();
        for &kind in group {
            let key = format!("wheel-{kind}");
            let label = name(kind);
            line = line.child(if let Some(part) = items.iter().find(|l| l.kind == kind) {
                let id = part.id.clone();
                tab(&key, label, kind == layer.kind, move |s| select(s, id.clone()))
                    .w(0.).min_w(0.)
            } else {
                let id = layer.id.clone();
                tab(&key, &format!("+ {label}"), false, move |s| {
                    modify(s, &id, Change::Add(kind))
                }).w(0.).min_w(0.).help(format!("Restore {label} defaults"))
            });
        }
        body = body.child(line);
    }
    body
}

fn picker(items: &[MotionLayer], selected: usize, ui: &MotionState, mesh: bool) -> El {
    let layer = &items[selected];
    let control = MotionLayer::wheel_properties(&layer.kind).is_some();
    let adding = ui.adding;
    let mut tabs = row()
        .w(0.)
        .grow(1.)
        .gap(3.)
        .scroll_x()
        .scroll_edge_fade(6.)
        .key("composition-tabs");
    for (idx, item) in items.iter().enumerate() {
        let id = item.id.clone();
        let active = selected == idx;
        let mut tab = row()
            .key(format!("composition-layer-{id}"))
            .role("tab")
            .focusable(true)
            .help(format!("{} · {id}", name(&item.kind)))
            .label(format!("Layer {} · {id}", idx + 1))
            .items_center()
            .gap(5.)
            .px(7.)
            .h(26.)
            .radius(5.)
            .fill(color(if active { theme::TOOL_SELECTED } else { CANVAS }))
            .hover_fill(color(theme::ROW))
            .child(el().size(8., 8.).radius(4.).fill(color(rgb(&item.color))))
            .child(title(
                format!("{}  {}", idx + 1, name(&item.kind)),
                11.,
                600.,
                if active { MINT } else { TEXT },
            ))
            .on_press(move |s: &mut Studio| select(s, id.clone()));
        // Reveal once on selection. Reissuing it on every layout would
        // trap the trackpad whenever the selected tab left the viewport.
        if active && ui.revealed_layer.as_ref() != Some(&item.id) {
            let key = format!("composition-layer-{}", item.id);
            let id = item.id.clone();
            tab = tab.on_layout_tx(move |s: &mut Studio, _, tx| {
                if let Some(state) = s.nle.ui.title.as_mut() {
                    state.motion.revealed_layer = Some(id.clone());
                    tx.scroll_into_view_in("composition-tabs", key.clone());
                }
            });
        }
        tabs = tabs.child(tab);
    }
    let mut result = col().w_full().gap(5.).child(
        row().w_full().items_center().gap(4.).child(tabs).child(
            chip(
                "composition-add",
                if adding { "Done" } else { "+ Layer" },
                adding,
                |s| {
                    if let Some(ui) = s.nle.ui.title.as_mut() {
                        ui.motion.adding ^= true;
                        ui.motion.replacing = false;
                    }
                },
            )
            .disabled(items.len() == 16 && !adding),
        ),
    );
    let replacing = ui.replacing;
    if adding || replacing {
        let choices = MOTION_KINDS.iter().copied().filter(|&kind| {
            if replacing { MotionLayer::wheel_properties(kind).is_none() }
            else { can_add(items, kind, mesh) }
        }).collect::<Vec<_>>();
        for group in choices.chunks(2) {
            let mut line = row().w_full().gap(3.);
            for &kind in group {
                let id = layer.id.clone();
                line = line.child(
                    button(
                        format!("composition-add-{kind}"),
                        if kind=="lightWheel" {"Light Wheel"} else {name(kind)},
                        replacing && kind == layer.kind,
                        move |s| {
                            modify(
                                s,
                                &id,
                                if replacing {
                                    Change::Replace(kind)
                                } else {
                                    Change::Add(kind)
                                },
                            )
                        },
                    )
                    .w(0.)
                    .grow(1.)
                    .px(2.)
                    .h(24.),
                );
            }
            result = result.child(line);
        }
    }
    let mut actions = row().w_full().scroll_x().items_center().gap(3.);
    actions = actions.child(
        chip(
            "composition-swap",
            if replacing { "Done" } else { "Swap" },
            replacing,
            |s| {
                if let Some(ui) = s.nle.ui.title.as_mut() {
                    ui.motion.replacing ^= true;
                    ui.motion.adding = false;
                }
            },
        )
        .disabled(control)
        .help("Change layer type and keep its colors and keyframes"),
    );
    for (key, label, help, change, disabled) in [
        (
            "back",
            "←",
            "Move one layer back",
            Change::Earlier,
            selected == 0,
        ),
        (
            "front",
            "→",
            "Move one layer forward",
            Change::Later,
            selected + 1 == items.len(),
        ),
        (
            "copy",
            "Duplicate",
            "Duplicate layer",
            Change::Duplicate,
            items.len() == 16 || control,
        ),
        (
            "remove",
            "Remove",
            "Remove layer",
            Change::Delete,
            items.len() == 1 || (scene_root(&layer.kind) && has_wheel_parts(items)),
        ),
    ] {
        let id = layer.id.clone();
        actions = actions.child(
            chip(&format!("composition-{key}"), label, false, move |s| {
                modify(s, &id, change)
            })
            .disabled(disabled)
            .help(help)
            .label(help),
        );
    }
    result.child(actions)
}

fn recolor(t: &Title, index: usize, accent: bool, value: String) -> Title {
    let mut t = t.clone();
    let layer = &mut layers_mut(&mut t)[index];
    if accent {
        layer.accent = value;
    } else {
        layer.color = value;
    }
    t
}

fn colors(s: &Studio, t: &Title, index: usize) -> El {
    let layer = &layers(t)[index];
    let ui = &s.nle.ui.title.as_ref().unwrap().motion;
    let mut body = col().w_full().gap(3.);
    let wheel = scene_root(&layer.kind);
    for (label, accent, current) in [
        (if wheel { "Light" } else { "Color" }, false, &layer.color),
        ("Accent", true, &layer.accent),
    ] {
        if wheel && accent { continue; }
        let mut line = row()
            .items_center()
            .w_full()
            .scroll_x()
            .gap(4.)
            .child(title(label, 11., 500., GRAY).w(42.));
        let initial = current.clone();
        let key = format!("composition-tint-{label}");
        line = line.child(
            row()
                .key(&key)
                .role("button")
                .label(format!("Change {label}"))
                .focusable(true)
                .help("Enter hex color")
                .items_center()
                .gap(4.)
                .h(23.)
                .px(4.)
                .radius(4.)
                .fill(color(CANVAS))
                .hover_fill(color(SURFACE))
                .child(el().size(11., 11.).radius(3.).fill(color(rgb(current))))
                .child(title(current.to_uppercase(), 10., 550., TEXT))
                .on_press_tx(move |s: &mut Studio, tx| {
                    if let Some(u) = s.nle.ui.title.as_mut() {
                        u.motion.tint = Some((accent, TextEdit::new(initial.clone())));
                        tx.focus("Layer color", false);
                    }
                }),
        );
        let palette = match layer.kind.as_str() {
            "lightWheel" | "evolution" => ["#FF6110", "#FFBD48", "#FFF3D8", "#42E2B8", "#27B5FF", "#9475FF"],
            "speaker" | "embers" | "filaments" | "horizon" => [
                "#FF0D56", "#6738FF", "#E0EDFF", "#FF6832", "#503ADA", "#75DBB6",
            ],
            _ => ["#0B1931", "#99D7FF", "#75DBB6", "#FFAD71", "#F24C34", "#FFF3D8"],
        };
        for hex in palette {
            let on = current.eq_ignore_ascii_case(hex);
            let value = recolor(t, index, accent, hex.into());
            line = line.child(
                el().key(format!("{key}-{hex}"))
                    .role("button")
                    .focusable(true)
                    .label(format!("{label} {hex}"))
                    .help(hex)
                    .size(16., 16.)
                    .radius(8.)
                    .fill(color(rgb(hex)))
                    .border(
                        if on { 2. } else { 1. },
                        color(if on { WHITE } else { LINE }),
                    )
                    .on_press(move |s: &mut Studio| {
                        if let Some(ui) = s.nle.ui.title.as_mut() {
                            ui.motion.tint = None;
                        }
                        s.nle.apply(vec![Op::Title {
                            value: value.clone(),
                        }]);
                    }),
            );
        }
        body = body.child(line);
        if let Some((editing, input)) = &ui.tint {
            if *editing != accent {
                continue;
            }
            let value = input.text.trim().trim_start_matches('#');
            let valid = value.len() == 6 && value.bytes().all(|x| x.is_ascii_hexdigit());
            let next = recolor(t, index, accent, format!("#{}", value.to_ascii_uppercase()));
            body = body.child(
                row()
                    .w_full()
                    .gap(4.)
                    .items_center()
                    .child(
                        field("Layer color", input, |s| {
                            &mut s
                                .nle
                                .ui
                                .title
                                .as_mut()
                                .unwrap()
                                .motion
                                .tint
                                .as_mut()
                                .unwrap()
                                .1
                        })
                        .w(0.)
                        .grow(1.)
                        .h(25.)
                        .placeholder("#RRGGBB", color(GRAY)),
                    )
                    .child(
                        chip("layer-set-color", "Apply", true, move |s| {
                            if let Some(ui) = s.nle.ui.title.as_mut() {
                                ui.motion.tint = None;
                            }
                            s.nle.apply(vec![Op::Title {
                                value: next.clone(),
                            }]);
                        })
                        .disabled(!valid),
                    )
                    .child(chip("layer-close-color", "Cancel", false, |s| {
                        if let Some(ui) = s.nle.ui.title.as_mut() {
                            ui.motion.tint = None;
                        }
                    })),
            );
        }
    }
    body
}

fn layer_effects(layer: &MotionLayer) -> El {
    let mut body = col().w_full().gap(3.);
    if layer.kind=="solid" || layer.lock_spacing {
        let id=layer.id.clone();
        body=body.child(chip("motion-spacing","Lock spacing",layer.lock_spacing,
            move|s| modify(s,&id,Change::LockSpacing))
            .help("Measure offsets on the short edge to keep groups proportional in both views"));
    }
    if layer.kind=="solid" {
        let mut forms=row().w_full().items_center().scroll_x().gap(3.);
        for value in MotionLayer::FORMS.into_iter().chain(["A","B","C","D","E","F","G","H","I","J","K","L","M","N","O","P","Q","R","S","T","U","V","W","X","Y","Z"]) {
            let id=layer.id.clone();
            forms=forms.child(chip(&format!("motion-solid-{value}"),if value.is_empty() {"Sphere"} else {value},
                value==layer.form,move|s| modify(s,&id,Change::Form(value))));
        }
        let mut surfaces=row().w_full().items_center().gap(3.);
        for (value,label) in MotionLayer::FINISHES.into_iter().zip(["Gloss","Glass","Chrome"]) {
            let id=layer.id.clone();
            surfaces=surfaces.child(chip(&format!("motion-finish-{value}"),label,value==layer.finish,
                move|s| modify(s,&id,Change::Surface(value))));
        }
        body=body.child(forms).child(surfaces);
    } else if layer.kind=="path" {
        let mut surfaces=row().w_full().scroll_x().items_center().gap(3.);
        for (value,label) in MotionLayer::PATH_FINISHES.into_iter().zip(["Flat","Gloss","Glass","Chrome"]) {
            let id=layer.id.clone();
            surfaces=surfaces.child(chip(&format!("motion-path-finish-{label}"),label,value==layer.finish,
                move|s| modify(s,&id,Change::Surface(value))));
        }
        body=body.child(surfaces);
    }
    if !matches!(layer.kind.as_str(), "iris" | "mask") {
        let mut line = row().w_full().items_center().scroll_x().gap(3.)
            .child(title("Blend", 11., 500., GRAY).w(43.));
        for (mode, label) in MotionLayer::BLENDS.into_iter()
            .zip(["Normal", "Screen", "Multiply", "Add", "Difference"])
        {
            let id = layer.id.clone();
            line = line.child(chip(&format!("motion-blend-{mode}"), label,
                mode == layer.blend, move |s| modify(s, &id, Change::Blend(mode)))
                .help("Blend with lower layers in this composition"));
        }
        body = body.child(line);
    }
    let mut line = row().w_full().items_center().scroll_x().gap(3.)
        .child(title("Shutter", 11., 500., GRAY).w(43.));
    let mut angles = vec![0, 90, 180, 270, 360];
    if !angles.contains(&layer.shutter) {
        angles.push(layer.shutter);
        angles.sort_unstable();
    }
    for angle in angles {
        let id = layer.id.clone();
        let label = if angle == 0 { "Off".into() } else { format!("{angle}°") };
        line = line.child(chip(&format!("motion-shutter-{angle}"), &label,
            angle == layer.shutter, move |s| modify(s, &id, Change::Shutter(angle)))
            .help("Motion blur from position, size and angle keys. 180° exposes half a frame."));
    }
    body.child(line)
}

// Split at t=1/2 using de Casteljau so adding an anchor preserves the curve.
fn split_segment(nodes: &mut Vec<MotionNode>, i: usize) {
    let j = (i + 1) % nodes.len();
    let (a, b) = (nodes[i], nodes[j]);
    let p = [a.x, a.y];
    let q = [b.x, b.y];
    let mid = |a: [f64; 2], b: [f64; 2]| [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
    let mut point = mid(p, q);
    let mut inserted = MotionNode::default();
    if a.outgoing.is_some() || b.incoming.is_some() {
        let u = a.outgoing.unwrap_or(p);
        let v = b.incoming.unwrap_or(q);
        let left = mid(p, u);
        let right = mid(v, q);
        let middle = mid(u, v);
        let incoming = mid(left, middle);
        let outgoing = mid(middle, right);
        nodes[i].outgoing = Some(left);
        nodes[j].incoming = Some(right);
        inserted.incoming = Some(incoming);
        inserted.outgoing = Some(outgoing);
        point = mid(incoming, outgoing);
    }
    inserted.x = point[0];
    inserted.y = point[1];
    nodes.insert(i + 1, inserted);
}

fn vector_editor(t: &Title, index: usize, ui: &MotionState) -> El {
    let layer = &layers(t)[index];
    let n = layer.nodes.len();
    if n < 3 {
        return col();
    }
    let i = ui.node.min(n - 1);
    let posing=ui.editing_pose && !layer.pose.is_empty();
    let anchor = if posing {layer.pose[i]} else {layer.nodes[i]};
    let mask = layer.kind == "mask";
    let mut next = t.clone();
    let changed = &mut layers_mut(&mut next)[index];
    if mask {
        changed.invert ^= true
    } else {
        changed.finish.clear();
        changed.stroke_only ^= true
    }
    let mut panel = col().gap(4.).w_full().child(
        row()
            .gap(3.)
            .w_full()
            .scroll_x()
            .child(
                chip("path-prev", "‹", false, move |s| {
                    if let Some(u) = s.nle.ui.title.as_mut() {
                        u.motion.node = (i + n - 1) % n;
                        u.motion.coord = None
                    }
                })
                .help("Previous anchor"),
            )
            .child(title(format!("Point {}/{}", i + 1, n), 11., 550., TEXT))
            .child(
                chip("path-next", "›", false, move |s| {
                    if let Some(u) = s.nle.ui.title.as_mut() {
                        u.motion.node = (i + 1) % n;
                        u.motion.coord = None
                    }
                })
                .help("Next anchor"),
            )
            .child(chip(
                "path-mode",
                if mask { "Invert" } else { "Stroke only" },
                layer.invert || layer.stroke_only,
                move |s| {
                    s.nle.apply(vec![Op::Title {
                        value: next.clone(),
                    }])
                },
            )),
    );
    let create_pose=layer.pose.is_empty();let mut paired=t.clone();
    let target=&mut layers_mut(&mut paired)[index];
    if layer.pose.is_empty() {
        target.pose=layer.nodes.clone();
        target.detail=0.;
    }
    panel=panel.child(row().gap(3.).w_full().scroll_x()
        .child(chip("path-rest","Base",!posing,move |s| {
            if let Some(u)=s.nle.ui.title.as_mut(){u.motion.editing_pose=false;u.motion.coord=None;}
        }))
        .child(chip("path-pose",if layer.pose.is_empty(){"+ Pose"}else{"Pose"},posing,move |s| {
            if create_pose {
                s.nle.apply(vec![Op::Title{value:paired.clone()}]);
            }
            if let Some(u)=s.nle.ui.title.as_mut(){u.motion.editing_pose=true;u.motion.coord=None;}
        })));
    if !mask && layer.finish.is_empty() {
        let mut ink=row().gap(3.).w_full().scroll_x();
        for (id,label,amount) in [("flat","Flat",0.),("wash","Wash",0.45),("dry","Dry ink",1.)]{
            let mut next=t.clone();
            layers_mut(&mut next)[index].brush=amount;
            ink=ink.child(chip(id,label,layer.brush==amount,move |s|{
                s.nle.apply(vec![Op::Title{value:next.clone()}]);
            }));
        }
        panel=panel.child(ink);
    }
    let mut add = t.clone();
    if n < 32 {
        let l=&mut layers_mut(&mut add)[index];
        split_segment(&mut l.nodes, i);
        if !l.pose.is_empty(){split_segment(&mut l.pose,i);}
    }
    let mut remove = t.clone();
    layers_mut(&mut remove)[index].nodes.remove(i);
    if !layer.pose.is_empty(){layers_mut(&mut remove)[index].pose.remove(i);}
    panel = panel.child(
        row()
            .gap(4.)
            .w_full()
            .scroll_x()
            .child(
                chip("path-insert", "Split edge", false, move |s| {
                    if let Some(u) = s.nle.ui.title.as_mut() {
                        u.motion.node = i + 1;
                        u.motion.coord = None
                    }
                    s.nle.apply(vec![Op::Title { value: add.clone() }]);
                })
                .disabled(n >= 32),
            )
            .child(
                chip("path-remove", "Delete point", false, move |s| {
                    if let Some(u) = s.nle.ui.title.as_mut() {
                        u.motion.node = i.min(n - 2);
                        u.motion.coord = None
                    }
                    s.nle.apply(vec![Op::Title {
                        value: remove.clone(),
                    }]);
                })
                .disabled(n <= 3),
            ),
    );
    for (k, label, pair) in [
        (0, "Anchor", Some([anchor.x, anchor.y])),
        (1, "In handle", anchor.incoming),
        (2, "Out handle", anchor.outgoing),
    ] {
        let value = pair.map(|[x, y]| format!("{x}, {y}")).unwrap_or_default();
        let caption = pair
            .map(|[x, y]| format!("{x:.3}, {y:.3}"))
            .unwrap_or_else(|| "+ Handle".into());
        panel = panel.child(
            row()
                .gap(4.)
                .w_full()
                .items_center()
                .child(title(label, 11., 500., GRAY).w(66.))
                .child(chip(
                    &format!("path-field-{k}"),
                    &caption,
                    ui.coord.as_ref().is_some_and(|x| x.0 == k),
                    move |s| {
                        if let Some(u) = s.nle.ui.title.as_mut() {
                            u.motion.coord = Some((k, TextEdit::new(value.clone())))
                        }
                    },
                )),
        );
    }
    if let Some((k, input)) = &ui.coord {
        let mut next = t.clone();
        let changed=&mut layers_mut(&mut next)[index];
        let node = if posing {&mut changed.pose[i]}else{&mut changed.nodes[i]};
        let text = input.text.trim();
        let point = text.split_once(',').and_then(|(x, y)| {
            Some([x.trim().parse::<f64>().ok()?, y.trim().parse::<f64>().ok()?])
        });
        let valid = if let Some([x, y]) = point {
            match *k {
                0 => {
                    node.x = x;
                    node.y = y
                }
                1 => node.incoming = point,
                _ => node.outgoing = point,
            }
            node.valid()
        } else if *k != 0 && text.is_empty() {
            if *k == 1 {
                node.incoming = None
            } else {
                node.outgoing = None
            }
            true
        } else {
            false
        };
        panel = panel
            .child(
                title(
                    "Enter x, y from −4 to 4. Clear a handle to remove it.",
                    11.,
                    450.,
                    GRAY,
                )
                .wrap(),
            )
            .child(
                row()
                    .gap(4.)
                    .w_full()
                    .items_center()
                    .child(
                        field("Path coordinates", input, |s| {
                            &mut s
                                .nle
                                .ui
                                .title
                                .as_mut()
                                .unwrap()
                                .motion
                                .coord
                                .as_mut()
                                .unwrap()
                                .1
                        })
                        .w(0.)
                        .grow(1.)
                        .h(25.),
                    )
                    .child(
                        chip("path-apply", "Apply", true, move |s| {
                            if let Some(u) = s.nle.ui.title.as_mut() {
                                u.motion.coord = None
                            }
                            s.nle.apply(vec![Op::Title {
                                value: next.clone(),
                            }]);
                        })
                        .disabled(!valid),
                    )
                    .child(chip("path-cancel", "Cancel", false, |s| {
                        if let Some(u) = s.nle.ui.title.as_mut() {
                            u.motion.coord = None
                        }
                    })),
            );
    }
    panel
}

fn parameter(kind: &str, property: &str) -> Option<&'static str> {
    Some(match (kind, property) {
        ("flight","x") => "Right",
        ("flight","y") => "Up",
        ("flight","speed") => "Forward",
        ("flight","angle") => "Yaw",
        ("flight","detail") => "Pitch",
        ("flight","width") => "Zoom",
        ("flight","opacity") => "Flight mix",
        ("clock","speed") => "World rate",
        ("evolution","detail") => "Stage",
        ("evolution","speed") => "Travel (m/s)",
        ("evolution","size") => "Scale",
        ("evolution","opacity") => "Glow",
        ("evolution","blur") => "Altitude",
        ("evolution","x") => "Framing X",
        ("evolution","y") => "Framing Y",
        ("lightWheel","size") => "Radius",
        ("lightWheel","width") => "Tube radius",
        ("lightWheel","speed") => "Travel (m/s)",
        ("lightWheel","detail") => "Path bend",
        ("lightWheel","blur") => "Bank",
        ("lightWheel","opacity") => "Intensity",
        ("lightWheel","x") => "Framing X",
        ("lightWheel","y") => "Framing Y",
        ("shore","speed") => "Crossing (s)",
        ("shore","size") => "Sand relief",
        ("shore","width") => "Waves",
        ("shore","detail") => "Wake",
        ("shore","opacity") => "Reflection",
        ("shore","blur") => "Water level",
        ("spray","size") => "Height",
        ("spray","opacity") => "Density",
        ("atmosphere","size") => "Sky light",
        ("atmosphere","width") => "Mist",
        ("atmosphere","detail") => "Exposure",
        ("atmosphere","opacity") => "Glow",
        ("atmosphere","blur") => "Grain",
        ("dolly","angle") => "Yaw",
        ("dolly","y") => "Height",
        ("dolly","size") => "Distance",
        ("dolly","width") => "Zoom",
        ("dolly","detail") => "Camera travel",
        _ if MotionLayer::wheel_properties(kind).is_some() => return None,
        ("solid", "speed") => "Yaw (rad)",
        ("solid", "width") => "Tilt",
        ("solid", "detail") => "Inflation",
        ("clouds" | "flock", "speed") => "Drift",
        ("clouds", "width") => "Fog",
        ("clouds", "detail") => "Scatter",
        ("flock", "width") => "Spread",
        ("flock", "detail") => "Density",
        ("skyline", "detail") => "Windows",
        ("skyline", "speed") => "Current",
        ("skyline", "width") => "Height",
        ("rain", "speed") => "Fall speed",
        ("rain", "detail") => "Density",
        ("rain", "width") => "Streak length",
        ("lens", "speed") => "Drift",
        ("lens", "detail") => "Reflections",
        ("lens", "width") => "Tint",
        ("solid" | "clouds" | "flock" | "skyline" | "rain" | "lens","blur") => "Defocus",
        ("speaker" | "embers", "width") => "Tilt",
        ("speaker" | "embers", "angle") => "Roll",
        ("filaments", "width") => "Ring to line",
        ("speaker" | "filaments" | "embers", "detail") => "Kick drive",
        ("speaker" | "filaments" | "embers" | "horizon", "speed") => "Motion rate",
        ("horizon", "width") => "Sun height",
        ("horizon", "detail") => "Heat",
        ("horizon", "size") => "Planet radius",
        ("fill", "width" | "speed" | "detail") | ("disc" | "box", "speed") => return None,
        (_, "x") => "Position X",
        (_, "y") => "Position Y",
        (_, "opacity") => "Opacity",
        ("radial" | "capsule", "speed") => return None,
        ("radial" | "capsule", "width") => "Aspect",
        ("radial", "detail") => "Inner stop",
        ("capsule", "detail") => "Roundness",
        ("path" | "mask", "speed") | ("mask", "width") => return None,
        ("path" | "mask", "detail") => "Feather",
        ("path", "width") => "Stroke",
        ("polygon", "speed") => "Turns/s",
        ("polygon", "width") => "Stroke",
        ("polygon", "detail") => "Sides",
        ("bounce", "size") => "Height",
        ("bounce", "speed") => "Bounces/s",
        ("bounce", "width") => "Ball size",
        ("bounce", "detail") => "Squash",
        ("ribbon" | "neon", "size") => "Half length",
        ("ribbon" | "neon", "width") => "Stroke",
        ("ribbon", "speed") => "Wave rate",
        ("ribbon", "detail") => "Reveal",
        ("neon", "detail") => "Glow",
        ("neon" | "iris" | "haze", "speed") => return None,
        ("iris" | "haze" | "prism", "width") => "Aspect",
        ("iris" | "haze", "detail") => "Feather",
        ("prism", "detail") => "Repeats",
        ("prism", "speed") => "Turns/s",
        ("fill", "size") => "Span",
        ("turbine", "width") => "Bore",
        ("turbine", "detail") => "Teeth",
        ("turbine", "speed") => "Turns/s",
        ("mercury", "size") => "Wavelength",
        ("mercury", "width") => "Progress",
        ("mercury", "detail") => "Ripple",
        ("sky" | "waves" | "ridge" | "grain", "size") => "Scale",
        ("flare", "size") => "Core",
        (_, "size") => "Radius",
        ("trail", "angle") => "Orbit",
        (_, "angle") => "Angle",
        ("trail" | "particle" | "burst" | "disc" | "box", "width") => "Aspect",
        ("sky", "width") => "Stars",
        ("flare", "width") => "Halo",
        ("ring", "width") => "Thickness",
        ("waves" | "ridge", "width") => "Height",
        ("grain", "width") => "Coverage",
        ("trail" | "ring", "speed") => "Turns/s",
        ("flare", "speed") => "Pulse",
        ("burst", "speed") => "Spin",
        (_, "speed") => "Drift",
        ("trail" | "particle", "detail") => "Density",
        ("sky", "detail") => "Dust",
        ("flare", "detail") => "Spikes",
        ("burst", "detail") => "Particles",
        ("disc" | "box", "detail") => "Texture",
        ("ring", "detail") => "Arc",
        ("waves" | "ridge", "detail") => "Texture",
        ("grain", "detail") => "Contrast",
        _ => return None,
    })
}

pub(super) fn wheel_unit(kind: &str, property: &str) -> Option<(f64, &'static str)> {
    Some(match (kind, property) {
        ("flight", "x" | "y") | ("evolution", "blur") => (10., " m"),
        ("flight", "speed") => (1., " m"),
        ("flight", "detail") => (180., "°"),
        ("flight", "width") => (2., "×"),
        ("clock", "speed") => (1., "×"),
        ("evolution", "speed") => (1., ""),
        ("evolution" | "shore", "blur") => (10., " m"),
        ("lightWheel", "size" | "width") => (100., " cm"),
        ("lightWheel" | "shore", "speed") => (1., ""),
        ("lightWheel", "detail" | "blur") | ("shore", "width" | "detail")
        | ("atmosphere", "width" | "detail" | "blur") | ("dolly", "width" | "detail")
            => (200., "%"),
        _ => return None,
    })
}

fn parameter_bounds(kind: &str, property: &str) -> Option<(f64, f64)> {
    Some(match (kind, property) {
        ("flight", "detail") => (0.5 - 89./180., 0.5 + 89./180.),
        ("flight", "width") => (0.2, 1.),
        ("clock", "speed") => (0., 4.),
        ("evolution", "size") => (0.3, 2.),
        ("evolution", "speed") => (0., 10.),
        ("evolution", "x" | "y") => (0., 1.),
        ("lightWheel", "size") => (0.15, 1.3),
        ("lightWheel", "width") => (0.005, 0.15),
        ("lightWheel", "speed") => (0., 10.),
        ("lightWheel", "x" | "y") | ("dolly", "y") => (0., 1.),
        ("shore", "speed") => (-4., 10.),
        ("shore" | "spray", "size") => (0., 2.),
        ("atmosphere", "size") => (0., 3.),
        ("dolly", "size") => (0.5, 3.),
        ("dolly", "width") => (0.2, 1.),
        ("dolly", "angle") => (-3600., 3600.),
        ("dolly", "detail") => (0., 0.8),
        _ => return MotionLayer::bounds(property),
    })
}

fn layout(s: &Studio, t: &Title, width: f32, timing: Timing) -> El {
    let ui = s.nle.ui.title.as_ref().unwrap();
    let fresh = TextEdit::new(t.text.clone());
    let input = if ui.base == t.text { &ui.text } else { &fresh };
    let base = t.text.clone();
    let rename = field("Composition name", input, move |s| {
        let ui = s.nle.ui.title.as_mut().unwrap();
        if ui.base != base {
            ui.base = base.clone();
            ui.text = TextEdit::new(base.clone());
        }
        &mut ui.text
    })
    .w(0.)
    .grow(1.)
    .h(27.);
    let mut choices = tabs();
    for (portrait, label) in [(false, "Landscape"), (true, "Portrait")] {
        choices = choices.child(tab(
            &format!("composition-view-{label}"),
            label,
            ui.portrait == portrait,
            move |s| {
                if let Some(u) = s.nle.ui.title.as_mut() {
                    u.portrait = portrait;
                }
            },
        ));
    }
    let place = if ui.portrait {
        decoration::portrait_controls(s, t, width)
    } else {
        animated_controls(
            s,
            width,
            Target::Graphic(t.clone()),
            timing,
            &[
                ("x", "Horizontal", 0., 1., 0.5),
                ("y", "Vertical", 0., 1., 0.5),
                ("size", "Size", 0.01, 0.30, 0.1),
            ],
        )
    };
    let mut next = t.clone();
    let seed = &mut next
        .style
        .motion
        .as_mut()
        .unwrap()
        .composition
        .as_mut()
        .unwrap()
        .seed;
    let current = *seed;
    let label = format!("Seed  {current}");
    *seed = seed.wrapping_add(1);
    let variation = if let Some(edit) = &ui.motion.seed_input {
        let parsed = edit.text.trim().parse::<u32>().ok();
        *seed = parsed.unwrap_or(current);
        let target = Target::Graphic(next);
        row()
            .w_full()
            .items_center()
            .gap(4.)
            .child(
                field("Variation seed", edit, |s| {
                    s.nle
                        .ui
                        .title
                        .as_mut()
                        .unwrap()
                        .motion
                        .seed_input
                        .as_mut()
                        .unwrap()
                })
                .w(0.)
                .grow(1.)
                .h(26.),
            )
            .child(
                chip("motion-seed-set", "Apply", true, move |s| {
                    if let Some(ui) = s.nle.ui.title.as_mut() {
                        ui.motion.seed_input = None;
                    }
                    s.nle.apply(vec![target.clone().op()]);
                })
                .disabled(parsed.is_none() || parsed == Some(current))
                .help("Enter a whole number from 0 to 4294967295"),
            )
            .child(chip("motion-seed-close", "Cancel", false, |s| {
                if let Some(ui) = s.nle.ui.title.as_mut() {
                    ui.motion.seed_input = None;
                }
            }))
    } else {
        row()
            .w_full()
            .items_center()
            .gap(4.)
            .scroll_x()
            .child(
                chip("motion-seed", &label, false, move |s| {
                    if let Some(ui) = s.nle.ui.title.as_mut() {
                        ui.motion.seed_input = Some(TextEdit::new(current.to_string()));
                    }
                })
                .help("Set an exact seed to reproduce a variation"),
            )
            .child(
                chip(
                    "composition-variation",
                    "Next variation",
                    false,
                    commit(Target::Graphic(next)),
                )
                .help("Change the placement of procedural details"),
            )
    };
    col()
        .w_full()
        .gap(5.)
        .child(row().w_full().items_center().gap(4.).child(rename).child(
            chip("composition-rename", "Rename", true, titles::commit_text).disabled(
                input.text.trim().is_empty() || input.text.len() > 512 || input.text == t.text,
            ),
        ))
        .child(if layers(t).iter().all(|item| MotionLayer::wheel_properties(&item.kind).is_some()) {
            col()
        } else { variation })
        .child(choices)
        .child(place)
        .child(animated_controls(
            s,
            width,
            Target::Graphic(t.clone()),
            timing,
            &[("opacity", "Opacity", 0., 1., 1.)],
        ))
}

pub(in crate::rune_studio::timeline::inspector) fn inspector(
    s: &Studio,
    width: f32,
    panel: El,
    t: &Title,
) -> El {
    let n = &s.nle;
    let ui = &n.ui.title.as_ref().unwrap().motion;
    let items = layers(t);
    let Some(index) = items
        .iter()
        .position(|l| Some(&l.id) == ui.layer.as_ref())
        .or_else(|| items.iter().position(|l| scene_root(&l.kind)))
        .or_else(|| items.len().checked_sub(1))
    else {
        return panel;
    };
    let item = &items[index];
    let timing = Timing {
        start: t.start,
        duration: t.duration,
        source: 0,
    };
    let world = t.style.motion.as_ref().unwrap().world.as_ref();
    let page = if n.ui.inspect_text_animate {
        Page::Animate
    } else {
        match ui.page {
            Some(Page::Layout) => Page::Layout,
            Some(Page::Layers) => Page::Layers,
            _ if world.is_some() => Page::Camera,
            _ => Page::Layers,
        }
    };
    let mut pages = tabs();
    for (i, label) in [
        (Page::Camera, "Camera"),
        (Page::Layers, "Layers"),
        (Page::Layout, "Layout"),
        (Page::Animate, "Animate"),
    ] {
        if i == Page::Camera && world.is_none() {
            continue;
        }
        pages = pages.child(tab(
            &format!("composition-tab-{label}"),
            label,
            i == page,
            move |s| {
                s.nle.ui.inspect_text_animate = i == Page::Animate;
                if let Some(u) = s.nle.ui.title.as_mut() {
                    u.motion.page = Some(i);
                    u.motion.screen = None;
                    u.motion.adding = false;
                    u.motion.replacing = false;
                    u.motion.seed_input = None;
                    u.motion.tint = None;
                }
            },
        ));
    }
    let mut body = col()
        .key(format!("composition-body-{}", page as u8))
        .w_full()
        .h(0.)
        .min_h(0.)
        .grow(1.)
        .gap(6.)
        .scroll(Default::default());
    if page == Page::Animate {
        body = body.child(crate::rune_studio::timeline::animate::panel(s, width));
    } else if page == Page::Layout {
        body = body.child(layout(s, t, width, timing));
    } else if page == Page::Camera {
        body = body.child(camera::panel(s, t, world.unwrap(), width));
    } else {
        let defaults = new_layer(&item.kind);
        let controls = MotionLayer::wheel_properties(&item.kind);
        let wheel_only = controls.is_some() && items.iter().all(|part| {
            MotionLayer::wheel_properties(&part.kind).is_some()
        });
        let properties = controls.unwrap_or(MOTION_PROPERTIES)
            .iter()
            .filter_map(|&property| {
                if item.kind=="shore" && property=="blur" && !items.iter().any(|l|l.kind=="evolution") {return None}
                // Shape swaps retain curves. Keep dormant keys reachable for retiming and removal.
                let surface = item.kind=="path" && !item.finish.is_empty();
                let label = match property {
                    "width" if surface => Some("Depth"),
                    "speed" if surface => Some("Light sweep"),
                    "detail" if surface && item.pose.is_empty() => Some("Bevel"),
                    _ => parameter(&item.kind, property),
                }.or_else(|| {
                    item.keys.iter().any(|k| k.property == property).then_some(match property {
                        "width" => "Width (inactive)",
                        "speed" => "Speed (inactive)",
                        "detail" => "Detail (inactive)",
                        _ => property,
                    })
                })?;
                let (min, max) = parameter_bounds(&item.kind, property)?;
                let label=if property=="detail" && item.form=="play" {"Eyes open"}else if property=="detail" && !item.pose.is_empty() {"Pose mix"}else{label};
                Some((property, label, min, max, defaults.sample(property, 0)))
            })
            .collect::<Vec<_>>();
        if wheel_only {
            body = body.child(wheel_picker(items, index));
        } else {
            body = body
            .child(picker(items, index, ui, world.is_some()))
            .child(el().h(1.).w_full().fill(color(LINE)))
            .child(
                row()
                    .w_full()
                    .items_center()
                    .gap(4.)
                    .child(title(item.id.clone(), 11., 650., MINT).grow(1.))
                    .child(title(
                        format!("{} / {}", index + 1, items.len()),
                        10.,
                        500.,
                        GRAY,
                    )),
            );
        }
        if controls.is_some() {
            body = body.child(flight::controls(s, t));
            let hint = match item.kind.as_str() {
                "flight" => "Offsets follow the dolly. Key a pose, move the playhead, then fly again.",
                "clock" => "World time controls the scene. Camera keys use timeline time.",
                "evolution" => "Key stages to transform the machine over time.",
                "lightWheel" => "Set the wheel’s path and the light it casts on the ground.",
                "shore" => "Crossing sets the waterline at the original travel speed of 2.9 m/s.",
                "spray" => "The trail changes from dust to droplets at the waterline.",
                "atmosphere" => "Choose a sky, then adjust light and mist.",
                _ => "Frame both views together. Use Layout for separate portrait framing.",
            };
            body = body.child(title(hint, 11., 450., GRAY).wrap());
            if scene_root(&item.kind) {
                body = body.child(colors(s, t, index));
            }
            if item.kind == "flight" {
                body = body.child(flight::reset_button());
            }
            if item.kind == "atmosphere" {
                let mut line = row().w_full().gap(3.).scroll_x();
                for (label, hex) in [("Day", "#65B8FF"), ("Clear", "#B1D9FF"), ("Sunset", "#FFBE84"),
                    ("Dusk", "#6B83C5"), ("Storm", "#838D99")] {
                    let value = recolor(t, index, false, hex.into());
                    line = line.child(chip(&format!("sky-{label}"), label, item.color.eq_ignore_ascii_case(hex),
                        commit(Target::Graphic(value))));
                }
                body = body.child(line);
            }
            if item.kind == "evolution" {
                let at = n.position.clamp(t.start,t.end()-1) - t.start;
                for (row_index, group) in [["Core", "Walker", "Rover"], ["Glider", "Boat", "Sentinel"]].into_iter().enumerate() {
                    let mut line = row().w_full().gap(3.);
                    for (i, label) in group.into_iter().enumerate() {
                        let stage = (3*row_index + i) as f64 / 5.;
                        let mut next = t.clone();
                        set(&mut layers_mut(&mut next)[index], "detail", at, stage);
                        line = line.child(chip(&format!("stage-{label}"), label,
                            (item.sample("detail",at) - stage).abs() < 1e-6, commit(Target::Graphic(next))).grow(1.));
                    }
                    body = body.child(line);
                }
            }
        } else {
            body = body.child(if matches!(item.kind.as_str(),"iris"|"mask") {
                title("Masks the layers below in this composition.", 11., 450., GRAY).wrap()
            } else {
                colors(s, t, index)
            })
            .child(layer_effects(item))
            .child(if matches!(item.kind.as_str(),"path"|"mask") {
                vector_editor(t,index,ui)
            } else { col() });
        }
        body = body.child(animated_controls(
                s,
                width,
                Target::Layer(t.clone(), index),
                timing,
                &properties,
            ))
            .child(title("Drag a label or type a value. Use ◇ to key it.", 11., 450., GRAY).wrap());
        if wheel_only && !scene_root(&item.kind) {
            let id = item.id.clone();
            body = body.child(chip("wheel-remove", &format!("Remove {}", name(&item.kind)), false,
                move |s| modify(s, &id, Change::Delete))
                .help("Remove this layer and its keys. Select its tab to restore defaults."));
        }
    }
    panel
        .child(
            row()
                .w_full()
                .items_center()
                .gap(5.)
                .child(title(t.text.clone(), 13., 650., WHITE).grow(1.))
                .child(title(timecode(t.duration, n.edit.fps), 10., 500., GRAY)),
        )
        .child(pages)
        .child(body)
        .child(crate::rune_studio::motion_cue::controls(s, t))
        .child(button(
            "delete-motion",
            "Delete composition",
            false,
            titles::remove,
        ))
}

#[test]
fn wheel_inspector_exposes_only_rendered_controls_and_keeps_keys_independent() {
    let mut items = Vec::new();
    assert!(can_add(&[], "evolution", false));
    for kind in MotionLayer::WHEEL_KINDS.into_iter().chain(["flight", "clock"]) {
        let mut layer = new_layer(kind);
        assert!(can_add(&items,kind,false));
        assert!(!can_add(&items,kind,true));
        let fields = MotionLayer::wheel_properties(kind).unwrap();
        for &property in MOTION_PROPERTIES {
            assert_eq!(parameter(kind,property).is_some(), fields.contains(&property));
        }
        for &property in fields {
            let (min,max) = parameter_bounds(kind,property).unwrap();
            let original = layer.sample(property,0);
            assert!((min..=max).contains(&original));
            put_key(&mut layer.keys,property,0,original);
            set(&mut layer,property,12,min);
            assert_eq!(layer.sample(property,0),original);
            assert_eq!(layer.sample(property,12),min);
        }
        items.push(layer);
        assert!(!can_add(&items,kind,false));
    }
    assert!(!can_add(&items, "evolution", false));
    items[0] = new_layer("evolution");
    assert!(!can_add(&items, "lightWheel", false));
    assert!(has_wheel_parts(&items));
    assert!(!replace_kind(&mut items[0],"ring"));
    assert!(!can_add(&[],"spray",false));
}

#[test]
fn pressure_and_horizon_layers_expose_all_keyable_controls() {
    for kind in ["speaker", "filaments", "embers", "horizon", "solid", "clouds", "flock", "skyline", "rain", "lens"] {
        let mut layer = new_layer(kind);
        assert!(MOTION_KINDS.contains(&kind));
        assert_ne!(name(kind), "Layer");
        for &property in MOTION_PROPERTIES {
            if property=="blur" && !matches!(kind,"solid"|"clouds"|"flock"|"skyline"|"rain"|"lens"){continue;}
            assert!(parameter(kind, property).is_some(), "{kind} {property}");
        }
        let initial = layer.detail;
        put_key(&mut layer.keys, "detail", 0, initial);
        set(&mut layer, "detail", 9, 0.91);
        assert_eq!(layer.sample("detail", 0), initial);
        assert_eq!(layer.sample("detail", 9), 0.91);
    }
}

#[test]
fn swap_keeps_authored_identity_color_and_curves() {
    let mut layer = new_layer("disc");
    put_key(&mut layer.keys, "size", 8, 0.23);
    let original = layer.clone();
    assert!(replace_kind(&mut layer, "ring"));
    assert_eq!(layer.sample("size", 8), 0.23);
    assert!(!replace_kind(&mut layer, "unknown"));
    assert_eq!(layer.kind, "ring");
    assert!(replace_kind(&mut layer, "disc"));
    assert_eq!(layer, original);
}

#[test]
fn splitting_the_closing_edge_preserves_the_curve_and_layer_swaps() {
    let mut layer=new_layer("path");
    layer.nodes[3].outgoing=Some([-1.,-1.]);
    layer.nodes[0].incoming=Some([-1.,-1.]);
    split_segment(&mut layer.nodes,3);
    assert_eq!([layer.nodes[4].x,layer.nodes[4].y],[-0.875,-0.875]);
    assert_eq!(layer.nodes[3].outgoing,Some([-1.,-0.5]));
    assert_eq!(layer.nodes[0].incoming,Some([-0.5,-1.]));
    let nodes=layer.nodes.clone();
    assert!(replace_kind(&mut layer,"mask"));
    assert_eq!(layer.nodes,nodes);
    assert!(replace_kind(&mut layer,"disc"));
    assert!(layer.nodes.is_empty());
}
