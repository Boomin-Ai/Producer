//! Keep all creative operations on the same path as Assistant, including
//! live private previews, revision checks and one undo step per drag.
use super::*;
mod easing;
mod retime;
use producer_production_contract::editorial::{put_key, Effect, Keyframe, Transform};

#[derive(Clone)]
enum Target {
    Clip(String, Transform),
    Graphic(Title),
    Layer(Title, usize),
}

impl Target {
    fn clip(c: &Clip) -> Self {
        Self::Clip(c.id.clone(), c.transform.clone())
    }
    fn op(self) -> Op {
        match self {
            Self::Clip(id, value) => Op::Transform { id, value },
            Self::Graphic(value) | Self::Layer(value, _) => Op::Title { value },
        }
    }
    fn effects(&mut self) -> &mut Vec<Effect> {
        match self {
            Self::Clip(_, m) => &mut m.effects,
            Self::Graphic(t) | Self::Layer(t, _) => &mut t.style.effects,
        }
    }
    fn keys(&mut self) -> &mut Vec<Keyframe> {
        match self {
            Self::Clip(_, m) => &mut m.keys,
            Self::Graphic(t) => &mut t.style.keys,
            Self::Layer(t, i) => &mut composition::layers_mut(t)[*i].keys,
        }
    }
    fn sample(&self, property: &str, at: u64) -> f64 {
        match self {
            Self::Clip(_, m) => m.sample(property, at),
            Self::Graphic(t) => t.sample(property, at),
            Self::Layer(t, i) => composition::layers(t)[*i].sample(property, at),
        }
    }
    fn set(&mut self, property: &str, at: u64, value: f64) {
        match self {
            Self::Clip(_, m) => m.set(property, at, value),
            Self::Graphic(t) => t.set(property, at, value),
            Self::Layer(t, i) => composition::set(&mut composition::layers_mut(t)[*i], property, at, value),
        }
    }
}

pub(in crate::rune_studio::timeline) fn apply_preset(s: &mut Studio, name: &str) {
    if let Some(effect) = Effect::preset(name) {
        let Some(mut target) = titles::selected(s)
            .filter(|t| t.kind == "adjustment")
            .cloned()
            .map(Target::Graphic)
            .or_else(|| {
                selected(s)
                    .filter(|c| c.lane > 0 && !s.nle.edit.audio_lane(c.lane))
                    .map(Target::clip)
            })
        else {
            s.nle.status = "Select a video clip or adjustment layer to apply an effect.".into();
            return;
        };
        if target.effects().len() >= 8 {
            s.nle.status = "Remove an effect before adding another.".into();
            return;
        }
        target.effects().push(effect);
        let rev = s.nle.edit.revision;
        s.nle.apply(vec![target.op()]);
        if s.nle.edit.revision != rev {
            s.nle.ui.transition = None;
            s.nle.ui.folds &= !(1 << 7);
            s.nle.ui.compact_groups |= 1 << 7;
            s.nle.ui.inspect_audio = false;
            s.nle.ui.inspect_page = 1;
            titles::show_inspector(s);
        }
        return;
    }
    if Transition::kind_for(name).is_some() {
        super::transitions::apply(s, name);
    }
}

fn commit(target: Target) -> impl Fn(&mut Studio) {
    move |s| s.nle.apply(vec![target.clone().op()])
}

