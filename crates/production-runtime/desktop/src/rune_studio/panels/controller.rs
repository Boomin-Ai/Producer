//! Shared operator controls. A position pad is one gesture, even though it
//! drives two named uniforms and two tracks in the saved cue.
use super::*;
use producer_production_contract::{GraphPass, Set, Value};
use rune::Key;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Sample {
    Number(f64),
    Position([f64; 2]),
}

impl Sample {
    pub fn number(self) -> Option<f64> {
        match self {
            Self::Number(n) => Some(n),
            _ => None,
        }
    }
    pub fn position(self) -> Option<[f64; 2]> {
        match self {
            Self::Position(pos) => Some(pos),
            _ => None,
        }
    }
    pub fn command(self, set: &str, field: &str, finished: bool) -> RoomCommand {
        let (set, field) = (set.to_owned(), field.to_owned());
        match self {
            Self::Position([x, y]) => RoomCommand::ControllerPosition {
                set,
                field,
                x,
                y,
                preview: !finished,
            },
            Self::Number(n) if finished => RoomCommand::ControllerValue {
                set,
                field,
                value: Value::Number(n),
            },
            Self::Number(n) => RoomCommand::ControllerScrub {
                set,
                field,
                value: Value::Number(n),
            },
        }
    }

    pub fn submit(
        self,
        s: &mut Studio,
        set: &str,
        field: &str,
        origin: Self,
        finished: bool,
        cancel: bool,
    ) {
        let drag = s
            .controller_scrubs
            .entry((set.to_owned(), field.to_owned()))
            .or_insert(ControllerScrub {
                origin,
                value: origin,
                finished: false,
                submitted: None,
                reply: None,
            });
        if drag.finished {
            drag.origin = drag.value;
        }
        drag.value = if cancel { drag.origin } else { self };
        drag.finished = finished || cancel;
        poll_controller_scrubs(s);
    }
}

/// Suppress e.g. screen placement on camera-only shots. Controls shared by
/// both outputs are shown once. Fields without graph bindings remain global.
pub(super) fn graph_visibility(
    set: &Set,
    pair: &crate::model::SetLayoutPair,
) -> std::collections::BTreeMap<String, bool> {
    let mut active = std::collections::BTreeMap::new();
    for (name, graph) in &set.output_graphs {
        let Some(graph) = set.graphs.get(graph) else {
            continue;
        };
        let visible = pair.ids().contains(&name.as_str());
        for pass in &graph.passes {
            if let GraphPass::Fragment { fields, .. } = pass {
                for field in fields.iter().flatten() {
                    *active.entry(field.clone()).or_insert(false) |= visible;
                }
            }
        }
    }
    active
}

fn label_row(
    key: &str,
    label: &str,
    value: String,
    can_reset: bool,
    reset: impl Fn(&mut Studio) + 'static,
) -> El {
    let action = format!("Reset {label}");
    row()
        .w_full()
        .h(22.)
        .gap(5.)
        .items_center()
        .child(
            title(label, 12., 560., TEXT)
                .w(0.)
                .grow(1.)
                .help_when_truncated(label),
        )
        .child(title(value, 11., 550., MUTED))
        .child(
            tool(&format!("{key}/reset"), "restart", &action, false, reset)
                .size(21., 21.)
                .disabled(!can_reset)
                .opacity(if can_reset { 1. } else { 0.32 }),
        )
}

pub(super) fn slider_label(
    key: &str,
    label: &str,
    set: &str,
    field: &str,
    shown: f64,
    default: f64,
    span: f64,
) -> El {
    let (set, field) = (set.to_owned(), field.to_owned());
    let digits = if span < 0.1 {
        3
    } else if span <= 10. {
        2
    } else {
        1
    };
    label_row(
        key,
        label,
        format!("{shown:.digits$}"),
        default != shown,
        move |s| {
            Sample::Number(default).submit(s, &set, &field, Sample::Number(shown), true, false);
        },
    )
}

