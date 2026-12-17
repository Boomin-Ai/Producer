//! The small button names the cut, while the tinted span always occupies
//! its exact timeline range. Neither changes the clip's actual trim edges.
use super::*;
use producer_production_contract::editorial::TransitionAlignment;

fn resize(s: &mut Studio, id: &str, d: &rune::Drag, tx: &mut Tx, view: View, left: bool) {
    if d.phase == Phase::Down {
        tx.focus("sequence", false);
        inspector::select_cut(s, id);
    }
    let n = &mut s.nle;
    if d.phase == Phase::Down {
        n.ui.revision = Some(n.edit.revision);
    }
    if d.cancelled() || n.reviewed().is_some() || n.ui.revision != Some(n.edit.revision) {
        n.ui.changing = None;
        n.ui.revision = None;
        n.preview(None);
        return;
    }
    let Some(c) = n.edit.clips.iter().find(|c| c.id == id) else {
        return;
    };
    let Some(mut t) = c.transition.clone() else {
        return;
    };
    let Some(handles) = n.edit.cut_handles(c) else {
        return;
    };
    let amount = if t.alignment == TransitionAlignment::Center {
        2.
    } else {
        1.
    };
    let delta = (view.delta(if left { -d.dx } else { d.dx }) * amount).round() as i64;
    let frames = t
        .frames
        .saturating_add_signed(delta)
        .clamp(1, handles.limit(t.alignment).max(1));
    let unchanged = frames == t.frames;
    t.frames = frames;
    let op = Op::Transition {
        id: id.to_owned(),
        value: Some(t),
    };
    if d.phase == Phase::Up {
        n.ui.changing = None;
        n.ui.revision = None;
        if unchanged {
            n.preview(None);
        } else {
            n.apply(vec![op]);
            inspector::select_cut(s, id);
        }
    } else if !unchanged {
        if n.ui.changing.as_ref() != Some(&op) {
            n.ui.changing = Some(op.clone());
            n.preview(Some(op));
        }
    } else if n.ui.changing.take().is_some() {
        n.preview(None);
    }
}

fn handle(id: &str, view: View, x: f32, h: f32, left: bool) -> El {
    let id = id.to_owned();
    let edge = if left { "left" } else { "right" };
    el().key(format!("transition-{edge}-{id}"))
        .absolute(x - 4., 3.)
        .cursor(Cursor::ResizeEw)
        .help("Drag to resize transition")
        .size(8., h)
        .radius(2.)
        .hover_fill(color(MINT).alpha(0.45))
        .child(
            el().absolute(3., 1.)
                .size(2., h - 2.)
                .fill(color(WHITE))
                .radius(1.),
        )
        .on_drag(move |s: &mut Studio, d, tx| resize(s, &id, d, tx, view, left))
}

fn dismiss(s: &mut Studio) {
    s.nle.ui.cut_menu = None;
}

// Mount once above all lanes. An overlay inside a strip inherits its clip and
// silently loses its lower hit targets, even when anchored to the window.
pub(super) fn decorate(s: &Studio, canvas: El) -> El {
    let Some((id, revision)) = &s.nle.ui.cut_menu else {
        return canvas;
    };
    if *revision != s.nle.edit.revision || s.nle.reviewed().is_some() || s.nle.ui.gesture.is_some()
    {
        return canvas;
    }
    match s.nle.edit.clips.iter().find(|c| &c.id == id) {
        Some(c) => canvas.child(popup(s, c)),
        None => canvas,
    }
}

