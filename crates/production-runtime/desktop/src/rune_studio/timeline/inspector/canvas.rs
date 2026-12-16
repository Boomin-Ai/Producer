//! Private Monitor overlays, deliberately outside the render graph.
use super::*;
#[derive(Clone, Copy, Debug)]
struct Bounds {
    left: f32,
    top: f32,
    w: f32,
    h: f32,
}
impl Bounds {
    fn canvas(target: &Target, frame: u64, width: f32, height: f32) -> Self {
        let x = target.sample("x", frame) as f32 * width;
        let y = target.sample("y", frame) as f32 * height;
        match target {
            Target::Clip(_, _) => {
                let scale = target.sample("scale", frame) as f32;
                let w = width * (scale * target.sample("width", frame) as f32).min(3.);
                let h = height * (scale * target.sample("height", frame) as f32).min(3.);
                Self {
                    left: x - w * 0.5,
                    top: y - h * 0.5,
                    w,
                    h,
                }
            }
            Target::Graphic(t) | Target::Layer(t, _) => {
                if t.style.motion.as_ref().is_some_and(|m| m.composition.is_some()) {
                    let scale = target.sample("size", frame) as f32 * 10.;
                    let (w, h) = (width * scale, height * scale);
                    return Self { left: x - w * 0.5, top: y - h * 0.5, w, h };
                }
                // The packaged helper owns font metrics. Estimate ink bounds
                // here for hit-testing, matching its fix_bounds edge clamp.
                let size = (target.sample("size", frame) as f32 * height).max(8.);
                let chars = t.text.lines().map(|l| l.chars().count()).max().unwrap_or(1);
                let w = (size * (chars as f32 * 0.60 + 0.5)).clamp(18., width);
                let h = (size * (t.text.lines().count() as f32 + 0.35)).clamp(18., height);
                let left = match t.style.align.as_str() {
                    "left" => x,
                    "right" => x - w,
                    _ => x - w * 0.5,
                };
                let ink = Self {
                    left: left.clamp(0., width - w),
                    top: (y - h * 0.5).clamp(0., height - h),
                    w,
                    h,
                };
                let Some(plate) = t.style.plate.as_ref().filter(|p| p.opacity > 0.) else {
                    return ink;
                };
                // Plate and ink are one hit target, including blank padding.
                let px = plate.left((x / width) as f64, &t.style.align) as f32 * width;
                let ph = height * plate.height as f32;
                let left = px.min(ink.left);
                let top = (y - ph * 0.5).min(ink.top);
                Self {
                    left,
                    top,
                    w: (px + plate.width as f32 * width).max(ink.left + ink.w) - left,
                    h: (y + ph * 0.5).max(ink.top + ink.h) - top,
                }
                .visible(width, height)
            }
        }
    }
    fn visible(self, width: f32, height: f32) -> Self {
        let left = self.left.max(0.);
        let top = self.top.max(0.);
        Self {
            left,
            top,
            w: ((self.left + self.w).min(width) - left).max(0.),
            h: ((self.top + self.h).min(height) - top).max(0.),
        }
    }
}

#[derive(Clone, Copy)]
enum Handle {
    Move,
    Scale(f32, f32),
    Edge { sx: f32, sy: f32, start: Bounds },
    Rotate,
}

fn drag(
    base: &Target,
    frame: u64,
    handle: Handle,
    dx: f32,
    dy: f32,
    width: f32,
    height: f32,
) -> Target {
    let mut value = base.clone();
    match handle {
        Handle::Move => {
            value.set(
                "x",
                frame,
                (base.sample("x", frame) + (dx / width) as f64).clamp(0., 1.),
            );
            value.set(
                "y",
                frame,
                (base.sample("y", frame) + (dy / height) as f64).clamp(0., 1.),
            );
        }
        Handle::Scale(sx, sy) => {
            let rect = Bounds::canvas(base, frame, width, height);
            let scale = 1. + (sx * dx / rect.w + sy * dy / rect.h) as f64;
            let (property, min, max) = match base {
                Target::Graphic(_) => ("size", 0.01, 0.3),
                _ => ("scale", 0.1, 3.),
            };
            value.set(
                property,
                frame,
                (base.sample(property, frame) * scale).clamp(min, max),
            );
        }
        Handle::Edge { sx, sy, start } => {
            // Use the fitted, unclipped size from pointer-down. Moving the
            // center half of the applied delta pins the opposite edge.
            let (axis, property, sign, distance, span, canvas) = if sx != 0. {
                ("x", "width", sx, dx, start.w, width)
            } else {
                ("y", "height", sy, dy, start.h, height)
            };
            let scale = base.sample("scale", frame);
            let original = base.sample(property, frame);
            let old_span = (original * scale).min(3.);
            let change = f64::from(sign * distance / span);
            let next = (old_span * (1. + change) / scale).clamp(0.1, 2.);
            let shift =
                f64::from(sign * span / (2. * canvas)) * ((next * scale).min(3.) / old_span - 1.);
            value.set(property, frame, next);
            value.set(
                axis,
                frame,
                (base.sample(axis, frame) + shift).clamp(0., 1.),
            );
        }
        Handle::Rotate => {
            let degrees = dx.atan2(height * 0.5 - dy).to_degrees();
            value.set(
                "rotation",
                frame,
                (base.sample("rotation", frame) + degrees as f64).clamp(-360., 360.),
            );
        }
    }
    value
}

