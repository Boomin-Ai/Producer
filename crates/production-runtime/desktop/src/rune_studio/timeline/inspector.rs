//! Every inspector control emits the same validated operation as an assistant
//! transaction. While dragging we preview in private and commit just once.
use super::*;
pub(super) mod creative;
pub(super) use creative::composition::MotionState;
mod audio;
pub(super) use audio::detach_audio;
mod curves;
pub(super) mod geometry;
mod live;
pub(in crate::rune_studio) use live::live_panel;
use crate::live_sources::Hit;
use crate::rune_studio::source_tools;
mod transitions;
pub(super) use creative::apply_preset;
pub(super) use transitions::{cut_range, nearest_cut, remove_transition, select_cut};

fn group(s: &Studio, mut panel: El, index: u32, name: &str, contents: impl FnOnce() -> El) -> El {
    let mask = 1 << index;
    use crate::workspace::PanelView::*;
    let view=s.panel_view(PanelId::Inspector);
    let folded=match view {
        Compact=>s.nle.ui.compact_groups & mask == 0,
        Focus=>s.nle.ui.focus_groups & mask == 0,
        Expanded=>s.nle.ui.expanded_folds & mask != 0,
        _=>s.nle.ui.folds & mask != 0,
    };
    panel = panel.child(el().w_full().h(1.).fill(color(LINE))).child(
        row()
            .key(format!("inspector-group-{index}"))
            .role("button")
            .focusable(true)
            .label(name.to_owned())
            .w_full()
            .h(25.)
            .items_center()
            .gap(6.)
            .radius(4.)
            .hover_fill(color(SURFACE))
            .child(glyph(
                if folded { "chevron-down" } else { "chevron-up" },
                12.,
                GRAY,
            ))
            .child(title(name.to_uppercase(), 10., 650., GRAY))
            .on_press(move |s: &mut Studio| {
                match view {
                    Compact=>s.nle.ui.compact_groups ^= mask,
                    Focus=>s.nle.ui.focus_groups=if folded{mask}else{0},
                    Expanded=>s.nle.ui.expanded_folds ^= mask,
                    _=>s.nle.ui.folds ^= mask,
                }
            }),
    );
    if !folded {
        let locked =
            index != 5 && selected(s).is_some_and(|clip| s.nle.edit.lane(clip.lane).locked);
        panel = panel.child(contents().disabled(locked));
    }
    panel
}

// Rune can report a repeated press immediately after a cancelled drag.
// Only treat an actual double-click as a reset. Once the pointer travels
// the gesture belongs to the slider or color wheel.
fn reset_click(d: &rune::Drag) -> bool {
    d.clicks >= 2 && d.dx.abs() < 3. && d.dy.abs() < 3.
}

pub(super) fn adjust(s: &mut Studio, drag: &rune::Drag, revision: u64, op: Op) {
    let n = &mut s.nle;
    if drag.phase == Phase::Down {
        n.ui.revision = Some(revision);
    }
    if drag.cancelled() || n.reviewed().is_some() || n.ui.revision != Some(n.edit.revision) {
        n.ui.changing = None;
        n.ui.revision = None;
        n.preview(None);
    } else if drag.phase == Phase::Up {
        n.ui.changing = None;
        n.ui.revision = None;
        // apply() clears the provisional frame on both success and failure.
        // Resetting it first would schedule a render of the previous edit.
        n.apply(vec![op]);
    } else {
        n.ui.changing = Some(op.clone());
        n.preview(Some(op));
    }
}

pub(super) fn slider(
    s: &Studio,
    width: f32,
    caption: &'static str,
    value: f64,
    min: f64,
    max: f64,
    step: f64,
    default: f64,
    display: String,
    op: impl Fn(f64) -> Op + Clone + 'static,
) -> El {
    let revision = s.nle.edit.revision;
    control(width, caption, value, min, max, step, default, display, move |s, drag, v| {
        if let Some(drag) = drag {
            adjust(s, drag, revision, op(v));
        } else {
            s.nle.apply(vec![op(v)]);
        }
    })
}

fn control(
    width: f32,
    caption: &'static str,
    value: f64,
    min: f64,
    max: f64,
    step: f64,
    default: f64,
    display: String,
    op: impl Fn(&mut Studio, Option<&rune::Drag>, f64) + Clone + 'static,
) -> El {
    let w = (width - 150.).max(38.);
    let ratio = (value - min) / (max - min).max(f64::EPSILON);
    let x = (w - 10.) * ratio.clamp(0., 1.) as f32;
    let drag_op = op.clone();
    let step_op = op.clone();
    let set_op = op.clone();
    let track = el()
        .key(format!("adjust-{caption}"))
        .role("slider")
        .label(caption)
        .focusable(true)
        .range_value(value, min, max)
        .range_step(step)
        .size(w, 23.)
        .cursor(Cursor::ResizeEw)
        .disabled(min == max)
        .child(
            el().absolute(5., 10.)
                .size(w - 10., 3.)
                .radius(1.5)
                .fill(color(theme::TRANSPORT_BORDER)),
        )
        .child(
            el().absolute(5., 10.)
                .size(x, 3.)
                .radius(1.5)
                .fill(color(theme::TOOL_ICON)),
        )
        .child(
            el().absolute(x, 6.)
                .size(10., 10.)
                .radius(5.)
                .fill(color(WHITE)),
        )
        .on_drag(move |s: &mut Studio, d, _| {
            if min >= max {
                return;
            }
            let ratio = ((d.x - 5.) / (d.w - 10.).max(1.)).clamp(0., 1.) as f64;
            let v = (min + (max - min) * ratio) / step;
            let value = if reset_click(d) { default } else { (v.round() * step).clamp(min, max) };
            drag_op(s, Some(d), value);
        })
        .on_step(move |s: &mut Studio, d, _| {
            if min >= max {
                return;
            }
            step_op(s, None, (value + d as f64 * step).clamp(min, max))
        })
        .on_set_value(move |s: &mut Studio, v, _| {
            if min < max {
                set_op(s, None, v.clamp(min, max));
            }
        });
    row()
        .w_full()
        .gap(4.)
        .items_center()
        .h(25.)
        .child(title(match (caption, width < 185.) {
            ("Contrast", true) => "Cont.",
            ("Saturation", true) => "Sat.",
            _ => caption,
        }, 11., 500., WHITE).grow(1.).w(0.).help(caption))
        .child(track)
        .child(
            el().key(format!("reset-{caption}"))
                .role("button")
                .label(format!("Reset {caption}"))
                .help(format!("Reset {caption}"))
                .size(53., 21.)
                .center()
                .fill(color(SURFACE))
                .hover_fill(color(theme::GRIP_HOVER))
                .radius(4.)
                .child(title(display, 11., 500., WHITE))
                .on_press(move |s: &mut Studio| op(s, None, default)),
        )
}