fn stack(s: &Studio, width: f32, mut target: Target) -> El {
    let mut body = col().w_full().gap(3.);
    let effects = target.effects().clone();
    for (i, fx) in effects.iter().enumerate() {
        let mut toggle = target.clone();
        toggle.effects()[i].bypass ^= true;
        let mut remove = target.clone();
        remove.effects().remove(i);
        let mut header = row()
            .w_full()
            .gap(3.)
            .items_center()
            .child(
                title(
                    fx.kind.to_uppercase(),
                    10.,
                    650.,
                    if fx.bypass { GRAY } else { MINT },
                )
                .grow(1.),
            )
            .child(chip(
                &format!("fx-off-{i}"),
                if fx.bypass { "Off" } else { "On" },
                !fx.bypass,
                commit(toggle),
            ));
        if i > 0 {
            let mut up = target.clone();
            up.effects().swap(i, i - 1);
            header = header.child(
                chip(&format!("fx-up-{i}"), "↑", false, commit(up))
                    .help("Move earlier in effect stack"),
            );
        }
        header = header.child(
            chip(&format!("fx-remove-{i}"), "×", false, commit(remove)).help("Remove effect"),
        );
        let base = target.clone();
        let label = [
            "Amount 1", "Amount 2", "Amount 3", "Amount 4", "Amount 5", "Amount 6", "Amount 7",
            "Amount 8",
        ][i];
        let reset = Effect::preset(&fx.kind).map_or(0.5, |p| p.amount);
        body = body.child(header).child(
            slider(
                s,
                width,
                label,
                fx.amount,
                0.,
                1.,
                0.01,
                reset,
                format!("{:.0}%", fx.amount * 100.),
                move |v| {
                    let mut next = base.clone();
                    next.effects()[i].amount = v;
                    next.op()
                },
            )
            .disabled(fx.bypass),
        );
    }
    body
}
pub(super) fn clip_effects(s: &Studio, c: &Clip, width: f32) -> El {
    stack(s, width, Target::clip(c))
}
pub(in crate::rune_studio::timeline) fn adjustment(s: &Studio, t: &Title, width: f32) -> El {
    stack(s, width, Target::Graphic(t.clone()))
}