fn popup(s: &Studio, c: &Clip) -> El {
    let locked = s.nle.edit.lane(c.lane).locked;
    let anchor = format!("transition-{}", c.id);
    let title_text = c.transition.as_ref().map_or_else(
        || "Picture cut".to_owned(),
        |t| format!("{} · {}f", t.kind, t.frames),
    );
    let action = |key: &str, label: &str, enabled: bool, op: fn(&mut Studio, &str)| {
        let id = c.id.clone();
        let revision = s.nle.edit.revision;
        chip(&format!("cut-menu-{key}"), label, false, move |s| {
            let valid = s
                .nle
                .ui
                .cut_menu
                .as_ref()
                .is_some_and(|(target, rev)| target == &id && revision == *rev)
                && s.nle.edit.revision == revision
                && s.nle.reviewed().is_none();
            dismiss(s);
            if valid {
                op(s, &id);
            }
        })
        .w_full()
        .disabled(!enabled)
    };
    let shell = col()
        .key("cut-menu")
        .role("dialog")
        .label("Transition actions")
        .instant_changes()
        .w(188.)
        .radius(7.)
        .fill(color(SURFACE))
        .border(1., color(theme::TRANSPORT_BORDER))
        .anchored_fit(&anchor, rune::Side::Right, rune::Align::Start, 2.)
        .modal(true, dismiss);
    let mut body = col()
        .w_full()
        .padding(6.)
        .gap(3.)
        .child(title(title_text, 11., 550., GRAY).h(17.))
        .child(action(
            "inspect",
            "Open in Inspector",
            true,
            inspector::select_cut,
        ));
    if let Some(t) = &c.transition {
        body = body.child(action("remove", "Remove transition", !locked, |s, id| {
            s.nle.apply(vec![Op::Transition {
                id: id.to_owned(),
                value: None,
            }]);
            if s.nle.ui.transition.as_deref() == Some(id) {
                s.nle.ui.transition = None;
            }
        }));
        if s.nle.edit.audio_crossfade_available(c) {
            body = body.child(action(
                "crossfade",
                if t.audio_crossfade {
                    "Remove audio crossfade"
                } else {
                    "Crossfade audio"
                },
                !locked,
                |s, id| {
                    if let Some(mut t) = s
                        .nle
                        .edit
                        .clips
                        .iter()
                        .find(|c| c.id == id)
                        .and_then(|c| c.transition.clone())
                    {
                        t.audio_crossfade = !t.audio_crossfade;
                        s.nle.apply(vec![Op::Transition {
                            id: id.to_owned(),
                            value: Some(t),
                        }]);
                        inspector::select_cut(s, id);
                    }
                },
            ));
        }
    } else {
        let available = s
            .nle
            .edit
            .cut_handles(c)
            .is_some_and(|h| h.before > 0 || h.after > 0);
        body = body.child(action(
            "dissolve",
            "Add dissolve",
            available && !locked,
            |s, id| {
                inspector::select_cut(s, id);
                inspector::apply_preset(s, "Dissolve");
            },
        ));
    }
    shell.child(
        col()
            .w_full()
            .min_h(0.)
            .shrink()
            .child(body)
            .scroll(Default::default()),
    )
}