fn fade_controls(s: &Studio, c: &Clip, width: f32, audio: bool) -> El {
    let mut body = col().gap(2.).w_full();
    if audio {
        let (id, gain_db, muted) = (c.id.clone(), c.gain_db, c.muted);
        let state = if muted {
            "Clip muted"
        } else if s.nle.edit.lane(c.lane).muted {
            "Track muted"
        } else if !s.nle.edit.audible(c) {
            "Other track solo"
        } else {
            "Clip audio on"
        };
        let action = if muted { "Unmute clip" } else { "Mute clip" };
        body = body.child(
            row()
                .w_full()
                .h(25.)
                .items_center()
                .gap(4.)
                .child(title(state, 11., 500., GRAY).grow(1.).w(0.))
                .child(chip("clip-mute", action, muted, move |s| {
                    s.nle.apply(vec![Op::Audio {
                        id: id.clone(),
                        gain_db,
                        muted: !muted,
                    }]);
                })),
        );
    }
    let fps = s.nle.edit.fps as f64;
    let (start, end) = if audio {
        (c.fade_in, c.fade_out)
    } else {
        (c.video_in, c.video_out)
    };
    let mut fade_in_field = None;
    for (label, value, other, rising) in [
        (
            if audio { "Audio in" } else { "Video in" },
            start,
            end,
            true,
        ),
        (
            if audio { "Audio out" } else { "Video out" },
            end,
            start,
            false,
        ),
    ] {
        if audio {
            let cut = if rising {
                Some(c)
            } else {
                s.nle
                    .edit
                    .clips
                    .iter()
                    .find(|n| n.lane == c.lane && n.start == c.end())
            };
            if let Some((next, t)) = cut.and_then(|n| {
                n.transition
                    .as_ref()
                    .filter(|t| t.audio_crossfade)
                    .map(|t| (n, t))
            }) {
                let id = next.id.clone();
                body = body.child(
                    row()
                        .w_full()
                        .h(25.)
                        .items_center()
                        .child(title(label, 11., 500., WHITE).grow(1.).w(0.))
                        .child(
                            chip(
                                &format!("fade-link-{rising}"),
                                &format!("Crossfade · {}f", t.frames),
                                true,
                                move |s| select_cut(s, &id),
                            )
                            .help("Edit audio crossfade at this cut"),
                        ),
                );
                continue;
            }
        }
        let id = c.id.clone();
        let (fade_in, fade_out, video_in, video_out) =
            (c.fade_in, c.fade_out, c.video_in, c.video_out);
        let max = c.duration
                .saturating_sub(other)
                .min((fps * 5.) as u64)
                .max(value) as f64;
        let write = move |v| Op::Fades {
                id: id.clone(),
                fade_in: if audio && rising { v as u64 } else { fade_in },
                fade_out: if audio && !rising { v as u64 } else { fade_out },
                video_in: if !audio && rising { v as u64 } else { video_in },
                video_out: if !audio && !rising {
                    v as u64
                } else {
                    video_out
                },
            };
        if audio {
            body = body.child(slider(s,width,label,value as f64,0.,max,1.,0.,
                format!("{:.2}s", value as f64 / fps), write));
        } else {
            let field = geometry::number(s,label,label,if rising { "In" } else { "Out" },
                value as f64,0.,max,1.,0.,1./fps,format!("{:.2}s",value as f64 / fps),write);
            if width >= 238. && rising { fade_in_field = Some(field); }
            else if let Some(left) = fade_in_field.take() { body = body.child(geometry::pair(left, field)); }
            else { body = body.child(field); }
        }
        if audio && value > 0 {
            body = body.child(audio::shape(c, rising));
        }
    }
    if audio {
        body = body.child(creative::mix_curve(s, c, width, "gainDb", "Gain"));
    }
    body
}

const THIRD: f64 = std::f64::consts::TAU / 3.;

// Orthogonal projection on the neutral RGB plane. Desaturate towards
// the center, with red at the top and blue at the lower right.
fn wheel_color(x: f64, y: f64) -> [f64; 3] {
    let angle = (-x).atan2(-y);
    let magnitude = x.hypot(y).min(1.);
    [angle, angle - THIRD, angle + THIRD].map(|a| a.cos() * magnitude)
}