#[derive(Clone, Copy)]
struct Timing {
    start: u64,
    source: u64,
    duration: u64,
}
fn animated_controls(
    s: &Studio,
    width: f32,
    mut target: Target,
    timing: Timing,
    properties: &[(&'static str, &'static str, f64, f64, f64)],
) -> El {
    let mut body = col().w_full().gap(3.);
    let local = s
        .nle
        .position
        .saturating_sub(timing.start)
        .min(timing.duration - 1);
    let at = timing.source + local;
    let mut first = None;
    for &(name, label, min, max, default) in properties {
        let curve = target.keys().iter().any(|k| k.property == name);
        let static_clip = if !curve && matches!(name, "contrast" | "saturation" | "gainDb") {
            if let Target::Clip(id, _) = &target {
                let mut c = s.nle.edit.clips.iter().find(|c| c.id == *id).cloned();
                if let Some(c) = &mut c {
                    match &s.nle.ui.changing {
                        Some(Op::Grade { id, value }) if *id == c.id => c.grade.clone_from(value),
                        Some(Op::Audio { id, gain_db, .. }) if *id == c.id => c.gain_db = *gain_db,
                        _ => {}
                    }
                }
                c
            } else {
                None
            }
        } else {
            None
        };
        let current = match &static_clip {
            Some(c) => match name {
                "gainDb" => c.gain_db,
                "contrast" => c.grade.contrast,
                _ => c.grade.saturation,
            },
            None => target.sample(name, at),
        };
        let point = target
            .keys()
            .iter()
            .position(|k| k.property == name && k.at == at);
        let mut toggle = target.clone();
        if let Some(i) = point {
            toggle.keys().remove(i);
            if !toggle.keys().iter().any(|k| k.property == name) {
                toggle.set(name, at, current);
            }
        } else {
            put_key(toggle.keys(), name, at, current);
        }
        let rotate = matches!(name, "angle" | "rotation");
        let value = if name == "speed" {
            format!("{current:+.2}")
        } else if name == "gainDb" {
            format!("{current:+.1}")
        } else if matches!(name, "contrast" | "saturation") {
            format!("{current:+.2}")
        } else if rotate {
            format!("{current:.0}°")
        } else {
            format!("{:.1}%", 100. * current)
        };
        let base = target.clone();
        let write = move |v| {
                if let Some(c) = &static_clip {
                    if name == "gainDb" {
                        return Op::Audio {
                            id: c.id.clone(),
                            gain_db: v,
                            muted: c.muted,
                        };
                    }
                    let mut grade = c.grade.clone();
                    if name == "contrast" {
                        grade.contrast = v;
                    } else {
                        grade.saturation = v;
                    }
                    return Op::Grade {
                        id: c.id.clone(),
                        value: grade,
                    };
                }
                let mut next = base.clone();
                next.set(name, at, v);
                next.op()
            };
        let geometry = matches!(target, Target::Clip(..))
            && matches!(name, "x"|"y"|"width"|"height"|"rotation"|"scale"|"opacity");
        let paired = geometry && width >= 262. && match name {
            "x" | "y" => !target.keys().iter().any(|k| matches!(k.property.as_str(), "x" | "y")),
            "width" | "height" => !target.keys().iter().any(|k| matches!(k.property.as_str(), "width" | "height")),
            _ => false,
        };
        let field = if !matches!(target, Target::Clip(..)) {
            let (wheel_unit, center) = if let Target::Layer(t, i) = &target {
                let kind = &composition::layers(t)[*i].kind;
                let center = if kind == "flight" && matches!(name, "x" | "y" | "detail") { 0.5 } else { 0. };
                (composition::wheel_unit(kind, name), center)
            } else { (None, 0.) };
            let current = current - center;
            let (unit, display) = match wheel_unit {
                Some((factor,suffix)) => (factor,format!("{:.2}{suffix}",current*factor)),
                None if rotate => (1.,format!("{current:.1}°")),
                None if name=="speed" => (1.,format!("{current:+.3}")),
                None => (100.,format!("{:.2}%",100.*current)),
            };
            let step = if rotate { 0.1 } else { 0.0001 };
            let apply = write.clone();
            geometry::number(s,label,label,label,current,min-center,max-center,step,default-center,unit,display,
                move |v| apply(v+center))
        } else if geometry {
            let caption = match name {
                "x" if paired => "X", "y" if paired => "Y",
                "width" if paired => "W", "height" if paired => "H",
                "rotation" if width < 270. => "Angle",
                _ => label,
            };
            geometry::number(s,label,label,caption,current,min,max,
                if rotate { 0.1 } else { 0.001 },default, if rotate { 1. } else { 100. },
                if rotate { format!("{current:.1}°") } else { value },write.clone())
        } else {
            slider(s, if name == "gainDb" { width } else { width - 27. },
                label,current,min,max, if rotate { 1. } else if name == "gainDb" { 0.1 } else { 0.005 },
                default,value,write.clone())
        };
        let can_key = (timing.start..timing.start + timing.duration).contains(&s.nle.position);
        let limit = point.is_none() && target.keys().len() >= 64;
        let parameter = row().w_full().items_center().gap(2.)
                .child(col().w(0.).min_w(0.).grow(1.).child(field.disabled(curve && limit)))
                .child(
                    chip(
                        &format!("key-{name}"),
                        if point.is_some() { "◆" } else { "◇" },
                        point.is_some(),
                        move |s| {
                            if matches!(&toggle, Target::Clip(..)) {
                                s.nle.ui.key_lane = Some(name.to_owned());
                            }
                            s.nle.apply(vec![toggle.clone().op()]);
                        },
                    )
                    .help(if !can_key {
                        "Move playhead onto this item"
                    } else if point.is_some() {
                        "Remove keyframe"
                    } else {
                        "Add keyframe"
                    })
                    .disabled(!can_key || limit),
                );
        if paired && matches!(name, "x" | "width") {
            first = Some(parameter);
            continue;
        }
        if let Some(left) = first.take() {
            body = body.child(geometry::pair(left, parameter));
        } else if geometry && rotate {
            let mut stops = row().w_full().gap(3.);
            for (text,degrees) in [("−90°",-90.),("0°",0.),("+90°",90.)] {
                let apply = write.clone();
                stops = stops.child(chip(&format!("rotation-{text}"),text,current == degrees,
                    move |s| s.nle.apply(vec![apply(degrees)])).grow(1.).px(3.).h(21.).disabled(curve && limit));
            }
            let ring = geometry::dial(s,current,write).disabled(curve && limit);
            if width >= 245. {
                body = body.child(row().items_center().gap(8.).w_full().child(ring)
                    .child(col().w(0.).grow(1.).min_w(0.).gap(2.).child(parameter).child(stops)));
            } else {
                body = body.child(parameter).child(row().w_full().items_center().gap(4.).child(ring)
                    .child(col().w(0.).grow(1.).min_w(0.).child(stops)));
            }
        } else {
            body = body.child(parameter);
        }
        let visible = target
            .keys()
            .iter()
            .filter(|k| {
                k.property == name
                    && (timing.source..timing.source + timing.duration).contains(&k.at)
            })
            .map(|k| k.at)
            .collect::<Vec<_>>();
        if visible.is_empty() {
            continue;
        }
        let mut options = row().w_full().scroll_x().gap(2.).items_center();
        for (direction, key) in [
            ("‹", visible.iter().copied().filter(|f| *f < at).max()),
            ("›", visible.iter().copied().filter(|f| *f > at).min()),
        ] {
            let frame = timing.start + key.unwrap_or(at) - timing.source;
            options = options.child(
                chip(
                    &format!("jump-{name}-{direction}"),
                    direction,
                    false,
                    move |s| s.nle.seek(frame),
                )
                .disabled(key.is_none())
                .help("Jump to keyframe"),
            );
        }
        if matches!(&target, Target::Clip(..)) && name != "gainDb" {
            let show = s.nle.ui.key_lane.as_deref() == Some(name);
            options = options.child(chip(&format!("rail-{name}"), "Lane", show, move |s| {
                s.nle.ui.key_lane = (!show).then(|| name.to_owned());
            }).help("Show keyframes on the selected clip · Drag to retime"));
        }
        let open = s.nle.ui.curve_editor.as_deref() == Some(name);
        if visible.len() > 1 {
            options = options.child(chip(&format!("ease-{name}-graph"), "Curve", open, move |s| {
                s.nle.ui.curve_editor = (!open).then(|| name.to_owned());
            }).help("Shape the easing between adjacent keyframes"));
        }
        if let Some(i) = point {
            for (ease, text) in [("linear", "Linear"), ("ease", "Ease"), ("hold", "Hold")] {
                let mut next = target.clone();
                let on = next.keys()[i].easing == ease;
                next.keys()[i].easing = ease.into();
                options =
                    options.child(chip(&format!("ease-{name}-{ease}"), text, on, commit(next)));
            }
        } else {
            options = options.child(title(format!("{} keys", visible.len()), 10., 500., MINT));
        }
        body = body.child(options);
        if point.is_some() && can_key && !matches!(target, Target::Clip(..)) {
            body = body.child(retime::controls(s, &target, name, timing, at));
        }
        if open && visible.len() > 1 {
            body = body.child(easing::panel(s, target.clone(), name, at, timing, width));
        }
    }
    body
}
pub(super) fn mix_curve(
    s: &Studio,
    c: &Clip,
    width: f32,
    property: &'static str,
    label: &'static str,
) -> El {
    let timing = Timing {
        start: c.start,
        duration: c.duration,
        source: c.source_in,
    };
    let (min, max) = if property == "gainDb" {
        (-96., 24.)
    } else {
        (-1., 1.)
    };
    animated_controls(
        s,
        width,
        Target::clip(c),
        timing,
        &[(property, label, min, max, 0.)],
    )
}