fn marker(s: &Studio, c: &Clip, view: View, height: f32, mut strip: El) -> El {
    let n = &s.nle;
    let active = n.ui.transition.as_ref() == Some(&c.id) && n.selected.as_ref() == Some(&c.id);
    let t = match &n.ui.changing {
        Some(Op::Transition { id, value }) if id == &c.id => value.as_ref(),
        _ => c.transition.as_ref(),
    };
    let cut = view.x(c.start);
    let (left, right) = if let Some(t) = t {
        let range = t.range(c.start);
        (view.x(range.start), view.x(range.end))
    } else {
        (cut, cut)
    };
    if left > view.width + 10. || right < -10. {
        return strip;
    }
    let h = (height * 0.38).clamp(13., 19.);
    let x = left.max(0.);
    let span = (right.min(view.width) - x).max(1.);
    let selected = if active { MINT } else { WHITE };
    if t.is_some() {
        strip = strip.child(
            el().key(format!("transition-range-{}", c.id))
                .absolute(x, 2.)
                .size(span, (height - 4.).max(1.))
                .radius(3.)
                .border(1., color(selected).alpha(if active { 0.95 } else { 0.45 }))
                .fill(color(MINT).alpha(if active { 0.21 } else { 0.10 })),
        );
    }
    let w = if t.is_some() {
        span.clamp(15., 136.)
    } else {
        15.
    };
    let center = if t.is_some() { x + span / 2. } else { cut };
    let label = match t {
        Some(t) if span > 96. => format!("{} · {}f", t.kind, t.frames),
        Some(t) if span > 38. => format!("{}f", t.frames),
        Some(_) => "⋈".into(),
        None => "+".into(),
    };
    let hint = if let Some(t) = t {
        let audio = if t.audio_crossfade {
            " · Audio crossfade"
        } else {
            ""
        };
        format!(
            "{} · {} frames{audio} · Select transition",
            t.kind, t.frames
        )
    } else {
        "Select cut to add transition".into()
    };
    let id = c.id.clone();
    let target = c.id.clone();
    let quiet = t.is_none() && !active && view.x(c.end()) - cut < 72.;
    strip = strip.child(
        el().absolute(center - w / 2., 3.)
            .size(w, h)
            .hover_group()
            .child(
                el().key(format!("transition-{id}"))
                    .group_opacity(if quiet { 0. } else { 1. }, 1.)
                    .size(w, h)
                    .role("button")
                    .focusable(true)
                    .help(hint.clone())
                    .label(hint)
                    .radius(4.)
                    .fill(if active {
                        color(MINT)
                    } else {
                        color(SURFACE).alpha(0.94)
                    })
                    .border(
                        1.,
                        color(selected).alpha(if t.is_some() { 0.86 } else { 0.48 }),
                    )
                    .hover_fill(if active {
                        color(MINT)
                    } else {
                        color(theme::GRIP_HOVER)
                    })
                    .center()
                    .child(title(label, 10., 650., if active { CANVAS } else { WHITE }))
                    .on_secondary_press(move |s: &mut Studio, _, tx| {
                        if s.nle.reviewed().is_some() {
                            return;
                        }
                        tx.focus("sequence", false);
                        groups::clear(s);
                        s.nle.ui.lane_menu = None;
                        s.nle.ui.cut_menu = Some((target.clone(), s.nle.edit.revision));
                    })
                    .on_press(move |s: &mut Studio| inspector::select_cut(s, &id)),
            ),
    );
    if let Some(t) = t.filter(|_| !n.edit.lane(c.lane).locked) {
        let margin = (11. - (right - left) * 0.5).max(0.);
        if left >= 0. && t.alignment != TransitionAlignment::Start {
            strip = strip.child(handle(&c.id, view, left - margin, h, true));
        }
        if right <= view.width && t.alignment != TransitionAlignment::End {
            strip = strip.child(handle(&c.id, view, right + margin, h, false));
        }
    }
    if let Some(t) = t.filter(|_| matches!(&n.ui.changing,Some(Op::Transition{id,..}) if id==&c.id))
    {
        let width = 108_f32.min(view.width);
        if height >= 42. && width >= 92. {
            strip = strip.child(
                el().key("transition-duration")
                    .absolute((center - width * 0.5).clamp(0., view.width - width), h + 5.)
                    .size(width, 17.)
                    .radius(4.)
                    .fill(color(CANVAS).alpha(0.95))
                    .center()
                    .child(title(
                        format!(
                            "{}f · {:.2} s",
                            t.frames,
                            t.frames as f64 / f64::from(n.edit.fps)
                        ),
                        11.,
                        600.,
                        MINT,
                    )),
            );
        }
    }
    strip
}

pub(super) fn paint(s: &Studio, lane: i32, view: View, height: f32, mut strip: El) -> El {
    if s.nle.reviewed().is_some() || s.nle.ui.gesture.is_some() {
        return strip;
    }
    let mut clips: Vec<_> = s.nle.edit.clips.iter().filter(|c| c.lane == lane).collect();
    clips.sort_unstable_by_key(|c| c.start);
    for pair in clips.windows(2) {
        if pair[0].end() == pair[1].start {
            strip = marker(s, pair[1], view, height, strip);
        }
    }
    strip
}
