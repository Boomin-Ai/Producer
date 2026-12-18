// Clip geometry and fades. Keep the inspector's normal private gesture and
// transaction path, including when a parameter has a key at the playhead.
use super::*;

#[derive(PartialEq, Clone)]
struct Binding {
    clip: Option<String>,
    graphic: Option<(String, Option<String>, bool)>,
    label: &'static str,
    revision: u64,
    frame: u64,
    portrait: bool,
    timeline: String,
}

#[derive(Default)]
pub(in crate::rune_studio::timeline) struct Entry {
    binding: Option<Binding>,
    text: TextEdit,
}

pub(super) fn pair(a: El, b: El) -> El {
    row()
        .w_full()
        .items_center()
        .gap(6.)
        .child(col().w(0.).min_w(0.).grow(1.).child(a))
        .child(col().w(0.).min_w(0.).grow(1.).child(b))
}

fn parse(text: &str, factor: f64, lo: f64, hi: f64, step: f64) -> Option<f64> {
    let raw = text
        .trim()
        .trim_end_matches(['%', '°', 's'])
        .trim()
        .replace(',', ".")
        .parse::<f64>()
        .ok()?
        / factor;
    if !raw.is_finite() || raw < lo - 1e-9 || raw > hi + 1e-9 {
        return None;
    }
    Some(((raw / step).round() * step).clamp(lo, hi))
}

fn graphic_binding(s: &Studio) -> Option<(String, Option<String>, bool)> {
    let t = titles::selected(s)?;
    let ui = s.nle.ui.title.as_ref()?;
    Some((t.id.clone(), ui.motion.layer.clone(), ui.portrait))
}

fn commit(s: &mut Studio, key: &Binding, value: f64, old: f64, op: Op) {
    let graphic = graphic_binding(s);
    let n = &mut s.nle;
    if n.ui.number.binding.as_ref() != Some(key) {
        return;
    }
    n.ui.number.binding = None;
    if n.edit.revision == key.revision
        && n.timeline_id() == key.timeline
        && n.selected == key.clip
        && graphic == key.graphic
        && (key.clip.is_some() || graphic.is_some())
        && n.position == key.frame
        && n.ui.portrait == key.portrait
        && n.reviewed().is_none()
        && (old - value).abs() > 1e-9
    {
        n.apply(vec![op]);
    }
}

pub(super) fn number(
    s: &Studio,
    name: &'static str,
    label: &'static str,
    caption: &'static str,
    current: f64,
    min: f64,
    max: f64,
    step: f64,
    default: f64,
    factor: f64,
    display: String,
    op: impl Fn(f64) -> Op + Clone + 'static,
) -> El {
    let revision = s.nle.edit.revision;
    let binding = Binding {
        clip: s.nle.selected.clone(),
        graphic: graphic_binding(s),
        label: name,
        revision,
        frame: s.nle.position,
        portrait: s.nle.ui.portrait,
        timeline: s.nle.timeline_id().to_owned(),
    };
    let edit = &s.nle.ui.number;
    let editor = format!("type-{name}");
    let help = format!("Enter {label} · {:.2} to {:.2}", min * factor, max * factor);
    let field = if edit.binding.as_ref() == Some(&binding) {
        let valid = parse(&edit.text.text, factor, min, max, step);
        let cancel = binding.clone();
        let save = op.clone();
        text_input(&edit.text, TextStyle::new(11., 550.))
            .key(editor)
            .label(label)
            .help(help)
            .px(3.)
            .color(color(WHITE))
            .fill(color(BG))
            .radius(4.)
            .border(1., color(if valid.is_some() { MINT } else { 0xe57a56 }))
            .on_edit(|s: &mut Studio| &mut s.nle.ui.number.text)
            .on_key_preview(|s: &mut Studio, event, _| {
                if event.key != rune::Key::Escape {
                    return false;
                }
                s.nle.ui.number.binding = None;
                true
            })
            .on_submit(move |s: &mut Studio, _| {
                if let Some(value) = parse(&s.nle.ui.number.text.text, factor, min, max, step) {
                    commit(s, &binding, value, current, save(value));
                }
            })
            .on_focus_change(move |s: &mut Studio, focused, _| {
                if !focused && s.nle.ui.number.binding.as_ref() == Some(&cancel) {
                    s.nle.ui.number.binding = None;
                }
            })
    } else {
        el().key(format!("number-{name}"))
            .role("button")
            .focusable(true)
            .label(format!("{label} {display}"))
            .help(help)
            .hover_fill(color(theme::GRIP_HOVER))
            .radius(4.)
            .center()
            .child(title(display, 11., 600., WHITE))
            .on_press_tx(move |s: &mut Studio, tx| {
                let raw = format!("{:.4}", current * factor);
                let mut text = TextEdit::new(raw.trim_end_matches('0').trim_end_matches('.'));
                text.set_selection(0, text.text.len());
                s.nle.ui.number = Entry {
                    binding: Some(binding.clone()),
                    text,
                };
                tx.focus(&editor, false);
            })
    };
    let reset = op.clone();
    let set = op.clone();
    let by_step = op.clone();
    let moved = (current - default).abs() > 1e-7;
    // Keep the small title-size range as responsive as the old slider.
    let span = if name == "Size" && max <= 0.30 { 200. } else { 320. };
    let drag = el()
        .key(format!("adjust-{name}"))
        .role("slider")
        .label(label)
        .focusable(true)
        .help(format!("Drag to adjust {label} · Double-click to reset"))
        .range_value(current, min, max)
        .range_step(step)
        .cursor(Cursor::ResizeEw)
        .h(26.)
        .grow(1.)
        .min_w(17.)
        .w(0.)
        .px(5.)
        .items_center()
        .justify_center()
        .child(title(caption, 11., 600., if moved { MINT } else { GRAY }).w_full())
        .on_drag(move |s: &mut Studio, d, _| {
            if d.phase == Phase::Down {
                d.data = current as f32;
                s.nle.ui.revision = Some(revision);
                return;
            }
            let start = d.data as f64;
            let px = d.dx as f64 - d.dy as f64 * 0.2;
            let v = start + px * ((max - min) / span).max(step);
            let value = if reset_click(d) {
                default
            } else {
                ((v / step).round() * step).clamp(min, max)
            };
            if d.phase == Phase::Up
                && ((value - start).abs() < 1e-6 || (!reset_click(d) && d.dx == 0. && d.dy == 0.))
            {
                s.nle.ui.revision = None;
                if s.nle.ui.changing.take().is_some() {
                    s.nle.preview(None);
                }
                return;
            }
            adjust(s, d, revision, op(value));
        })
        .on_step(move |s: &mut Studio, d, _| {
            s.nle
                .apply(vec![by_step((current + d as f64 * step).clamp(min, max))])
        })
        .on_set_value(move |s: &mut Studio, v, _| {
            if v.is_finite() {
                s.nle.apply(vec![set(v.clamp(min, max))]);
            }
        });
    row()
        .w_full()
        .items_center()
        .h(27.)
        .radius(5.)
        .fill(color(SURFACE))
        .child(drag)
        .child(field.size(55., 24.))
        .child(
            el().key(format!("reset-{name}"))
                .role("button")
                .focusable(true)
                .label(format!("Reset {label}"))
                .help(format!("Reset {label}"))
                .size(18., 23.)
                .center()
                .radius(4.)
                .hover_fill(color(theme::GRIP_HOVER))
                .child(glyph("restart", 12., if moved { WHITE } else { GRAY }))
                .on_press(move |s: &mut Studio| s.nle.apply(vec![reset(default)])),
        )
        .disabled(min >= max)
}