pub(super) fn motion(s: &Studio, c: &Clip, width: f32) -> El {
    let timing = Timing {
        start: c.start,
        duration: c.duration,
        source: c.source_in,
    };
    let mut controls = animated_controls(
        s,
        width,
        Target::clip(c),
        timing,
        &[
            ("scale", "Scale", 0.1, 3., 1.),
            ("x", "Position X", 0., 1., 0.5),
            ("y", "Position Y", 0., 1., 0.5),
            ("width", "Width", 0.1, 2., 1.),
            ("height", "Height", 0.1, 2., 1.),
            ("rotation", "Rotation", -360., 360., 0.),
            ("opacity", "Opacity", 0., 1., 1.),
        ],
    );
    let mut flip_x = c.transform.clone();
    flip_x.flip_x ^= true;
    let mut flip_y = c.transform.clone();
    flip_y.flip_y ^= true;
    // Reset only the geometry owned here. The sibling Audio, Adjust and
    // Animate tabs keep their settings and the user’s effect stack.
    let mut reset = c.transform.clone();
    let neutral = Transform::default();
    reset.x = neutral.x;
    reset.y = neutral.y;
    reset.width = neutral.width;
    reset.height = neutral.height;
    reset.scale = neutral.scale;
    reset.rotation = neutral.rotation;
    reset.opacity = neutral.opacity;
    reset.fit = neutral.fit;
    reset.flip_x = neutral.flip_x;
    reset.flip_y = neutral.flip_y;
    reset.keys.retain(|k| {
        !matches!(
            k.property.as_str(),
            "x" | "y" | "scale" | "width" | "height" | "rotation" | "opacity"
        )
    });
    let mut framing = row()
        .w_full()
        .gap(3.)
        .items_center()
        .child(title("Frame", 11., 500., GRAY).grow(1.));
    for (name, fit) in [("Fit", true), ("Fill", false)] {
        let mut next = c.transform.clone();
        next.fit = fit;
        framing = framing.child(chip(
            &format!("frame-{name}"),
            name,
            c.transform.fit == fit,
            commit(Target::Clip(c.id.clone(), next)),
        ));
    }
    let handles = chip("transform-handles", "Handles", s.nle.ui.motion_handles, |s| {
        s.nle.ui.motion_handles ^= true;
        s.nle.ui.crop_handles = false;
    }).help("Move and resize in the monitor");
    let flip_x = chip("transform-flip-x", "Flip X", c.transform.flip_x,
        commit(Target::Clip(c.id.clone(), flip_x))).help("Flip horizontally");
    let flip_y = chip("transform-flip-y", "Flip Y", c.transform.flip_y,
        commit(Target::Clip(c.id.clone(), flip_y))).help("Flip vertically");
    let reset = chip("transform-reset", "Reset", false,
        commit(Target::Clip(c.id.clone(), reset))).help("Reset transform and its keyframes");
    controls = controls.child(framing);
    if width < 229. {
        controls.child(geometry::pair(handles, reset)).child(geometry::pair(flip_x, flip_y))
    } else {
        controls.child(row().w_full().gap(2.)
            .child(handles.grow(1.)).child(flip_x.grow(1.)).child(flip_y.grow(1.)).child(reset.grow(1.)))
    }
}