fn ring() -> rune::Pixels {
    let out = rune::Pixels::new();
    let mut rgba = Vec::with_capacity(128 * 128 * 4);
    for j in 0..128 {
        for i in 0..128 {
            let x = (i as f64 - 63.5) / 63.;
            let y = (j as f64 - 63.5) / 63.;
            let dist = x.hypot(y);
            let alpha = ((1. - dist) * 63.).min((dist - 0.91) * 63.).clamp(0., 1.);
            let [r, g, b] = wheel_color(x, y).map(|v| (125. + v * 74.) as u8);
            rgba.extend_from_slice(&[r, g, b, (alpha * 255.) as u8]);
        }
    }
    out.set(128, 128, rgba);
    out
}

#[derive(Clone, Copy)]
enum Subject<'a> {
    Clip(&'a Clip),
    Layer(&'a Title),
    Live(&'a Hit),
}
impl Subject<'_> {
    fn grade(&self) -> &Grade {
        match self {
            Self::Clip(c) => &c.grade,
            Self::Layer(t) => &t.style.grade,
            Self::Live(h) => &h.value.grade,
        }
    }
    fn operation(&self) -> GradeTarget {
        match self {
            Self::Clip(c) => GradeTarget::Timeline(Op::Grade {
                id: c.id.clone(),
                value: c.grade.clone(),
            }),
            Self::Layer(t) => GradeTarget::Timeline(Op::Title {
                value: (*t).clone(),
            }),
            Self::Live(h) => GradeTarget::Live((*h).clone()),
        }
    }
}

// A live gesture shares controls with the timeline but never enters its
// history, private preview or playhead. A release persists a single change.
#[derive(Clone)]
enum GradeTarget {
    Timeline(Op),
    Live(Hit),
}
impl GradeTarget {
    fn write(&self, s: &mut Studio, drag: Option<&rune::Drag>, revision: u64, grade: Grade) {
        match self {
            Self::Live(hit) => source_tools::grade_change(s, hit, drag, grade),
            Self::Timeline(op) => {
                let op = change_grade(op, grade);
                match drag {
                    Some(drag) => adjust(s, drag, revision, op),
                    None => s.nle.apply(vec![op]),
                }
            }
        }
    }
}

fn change_grade(base: &Op, grade: Grade) -> Op {
    match base {
        Op::Grade { id, .. } => Op::Grade {
            id: id.clone(),
            value: grade,
        },
        Op::Title { value } => {
            let mut next = value.clone();
            next.style.grade = grade;
            Op::Title { value: next }
        }
        _ => unreachable!(),
    }
}

fn grade(s: &Studio, subject: Subject<'_>, width: f32) -> El {
    thread_local! { static RING: rune::Pixels = ring(); }
    let grade = subject.grade();
    let revision = s.nle.edit.revision;
    // Narrow docks need all three wheels within reach above the scroll fold.
    let compact = width < 320.;
    let d = ((width - 36.) / 3.).clamp(32., if compact { 70. } else { 144. });
    let mut wheels = row().w_full().items_center();
    for (idx, (label, rgb)) in [
        ("Shadows", grade.shadows),
        ("Midtones", grade.midtones),
        ("Highlights", grade.highlights),
    ]
    .into_iter()
    .enumerate()
    {
        let base = subject.operation();
        let grade = grade.clone();
        let x = ((rgb[2] - rgb[1]) / 3f64.sqrt()) as f32;
        let y = ((rgb[1] + rgb[2] - 2. * rgb[0]) / 3.) as f32;
        let mid = d / 2.;
        let radius = mid - 5.;
        // Project imported triplets onto the dial without rewriting their actual values.
        let scale = radius / x.hypot(y).max(1.);
        let changed = rgb != [0.; 3];
        let mut caption = row()
            .h(19.)
            .w_full()
            .center()
            .gap(3.)
            .child(title(label, 10., 550., if changed { MINT } else { GRAY }));
        if changed {
            let reset = base.clone();
            let mut cleared = grade.clone();
            match idx {
                0 => cleared.shadows = [0.; 3],
                1 => cleared.midtones = [0.; 3],
                _ => cleared.highlights = [0.; 3],
            }
            if width >= 240. {
                caption = caption.child(glyph("undo", 10., MINT));
            }
            caption = caption
                .key(format!("reset-wheel-{idx}"))
                .role("button")
                .focusable(true)
                .label(format!("Reset {label}"))
                .help(format!("Reset {label} only"))
                .radius(4.)
                .hover_fill(color(SURFACE))
                .on_press(move |s: &mut Studio| reset.write(s, None, revision, cleared.clone()));
        }
        let wheel = el()
            .key(format!("wheel-{idx}"))
            .role("slider")
            .label(label)
            .size(d, d)
            .cursor(Cursor::Grab)
            .radius(mid)
            .fill(color(theme::ROW))
            .help("Drag to balance color · Double-click to reset")
            .child(
                el().absolute(mid, 4.)
                    .size(1., d - 8.)
                    .fill(color(theme::SEAM)),
            )
            .child(
                el().absolute(4., mid)
                    .size(d - 8., 1.)
                    .fill(color(theme::SEAM)),
            )
            .child(RING.with(|p| {
                el().absolute(0., 0.)
                    .size(d, d)
                    .pixels_fit(p, SurfaceFit::Fit)
            }))
            .child(
                el().absolute(mid - 4.5 + x * scale, mid - 4.5 + y * scale)
                    .size(9., 9.)
                    .radius(4.5)
                    .fill(color(WHITE))
                    .border(1.5, color(BG)),
            )
            .on_drag(move |s: &mut Studio, drag, _| {
                let rgb = if reset_click(drag) {
                    [0.; 3]
                } else {
                    wheel_color(
                        ((drag.x - mid) / radius) as f64,
                        ((drag.y - mid) / radius) as f64,
                    )
                };
                let mut value = grade.clone();
                match idx {
                    0 => value.shadows = rgb,
                    1 => value.midtones = rgb,
                    _ => value.highlights = rgb,
                }
                base.write(s, Some(drag), revision, value);
            });
        wheels = wheels.child(
            col()
                .grow(1.)
                .w(0.)
                .items_center()
                .gap(2.)
                .child(wheel)
                .child(caption),
        );
    }
    let field = |label: &'static str, value: f64, width: f32| {
        if let Subject::Clip(c) = subject {
            match label {
                "Contrast" => return creative::mix_curve(s, c, width, "contrast", label),
                "Saturation" => return creative::mix_curve(s, c, width, "saturation", label),
                _ => {}
            }
        }
        let range = if label == "Exposure" { 4. } else { 1. };
        let display = match label {
            "Exposure" => format!("{value:+.2} EV"),
            "Temp" | "Tint" => format!("{:+.0}%", value * 100.),
            _ => format!("{value:+.2}"),
        };
        let grade = grade.clone();
        let base = subject.operation();
        control(
            width,
            label,
            value,
            -range,
            range,
            0.01,
            0.,
            display,
            move |s, drag, v| {
                let mut value = grade.clone();
                match label {
                    "Exposure" => value.exposure = v,
                    "Contrast" => value.contrast = v,
                    "Saturation" => value.saturation = v,
                    "Temp" => value.warmth = v,
                    _ => value.tint = v,
                }
                base.write(s, drag, revision, value)
            },
        )
    };
    // Reserve space for the keyframe button as well as the numeric readout.
    // Animated controls can expand below their slider, so align pairs at the top.
    let pair = |a: &'static str, av: f64, b: &'static str, bv: f64| {
        if width < 500. {
            return col().w_full().gap(2.)
                .child(field(a, av, width))
                .child(field(b, bv, width));
        }
        let cell = (width - 12.) * 0.5;
        row().w_full().gap(12.)
            .child(col().w(0.).grow(1.).min_w(0.).child(field(a, av, cell)))
            .child(col().w(0.).grow(1.).min_w(0.).child(field(b, bv, cell)))
    };
    let rule = || el().w_full().h(1.).fill(color(LINE));
    let balance = col().w_full().gap(if compact { 2. } else { 5. })
        .child(pair("Exposure", grade.exposure, "Contrast", grade.contrast))
        .child(rule())
        .child(pair("Temp", grade.warmth, "Tint", grade.tint))
        .child(field("Saturation", grade.saturation, width));
    let body = if compact {
        col().w_full().gap(3.).child(wheels).child(rule()).child(balance)
    } else {
        col().w_full().gap(6.)
            .child(title("Balance", 11., 600., WHITE))
            .child(balance)
            .child(rule())
            .child(title("Color wheels", 11., 600., WHITE))
            .child(wheels)
    };
    let target = subject.operation();
    let GradeTarget::Timeline(op) = target else {
        return body.child(chip("reset-grade", "Reset grade", false, move |s| {
            target.write(s, None, revision, Grade::default())
        }).help("Reset live grade and curves, keeping the input conversion"));
    };
    let mut ops = vec![change_grade(&op, Grade::default())];
    if let Subject::Clip(c) = subject {
        let mut transform = c.transform.clone();
        transform
            .keys
            .retain(|k| !matches!(k.property.as_str(), "contrast" | "saturation"));
        if transform.keys.len() != c.transform.keys.len() {
            ops.push(Op::Transform {
                id: c.id.clone(),
                value: transform,
            });
        }
    }
    let reset_help = if ops.len() > 1 {
        "Reset grade and curves, including contrast and saturation keyframes"
    } else {
        "Reset grade and curves"
    };
    body.child(chip("reset-grade", "Reset grade", false, move |s| {
        s.nle.apply(ops.clone())
    }).help(reset_help))
}