// Accumulate the shortest arc across twelve o'clock. The center has no
// stable angle, so pressing there starts a horizontal fine adjustment.
fn arc(a: f32, b: f32) -> f32 {
    (b - a + 180.).rem_euclid(360.) - 180.
}
pub(super) fn dial(s: &Studio, current: f64, op: impl Fn(f64) -> Op + Clone + 'static) -> El {
    let revision = s.nle.edit.revision;
    let mut ring = el()
        .key("rotation-ring")
        .size(50., 50.)
        .radius(25.)
        .fill(color(SURFACE))
        .border(1., color(LINE))
        .cursor(Cursor::ResizeEw)
        .help("Turn to rotate · Double-click for 0°");
    for i in 0..24 {
        let a = (i as f32 * 15.).to_radians();
        let r = if i % 6 == 0 { 1.5 } else { 0.8 };
        ring = ring.child(
            el().absolute(24. + 20. * a.sin() - r, 24. - 20. * a.cos() - r)
                .size(2. * r, 2. * r)
                .radius(r)
                .fill(color(if i % 6 == 0 { WHITE } else { GRAY })),
        );
    }
    let a = (current as f32).to_radians();
    ring.child(
        el().absolute(9., 9.)
            .size(30., 30.)
            .radius(15.)
            .fill(color(theme::TOOL_SELECTED)),
    )
    .child(
        el().absolute(21. + 10. * a.sin(), 21. - 10. * a.cos())
            .size(6., 6.)
            .radius(3.)
            .fill(color(MINT)),
    )
    .on_drag(move |s: &mut Studio, d, _| {
        let radius = (d.start_x - 25.).hypot(d.start_y - 25.);
        let angle = (d.x - 25.).atan2(25. - d.y).to_degrees();
        if d.phase == Phase::Down {
            d.data = if radius < 6. {
                current as f32
            } else {
                angle - current as f32
            };
            s.nle.ui.revision = Some(revision);
            return;
        }
        let mut next = if radius < 6. {
            d.data + d.dx
        } else {
            let old = current as f32;
            old + arc(old, angle - d.data)
        };
        if reset_click(d) {
            next = 0.;
        }
        if d.phase == Phase::Up && s.nle.ui.changing.is_none() && !reset_click(d) {
            s.nle.ui.revision = None;
            return;
        }
        adjust(s, d, revision, op(next.round().clamp(-360., 360.) as f64));
    })
}

#[test]
fn units_ranges_and_dial_wrap() {
    assert_eq!(parse("12,4%", 100., 0., 1., 0.001), Some(0.124));
    assert_eq!(parse("0.5s", 1. / 30., 0., 60., 1.), Some(15.));
    for text in ["", "NaN", "inf", "101%", "-1"] {
        assert_eq!(parse(text, 100., 0., 1., 0.001), None);
    }
    assert_eq!(arc(178., -179.), 3.);
    assert_eq!(arc(-179., 178.), -3.);
}
