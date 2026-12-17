//! A cut selects the incoming picture by ID. A transition is a property
//! of that cut. It never becomes an extra clip, track or source.
use super::*;
use producer_production_contract::editorial::{
    CutHandles, TransitionAlignment as Align, TransitionCurve, WipeDirection,
};

pub(in crate::rune_studio::timeline) fn nearest_cut(
    edit: &Edit,
    lane: i32,
    at: u64,
    tolerance: u64,
) -> Option<&Clip> {
    if lane <= 0 || edit.audio_lane(lane) || edit.lane(lane).locked {
        return None;
    }
    edit.clips
        .iter()
        .filter(|c| {
            c.lane == lane
                && (c.start.abs_diff(at) <= tolerance
                    || c.transition
                        .as_ref()
                        .is_some_and(|t| t.range(c.start).contains(&at)))
        })
        .filter(|c| edit.cut_handles(c).is_some())
        .min_by_key(|c| c.start.abs_diff(at))
}

fn default_length(fps: u32, max: u64) -> u64 {
    (u64::from(fps) / 2).max(1).min(max)
}

fn recipe(edit: &Edit, c: &Clip, name: &str) -> Option<Transition> {
    let kind = Transition::kind_for(name)?;
    let h = edit.cut_handles(c)?;
    let ideal = default_length(edit.fps, u64::MAX);
    let preferred = c
        .transition
        .as_ref()
        .map(|t| t.alignment)
        .unwrap_or(Align::Center);
    let alignment = [preferred, Align::Center, Align::Start, Align::End]
        .into_iter()
        .find(|a| h.limit(*a) >= ideal)
        .unwrap_or_else(|| {
            if h.before > h.after {
                Align::End
            } else {
                Align::Start
            }
        });
    let mut t = c.transition.clone().unwrap_or_else(|| Transition {
        alignment,
        frames: default_length(edit.fps, h.limit(alignment)),
        ..Default::default()
    });
    t.kind = kind.into();
    if !t.directional() {
        t.direction = Default::default();
    }
    (t.frames > 0).then_some(t)
}

pub(in crate::rune_studio::timeline) fn cut_range(
    edit: &Edit,
    c: &Clip,
    name: &str,
) -> Option<(u64, u64)> {
    let range = recipe(edit, c, name)?.range(c.start);
    Some((range.start, range.end))
}

pub(in crate::rune_studio::timeline) fn select_cut(s: &mut Studio, id: &str) {
    tracks::groups::clear(s);
    s.nle.ui.cut_menu = None;
    let n = &mut s.nle;
    if n.reviewed().is_some() {
        return;
    }
    let Some(c) = n
        .edit
        .clips
        .iter()
        .find(|c| c.id == id && n.edit.cut_handles(c).is_some())
    else {
        return;
    };
    let at = c
        .transition
        .as_ref()
        .map_or(c.start, |t| t.range(c.start).start + t.frames / 2);
    n.end_source();
    n.ui.title = None;
    n.ui.transition = Some(id.to_owned());
    n.ui.crop_handles = false;
    n.ui.motion_handles = false;
    n.selected = Some(id.to_owned());
    n.seek(at);
    titles::show_inspector(s);
}

pub(super) fn apply(s: &mut Studio, name: &str) {
    let Some(c) = selected(s).filter(|c| c.lane > 0) else {
        s.nle.status = "Select a cut or the incoming video clip first.".into();
        return;
    };
    if s.nle.edit.cut_handles(c).is_none() {
        s.nle.status = "Move two clips together on the same video track.".into();
        return;
    }
    let Some(value) = recipe(&s.nle.edit, c, name) else {
        s.nle.status =
            "Trim the outgoing end or incoming start to leave frames for a transition.".into();
        return;
    };
    let id = c.id.clone();
    if c.transition.as_ref() != Some(&value) {
        let rev = s.nle.edit.revision;
        s.nle.apply(vec![Op::Transition {
            id: id.clone(),
            value: Some(value),
        }]);
        if s.nle.edit.revision == rev {
            return;
        }
    }
    select_cut(s, &id);
}

pub(in crate::rune_studio::timeline) fn remove_transition(s: &mut Studio) -> bool {
    let Some(c) = selected(s).filter(|c| s.nle.ui.transition.as_ref() == Some(&c.id)) else {
        return false;
    };
    if c.transition.is_some() {
        let id = c.id.clone();
        let rev = s.nle.edit.revision;
        s.nle.apply(vec![Op::Transition { id, value: None }]);
        if s.nle.edit.revision == rev {
            return true;
        }
    }
    s.nle.ui.transition = None;
    true
}