pub(super) fn layer(s: &Studio, t: &Title, width: f32) -> El {
    let mut toggle = t.clone();
    toggle.style.bypass ^= true;
    let base = t.clone();
    let amount = t.style.opacity;
    let mut list = col()
        .w_full()
        .gap(3.)
        .child(
            row()
                .w_full()
                .items_center()
                .gap(5.)
                .child(chip(
                    "layer-bypass",
                    if t.style.bypass {
                        "Bypassed"
                    } else {
                        "Enabled"
                    },
                    !t.style.bypass,
                    move |s| {
                        s.nle.apply(vec![Op::Title {
                            value: toggle.clone(),
                        }])
                    },
                ))
                .child(el().grow(1.))
                .child(chip(
                    "overlay-delete",
                    "Delete layer",
                    false,
                    titles::remove,
                )),
        )
        .child(slider(
            s,
            width,
            "Mix",
            amount,
            0.,
            1.,
            0.01,
            1.,
            format!("{:.0}%", amount * 100.),
            move |v| {
                let mut value = base.clone();
                value.style.opacity = v;
                Op::Title { value }
            },
        ));
    if !t.style.effects.is_empty() {
        list = group(s, list, 7, "Applied effects", || {
            creative::adjustment(s, t, width)
        });
    }
    list = group(s, list, 2, "Grade", || grade(s, Subject::Layer(t), width));
    group(s, list, 8, "Curves", || {
        curves::panel(s, Subject::Layer(t), width)
    })
}