pub(super) fn choices(
    key: &str,
    label: &str,
    set: String,
    field: String,
    selected: usize,
    options: &[String],
    width: f32,
) -> El {
    let longest = options.iter().map(|s| s.chars().count()).max().unwrap_or(0) as f32;
    let item = (longest * 7. + 16.).clamp(55., 135.);
    let cols = (((width - 6.) / item).floor() as usize)
        .clamp(1, 4)
        .min(options.len().max(1));
    let mut group = col()
        .key(key.to_owned())
        .min_w(0.)
        .w_full()
        .gap(3.)
        .child(title(label, 12., 560., TEXT).help_when_truncated(label));
    for (row, chunk) in options.chunks(cols).enumerate() {
        let mut bar = controls::segmented_group(label).w_full();
        for (col, text) in chunk.iter().enumerate() {
            let index = row * cols + col;
            let (owner, id) = (set.clone(), field.clone());
            bar = bar.child(
                controls::segment(
                    format!("{key}/{index}"),
                    text,
                    index == selected,
                    move |s| {
                        Sample::Number(index as f64).submit(
                            s,
                            &owner,
                            &id,
                            Sample::Number(selected as f64),
                            true,
                            false,
                        );
                    },
                )
                .w(0.)
                .h(24.)
                .label(format!("{label} · {text}"))
                .help(text.clone()),
            );
        }
        group = group.child(bar);
    }
    group
}

const PAD_H: f32 = 98.;
const PAD_X: f32 = 17.;
const PAD_Y: f32 = 13.;

fn pointer(px: f32, span: f32) -> f64 {
    let raw = px.clamp(0., span);
    let anchor = (raw * 2. / span).round() * 0.5;
    if (raw - anchor * span).abs() <= 4. {
        f64::from(anchor)
    } else {
        f64::from(raw / span)
    }
}

fn at(x: f32, y: f32, marker: El) -> El {
    // Center every mark in the same usable region across all dock widths.
    row()
        .absolute(0., y * (PAD_H - 2. * PAD_Y))
        .w_full()
        .h(2. * PAD_Y)
        .px(PAD_X - 13.)
        .items_center()
        .child(el().w(0.).grow(x))
        .child(el().w(26.).h(26.).center().child(marker))
        .child(el().w(0.).grow(1. - x))
}