pub(super) fn balance(s: &Studio, c: &Clip, width: f32) -> El {
    let v = c.transform.pan;
    let id = c.id.clone();
    let base = c.transform.clone();
    slider(
        s,
        width,
        "Balance",
        v,
        -1.,
        1.,
        0.01,
        0.,
        if v.abs() < 0.005 {
            "Center".into()
        } else {
            format!("{} {:.0}", if v < 0. { "L" } else { "R" }, v.abs() * 100.)
        },
        move |pan| Op::Transform {
            id: id.clone(),
            value: Transform {
                pan,
                ..base.clone()
            },
        },
    )
}

pub(in crate::rune_studio::timeline) fn type_controls(s: &Studio, t: &Title, width: f32) -> El {
    let mut fonts = row().w_full().gap(2.).scroll_x();
    for (name, text) in [
        ("bold", "Bold"),
        ("sans", "Sans"),
        ("serif", "Serif"),
        ("mono", "Mono"),
        ("italic", "Italic"),
    ] {
        let mut next = t.clone();
        next.style.font = name.into();
        fonts = fonts.child(chip(
            &format!("font-{name}"),
            text,
            t.style.font == name,
            commit(Target::Graphic(next)),
        ));
    }
    let mut align = row().w_full().gap(2.).scroll_x();
    for (name, text) in [("left", "Left"), ("center", "Center"), ("right", "Right")] {
        let mut next = t.clone();
        next.style.align = name.into();
        align = align.child(chip(
            &format!("align-{name}"),
            text,
            t.style.align == name,
            commit(Target::Graphic(next)),
        ));
    }
    let mut styles = row().w_full().gap(2.).scroll_x();
    for (text, on) in [
        ("Caps", t.style.uppercase),
        ("Stroke", t.style.stroke),
        ("Shadow", t.style.shadow),
    ] {
        let mut next = t.clone();
        match text {
            "Caps" => next.style.uppercase = !on,
            "Stroke" => next.style.stroke = !on,
            _ => next.style.shadow = !on,
        }
        styles = styles.child(chip(
            &format!("type-{text}"),
            text,
            on,
            commit(Target::Graphic(next)),
        ));
    }
    let timing = Timing {
        start: t.start,
        duration: t.duration,
        source: 0,
    };
    let caption = t.kind == "caption";
    let mut controls = col()
        .w_full()
        .gap(3.)
        .child(fonts)
        .child(styles)
        .child(align);
    let portrait = s.nle.ui.title.as_ref().is_some_and(|state| state.portrait);
    let mut output = tabs();
    for (view, label) in [(false, "Landscape"), (true, "Portrait")] {
        output = output.child(tab(
            &format!("title-view-{label}"),
            label,
            portrait == view,
            move |s| {
                if let Some(state) = s.nle.ui.title.as_mut() {
                    state.portrait = view;
                }
            },
        ));
    }
    controls = controls.child(output);
    if portrait {
        controls = controls.child(decoration::portrait_controls(s, t, width));
    } else {
        controls = controls.child(animated_controls(
            s,
            width,
            Target::Graphic(t.clone()),
            timing,
            &[
                (
                    "size",
                    "Size",
                    0.01,
                    0.30,
                    if caption { 0.05 } else { 0.09 },
                ),
                ("x", "Horizontal", 0., 1., 0.5),
                ("y", "Vertical", 0., 1., if caption { 0.82 } else { 0.5 }),
            ],
        ));
    }
    controls = controls.child(animated_controls(
        s,
        width,
        Target::Graphic(t.clone()),
        timing,
        &[("opacity", "Opacity", 0., 1., 1.)],
    ));
    if t.text.contains('\n') {
        let item = t.clone();
        controls = controls.child(slider(
            s,
            width,
            "Line gap",
            t.style.line_spacing,
            0.,
            1.,
            0.01,
            0.,
            format!("{:.0}%", 100. * t.style.line_spacing),
            move |v| {
                let mut value = item.clone();
                value.style.line_spacing = v;
                Op::Title { value }
            },
        ));
    }
    if t.duration > 1 {
        let mut menu = row()
            .w_full()
            .gap(2.)
            .items_center()
            .scroll_x()
            .child(title("Intro", 10., 500., GRAY));
        for (label, property) in [("Fade", "opacity"), ("Rise", "y"), ("Pop", "size")] {
            let mut item = t.clone();
            item.style.keys.retain(|k| k.property != property);
            let end = item.sample(property, 0);
            let start = match property {
                "opacity" => 0.,
                "y" => (end + 0.08).min(1.),
                _ => (end * 0.55).max(0.01),
            };
            let duration = (s.nle.edit.fps as u64 / 3).max(1).min(item.duration - 1);
            put_key(&mut item.style.keys, property, 0, start);
            put_key(&mut item.style.keys, property, duration, end);
            if let Some(first) = item.style.keys.iter_mut().find(|k| k.property == property) {
                first.easing = "ease".into();
            }
            menu = menu.child(
                chip(
                    &format!("intro-{label}"),
                    label,
                    false,
                    commit(Target::Graphic(item)),
                )
                .help(format!("Replace {property} keys with an eased intro")),
            );
        }
        controls = controls.child(menu);
    }
    controls
}