fn crop(s: &Studio, c: &Clip, width: f32) -> El {
    let portrait = s.nle.ui.portrait;
    let crop = if portrait {
        c.portrait.unwrap_or(c.crop)
    } else {
        c.crop
    };
    let mut body = col().gap(4.).w_full().child(
        tabs().child(tab("crop-landscape", "Landscape", !portrait, |s| s.nle.ui.portrait = false))
            .child(tab("crop-portrait", "Portrait", portrait, |s| s.nle.ui.portrait = true))
    );
    let mut left = None;
    for (label, value, min, max, default) in [
        ("Width", crop.w, 0.01, 1., 1.),
        ("Height", crop.h, 0.01, 1., 1.),
        ("Left", crop.x, 0., 1. - crop.w, 0.),
        ("Top", crop.y, 0., 1. - crop.h, 0.),
    ] {
        let id = c.id.clone();
        let id_name = match label { "Width" => "Crop width", "Height" => "Crop height", _ => label };
        let field = geometry::number(
            s, id_name, id_name, label, value, min, max.max(min), 0.001, default, 100.,
            format!("{:.1}%", 100. * value),
            move |v| {
                let mut value = crop;
                match label {
                    "Width" => value.w = v,
                    "Height" => value.h = v,
                    "Left" => value.x = v,
                    _ => value.y = v,
                }
                value.x = value.x.min(1. - value.w);
                value.y = value.y.min(1. - value.h);
                Op::Crop {
                    id: id.clone(),
                    value,
                    portrait,
                }
            },
        );
        if width < 256. { body = body.child(field); }
        else if let Some(first) = left.take() { body = body.child(geometry::pair(first,field)); }
        else { left = Some(field); }
    }
    let id = c.id.clone();
    let actions = if width >= 280. { row().w_full() } else { col().w_full() };
    body.child(actions.gap(2.).child(chip(
        "enable-crop", "Edit in viewer", s.nle.ui.crop_handles, |s| {
            s.nle.ui.crop_handles ^= true;
            s.nle.ui.motion_handles = false;
        }).grow(1.)).child(chip(
        "reset-frame",
        if portrait {
            "Link to landscape"
        } else {
            "Reset crop"
        },
        false,
        move |s| {
            s.nle.apply(vec![if portrait {
                Op::LinkCrop { id: id.clone() }
            } else {
                Op::Crop {
                    id: id.clone(),
                    value: Crop::default(),
                    portrait,
                }
            }]);
        },
    ).grow(1.)))
}

fn tabs() -> El {
    panel_frame::segments().w_full().scroll_x()
}

fn tab(key: &str, label: &str, active: bool, action: impl Fn(&mut Studio) + 'static) -> El {
    chip(key, label, active, action).grow(1.).h(25.).px(6.).radius(panel_frame::CONTROL)
}

fn video_tabs(s: &Studio, c: &Clip, a: &Asset) -> El {
    let mut head = col().w_full().gap(3.);
    let audio = a.audio && (s.nle.ui.inspect_audio || c.lane < 0 || !a.video);
    let mut media = tabs();
    if c.lane > 0 && a.video {
        media = media.child(tab("inspect-video", "Video", !audio, |s| {
            s.nle.ui.inspect_audio = false
        }));
    }
    if a.audio {
        media = media.child(tab("inspect-audio", "Audio", audio, |s| {
            s.nle.ui.inspect_audio = true;
            s.nle.ui.crop_handles = false;
            s.nle.ui.motion_handles = false;
        }));
    }
    if a.video && a.audio && c.lane > 0 { head = head.child(media); }
    if !audio {
        let mut sub = row().w_full().gap(2.).scroll_x();
        for (page, name, key) in [
            (0, "Basic", "inspect-basic"),
            (1, "Adjust", "inspect-adjust"),
            (2, "Animate", "inspect-animate"),
        ] {
            sub = sub.child(tab(key, name, s.nle.ui.inspect_page == page, move |s| {
                s.nle.ui.inspect_page = page;
                if page != 0 {
                    s.nle.ui.crop_handles = false;
                    s.nle.ui.motion_handles = false;
                }
            }));
        }
        head = head.child(sub);
    }
    head
}

fn clip_body(s: &Studio, width: f32, c: &Clip, asset: &Asset) -> El {
    let audio = asset.audio && (s.nle.ui.inspect_audio || c.lane < 0 || !asset.video);
    let mut list = col()
        .key(if audio {
            "clip-audio"
        } else {
            match s.nle.ui.inspect_page {
                1 => "clip-adjust",
                2 => "clip-animate",
                _ => "clip-inspector",
            }
        })
        .w_full()
        .h(0.)
        .min_h(0.)
        .grow(1.)
        .scroll(Default::default())
        .gap(3.);
    if audio {
        list = group(
            s,
            list,
            1,
            if c.muted { "Audio · Muted" } else { "Audio" },
            || {
                let body = fade_controls(s, c, width, true).child(creative::balance(s, c, width));
                if c.lane > 0 && asset.video {
                    body.child(audio::controls(s, c, false))
                } else { body }
            },
        );
        return group(s, list, 5, "Transcript", || transcript(s, c, asset));
    }
    match s.nle.ui.inspect_page {
        1 => {
            if !c.transform.effects.is_empty() {
                list = group(s, list, 7, "Applied effects", || {
                    creative::clip_effects(s, c, width)
                });
            }
            list = group(s, list, 2, "Grade", || grade(s, Subject::Clip(c), width));
            group(s, list, 8, "Curves", || {
                curves::panel(s, Subject::Clip(c), width)
            })
        }
        2 => list.child(super::animate::panel(s, width).disabled(s.nle.edit.lane(c.lane).locked)),
        _ => {
            if let Some(t) = &c.transition {
                let id = c.id.clone();
                list = list.child(chip(
                    "inspect-transition",
                    &format!("{} · {}f", t.kind, t.frames),
                    false,
                    move |s| select_cut(s, &id),
                ));
            }
            list = group(s, list, 6, "Transform", || creative::motion(s, c, width));
            list = group(s, list, 0, "Video fade", || {
                fade_controls(s, c, width, false)
            });
            group(s, list, 3, "Crop", || crop(s, c, width))
        }
    }
}