fn types(s: &Studio, c: &Clip, t: Option<&Transition>, width: f32) -> El {
    let w = ((width - 40.) / 3.).clamp(22., 92.);
    let h = (w * 0.54).clamp(18., 40.);
    let mut rows = col().w_full().gap(4.);
    for group in Transition::KINDS.chunks(3) {
        let mut line = row().w_full().gap(3.);
        for &name in group {
            let kind = Transition::kind_for(name).unwrap();
            let active = t.is_some_and(|t| t.kind == kind);
            let enabled = recipe(&s.nle.edit, c, name).is_some();
            let hint = if enabled {
                format!("Apply {name} at this cut")
            } else {
                format!("{name} needs more footage around this cut")
            };
            line = line.child(
                col()
                    .key(format!("fx-{kind}"))
                    .w(0.)
                    .grow(1.)
                    .items_center()
                    .padding(3.)
                    .gap(2.)
                    .radius(6.)
                    .role("button")
                    .focusable(true)
                    .label(name)
                    .help(hint)
                    .fill(color(if active { theme::TOOL_SELECTED } else { PANEL }))
                    .hover_fill(color(theme::ROW))
                    .border(1., color(if active { MINT } else { LINE }))
                    .child(library::transition_swatch(s, name, w, h))
                    .child(title(name, 10., 600., if active { MINT } else { TEXT }).max_w(w + 4.))
                    .on_press(move |s: &mut Studio| apply(s, name))
                    .disabled(!enabled),
            );
        }
        for _ in group.len()..3 {
            line = line.child(el().grow(1.).w(0.));
        }
        rows = rows.child(line);
    }
    rows
}

fn properties(s: &Studio, width: f32, c: &Clip, t: &Transition, h: CutHandles) -> El {
    let fps = s.nle.edit.fps;
    let mut body = col().w_full().gap(6.);
    let apply = |value: Transition| {
        let id = c.id.clone();
        move |s: &mut Studio| {
            let rev = s.nle.edit.revision;
            s.nle.apply(vec![Op::Transition {
                id: id.clone(),
                value: Some(value.clone()),
            }]);
            if s.nle.edit.revision != rev {
                select_cut(s, &id);
            }
        }
    };
    let range = t.range(c.start);
    body = body
        .child(title(
            format!(
                "{} – {}",
                timecode(range.start, fps),
                timecode(range.end, fps)
            ),
            12.,
            550.,
            WHITE,
        ))
        .child(title(
            format!(
                "{} frames · {:.3} s",
                t.frames,
                t.frames as f64 / f64::from(fps)
            ),
            11.,
            500.,
            GRAY,
        ));
    let mut align = tabs();
    for (label, alignment) in [
        ("Start", Align::Start),
        ("Center", Align::Center),
        ("End", Align::End),
    ] {
        let limit = h.limit(alignment);
        let frames = t.frames.min(limit);
        let mut button = tab(
            &format!("align-{label}"),
            label,
            t.alignment == alignment,
            apply(Transition {
                alignment,
                frames,
                ..t.clone()
            }),
        )
        .disabled(limit == 0);
        button = button.help(if limit == 0 {
            "Insufficient source frames".to_string()
        } else if frames < t.frames {
            format!("{label} at cut · shortens to {frames} frames")
        } else {
            format!("{label} at cut")
        });
        align = align.child(button);
    }
    let max = h.limit(t.alignment);
    let (id, recipe) = (c.id.clone(), t.clone());
    let precise = row()
        .w_full()
        .gap(5.)
        .child(
            chip(
                "transition-shorter",
                "− 1f",
                false,
                apply(Transition {
                    frames: t.frames.saturating_sub(1),
                    ..t.clone()
                }),
            )
            .disabled(t.frames <= 1),
        )
        .child(
            chip(
                "transition-longer",
                "+ 1f",
                false,
                apply(Transition {
                    frames: t.frames + 1,
                    ..t.clone()
                }),
            )
            .disabled(t.frames >= max),
        );
    body = body
        .child(title("ALIGN TO CUT", 10., 600., GRAY))
        .child(align)
        .child(slider(
            s,
            width,
            "Frames",
            t.frames as f64,
            1.,
            max.min(u64::from(fps) * 5).max(t.frames) as f64,
            1.,
            default_length(fps, max) as f64,
            t.frames.to_string(),
            move |v| Op::Transition {
                id: id.clone(),
                value: Some(Transition {
                    frames: v as u64,
                    ..recipe.clone()
                }),
            },
        ))
        .child(precise)
        .child(
            title(
                format!("Available · {}f before · {}f after", h.before, h.after),
                11.,
                450.,
                GRAY,
            )
            .wrap(),
        );
    if t.directional() {
        let mut directions = row()
            .w_full()
            .gap(3.)
            .scroll_x()
            .items_center()
            .child(title("Direction", 11., 500., GRAY));
        for (label, direction) in [
            ("→", WipeDirection::Right),
            ("←", WipeDirection::Left),
            ("↓", WipeDirection::Down),
            ("↑", WipeDirection::Up),
        ] {
            directions = directions.child(
                chip(
                    &format!("wipe-{direction:?}"),
                    label,
                    t.direction == direction,
                    apply(Transition {
                        direction,
                        ..t.clone()
                    }),
                )
                .help(format!("{} {direction:?}", t.kind)),
            );
        }
        body = body.child(directions);
    }
    let mut curves = row()
        .w_full()
        .gap(3.)
        .scroll_x()
        .items_center()
        .child(title("Curve", 11., 500., GRAY));
    for (label, curve) in [
        ("Linear", TransitionCurve::Linear),
        ("Ease", TransitionCurve::Ease),
    ] {
        curves = curves.child(chip(
            &format!("transition-{label}"),
            label,
            t.curve == curve,
            apply(Transition { curve, ..t.clone() }),
        ));
    }
    let available = s.nle.edit.audio_crossfade_available(c);
    let label = if t.audio_crossfade {
        "Audio crossfade · On"
    } else {
        "Audio crossfade · Off"
    };
    let body = body.child(curves).child(
        chip(
            "transition-audio",
            label,
            t.audio_crossfade,
            apply(Transition {
                audio_crossfade: !t.audio_crossfade,
                ..t.clone()
            }),
        )
        .fill(color(if t.audio_crossfade {
            theme::TOOL_SELECTED
        } else {
            PANEL
        }))
        .disabled(!available)
        .help(if available {
            "Blend sound across this transition. Turn off to restore the original fades."
        } else {
            "Audio crossfade needs sound on both clips"
        }),
    );
    if available && t.audio_crossfade {
        body.child(audio::crossfade(s, c))
    } else {
        body
    }
}