#[path = "decoration.rs"]
pub(super) mod decoration;
#[path = "composition.rs"]
pub(in crate::rune_studio::timeline) mod composition;
#[path = "canvas.rs"]
mod direct;
pub(super) use direct::canvas;

// Browser-rendered assets carry immutable content. Match the placement
// supported by both renderers and keep the original package hash unchanged.
pub(super) fn web_inspector(s: &Studio, width: f32, panel: El, t: &Title) -> El {
    let portrait = s.nle.ui.title.as_ref().is_some_and(|ui| ui.portrait);
    let mut views = tabs();
    for (view, label) in [(false,"Landscape"), (true,"Portrait")] {
        views = views.child(tab(&format!("web-view-{label}"), label, portrait == view, move |s| {
            if let Some(ui) = s.nle.ui.title.as_mut() { ui.portrait = view; }
        }));
    }
    let mut body = col().w_full().min_h(0.).h(0.).grow(1.).gap(5.).scroll(Default::default())
        .child(title("Web composition",12.,600.,MINT))
        .child(title(t.text.clone(),14.,600.,WHITE).wrap())
        .child(views);
    if portrait {
        body = body.child(decoration::portrait_controls(s,t,width));
    } else {
        for (name, value, min, max, default) in [
            ("Position X",t.x,0.,1.,0.5),
            ("Position Y",t.y,0.,1.,0.5),
            ("Scale",t.size,0.01,0.30,0.10),
        ] {
            let original = t.clone();
            let factor = if name == "Scale" { 1000. } else { 100. };
            body = body.child(geometry::number(s,name,name,name,value,min,max,0.0001,default,
                factor,format!("{:.2}%",factor*value),move |v| {
                    let mut value = original.clone();
                    match name {
                        "Position X" => value.x = v,
                        "Position Y" => value.y = v,
                        _ => value.size = v,
                    }
                    Op::Title { value }
                }));
        }
    }
    let original = t.clone();
    let opacity = t.style.opacity;
    panel.child(body.child(geometry::number(s,"Opacity","Opacity","Opacity",opacity,0.,1.,0.0001,
        1.,100.,format!("{:.2}%",100.*opacity),move |v| {
            let mut value = original.clone();
            value.style.opacity = v;
            Op::Title { value }
        }))
        .child(title("Opacity is shared. Edit the web package to change its content.",11.,450.,GRAY).wrap()))
        .child(button("delete-web","Delete web layer",false,titles::remove))
}
