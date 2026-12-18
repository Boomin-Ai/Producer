//! Title backplates and per-output placement are ordinary title revisions.
//! Inspector and direct manipulation share the same portrait projection.
use super::*;
use producer_production_contract::editorial::{TitlePlacement, TitlePlate};

pub(super) fn placement(t: &Title) -> TitlePlacement {
    t.style.portrait.unwrap_or(TitlePlacement {
        x: t.x,
        y: t.y,
        size: t.size,
    })
}

pub(super) fn portrait_controls(s: &Studio, t: &Title, width: f32) -> El {
    let base = placement(t);
    let mut controls = col().w_full().gap(3.);
    for (label, value, min, max, default) in [
        ("Size", base.size, 0.01, 0.30, t.size),
        ("Horizontal", base.x, 0., 1., t.x),
        ("Vertical", base.y, 0., 1., t.y),
    ] {
        let original = t.clone();
        let web_scale = label == "Size" && t.style.motion.as_ref().is_some_and(|scene|scene.design=="web");
        let scale = if web_scale { 1000. } else { 100. };
        controls = controls.child(geometry::number(
            s,
            label,
            label,
            if web_scale { "Scale" } else if width < 200. { match label { "Horizontal" => "X", "Vertical" => "Y", _ => label } } else { label },
            value,
            min,
            max,
            0.0001,
            default,
            scale,
            format!("{:.2}%", value * scale),
            move |v| {
                let mut value = original.clone();
                let mut p = placement(&value);
                match label {
                    "Size" => p.size = v,
                    "Horizontal" => p.x = v,
                    _ => p.y = v,
                }
                value.style.portrait = Some(p);
                Op::Title { value }
            },
        ));
    }
    let mut reset = t.clone();
    reset.style.portrait = None;
    controls.child(
        chip(
            "title-link",
            if t.style.portrait.is_some() {
                "Link to landscape"
            } else {
                "Linked to landscape"
            },
            false,
            commit(Target::Graphic(reset)),
        )
        .disabled(t.style.portrait.is_none())
        .help("Restore landscape placement. Both views share motion keyframes."),
    )
}

fn swatches(t: &Title, accent: bool) -> El {
    let mut row = row().w_full().scroll_x().items_center().gap(5.);
    let field = if accent { "accent" } else { "fill" };
    for (label, rgb) in [
        ("Ink", 0x101a2e),
        ("Black", 0x101010),
        ("Paper", 0xffffff),
        ("Mint", 0x76e0c2),
        ("Gold", 0xffdc46),
        ("Blue", 0x6fbcff),
        ("Red", 0xf05955),
    ] {
        let mut next = t.clone();
        let plate = next.style.plate.as_mut().unwrap();
        let channel = if accent {
            &mut plate.accent
        } else {
            &mut plate.fill
        };
        let hex = format!("#{rgb:06X}");
        let current = channel.eq_ignore_ascii_case(&hex);
        *channel = hex;
        let swatch = el().size(17., 17.).radius(8.5).fill(color(rgb));
        row = row.child(
            el().key(format!("plate-{field}-{label}"))
                .role("button")
                .focusable(true)
                .label(format!("Plate {field} · {label}"))
                .help(label)
                .size(23., 23.)
                .center()
                .radius(11.5)
                .border(1.5, color(if current { WHITE } else { LINE }))
                .child(swatch)
                .on_press(commit(Target::Graphic(next))),
        );
    }
    row
}

pub(in crate::rune_studio::timeline::inspector) fn plate_panel(
    s: &Studio,
    t: &Title,
    width: f32,
) -> El {
    let mut next = t.clone();
    next.style.plate = t.style.plate.is_none().then(TitlePlate::default);
    let has_plate = t.style.plate.is_some();
    let mut body = col()
        .key("plate-controls")
        .w_full()
        .h(0.)
        .min_h(0.)
        .grow(1.)
        .scroll(Default::default())
        .gap(7.)
        .child(
            chip(
                "toggle-plate",
                if has_plate {
                    "Remove plate"
                } else {
                    "Add plate"
                },
                has_plate,
                commit(Target::Graphic(next)),
            )
            .fill(color(PANEL)),
        );
    let Some(plate) = &t.style.plate else {
        return body.child(
            title(
                "Add a color block and accent stripe behind this text.",
                12.,
                450.,
                GRAY,
            )
            .wrap(),
        );
    };
    let mut designs = row().w_full().gap(4.).flex_wrap();
    for name in
        std::iter::once("Plain").chain(crate::render_graph::overlay::DESIGNS.map(|(name, _)| name))
    {
        let preset = crate::render_graph::overlay::preset(name);
        let graph = preset.as_ref().and_then(|p| p.graph.clone());
        let current = plate.graph.as_ref().map(|g| g.design) == graph.as_ref().map(|g| g.design);
        let mut next = t.clone();
        let style = next.style.plate.as_mut().unwrap();
        style.graph = graph;
        if let (Some(old), Some(new)) = (&plate.graph, &mut style.graph) {
            new.layers.clone_from(&old.layers);
            new.still = old.still;
        }
        if let Some(preset) = preset {
            style.fill = preset.fill;
            style.accent = preset.accent;
        }
        designs = designs.child(
            chip(
                &format!("design-{name}"),
                name,
                current,
                commit(Target::Graphic(next)),
            )
            .disabled(current),
        );
    }
    body = body.child(title("DESIGN", 10., 600., GRAY)).child(designs);
    use producer_production_contract::editorial::OverlayDesign;
    if let Some(g) = plate
        .graph
        .as_ref()
        .filter(|g| matches!(g.design, OverlayDesign::Orbit | OverlayDesign::Aerie))
    {
        let mut next = t.clone();
        next.style
            .plate
            .as_mut()
            .unwrap()
            .graph
            .as_mut()
            .unwrap()
            .still = !g.still;
        body = body.child(chip(
            "dial-motion",
            "Animate dial",
            !g.still,
            commit(Target::Graphic(next)),
        ));
    }
    body = body
        .child(title("FILL", 10., 600., GRAY))
        .child(swatches(t, false))
        .child(title("ACCENT", 10., 600., GRAY))
        .child(swatches(t, true));
    let defaults = TitlePlate::default();
    for (label, current, min, default) in [
        ("Width", plate.width, 0.05, defaults.width),
        ("Height", plate.height, 0.02, defaults.height),
        ("Opacity", plate.opacity, 0., defaults.opacity),
    ] {
        let original = t.clone();
        body = body.child(slider(
            s,
            width,
            label,
            current,
            min,
            1.,
            0.005,
            default,
            format!("{:.1}%", 100. * current),
            move |v| {
                let mut value = original.clone();
                let p = value.style.plate.as_mut().unwrap();
                match label {
                    "Width" => p.width = v,
                    "Height" => p.height = v,
                    _ => p.opacity = v,
                }
                Op::Title { value }
            },
        ));
    }
    body.child(
        title(
            "The plate follows the text. Change placement under Text.",
            11.,
            450.,
            GRAY,
        )
        .wrap(),
    )
}