// A portrait gesture changes only its layout. Apply deltas from the
// sampled pose so shared animation curves and landscape placement survive.
fn portrait_drag(original: &Title, base: &Target, next: &Target, frame: u64) -> Target {
    let mut value = original.clone();
    let mut layout = decoration::placement(original);
    layout.x = (layout.x + next.sample("x", frame) - base.sample("x", frame)).clamp(0., 1.);
    layout.y = (layout.y + next.sample("y", frame) - base.sample("y", frame)).clamp(0., 1.);
    layout.size = (layout.size * next.sample("size", frame) / base.sample("size", frame).max(0.01))
        .clamp(0.01, 0.30);
    value.style.portrait = Some(layout);
    Target::Graphic(value)
}

fn item_bounds(
    draft: &Target,
    frame: u64,
    width: f32,
    height: f32,
    clip: Option<&Clip>,
    edit: &Edit,
) -> Bounds {
    let mut bounds = Bounds::canvas(draft, frame, width, height);
    if let Target::Clip(_, m) = draft {
        if m.fit {
            let Some(c) = clip else {
                return bounds;
            };
            let media = &edit.assets[&c.asset];
            let crop = if height > width {
                c.portrait.unwrap_or(c.crop)
            } else {
                c.crop
            };
            let aspect =
                media.width as f32 * crop.w as f32 / (media.height as f32 * crop.h as f32).max(1.);
            let factor = aspect / (width / height);
            let w = bounds.w * factor.min(1.);
            let h = bounds.h / factor.max(1.);
            bounds.left += (bounds.w - w) * 0.5;
            bounds.top += (bounds.h - h) * 0.5;
            bounds.w = w;
            bounds.h = h;
        }
    }
    bounds
}

fn pick(s: &mut Studio, x: f32, y: f32, width: f32, height: f32, tx: &mut Tx, double: bool) {
    let n = &s.nle;
    if n.playing || n.reviewed().is_some() {
        return;
    }
    let at = n.position;
    let hit =
        |b: Bounds| (b.left..=b.left + b.w).contains(&x) && (b.top..=b.top + b.h).contains(&y);
    // A full-canvas composition sits behind captions and titles, regardless
    // of insertion order. Their ink must still win hit testing.
    let graphic = n.edit.titles.iter().rev().filter(|t| {
        t.kind != "adjustment"
            && (t.start..t.end()).contains(&at)
            && t.sample("opacity", at - t.start) > 0.
            && hit(Bounds::canvas(
                &Target::Graphic(t.projected(height > width).into_owned()),
                at - t.start,
                width,
                height,
            ))
    }).min_by_key(|t| t.style.motion.as_ref().is_some_and(|m| m.composition.is_some()));
    if let Some(t) = graphic {
        let id = t.id.clone();
        let composition = t.style.motion.as_ref().is_some_and(|m| m.composition.is_some());
        if titles::selected(s).is_none_or(|current| current.id != id) {
            titles::select_here(s, &id);
        }
        titles::show_inspector(s);
        if let Some(state) = s.nle.ui.title.as_mut() {
            state.portrait = height > width;
            if double {
                state.plate = false;
            }
        }
        if double && !composition {
            s.nle.ui.inspect_text_animate = false;
            tx.focus("Overlay text", false);
        }
        return;
    }
    let clip = n
        .edit
        .clips
        .iter()
        .filter(|c| c.lane > 0 && n.edit.visible(c) && (c.start..c.end()).contains(&at))
        .filter(|c| {
            let frame = c.source_in + at - c.start;
            c.transform.sample("opacity", frame) > 0.
                && hit(item_bounds(
                    &Target::clip(c),
                    frame,
                    width,
                    height,
                    Some(c),
                    &n.edit,
                ))
        })
        .max_by_key(|c| c.lane)
        .map(|c| c.id.clone());
    let n = &mut s.nle;
    if n.selected != clip {
        n.ui.transcript_page = 0;
    }
    n.ui.title = None;
    n.ui.transition = None;
    n.ui.inspect_audio = false;
    n.ui.inspect_page = 0;
    n.ui.motion_handles = clip.is_some();
    n.selected = clip;
    if n.selected.is_some() {
        titles::show_inspector(s);
    }
}