pub(super) fn pad(
    key: &str,
    label: &str,
    set: String,
    field: String,
    xy: [f64; 2],
    default: [f64; 2],
) -> El {
    let (owner, id) = (set.clone(), field.clone());
    let caption = label_row(
        key,
        label,
        format!("{:.0}%  {:.0}%", xy[0] * 100., xy[1] * 100.),
        xy != default,
        move |s| {
            Sample::Position(default).submit(s, &owner, &id, Sample::Position(xy), true, false);
        },
    );
    let mut plane = el()
        .key(key.to_owned())
        .role("group")
        .label(label.to_owned())
        .help("Drag freely or snap to a dot. Arrow keys nudge. Shift for larger steps.")
        .focusable(true)
        .focus_ring(2., 1., color(MINT))
        .cursor(rune::Cursor::Crosshair)
        .w_full()
        .min_w(0.)
        .h(PAD_H)
        .min_h(PAD_H)
        .radius(frame::RADIUS)
        .clip_rounded(frame::RADIUS)
        .gradient(color(theme::ROW), color(BG))
        .border(1., color(theme::TRANSPORT_BORDER));
    for y in [0., 0.5, 1.] {
        for x in [0., 0.5, 1.] {
            plane = plane.child(at(
                x,
                y,
                el().size(5., 5.).radius(2.5).fill(color(MUTED).alpha(0.75)),
            ));
        }
    }
    let marker = el()
        .key(format!("{key}/position"))
        .size(26., 17.)
        .radius(4.)
        .center()
        .border(1.3, color(MINT))
        .fill(color(MINT).alpha(0.23))
        .child(el().size(5., 5.).radius(2.5).fill(color(MINT)));
    let (owner, id) = (set.clone(), field.clone());
    plane = plane
        .child(at(xy[0] as f32, xy[1] as f32, marker))
        .on_drag(move |s: &mut Studio, d, tx| {
            // Rune only snaps Move. A direct tap and the release must land in
            // the same frame as the corresponding command as well.
            tx.instant();
            let w = (d.w - 2. * PAD_X).max(1.);
            let h = (d.h - 2. * PAD_Y).max(1.);
            let origin = s
                .controller_scrubs
                .get(&(owner.clone(), id.clone()))
                .filter(|drag| !drag.finished)
                .and_then(|drag| drag.origin.position())
                .unwrap_or(xy);
            let x = origin[0] as f32 * w;
            let y = origin[1] as f32 * h;
            if matches!(d.phase, rune::Phase::Down) {
                d.data = if (d.x - PAD_X - x).abs() <= 13. && (d.y - PAD_Y - y).abs() <= 8.5 {
                    1.
                } else {
                    0.
                };
            }
            let pos = if d.data == 1. {
                [
                    f64::from(((x + d.dx) / w).clamp(0., 1.)),
                    f64::from(((y + d.dy) / h).clamp(0., 1.)),
                ]
            } else {
                [pointer(d.x - PAD_X, w), pointer(d.y - PAD_Y, h)]
            };
            Sample::Position(pos).submit(
                s,
                &owner,
                &id,
                Sample::Position(origin),
                matches!(d.phase, rune::Phase::Up),
                d.cancelled(),
            );
        })
        .on_key_preview(move |s: &mut Studio, event, _| {
            if event.mods.cmd || event.mods.ctrl || event.mods.alt || event.mods.logo {
                return false;
            }
            let step = if event.mods.shift { 0.1 } else { 0.01 };
            let [x, y] = xy;
            let next = match event.key {
                Key::Left => [(x - step).max(0.), y],
                Key::Right => [(x + step).min(1.), y],
                Key::Up => [x, (y - step).max(0.)],
                Key::Down => [x, (y + step).min(1.)],
                _ => return false,
            };
            Sample::Position(next).submit(s, &set, &field, Sample::Position(xy), true, false);
            true
        });
    col().w_full().min_w(0.).gap(2.).child(caption).child(plane)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controller_pad_tracks_both_axes_in_narrow_and_wide_docks() {
        let root = tempfile::tempdir().unwrap();
        for width in [152., 294., 480.] {
            let studio = Studio::new(root.path().into());
            let mut rt = rune::Runtime::new(
                studio,
                |s, _| {
                    let panel = serde_json::from_value(serde_json::json!({
                    "fields":{
                        "place":{"label":"Camera","input":{"kind":"position","vertical":"top","default":1.}},
                        "top":{"label":"Top","input":{"kind":"slider","min":0,"max":1,"default":1.}},
                        "size":{"label":"Size","input":{"kind":"slider","min":0.1,"max":0.5,"default":0.35}},
                        "theme":{"label":"Theme","input":{"kind":"choice","options":["Day","Dusk","Night"],"default":0}}
                    },
                    "sections":[{"id":"camera","label":"Position","controls":["place","top","size","theme"]}]
                })).unwrap();
                    authored_controls(s, "demo", &panel, None)
                },
                (width, 420.),
                rune::Env::default(),
            );
            rune::render::cpu_boot::attach_text(&mut rt.text.atlas);
            rt.frame(0.);
            rt.settle_all();
            rt.frame(0.);
            let pad = "controller/demo/fields/place";
            let icon = format!("{pad}/position");
            assert!(rt.find("controller/demo/fields/top").is_none());
            let (cx, cy) = rt.find(pad).unwrap();
            let (x0, y0) = rt.find(&icon).unwrap();
            assert!(x0 > cx && y0 > cy && x0 < width);
            rt.pointer_down(cx, cy);
            rt.frame(0.02);
            let (x1, y1) = rt.find(&icon).unwrap();
            let key = ("demo".to_owned(), "place".to_owned());
            assert_eq!(rt.state.controller_scrubs[&key].value.position(), Some([0.5, 0.5]));
            assert!(
                (x1 - cx).abs() < 1.1 && (y1 - cy).abs() < 1.1,
                "width {width} expected ({cx}, {cy}), got ({x1}, {y1})"
            );
            rt.pointer_move(0., 0.);
            rt.pointer_up(0., 0.);
            rt.frame(0.02);
            let drag = &rt.state.controller_scrubs[&key];
            assert!(drag.finished && drag.value == Sample::Position([0., 0.]));
            assert!(matches!(
                drag.value.command("demo", "place", true),
                RoomCommand::ControllerPosition {
                    x: 0.,
                    y: 0.,
                    preview: false,
                    ..
                }
            ));
            let (x, y) = rt.find("controller/demo/fields/theme/2").unwrap();
            assert!(x > 0. && x < width && y > cy && y < 420.);
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(0.02);
            let clicked = &rt.state.controller_scrubs[&("demo".to_owned(), "theme".to_owned())];
            assert!(clicked.finished && clicked.value == Sample::Number(2.));
            let (x, y) = rt.find(&format!("{pad}/reset")).unwrap();
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(0.02);
            assert!(rt.state.controller_scrubs[&key].value == Sample::Position([1., 1.]));
        }
    }
}