pub(super) fn panel(s: &Studio, width: f32, panel: El, c: &Clip, h: CutHandles) -> El {
    let t = c.transition.as_ref();
    let locked = s.nle.edit.lane(c.lane).locked;
    let mut body = col()
        .w_full()
        .min_h(0.)
        .h(0.)
        .grow(1.)
        .gap(8.)
        .scroll(Default::default());
    if locked {
        body = body.child(title("Track locked", 12., 550., GRAY));
    }
    if let Some(t) = t {
        body = body
            .child(properties(s, width, c, t, h).disabled(locked))
            .child(
                chip("fx-cut", "Delete transition", false, |s| {
                    remove_transition(s);
                })
                .fill(color(PANEL))
                .disabled(locked),
            );
    } else if h.before == 0 && h.after == 0 {
        body = body.child(
            title(
                "Trim either clip to leave source frames at this cut.",
                12.,
                450.,
                GRAY,
            )
            .wrap(),
        );
    }
    if s.nle.edit.audio_crossfade_available(c) && !t.is_some_and(|t| t.audio_crossfade) {
        body = body.child(audio::controls(s, c, true).disabled(locked));
    }
    let kind = t
        .and_then(|t| {
            Transition::KINDS
                .into_iter()
                .find(|k| k.eq_ignore_ascii_case(&t.kind))
        })
        .unwrap_or("Cut");
    panel
        .child(
            row()
                .w_full()
                .items_center()
                .gap(4.)
                .child(title(kind, 14., 650., WHITE).grow(1.))
                .child(
                    chip("inspect-clip", "Back to clip", false, |s| {
                        s.nle.ui.transition = None
                    })
                    .fill(color(theme::GRIP_HOVER)),
                ),
        )
        .child(title(
            format!("V{} · {}", c.lane, timecode(c.start, s.nle.edit.fps)),
            11.,
            500.,
            GRAY,
        ))
        .child(
            body.child(title("TRANSITION", 10., 650., GRAY))
                .child(types(s, c, t, width).disabled(locked)),
        )
}