pub(in crate::rune_studio::timeline::inspector) fn canvas(
    s: &Studio,
    monitor: El,
    width: f32,
    height: f32,
) -> El {
    let n = &s.nle;
    if n.reviewed().is_some() || n.playing || width < 32. || height < 32. {
        return monitor;
    }
    let monitor = monitor.child(
        el().key(if width < height {
            "pick-portrait"
        } else {
            "pick-landscape"
        })
        .absolute(0., 0.)
        .size(width, height)
        .on_drag(move |s: &mut Studio, d, tx| {
            if d.phase == Phase::Up && !d.cancelled() && d.dx.abs() < 3. && d.dy.abs() < 3. {
                pick(s, d.x, d.y, width, height, tx, d.clicks >= 2);
            }
        }),
    );
    let revision = n.edit.revision;
    let at = n.position;
    let portrait = height > width;
    let (base, draft, frame) = if let Some(t) =
        titles::selected(s).filter(|t| t.kind != "adjustment" && (t.start..t.end()).contains(&at))
    {
        let candidate = match n.ui.changing.as_ref() {
            Some(Op::Title { value }) if value.id == t.id => value,
            _ => t,
        };
        (
            Target::Graphic(t.projected(portrait).into_owned()),
            Target::Graphic(candidate.projected(portrait).into_owned()),
            at - t.start,
        )
    } else if let Some(c) = selected(s).filter(|c| {
        n.ui.motion_handles
            && c.lane > 0
            && !n.edit.lane(c.lane).locked
            && n.edit.visible(c)
            && (c.start..c.end()).contains(&at)
    }) {
        let candidate = match n.ui.changing.as_ref() {
            Some(Op::Transform { id, value }) if *id == c.id => {
                Target::Clip(id.clone(), value.clone())
            }
            _ => Target::clip(c),
        };
        (Target::clip(c), candidate, c.source_in + (at - c.start))
    } else {
        return monitor;
    };
    let start = item_bounds(&base, frame, width, height, selected(s), &n.edit);
    let bounds =
        item_bounds(&draft, frame, width, height, selected(s), &n.edit).visible(width, height);
    if bounds.w < 8. || bounds.h < 8. {
        return monitor;
    }
    let handler = |handle: Handle| {
        let base = base.clone();
        move |s: &mut Studio, d: &mut rune::Drag, tx: &mut Tx| {
            if d.phase == Phase::Down {
                s.nle.ui.revision = Some(revision);
                if matches!(base, Target::Graphic(_)) {
                    if let Some(state) = s.nle.ui.title.as_mut() {
                        state.portrait = portrait;
                    }
                }
                return;
            }
            if d.cancelled() || (d.dx.abs() < 1. && d.dy.abs() < 1.) {
                if s.nle.ui.changing.take().is_some() {
                    s.nle.preview(None);
                }
                if d.phase == Phase::Up && !d.cancelled() && matches!(handle, Handle::Move) {
                    pick(
                        s,
                        bounds.left + d.x,
                        bounds.top + d.y,
                        width,
                        height,
                        tx,
                        d.clicks >= 2,
                    );
                }
                if d.cancelled() || d.phase == Phase::Up {
                    s.nle.ui.revision = None;
                }
                return;
            }
            let mut candidate = drag(&base, frame, handle, d.dx, d.dy, width, height);
            if matches!(handle, Handle::Move) && !s.nle.ui.free {
                for (axis, pixels) in [("x", width), ("y", height)] {
                    let current = candidate.sample(axis, frame);
                    for anchor in [0.05, 0.5, 0.95] {
                        if (current - anchor).abs() * f64::from(pixels) < 3. {
                            candidate.set(axis, frame, anchor);
                            break;
                        }
                    }
                }
            }
            if portrait {
                if let Target::Graphic(item) = &candidate {
                    let Some(original) = titles::selected(s).filter(|t| t.id == item.id) else {
                        return;
                    };
                    candidate = portrait_drag(original, &base, &candidate, frame);
                }
            }
            adjust(s, d, revision, candidate.op());
        }
    };
    let handles = el()
        .key("motion-bounds")
        .absolute(bounds.left, bounds.top)
        .size(bounds.w, bounds.h)
        .cursor(Cursor::Grab)
        .border(1., color(MINT))
        .on_drag(handler(Handle::Move));
    let clip = matches!(base, Target::Clip(..));
    let handles = resize_grips(
        handles,
        "motion",
        bounds.w,
        bounds.h,
        clip,
        MINT,
        |grip, sx, sy| {
            let handle = if sx == 0. || sy == 0. {
                Handle::Edge { sx, sy, start }
            } else {
                Handle::Scale(sx, sy)
            };
            grip.on_drag(handler(handle))
        },
    );
    let monitor = if n.ui.changing.is_some() {
        let x = draft.sample("x", frame);
        let y = draft.sample("y", frame);
        let info = if matches!(draft, Target::Graphic(_)) {
            format!(
                "{:.0}%  ·  {:.0}%  ·  {:.1}%",
                x * 100.,
                y * 100.,
                draft.sample("size", frame) * 100.
            )
        } else {
            format!(
                "{:.0}%  ·  {:.0}°",
                draft.sample("scale", frame) * 100.,
                draft.sample("rotation", frame)
            )
        };
        monitor.child(
            el().absolute(
                (width * 0.5 - 62.).max(0.),
                (bounds.top + bounds.h + 4.).min(height - 21.),
            )
            .size(124., 20.)
            .fill(color(LINE))
            .radius(4.)
            .center()
            .child(title(info, 10., 550., WHITE)),
        )
    } else {
        monitor
    };
    let mut monitor = monitor.child(handles);
    // Keep the rotation control clear of the top resize strip, including
    // when full-frame footage has no letterbox space above it.
    if clip && bounds.w >= 42. && (bounds.top >= 22. || bounds.h >= 54.) {
        let top = if bounds.top >= 22. {
            bounds.top - 19.
        } else {
            bounds.top + 15.
        };
        monitor = monitor.child(
            el().key("motion-rotate")
                .absolute(bounds.left + bounds.w * 0.5 - 6., top)
                .size(12., 12.)
                .radius(6.)
                .fill(color(WHITE))
                .border(1., color(LINE))
                .cursor(Cursor::Grab)
                .help("Drag left or right to rotate")
                .on_drag(handler(Handle::Rotate)),
        );
    }
    monitor
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canvas_edits_follow_a_keyed_curve_and_leave_other_values_intact() {
        let mut m = Transform::default();
        put_key(&mut m.keys, "x", 4, 0.2);
        put_key(&mut m.keys, "x", 24, 0.8);
        let base = Target::Clip("sample".into(), m);
        let next = drag(&base, 14, Handle::Move, 100., -100., 1000., 500.);
        assert!((next.sample("x", 14) - 0.6).abs() < 0.0001);
        assert_eq!(next.sample("x", 4), 0.2);
        assert_eq!(next.sample("x", 24), 0.8);
        assert!((next.sample("y", 14) - 0.3).abs() < 0.0001);
        assert_eq!(base.sample("x", 14), 0.5);
        let scaled = drag(&next, 14, Handle::Scale(1., 1.), 500., 250., 1000., 500.);
        assert_eq!(scaled.sample("scale", 14), 2.);
        let rect = Bounds::canvas(&scaled, 14, 1000., 500.).visible(1000., 500.);
        assert!(rect.left >= 0. && rect.top >= 0. && rect.w <= 1000. && rect.h <= 500.);
    }

    #[test]
    fn portrait_moves_preserve_original_title_motion_and_plate() {
        let mut original = Title {
            text: "Speaker".into(),
            duration: 100,
            ..Default::default()
        };
        crate::nle::set_overlays::lower_third(&mut original);
        put_key(&mut original.style.keys, "x", 0, 0.05);
        put_key(&mut original.style.keys, "x", 30, 0.18);
        let base = Target::Graphic(original.projected(true).into_owned());
        let shifted = drag(&base, 15, Handle::Move, 54., -192., 1080., 1920.);
        let Target::Graphic(next) = portrait_drag(&original, &base, &shifted, 15) else {
            unreachable!()
        };
        let view = next.projected(true);
        assert!((view.sample("x", 15) - base.sample("x", 15) - 0.05).abs() < 0.0001);
        assert!((view.sample("y", 15) - base.sample("y", 15) + 0.10).abs() < 0.0001);
        assert_eq!(next.style.keys, original.style.keys);
        assert_eq!(next.style.plate, original.style.plate);
        assert_eq!(next.x, original.x);
        assert_eq!(next.y, original.y);
        assert_eq!(next.size, original.size);
    }

    #[test]
    fn text_handles_clamp_to_both_aspect_ratios() {
        let t = Target::Graphic(Title {
            text: "A long title".into(),
            x: 0.99,
            y: 0.01,
            ..Default::default()
        });
        for (width, height) in [(1080., 1920.), (1920., 1080.)] {
            let rect = Bounds::canvas(&t, 0, width, height);
            assert!(
                rect.left >= 0.
                    && rect.top >= 0.
                    && rect.left + rect.w <= width
                    && rect.top + rect.h <= height
            );
            let scaled = drag(&t, 0, Handle::Scale(1., 1.), 10000., 10000., width, height);
            assert_eq!(scaled.sample("size", 0), 0.3);
        }
    }
}