fn transcript(s: &Studio, c: &Clip, a: &Asset) -> El {
    let mut body = col().w_full().gap(4.);
    // Keep long transcripts bounded at playback rate. Word starts are sorted
    // by the protocol. Include a word cut by the clip's left boundary.
    let from = a
        .words
        .partition_point(|w| w.start < c.source_in)
        .saturating_sub(1);
    let to = a
        .words
        .partition_point(|w| w.start < c.source_in + c.duration);
    let words = &a.words[from..to];
    let words = if words.first().is_some_and(|w| w.end <= c.source_in) {
        &words[1..]
    } else {
        words
    };
    if words.is_empty() {
        return title("No transcript available for this clip.", 11., 450., GRAY);
    }
    const PAGE: usize = 9 * 16;
    let last = (words.len() - 1) / PAGE;
    let page = s.nle.ui.transcript_page.min(last);
    if last > 0 {
        body = body.child(
            row()
                .w_full()
                .gap(5.)
                .items_center()
                .child(
                    chip("transcript-back", "‹", false, move |s| {
                        s.nle.ui.transcript_page = page.saturating_sub(1)
                    })
                    .label("Previous transcript page")
                    .disabled(page == 0),
                )
                .child(title(format!("{} / {}", page + 1, last + 1), 11., 500., GRAY).grow(1.))
                .child(
                    chip("transcript-next", "›", false, move |s| {
                        s.nle.ui.transcript_page = page + 1
                    })
                    .label("Next transcript page")
                    .disabled(page == last),
                ),
        );
    }
    for (i, phrase) in words[page * PAGE..].chunks(9).take(PAGE / 9).enumerate() {
        let frame = c.start + phrase[0].start.saturating_sub(c.source_in);
        let end = c.start + phrase.last().unwrap().end.saturating_sub(c.source_in);
        let text = phrase
            .iter()
            .map(|w| w.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let hot = (frame..end.min(c.end())).contains(&s.nle.position);
        body = body.child(
            col()
                .key(format!("line-{i}"))
                .w_full()
                .gap(2.)
                .radius(4.)
                .padding(4.)
                .hover_fill(color(SURFACE))
                .child(title(timecode(frame, s.nle.edit.fps), 10., 500., GRAY))
                .child(title(text, 12., 450., if hot { MINT } else { WHITE }).wrap())
                .on_press(move |s: &mut Studio| s.nle.seek(frame)),
        );
    }
    body
}

pub(in crate::rune_studio) fn inspector(s: &Studio, width: f32, _height: f32) -> El {
    let mut panel = col()
        .instant_changes()
        .w_full()
        .h_full()
        .min_w(0.)
        .padding(8.)
        .gap(5.);
    if s.header_label(PanelId::Inspector) {
        panel = panel.child(title("Inspector", 15., 650., TEXT));
    }
    if let Some(draft) = s.nle.reviewed() {
        return panel
            .child(title("Assistant preview", 12., 600., MINT))
            .child(title(
                format!(
                    "{} clips · {}",
                    draft.clips.len(),
                    timecode(draft.duration(), draft.fps)
                ),
                12.,
                500.,
                WHITE,
            ))
            .child(
                title(
                    "Apply or dismiss in Assistant to edit the timeline.",
                    12.,
                    450.,
                    GRAY,
                )
                .wrap(),
            );
    }
    if let Some(t) = titles::selected(s) {
        if t.style.motion.as_ref().is_some_and(|m| m.design == "web") {
            let draft = match &s.nle.ui.changing {
                Some(Op::Title { value }) if value.id == t.id => value,
                _ => t,
            };
            panel = panel.child(title("Web composition", 12., 600., MINT))
                .child(title(draft.text.clone(), 14., 600., WHITE).wrap());
            for (name, v, default, max) in [
                ("Position X", draft.x, 0.5, 1.),
                ("Position Y", draft.y, 0.5, 1.),
                ("Scale", draft.size * 10., 1., 2.),
                ("Opacity", draft.style.opacity, 1., 1.),
            ] {
                let original = draft.clone();
                panel = panel.child(slider(s, width, name, v, if name == "Scale" {0.1} else {0.},
                    max, 0.01, default, format!("{:.0}%", v * 100.), move |n| {
                        let mut value = original.clone();
                        match name {
                            "Position X" => value.x = n,
                            "Position Y" => value.y = n,
                            "Scale" => value.size = n / 10.,
                            _ => value.style.opacity = n,
                        }
                        Op::Title { value }
                    }));
            }
            return panel.child(title("Edit the source package to change content.", 11., 450., GRAY).wrap());
        }
        if t.style.motion.as_ref().is_some_and(|m| m.composition.is_some()) {
            let draft = match &s.nle.ui.changing {
                Some(Op::Title { value }) if value.id == t.id => value,
                _ => t,
            };
            return creative::composition::inspector(s, width, panel, draft);
        }
        if t.kind != "adjustment" {
            let animate = s.nle.ui.inspect_text_animate;
            let plate = !animate && s.nle.ui.title.as_ref().is_some_and(|state| state.plate);
            panel = panel.child(
                tabs()
                    .child(tab("inspect-text", "Text", !animate && !plate, |s| {
                        s.nle.ui.inspect_text_animate = false;
                        if let Some(state) = s.nle.ui.title.as_mut() {
                            state.plate = false;
                        }
                    }))
                    .child(tab("inspect-plate", "Plate", plate, |s| {
                        s.nle.ui.inspect_text_animate = false;
                        if let Some(state) = s.nle.ui.title.as_mut() {
                            state.plate = true;
                        }
                    }))
                    .child(tab("inspect-text-animate", "Animate", animate, |s| {
                        s.nle.ui.inspect_text_animate = true
                    })),
            );
            if plate {
                let draft = match &s.nle.ui.changing {
                    Some(Op::Title { value }) if value.id == t.id => value,
                    _ => t,
                };
                return panel.child(creative::decoration::plate_panel(s, draft, width));
            }
            if animate {
                return panel.child(
                    col()
                        .key("text-animate")
                        .w_full()
                        .h(0.)
                        .min_h(0.)
                        .grow(1.)
                        .scroll(Default::default())
                        .child(super::animate::panel(s, width)),
                );
            }
        }
        return titles::inspector(s, width, panel, t);
    }
    let Some(clip) = selected(s) else {
        if let Some(source) = super::library::source_inspector(s, width) {
            return panel.child(source);
        }
        return panel.child(
            title(
                if source_tools::available(s) { "Select a source in the monitor or the Sources panel." } else { "Select a timeline clip or asset to edit it." },
                12.,
                450.,
                GRAY,
            )
            .wrap(),
        );
    };
    let mut draft = clip.clone();
    if let Some(op) = s.nle.ui.changing.as_ref() {
        match op {
            Op::Transform { id, value } if *id == clip.id => draft.transform.clone_from(value),
            Op::Grade { id, value } if *id == clip.id => draft.grade.clone_from(value),
            Op::Crop {
                id,
                value,
                portrait,
            } if *id == clip.id => {
                if *portrait {
                    draft.portrait = Some(*value)
                } else {
                    draft.crop = *value
                }
            }
            Op::Audio { id, gain_db, .. } if *id == clip.id => draft.gain_db = *gain_db,
            Op::Fades {
                id,
                fade_in,
                fade_out,
                video_in,
                video_out,
            } if *id == clip.id => {
                draft.fade_in = *fade_in;
                draft.fade_out = *fade_out;
                draft.video_in = *video_in;
                draft.video_out = *video_out;
            }
            Op::Transition { id, value } if *id == clip.id => draft.transition = value.clone(),
            _ => {}
        }
    }
    let c = &draft;
    if s.nle.ui.transition.as_ref() == Some(&c.id) {
        if let Some(h) = s.nle.edit.cut_handles(c) {
            return transitions::panel(s, width, panel, c, h);
        }
    }
    let asset = &s.nle.edit.assets[&c.asset];
    panel = panel.child(
        row()
            .w_full()
            .items_center()
            .gap(6.)
            .h(23.)
            .child(glyph(
                if c.lane > 0 && asset.video {
                    "clip"
                } else {
                    "waveform"
                },
                15.,
                GRAY,
            ))
            .child(title(asset.name.clone(), 13., 600., TEXT).grow(1.).min_w(0.).shrink().help_when_truncated(asset.name.clone()))
            .child(title(timecode(c.duration, s.nle.edit.fps), 10., 450., GRAY)),
    );
    if s.nle.edit.lane(c.lane).locked {
        panel = panel.child(title("Track locked · Unlock to edit", 11., 550., GRAY));
    }
    panel
        .child(video_tabs(s, c, asset))
        .child(clip_body(s, width, c, asset))
}

// The monitor displays a centered cover of the source crop. Project the
// visible rectangle back to source coordinates before applying pointer travel.
fn visible_crop(c: Crop, source_aspect: f64, view_aspect: f64) -> Crop {
    let w = c.w.min(c.h * view_aspect / source_aspect);
    let h = c.h.min(c.w * source_aspect / view_aspect);
    Crop {
        x: c.x + (c.w - w) / 2.,
        y: c.y + (c.h - h) / 2.,
        w,
        h,
    }
}

// Keep the visible marks small, but make the whole border a resize target.
// The four corner hit areas take precedence over the edge strips.
pub(in crate::rune_studio) fn resize_grips(
    mut handles: El,
    prefix: &str,
    w: f32,
    h: f32,
    edges: bool,
    ink: u32,
    bind: impl Fn(El, f32, f32) -> El,
) -> El {
    let grip = 12_f32.min(w / 3.).min(h / 3.);
    let mark = grip.min(9.);
    let dot = || {
        el().size(mark, mark)
            .radius(2.)
            .fill(color(ink))
            .border(1., color(LINE))
    };
    if edges && grip >= 6. {
        for (side, sx, sy) in [
            ("left", -1., 0.),
            ("right", 1., 0.),
            ("top", 0., -1.),
            ("bottom", 0., 1.),
        ] {
            let (x, y, width, height, cursor) = if sx != 0. {
                (
                    if sx < 0. { 0. } else { w - grip },
                    grip,
                    grip,
                    h - 2. * grip,
                    Cursor::ResizeEw,
                )
            } else {
                (
                    grip,
                    if sy < 0. { 0. } else { h - grip },
                    w - 2. * grip,
                    grip,
                    Cursor::ResizeNs,
                )
            };
            let edge = el()
                .key(format!("{prefix}-edge-{side}"))
                .absolute(x, y)
                .size(width, height)
                .cursor(cursor)
                .center()
                .child(dot());
            handles = handles.child(bind(edge, sx, sy));
        }
    }
    for (i, (sx, sy)) in [(-1., -1.), (1., -1.), (-1., 1.), (1., 1.)]
        .into_iter()
        .enumerate()
    {
        let x = if sx < 0. { 0. } else { w - grip };
        let y = if sy < 0. { 0. } else { h - grip };
        let cursor = if sx == sy {
            Cursor::ResizeNwse
        } else {
            Cursor::ResizeNesw
        };
        let corner = el()
            .key(format!("{prefix}-corner-{i}"))
            .absolute(x, y)
            .size(grip, grip)
            .cursor(cursor)
            .center()
            .child(dot());
        handles = handles.child(bind(corner, sx, sy));
    }
    handles
}

fn reframe(c: Crop, dx: f64, dy: f64, corner: Option<(f64, f64)>) -> Crop {
    let Some((sx, sy)) = corner else {
        return Crop {
            x: (c.x - dx * c.w).clamp(0., (1. - c.w).max(0.)),
            y: (c.y - dy * c.h).clamp(0., (1. - c.h).max(0.)),
            ..c
        };
    };
    let anchor_x = if sx < 0. { c.x + c.w } else { c.x };
    let anchor_y = if sy < 0. { c.y + c.h } else { c.y };
    let max_w = if sx < 0. { anchor_x } else { 1. - anchor_x };
    let max_h = if sy < 0. { anchor_y } else { 1. - anchor_y };
    let (w, h) = if sy == 0. {
        ((c.w * (1. + sx * dx)).max(0.01).min(max_w), c.h)
    } else if sx == 0. {
        (c.w, (c.h * (1. + sy * dy)).max(0.01).min(max_h))
    } else {
        let factor = (1. + (sx * dx + sy * dy) * 0.5)
            .max(0.01 / c.w.min(c.h))
            .min(max_w / c.w)
            .min(max_h / c.h);
        (c.w * factor, c.h * factor)
    };
    Crop {
        x: if sx < 0. {
            (anchor_x - w).max(0.)
        } else {
            anchor_x
        },
        y: if sy < 0. {
            (anchor_y - h).max(0.)
        } else {
            anchor_y
        },
        w,
        h,
    }
}

pub(in crate::rune_studio) fn overlay(
    s: &Studio,
    monitor: El,
    portrait: bool,
    width: f32,
    height: f32,
) -> El {
    let n = &s.nle;
    if !n.ui.crop_handles || titles::selected(s).is_some() {
        return creative::canvas(s, monitor, width, height);
    }
    if n.reviewed().is_some() || n.ui.portrait != portrait || width < 32. || height < 32. {
        return monitor;
    }
    let Some(c) = selected(s).filter(|c| {
        c.lane > 0
            && !n.edit.lane(c.lane).locked
            && n.edit.visible(c)
            && c.start <= n.position
            && n.position < c.end()
    }) else {
        return monitor;
    };
    let asset = &n.edit.assets[&c.asset];
    let crop = if portrait {
        c.portrait.unwrap_or(c.crop)
    } else {
        c.crop
    };
    let source_aspect = asset.width.max(1) as f64 / asset.height.max(1) as f64;
    let visible = if c.transform.fit {
        crop
    } else {
        visible_crop(crop, source_aspect, width as f64 / height as f64)
    };
    let revision = n.edit.revision;
    let handler = |corner| {
        let id = c.id.clone();
        move |s: &mut Studio, d: &mut rune::Drag, _: &mut Tx| {
            // A click alone must not bake the current cover into a crop or
            // silently unlink portrait. Wait for genuine pointer travel.
            if d.phase == Phase::Down {
                s.nle.ui.revision = Some(revision);
                return;
            }
            if d.dx.abs() < 1. && d.dy.abs() < 1. {
                if s.nle.ui.changing.take().is_some() {
                    s.nle.preview(None);
                }
                if d.phase == Phase::Up {
                    s.nle.ui.revision = None;
                }
                return;
            }
            let value = reframe(
                visible,
                (d.dx / width) as f64,
                (d.dy / height) as f64,
                corner,
            );
            adjust(
                s,
                d,
                revision,
                Op::Crop {
                    id: id.clone(),
                    value,
                    portrait,
                },
            );
        }
    };
    let handles = el()
        .key("viewer-crop")
        .absolute(0., 0.)
        .size(width, height)
        .cursor(Cursor::Grab)
        .border(1., color(WHITE))
        .on_drag(handler(None));
    monitor.child(resize_grips(
        handles,
        "crop",
        width,
        height,
        true,
        WHITE,
        |grip, sx, sy| grip.on_drag(handler(Some((sx.into(), sy.into())))),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn crop_handle_matches_cover_and_preserves_anchor() {
        let vertical = visible_crop(Crop::default(), 16. / 9., 9. / 16.);
        assert!((vertical.w - 81. / 256.).abs() < 1e-8);
        let smaller = reframe(vertical, 0.5, 0.5, Some((-1., -1.)));
        assert_eq!(smaller.h, 0.5);
        assert_eq!(smaller.x + smaller.w, vertical.x + vertical.w);
        let pan = reframe(smaller, -10., 20., None);
        assert_eq!(pan.y, 0.);
        assert_eq!(pan.x + pan.w, 1.);
    }

    #[test]
    fn color_wheels_are_neutral_at_center_and_bounded() {
        assert_eq!(wheel_color(0., 0.), [0.; 3]);
        let v = wheel_color(-40., 0.);
        assert!(v.into_iter().all(|value| value.abs() <= 1.));
        assert!(v.iter().sum::<f64>().abs() < 1e-10);
    }
}
#[cfg(test)]
mod input_tests;
