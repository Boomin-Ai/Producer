//! A composition is edited as one title. Layer selection is local view state,
//! while every gesture previews and commits a revisioned title operation.
use super::*;
use producer_production_contract::editorial::{MotionLayer, MOTION_KINDS, MOTION_PROPERTIES};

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
    tint: Option<(bool, TextEdit)>,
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

pub(super) fn set(layer: &mut MotionLayer, property: &str, at: u64, value: f64) {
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
        _ => "Layer",
    }
}

fn new_layer(kind: &str) -> MotionLayer {
    MotionLayer {
        id: kind.into(),
        kind: kind.into(),
        color: "#99D7FF".into(),
        accent: "#FFF3D8".into(),
        size: match kind {
            "flare" => 0.025,
            "turbine" => 0.43,
            "trail" | "burst" | "ring" | "particle" => 0.32,
            "disc" | "box" | "polygon" | "bounce" | "capsule" => 0.16,
            _ => 1.,
        },
        width: match kind {
            "ring" => 0.04,
            "turbine" => 0.22,
            "disc" => 1.,
            _ => 0.5,
        },
        speed: if matches!(kind, "trail" | "turbine") {
            0.12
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
    Duplicate,
    Earlier,
    Later,
    Delete,
}

// Keep ids, poses and authored curves stable across a shape swap.
fn replace_kind(layer: &mut MotionLayer, kind: &str) -> bool {
    if !MOTION_KINDS.contains(&kind) || layer.kind == kind {
        return false;
    }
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
    let items = layers_mut(&mut t);
    let Some(i) = items.iter().position(|p| p.id == active) else {
        return;
    };
    let next = match change {
        Change::Add(_) | Change::Duplicate if items.len() < 16 => {
            let mut layer = match change {
                Change::Add(kind) => new_layer(kind),
                _ => items[i].clone(),
            };
            let mut n = 1;
            while items.iter().any(|a| a.id == layer.id) {
                n += 1;
                layer.id = format!("{}-{n}", layer.kind);
            }
            items.insert(i + 1, layer);
            i + 1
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

fn rgb(hex: &str) -> u32 {
    u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(WHITE)
}

fn picker(items: &[MotionLayer], selected: usize, ui: &MotionState) -> El {
    let layer = &items[selected];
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
        for group in MOTION_KINDS.chunks(2) {
            let mut line = row().w_full().gap(3.);
            for &kind in group {
                let id = layer.id.clone();
                line = line.child(
                    button(
                        format!("composition-add-{kind}"),
                        name(kind),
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
            items.len() == 16,
        ),
        (
            "remove",
            "Remove",
            "Remove layer",
            Change::Delete,
            items.len() == 1,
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
    for (label, accent, current) in [
        ("Color", false, &layer.color),
        ("Accent", true, &layer.accent),
    ] {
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
        for hex in [
            "#0B1931", "#99D7FF", "#75DBB6", "#FFAD71", "#F24C34", "#FFF3D8",
        ] {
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

fn parameter(kind: &str, property: &str) -> Option<&'static str> {
    Some(match (kind, property) {
        ("fill", "width" | "speed" | "detail") | ("disc" | "box", "speed") => return None,
        (_, "x") => "Position X",
        (_, "y") => "Position Y",
        (_, "opacity") => "Opacity",
        ("radial" | "capsule", "speed") => return None,
        ("radial" | "capsule", "width") => "Aspect",
        ("radial", "detail") => "Inner stop",
        ("capsule", "detail") => "Roundness",
        ("polygon", "speed") => "Turns/s",
        ("polygon", "width") => "Stroke",
        ("polygon", "detail") => "Sides",
        ("bounce", "size") => "Height",
        ("bounce", "speed") => "Bounces/s",
        ("bounce", "width") => "Ball size",
        ("bounce", "detail") => "Squash",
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
        .child(variation)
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
        let properties = MOTION_PROPERTIES
            .iter()
            .filter_map(|&property| {
                // Shape swaps retain curves. Keep dormant keys reachable for retiming and removal.
                let label = parameter(&item.kind, property).or_else(|| {
                    item.keys.iter().any(|k| k.property == property).then_some(match property {
                        "width" => "Width (inactive)",
                        "speed" => "Speed (inactive)",
                        "detail" => "Detail (inactive)",
                        _ => property,
                    })
                })?;
                let (min, max) = MotionLayer::bounds(property)?;
                Some((property, label, min, max, defaults.sample(property, 0)))
            })
            .collect::<Vec<_>>();
        body = body
            .child(picker(items, index, ui))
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
            )
            .child(colors(s, t, index))
            .child(animated_controls(
                s,
                width,
                Target::Layer(t.clone(), index),
                timing,
                &properties,
            ))
            .child(title("Drag a label or type a value. Use ◇ to key it.", 11., 450., GRAY).wrap());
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
