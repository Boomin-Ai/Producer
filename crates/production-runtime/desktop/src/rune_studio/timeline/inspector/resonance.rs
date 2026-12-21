//! The set controls share the live source Inspector and its fold/view settings.
use super::*;
mod world;
use serde_json::Value;

fn change(key: &'static str, value: f64) -> RoomCommand {
    RoomCommand::Resonance { key: key.into(), value }
}

fn presets(width: f32, values: &Value, key: &'static str, labels: [&str; 4]) -> El {
    let selected = values[key].as_f64().unwrap_or_default() as usize;
    let mut group = col().w_full().gap(4.);
    let mut line = row().w_full().gap(4.);
    for (i, label) in labels.into_iter().enumerate() {
        if i == 2 && width < 250. {
            group = group.child(line);
            line = row().w_full().gap(4.);
        }
        let active = i == selected;
        let mut choice = row()
            .key(format!("resonance-{key}-{i}"))
            .role("button")
            .label(format!("{key} · {label}"))
            .focusable(true)
            .checked(active)
            .focus_ring(2., 2., color(theme::SLIDER_VALUE))
            .w(0.)
            .grow(1.)
            .min_w(0.)
            .h(28.)
            .center()
            .gap(4.)
            .radius(panel_frame::CONTROL)
            .fill(color(if active { theme::TRACK_SELECTED } else { SURFACE }))
            .border(1., color(if active { MINT } else { LINE }))
            .hover_fill(color(theme::GRIP_HOVER))
            .press_fill(color(theme::ROW))
            .on_press(move |s: &mut Studio| s.send(change(key, i as f64)));
        if key == "palette" {
            let (shine, base) =
                [(0xffe6a8, 0xbb752b), (0xfffdf2, 0x9db2ce), (0xff9e9b, 0xb21a45), (0xe0c8ff, 0x7851c1)]
                    [i];
            choice = choice.child(el().size(10., 10.).radius(5.).gradient(color(shine), color(base)));
        }
        line = line.child(choice.child(title(label, 11., if active { 650. } else { 500. }, TEXT)));
    }
    group.child(line)
}

pub(super) fn controls(s: &Studio, values: &Value, width: f32) -> El {
    let columns = if width >= 740. {
        3
    } else if width >= 500. {
        2
    } else {
        1
    };
    let w = width / columns as f32;
    let slider = |key: &'static str, label: &'static str, min: f64, max: f64, default: f64| {
        let current = values[key].as_f64().unwrap_or(default);
        let value =
            s.source_tools.resonance_drag.filter(|(id, _)| *id == key).map_or(current, |(_, v)| v);
        let display = if matches!(key, "roughness" | "depth") {
            format!("{:.0}%", value * 100.)
        } else {
            format!("{value:.2}×")
        };
        control(w - 6., label, value, min, max, 0.01, default, display, move |s, drag, next| {
            // Keep the readout responsive without writing the project on each pointer move.
            s.source_tools.resonance_drag = None;
            if let Some(d) = drag {
                if d.cancelled() {
                    return;
                }
                if d.phase != Phase::Up {
                    s.source_tools.resonance_drag = Some((key, next));
                    return;
                }
            }
            if source_tools::resonance_values(s).is_some() {
                s.send(change(key, next));
            }
        })
    };
    let pulse = || {
        command("resonance-trigger", "Pulse light", false, change("trigger", 1.))
            .help("Trigger one light pulse on Program")
            .px(6.)
            .h(25.)
    };
    let layers = values["world"]["layers"].as_array().filter(|l| !l.is_empty());
    let name = if layers.is_some() { "World" } else { "Resonance" };
    let mut header =
        row().w_full().gap(5.).items_center().child(title(name, 15., 650., TEXT).w(0.).grow(1.));
    if width >= 238. {
        header = header.child(pulse());
    }
    header = header.child(
        chip("resonance-reset", "Reset", false, |s| s.send(change("reset", 1.)))
            .help(if layers.is_some() {
                "Reset stage settings and keep all layers"
            } else {
                "Restore all Resonance defaults"
            })
            .label("Reset stage"),
    );

    let stack = || col().min_w(0.).gap(4.).w(0.).grow(1.);
    let body = || col().w_full().gap(2.);
    let surface = live::section(s, stack(), 3, "Surface & light", || {
        let finish = if layers.is_some() {
            body()
        } else {
            body().child(presets(w, values, "palette", ["Brass", "Pearl", "Ruby", "Violet"]))
        };
        finish
            .child(slider("roughness", "Roughness", 0.05, 1., 0.28))
            .child(slider("reflection", "Reflection", 0., 1.5, 1.))
            .child(slider("light", "Light", 0.2, 2., 1.))
            .child(slider("haze", "Haze", 0., 2., 1.))
    });
    let movement = |list| {
        live::section(s, list, 4, "Camera & motion", || {
            let camera = if let Some(path) = values["world"]["path"].as_array() {
                let duration = path.last().and_then(|key| key["time"].as_f64()).unwrap_or_default();
                body().child(title(format!("Path · {} keys · {duration:.1}s", path.len()), 11., 550., MINT))
            } else {
                body().child(presets(w, values, "camera", ["Drift", "Push", "Orbit", "Still"]))
                    .child(slider("depth", "Depth", 0., 1., 0.65))
            };
            camera
                .child(slider("motion", "Motion", 0., 2., 1.))
                .child(slider("speed", "Speed", 0.1, 2., 1.))
        })
    };
    let response = |list| {
        live::section(s, list, 5, "Response", || {
            let level = s.live.as_ref().map_or(0., |l| l.snapshot.motion_response.clamp(0., 1.));
            let meter = row()
                .w_full()
                .h(20.)
                .items_center()
                .gap(8.)
                .child(title("Mic", 11., 550., MUTED))
                .child(
                    row()
                        .w(0.)
                        .grow(1.)
                        .h(4.)
                        .radius(2.)
                        .fill(color(theme::SLIDER_RAIL))
                        .child(el().w_frac(level).h_full().radius(2.).fill(color(MINT))),
                );
            body()
                .child(meter)
                .child(slider("voice", "Voice", 0., 3., 1.))
                .child(slider("bass", "Bass", 0., 3., 1.))
                .child(slider("music", "Music", 0., 3., 1.))
                .child(slider("event", "Pulse", 0., 2., 1.))
        })
    };
    let split = || row().w_full().gap(12.);
    let content = match columns {
        3 => split().child(surface).child(movement(stack())).child(response(stack())),
        2 => split().child(surface).child(response(movement(stack()))),
        _ => response(movement(surface)).w_full(),
    };
    let mut list = col()
        .key("resonance-inspector")
        .role("group")
        .label(name)
        .w_full()
        .min_h(0.)
        .h(0.)
        .grow(1.)
        .gap(6.)
        .child(header);
    if width < 238. {
        list = list.child(pulse().w_full());
    }
    if let Some(layers) = layers {
        let selected = s.source_tools.world_layer.filter(|i| *i < layers.len());
        list = list.child(world::selector(layers, selected, width));
        if let Some(i) = selected {
            return list.child(world::editor(s, &layers[i], i, width)).scroll(Default::default());
        }
    }
    list.child(content).scroll(Default::default())
}
