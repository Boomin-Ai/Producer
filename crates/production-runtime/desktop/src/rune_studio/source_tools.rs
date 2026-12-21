//! Direct manipulation of the actual Program surfaces. Rune owns selection and
//! handles only. The engine owns both the transient and saved composition.
use super::*;
use crate::live_sources::{Change, Hit, Target, Transform};
use producer_production_contract::editorial::Grade;
use rune::{Cursor, Drag, Key, KeyEvent, Phase};

#[derive(Default)]
pub(super) struct Ui {
    #[cfg(debug_assertions)]
    pub(super) rehearsal: bool,
    pub(super) locked: bool,
    selected: Option<Target>,
    crop: bool,
    serial: u64,
    gesture: Option<Gesture>,
    grade_start: Option<(Hit, u64)>,
    pub(super) curve_channel: usize,
    pub(super) input: bool,
    pub(super) resonance: bool,
    pub(super) world_layer: Option<usize>,
    pub(super) world_drag: Option<(usize, &'static str, f64)>,
    pub(super) resonance_drag: Option<(&'static str, f64)>,
    pub(super) popup: bool,
    pub(super) folds: u8,
    pub(super) reorder: Option<panels::SourceDrag>,
}
impl Ui {
    pub(super) fn dragging(&self) -> bool {
        self.gesture.is_some() || self.grade_start.is_some()
    }
    fn token(&mut self) -> u64 {
        self.serial = self.serial.wrapping_add(1).max(1);
        self.serial
    }
}
#[derive(Clone, Copy)]
enum Action {
    Move,
    Resize(f32, f32),
    Rotate,
    Radius,
}
struct Gesture {
    hit: Hit,
    action: Action,
    view: [f32; 2],
    token: u64,
    crop: bool,
}
pub(super) fn available(s: &Studio) -> bool {
    s.page == Page::Studio
        && !s.nle.private()
        && !s.editing_docks
        && s.editor.is_none()
        && s.room_transition.is_none()
        && s.live.as_ref().is_some_and(|l| {
            !l.snapshot.previewing
                && !l.snapshot.edit_on_output
                && l.snapshot.program_kind != "timeline"
                && !l.guest_view.load(Ordering::Acquire)
                && !l.reviewing.load(Ordering::Acquire)
        })
}
pub(super) fn resonance_values(s: &Studio) -> Option<&serde_json::Value> {
    let snap = &s.live.as_ref()?.snapshot;
    if snap.project.mounted_set.as_deref() != Some(snap.project.scene.as_str())
        || snap.program_kind != "set"
        || !available(s)
    {
        return None;
    }
    crate::authored_set::motion::resonance_values(&snap.project)
}
fn matches_view(l: &Live, t: &Target) -> bool {
    let snap = &l.snapshot;
    snap.program_revision == t.revision
        && snap.project.active_scene == t.scene.as_ref()
        && !matches!(
            (snap.project.canvas.view, t.output),
            (CanvasView::Landscape, 1) | (CanvasView::Vertical, 0)
        )
}
pub(super) fn visible(s: &Studio) -> Vec<Hit> {
    if s.source_tools.locked || !available(s) {
        return Vec::new();
    }
    let l = s.live.as_ref().unwrap();
    let mut hits = l.handle.live_sources.visible();
    hits.retain(|h| matches_view(l, &h.target));
    hits
}
fn active(s: &Studio, t: &Target) -> bool {
    !s.source_tools.locked
        && available(s)
        && s.live
            .as_ref()
            .is_some_and(|l| matches_view(l, t) && l.handle.live_sources.contains(t))
}
pub(super) fn cancel(s: &mut Studio) {
    if let (Some(g), Some(l)) = (s.source_tools.gesture.take(), &s.live) {
        l.handle.live_sources.finish(g.token, None);
    }
    if let (Some((_, token)), Some(l)) = (s.source_tools.grade_start.take(), &s.live) {
        l.handle.live_sources.finish(token, None);
    }
}
pub(super) fn clear(s: &mut Studio) {
    cancel(s);
    s.source_tools.selected = None;
    s.source_tools.popup = false;
    s.source_tools.input = false;
    s.source_tools.resonance = false;
    s.source_tools.resonance_drag = None;
    s.source_tools.world_drag = None;
    s.source_tools.crop = false;
}
pub(super) fn check(s: &mut Studio, tx: &mut Tx) {
    #[cfg(debug_assertions)]
    if s.source_tools.rehearsal && inspect_source(s, "camera") {
        s.source_tools.rehearsal = false;
    }
    if s.source_tools
        .selected
        .as_ref()
        .is_some_and(|t| !active(s, t))
    {
        if s.source_tools.dragging() {
            tx.cancel_pointer();
        }
        clear(s);
    }
}
fn select(s: &mut Studio, t: &Target) {
    if s.source_tools.selected.as_ref() != Some(t) {
        clear(s);
        s.source_tools.selected = Some(t.clone());
    }
    s.source_tools.popup = true;
}

pub(super) fn selected(s: &Studio) -> Option<Hit> {
    let t = s.source_tools.selected.as_ref()?;
    visible(s).into_iter().find(|h| h.target == *t)
}

pub(super) fn id(h: &Hit) -> &str {
    h.target.input()
}

// Use the same selection as a click on Program. Prefer the already selected
// output when the same input appears in landscape and portrait.
pub(super) fn inspect_source(s: &mut Studio, source: &str) -> bool {
    let Some(h) = selected(s)
        .filter(|h| id(h) == source)
        .or_else(|| visible(s).into_iter().find(|h| id(h) == source))
    else {
        return false;
    };
    select(s, &h.target);
    s.source = None;
    s.compact_control = None;
    s.quick_controls.collapse();
    s.source_tools.input = false;
    s.source_tools.resonance = false;
    true
}

pub(super) fn grade_origin(s: &Studio, hit: &Hit) -> Grade {
    s.source_tools
        .grade_start
        .as_ref()
        .filter(|(h, _)| h.target == hit.target)
        .map_or(hit, |(h, _)| h)
        .value
        .grade
        .clone()
}

pub(super) fn grade_change(s: &mut Studio, hit: &Hit, drag: Option<&Drag>, grade: Grade) {
    if !active(s, &hit.target) || s.source_tools.selected.as_ref() != Some(&hit.target) {
        cancel(s);
        return;
    }
    let Some(d) = drag else {
        apply(
            s,
            hit,
            Transform {
                grade,
                ..hit.value.clone()
            },
        );
        return;
    };
    if d.cancelled() {
        cancel(s);
        return;
    }
    if d.phase == Phase::Down {
        cancel(s);
        let token = s.source_tools.token();
        s.source_tools.grade_start = Some((hit.clone(), token));
    }
    let Some((base, token)) = s.source_tools.grade_start.as_ref() else {
        return;
    };
    if base.target != hit.target {
        cancel(s);
        return;
    }
    let change = Change {
        target: base.target.clone(),
        token: *token,
        value: Transform {
            grade,
            ..base.value.clone()
        },
    };
    if change.value == base.value || !change.value.valid() {
        s.live
            .as_ref()
            .unwrap()
            .handle
            .live_sources
            .finish(*token, None);
    } else if d.phase == Phase::Up {
        submit(s, change);
    } else {
        s.live.as_ref().unwrap().handle.live_sources.preview(change);
    }
    if d.phase == Phase::Up {
        s.source_tools.grade_start = None;
    }
}
fn submit(s: &mut Studio, change: Change) {
    let Some(l) = &mut s.live else {
        return;
    };
    let token = change.token;
    l.handle.live_sources.preview(change.clone());
    if let Err(e) = l.handle.send(RoomCommand::LiveSource(change)) {
        l.handle.live_sources.finish(token, None);
        s.error = e.to_string();
    }
}
pub(super) fn apply(s: &mut Studio, hit: &Hit, value: Transform) {
    if !active(s, &hit.target) || !value.valid() || value == hit.value {
        return;
    }
    let token = s.source_tools.token();
    submit(
        s,
        Change {
            target: hit.target.clone(),
            value,
            token,
        },
    );
}

fn keep_visible(rect: &mut [f32; 4], view: [f32; 2]) {
    for i in 0..2 {
        let grip = (14. / view[i]).min(rect[i + 2] * 0.5).min(0.5);
        rect[i] = rect[i].clamp(grip - rect[i + 2], 1. - grip);
    }
}
fn shifted(mut rect: [f32; 4], delta: [f32; 2], view: [f32; 2], snap: bool) -> [f32; 4] {
    for i in 0..2 {
        rect[i] += delta[i] / view[i];
        if snap {
            let gap = 1. - rect[i + 2];
            for edge in [0., gap, 0.5 * gap] {
                if (rect[i] - edge).abs() * view[i] < 5. {
                    rect[i] = edge;
                    break;
                }
            }
        }
    }
    keep_visible(&mut rect, view);
    rect
}

impl Gesture {
    fn update(&self, delta: [f32; 2], shift: bool, snap: bool) -> Transform {
        let hit = &self.hit;
        let mut v = hit.value.clone();
        let mut r = hit.current();
        let mut uv = hit.crop();
        let [dx, dy] = delta;
        let (sin, cos) = hit.rotation().sin_cos();
        let view = self.view;
        let local = [dx * cos + dy * sin, dy * cos - dx * sin];
        match self.action {
            Action::Radius => unreachable!(),
            Action::Move if self.crop => {
                for i in 0..2 {
                    uv[i] = (uv[i] - local[i] * uv[i + 2] / (r[i + 2] * view[i]))
                        .clamp(0., (1. - uv[i + 2]).max(0.));
                }
                if uv != hit.crop() {
                    v.uv = Some(uv);
                }
            }
            Action::Move => v.rect = Some(shifted(r, delta, view, snap)),
            Action::Rotate => {
                let arm = (r[3] * view[1] * 0.5 - 16.).max(1.);
                let mut angle = (sin * arm + dx).atan2(cos * arm - dy);
                let step = std::f32::consts::FRAC_PI_4;
                let nearest = (angle / step).round() * step;
                if shift || (snap && (angle - nearest).abs() < 0.05) {
                    angle = nearest;
                }
                v.rotation = Some(angle);
            }
            Action::Resize(sx, sy) => {
                let side = [sx, sy];
                let old = [r[2] * view[0], r[3] * view[1]];
                let mut size = old;
                if sx != 0. && sy != 0. && !shift && !self.crop {
                    let factor = 1.
                        + (local[0] * sx * old[0] + local[1] * sy * old[1])
                            / (old[0] * old[0] + old[1] * old[1]);
                    let factor = factor
                        .max((24. / old[0].min(old[1])).min(1.))
                        .min(8. / r[2].max(r[3]));
                    size = old.map(|n| n * factor);
                } else {
                    for i in 0..2 {
                        if side[i] == 0. {
                            continue;
                        }
                        let mut limit = 8. * view[i];
                        if self.crop {
                            let available = if side[i] < 0. {
                                uv[i] + uv[i + 2]
                            } else {
                                1. - uv[i]
                            };
                            limit = limit.min(old[i] * available / uv[i + 2]);
                        }
                        size[i] = (old[i] + side[i] * local[i])
                            .clamp(24_f32.min(old[i]).min(limit), limit);
                        if self.crop {
                            let extent = uv[i + 2] * size[i] / old[i];
                            if side[i] < 0. {
                                uv[i] = (uv[i] + uv[i + 2] - extent).max(0.);
                            }
                            uv[i + 2] = extent;
                        }
                    }
                    if self.crop && uv != hit.crop() {
                        v.uv = Some(uv);
                    }
                }
                // Anchor the opposite grip, even when the picture is rotated.
                let dw = (size[0] - old[0]) * 0.5;
                let dh = (size[1] - old[1]) * 0.5;
                r[0] += (sx * dw * cos - sy * dh * sin - dw) / view[0];
                r[1] += (sx * dw * sin + sy * dh * cos - dh) / view[1];
                r[2] = size[0] / view[0];
                r[3] = size[1] / view[1];
                keep_visible(&mut r, view);
                if r != hit.current() {
                    v.rect = Some(r);
                }
            }
        }
        v
    }
}

fn drag(
    hit: Hit,
    action: Action,
    view: [f32; 2],
    key: String,
) -> impl Fn(&mut Studio, &mut Drag, &mut Tx) {
    move |s, d, tx| {
        if d.cancelled() || !active(s, &hit.target) {
            cancel(s);
            return;
        }
        if d.phase == Phase::Down {
            cancel(s);
            select(s, &hit.target);
            tx.focus(&key, false);
            let token = s.source_tools.token();
            s.source_tools.gesture = Some(Gesture {
                hit: hit.clone(),
                action,
                view,
                token,
                crop: s.source_tools.crop || tx.mods().alt,
            });
        }
        let Some(g) = s.source_tools.gesture.as_ref() else {
            return;
        };
        if g.hit.target != hit.target {
            cancel(s);
            return;
        }
        let value = if matches!(g.action, Action::Radius) {
            let r = ((d.x - 5.) / (d.w - 10.).max(1.)).clamp(0., 1.) * g.hit.max_radius();
            Transform {
                radius: Some(r.round()),
                ..g.hit.value.clone()
            }
        } else if d.dx.abs() < 1. && d.dy.abs() < 1. {
            g.hit.value.clone()
        } else {
            g.update([d.dx, d.dy], tx.mods().shift, !tx.mods().cmd)
        };
        let change = Change {
            target: g.hit.target.clone(),
            value,
            token: g.token,
        };
        if change.value == g.hit.value || !change.value.valid() {
            s.live
                .as_ref()
                .unwrap()
                .handle
                .live_sources
                .finish(g.token, None);
        } else if d.phase == Phase::Up {
            submit(s, change);
        } else {
            s.live.as_ref().unwrap().handle.live_sources.preview(change);
        }
        if d.phase == Phase::Up {
            s.source_tools.gesture = None;
        }
    }
}

pub(super) fn name(s: &Studio, h: &Hit) -> String {
    let id = id(h);
    s.live
        .as_ref()
        .and_then(|l| l.snapshot.project.lanes.iter().find(|l| l.source == id))
        .map_or_else(|| id.to_owned(), |l| l.label.clone())
}
pub(super) fn overlay(
    s: &Studio,
    mut monitor: El,
    layers: &[Hit],
    output: usize,
    view: [f32; 2],
) -> El {
    let [width, height] = view;
    if layers.is_empty() || width < 32. || height < 32. {
        return monitor;
    }
    monitor = monitor.clip_rounded(0.);
    if s.source_tools.selected.is_some() {
        monitor = monitor.child(el().absolute(0., 0.).size(width, height).on_press(clear));
    }
    let mut border = None;
    for (index, h) in layers
        .iter()
        .enumerate()
        .filter(|(_, h)| h.target.output == output)
    {
        let [x, y, w, b] = h.current();
        let (w, b) = (w * width, b * height);
        let key = format!("live-source-{output}-{index}");
        let frame = || {
            el().absolute(x * width, y * height)
                .size(w, b)
                .instant_changes()
                .rotate(h.rotation())
        };
        let pick = h.target.clone();
        monitor = monitor.child(
            frame()
                .key(key.clone())
                .role("button")
                .label(name(s, h))
                .focusable(true)
                .cursor(Cursor::Grab)
                .border(1., color(MINT).alpha(0.))
                .hover_border(color(MINT).alpha(0.65))
                .on_press(move |s| select(s, &pick))
                .on_drag(drag(h.clone(), Action::Move, view, key.clone())),
        );
        if s.source_tools.selected.as_ref() != Some(&h.target) {
            continue;
        }
        let crop = s.source_tools.crop || s.source_tools.gesture.as_ref().is_some_and(|g| g.crop);
        let ink = if crop { 0xffbc5c } else { MINT };
        // Guides stay in the operator UI. They never enter the draw list.
        if s.source_tools
            .gesture
            .as_ref()
            .is_some_and(|g| matches!(g.action, Action::Move) && !g.crop)
        {
            if (x * width + 0.5 * w - 0.5 * width).abs() < 0.5 {
                monitor = monitor.child(
                    el().key("live-guide-x")
                        .absolute(width * 0.5, 0.)
                        .size(1., height)
                        .fill(color(MINT).alpha(0.68)),
                );
            }
            if (y * height + 0.5 * b - 0.5 * height).abs() < 0.5 {
                monitor = monitor.child(
                    el().key("live-guide-y")
                        .absolute(0., height * 0.5)
                        .size(width, 1.)
                        .fill(color(MINT).alpha(0.68)),
                );
            }
        }
        let handles = frame().key("live-handles").border(1., color(ink));
        let mut handles = timeline::resize_grips(handles, "live", w, b, true, ink, |e, sx, sy| {
            e.on_drag(drag(h.clone(), Action::Resize(sx, sy), view, key.clone()))
        });
        if !crop && w >= 70. && b >= 74. {
            handles = handles.child(
                el().key("live-rotate")
                    .absolute(w * 0.5 - 6., 10.)
                    .size(12., 12.)
                    .radius(6.)
                    .fill(color(TEXT))
                    .border(1., color(BG))
                    .cursor(Cursor::Grab)
                    .help("Rotate · Shift snaps to 45°")
                    .on_drag(drag(h.clone(), Action::Rotate, view, key)),
            );
        }
        border = Some(handles);
    }
    if let Some(border) = border {
        monitor = monitor.child(border);
    }
    monitor
}

#[derive(Clone, Copy)]
enum Framing {
    Fit,
    Fill,
    Stretch,
    Center,
    Reset,
}
fn framing(hit: &Hit, mode: Framing) -> Transform {
    if matches!(mode, Framing::Reset) {
        return Transform {
            grade: hit.value.grade.clone(),
            grade_bypass: hit.value.grade_bypass,
            slog3: hit.value.slog3,
            ..Default::default()
        };
    }
    let mut v = hit.value.clone();
    let [_, _, w, h] = hit.current();
    let centered = |w: f32, h: f32| [(1. - w) * 0.5, (1. - h) * 0.5, w, h];
    if matches!(mode, Framing::Center) {
        v.rect = Some(centered(w, h));
        return v;
    }
    let ratio = hit.aspect * hit.pixels[1] / hit.pixels[0];
    let full = [0., 0., 1., 1.];
    v.rect = Some(if matches!(mode, Framing::Fit) {
        centered(ratio.min(1.), ratio.recip().min(1.))
    } else {
        full
    });
    v.uv = Some(if matches!(mode, Framing::Fill) {
        centered(ratio.recip().min(1.), ratio.min(1.))
    } else {
        full
    });
    v.rotation = Some(0.);
    v
}
fn frame(s: &mut Studio, h: &Hit, mode: Framing) {
    s.source_tools.crop = false;
    apply(s, h, framing(h, mode));
}
fn radius(h: &Hit, w: f32) -> El {
    let max = h.max_radius();
    let value = h.rounding();
    let x = (w - 10.) * value / max.max(1.);
    let a = h.clone();
    let b = h.clone();
    let slider = el()
        .key("live-radius")
        .role("slider")
        .label("Corner radius")
        .focusable(true)
        .range_value(value.into(), 0., max.into())
        .range_step(1.)
        .size(w, 24.)
        .cursor(Cursor::ResizeEw)
        .child(
            el().absolute(5., 11.)
                .size(w - 10., 3.)
                .radius(1.5)
                .fill(color(0x45494b)),
        )
        .child(
            el().absolute(5., 11.)
                .size(x, 3.)
                .radius(1.5)
                .fill(color(MINT)),
        )
        .child(
            el().absolute(x, 7.)
                .size(10., 10.)
                .radius(5.)
                .fill(color(TEXT)),
        )
        .on_drag(drag(
            h.clone(),
            Action::Radius,
            [w, 24.],
            "live-radius".into(),
        ))
        .on_step(move |s, d, _| {
            apply(
                s,
                &a,
                Transform {
                    radius: Some((value + d as f32).clamp(0., max)),
                    ..a.value.clone()
                },
            )
        })
        .on_set_value(move |s, d, _| {
            apply(
                s,
                &b,
                Transform {
                    radius: Some((d as f32).clamp(0., max)),
                    ..b.value.clone()
                },
            )
        });
    row()
        .items_center()
        .gap(4.)
        .child(title("Radius", 11., 550., MUTED))
        .child(slider)
        .child(title(format!("{value:.0}"), 11., 550., TEXT).w(30.))
}
pub(super) fn frame_controls(s: &Studio, h: &Hit, width: f32) -> El {
    let mut bar = row().w_full().gap(3.).items_center().flex_wrap();
    bar = bar.child(
        button("live-crop", "Crop", s.source_tools.crop, |s| {
            s.source_tools.crop = !s.source_tools.crop
        })
        .h(24.)
        .px(6.)
        .help("Drag an edge to crop or drag inside to reframe. Option-drag also crops."),
    );
    for (mode, key, label, help) in [
        (
            Framing::Fit,
            "live-fit",
            "Fit",
            "Fit entire source in output",
        ),
        (
            Framing::Fill,
            "live-fill",
            "Fill",
            "Fill output without stretching",
        ),
        (Framing::Center, "live-center", "Center", "Center on output"),
        (
            Framing::Reset,
            "live-reset",
            "Reset",
            "Restore this source’s original framing",
        ),
    ] {
        let hit = h.clone();
        bar = bar.child(
            button(key, label, false, move |s| frame(s, &hit, mode))
                .h(24.)
                .px(6.)
                .help(help),
        );
    }

    col()
        .w_full()
        .gap(2.)
        .child(bar)
        .child(radius(h, (width - 122.).clamp(48., 242.)))
}
pub(super) fn toolbar(s: &Studio, layers: &[Hit], available: f32) -> El {
    let locked = s.source_tools.locked;
    let mut bar = row().key("live-tools").gap(4.).items_center();
    let selected = layers
        .iter()
        .position(|h| s.source_tools.selected.as_ref() == Some(&h.target));
    if let Some(i) = selected {
        let h = &layers[i];
        let next = layers[(i + 1) % layers.len()].target.clone();
        if layers.len() > 1 {
            let label = if available > 880. {
                format!("{}  ›", name(s, h))
            } else {
                "Next".to_owned()
            };
            bar = bar.child(
                button("live-next", label, false, move |s| select(s, &next))
                    .h(24.)
                    .px(5.)
                    .max_w(118.)
                    .help("Select next source, including those behind this one"),
            );
        }
        // When a small center grid folds to a single tab, the popover may
        // still be needed. Never hide its shortcut behind an inactive cell.
        let inspector_open = s.live.as_ref().is_some_and(|l| {
            let ws = &l.snapshot.project.workspace;
            ws.panel_mounted(PanelId::Inspector)
                && (!ws.centered(PanelId::Inspector) || ws.center_grid().len() == 1)
        });
        if !inspector_open {
            bar = bar.child(
                button("live-inspect", "Inspector", false, |s| {
                    s.source_tools.popup = true;
                    s.source_tools.input = false;
                    s.source_tools.resonance = false;
                })
                .label("Inspect live source")
                .help("Framing, color and input settings")
                .h(24.)
                .px(6.),
            );
        }
    } else if resonance_values(s).is_some() && s.live.as_ref().is_some_and(|live| {
        let ws = &live.snapshot.project.workspace;
        !ws.layout.maximized && !ws.panel_mounted(PanelId::Inspector)
    }) {
        bar = bar.child(
            command("open-resonance", if resonance_values(s).is_some_and(|v| v["world"].is_object()) { "World" } else { "Resonance" }, false, RoomCommand::Workspace {
                command: WorkspaceCommand::Activate { panel: PanelId::Inspector },
            })
            .help("Open set controls in Inspector")
            .h(24.)
            .px(6.),
        );
    } else if !locked && !layers.is_empty() && available > 570. {
        bar = bar.child(title("Select a source to edit", 11., 500., MUTED).px(4.));
    }
    bar.child(
        panels::tool(
            "live-source-lock",
            if locked {
                "track-locked"
            } else {
                "track-unlocked"
            },
            if locked {
                "Unlock live framing"
            } else {
                "Lock live framing to prevent accidental changes on output"
            },
            locked,
            move |s| {
                clear(s);
                s.source_tools.locked = !locked;
            },
        )
        .size(26., 25.),
    )
}

pub(super) fn key(s: &mut Studio, event: &KeyEvent, tx: &mut Tx) -> bool {
    if s.source_tools.dragging()
        || s.source_tools.selected.is_none()
        || s.desk_ui.monitor_menu.is_some()
        || !(tx.focus_within("live-tools")
            || (event.key == Key::Escape && tx.focus_within("live-inspector"))
            || tx.focused().is_some_and(|k| k.starts_with("live-source-")))
    {
        return false;
    }
    if event.key == Key::Escape {
        clear(s);
        return true;
    }
    let hits = visible(s);
    let Some(h) = hits
        .iter()
        .find(|h| s.source_tools.selected.as_ref() == Some(&h.target))
    else {
        return false;
    };
    match event.key {
        Key::Command('f') => frame(s, h, Framing::Fit),
        Key::Command('d') => frame(s, h, Framing::Center),
        Key::Command('r') => frame(s, h, Framing::Reset),
        Key::Command('s') => frame(s, h, Framing::Stretch),
        Key::Up | Key::Down | Key::Left | Key::Right if !event.mods.cmd && !event.mods.alt => {
            let step = if event.mods.shift { 10. } else { 1. };
            let d = match event.key {
                Key::Up => [0., -step],
                Key::Down => [0., step],
                Key::Right => [step, 0.],
                _ => [-step, 0.],
            };
            apply(
                s,
                h,
                Transform {
                    rect: Some(shifted(h.current(), d, h.pixels, false)),
                    ..h.value.clone()
                },
            );
        }
        _ => return false,
    }
    true
}

#[cfg(test)]
#[path = "live_source_tests.rs"]
mod tests;
