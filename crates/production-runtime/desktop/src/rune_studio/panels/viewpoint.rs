//! The selected Set layout owns the viewpoint. A drag previews an absolute
//! pose from its starting camera. Only releasing the pointer writes the room.
use super::*;
use crate::engine::CameraCue;
use crate::model::{SetCamera as Camera, SetCameraAction as Action, SetLayoutPair};
use rune::{Drag, Key, Phase};
pub(in crate::rune_studio) mod hotkeys;
mod stage;
pub(super) use stage::post_strip;

#[derive(Clone, PartialEq)]
struct Target {
    set: String,
    layout: SetLayoutPair,
}

impl Target {
    fn selected(&self, s: &Studio) -> bool {
        s.live.as_ref().is_some_and(|live| {
            live.snapshot.can_move_set_camera(&self.set, &self.layout)
                && set_control_target(s, &live.snapshot)
                    .is_some_and(|t| t.key == self.set && t.pair == self.layout)
        })
    }

    fn command(&self, action: Action) -> RoomCommand {
        RoomCommand::SetCamera {
            set: self.set.clone(),
            layout: self.layout.clone(),
            action,
        }
    }

    fn apply(&self, s: &mut Studio, action: Action) {
        if self.selected(s) {
            s.send(self.command(action));
        }
    }
}

#[derive(Default, Clone, Copy, PartialEq)]
enum Mode {
    #[default]
    Orbit,
    Truck,
    Look,
}

impl Mode {
    fn motion(self, dx: f32, dy: f32) -> Action {
        // Orbit moves the eye. Look moves the aim point, hence the reversed angles.
        match self {
            Self::Orbit => Action::Orbit {
                yaw: dx * 0.48,
                pitch: -dy * 0.48,
            },
            Self::Truck => Action::Truck {
                right: dx / 180.,
                up: -dy / 180.,
            },
            Self::Look => Action::Look {
                yaw: -dx * 0.32,
                pitch: dy * 0.32,
            },
        }
    }
}

struct Gesture {
    target: Target,
    origin: Camera,
    pose: Camera,
    reticle: [f32; 2],
}

#[derive(Default)]
pub(in crate::rune_studio) struct State {
    mode: Mode,
    flight: Option<hotkeys::Flight>,
    gesture: Option<Gesture>,
    pending: Option<(Gesture, mpsc::Receiver<serde_json::Value>)>,
    cue: Option<(CameraCue, mpsc::Receiver<serde_json::Value>)>,
    stage: stage::State,
}

// Keep the readout at the released position until the engine acknowledges it.
pub(in crate::rune_studio) fn poll(s: &mut Studio) -> bool {
    if stage::poll(s) {
        return true;
    }
    if let Some((_, reply)) = &s.viewpoint.cue {
        let result = reply.try_recv();
        if !matches!(result, Err(mpsc::TryRecvError::Empty)) {
            let (cue, _) = s.viewpoint.cue.take().unwrap();
            if matches!(&result, Ok(data) if data["ok"] == true) {
                if let Err(error) = cue.apply_timeline(&mut s.nle) {
                    s.error = error.to_string();
                }
                if let Some(live) = &mut s.live {
                    live.accept_snapshot(live.handle.snapshot(), s.desk_ui.switching());
                }
            } else {
                s.error = result
                    .ok()
                    .and_then(|v| v["error"].as_str().map(str::to_owned))
                    .unwrap_or_else(|| "Cue interrupted".into());
            }
            return true;
        }
    }
    if s.viewpoint
        .gesture
        .as_ref()
        .is_some_and(|g| !g.target.selected(s))
    {
        let target = s.viewpoint.gesture.take().unwrap().target;
        if let Some(live) = &s.live {
            live.handle.preview_set_camera(&target.set, &target.layout, None);
        }
        return true;
    }
    let Some((_, reply)) = &s.viewpoint.pending else {
        return false;
    };
    let result = reply.try_recv();
    if matches!(result, Err(mpsc::TryRecvError::Empty)) {
        return false;
    }
    let (gesture, _) = s.viewpoint.pending.take().unwrap();
    if let Some(live) = &mut s.live {
        if !matches!(&result, Ok(value) if value["ok"] == true) {
            if s.viewpoint.gesture.is_none() {
                live.handle
                    .preview_set_camera(&gesture.target.set, &gesture.target.layout, None);
            }
            s.error = result
                .ok()
                .and_then(|v| v["error"].as_str().map(str::to_owned))
                .unwrap_or_else(|| "Viewpoint update interrupted".into());
        }
        live.accept_snapshot(live.handle.snapshot(), s.desk_ui.switching());
    }
    true
}

fn drag(
    s: &mut Studio,
    d: &Drag,
    target: &Target,
    camera: Camera,
    reticle: [f32; 2],
    motion: impl FnOnce(Camera) -> Option<Action>,
) {
    if d.phase == Phase::Down {
        s.viewpoint.gesture = Some(Gesture {
            target: target.clone(),
            origin: camera,
            pose: camera,
            reticle,
        });
    }
    let Some(mut gesture) = s.viewpoint.gesture.take() else {
        return;
    };
    let Some(live) = &s.live else { return };
    let cancel = || {
        live.handle
            .preview_set_camera(&gesture.target.set, &gesture.target.layout, None)
    };
    if d.cancelled() || gesture.target != *target || !target.selected(s) {
        cancel();
        return;
    }
    gesture.reticle = reticle;
    let origin = gesture.origin;
    gesture.pose = match motion(origin) {
        Some(action) => origin.moved(action).unwrap_or(gesture.pose),
        None => origin,
    };
    if d.phase != Phase::Up {
        let pose = (gesture.pose != origin).then_some(gesture.pose);
        live.handle.preview_set_camera(&target.set, &target.layout, pose);
        s.viewpoint.gesture = Some(gesture);
    } else if gesture.pose == origin {
        cancel();
    } else {
        match live
            .handle
            .submit(target.command(Action::Pose { camera: gesture.pose }))
        {
            Ok(reply) => s.viewpoint.pending = Some((gesture, reply)),
            Err(e) => {
                cancel();
                s.error = e.to_string();
            }
        }
    }
}

fn navigation(mode: Mode) -> El {
    let mut strip = controls::segmented_group("Viewpoint movement").w_full();
    for (choice, label, help) in [
        (Mode::Orbit, "Orbit", "Circle the point in focus"),
        (Mode::Truck, "Truck", "Move the camera sideways or vertically"),
        (Mode::Look, "Look", "Turn the camera in place"),
    ] {
        strip = strip.child(
            controls::segment(format!("viewpoint-{label}"), label, choice == mode, move |s| {
                s.viewpoint.mode = choice;
            })
            .w(0.)
            .px(2.)
            .h(23.)
            .help(help),
        );
    }
    strip
}

fn pad(
    target: &Target,
    camera: Camera,
    mode: Mode,
    offset: [f32; 2],
    width: f32,
    custom_keys: bool,
) -> El {
    let key_target = target.clone();
    let drag_target = target.clone();
    let hint = match mode {
        Mode::Orbit => "Drag to orbit",
        Mode::Truck => "Drag to move",
        Mode::Look => "Drag to look",
    };
    let help = if custom_keys {
        format!("{hint} · Hold a camera key to travel, Shift for more speed. Choose keys in Edit Set → Hotkeys.")
    } else {
        format!("{hint} · Use the arrow keys to adjust, W and S to travel, and Shift for larger steps")
    };
    let mut pad = el()
        .key("viewpoint-pad")
        .role("group")
        .focusable(true)
        .label(help.clone())
        .help(help)
        .w_full()
        .min_w(0.)
        .h(59.)
        .min_h(59.)
        .center()
        .cursor(rune::Cursor::Crosshair)
        .focus_ring(2., 1., color(MINT))
        .radius(frame::RADIUS)
        .clip_rounded(frame::RADIUS)
        .gradient(color(theme::ROW), color(BG))
        .border(1., color(theme::TRANSPORT_BORDER));
    // Center the guides with flex layout, including when the dock is being resized.
    let mut vertical = row().absolute(0., 0.).w_full().h_full();
    for i in 0..8 {
        if i > 0 {
            vertical = vertical.child(el().w(1.).h_full().fill(color(theme::GRIP).alpha(if i == 4 {
                0.5
            } else {
                0.18
            })));
        }
        vertical = vertical.child(el().w(0.).grow(1.));
    }
    pad = pad.child(vertical);
    for y in [14., 29., 44.] {
        pad = pad.child(
            el().absolute(0., y)
                .w_full()
                .h(1.)
                .fill(color(theme::GRIP).alpha(if y == 29. { 0.5 } else { 0.18 })),
        );
    }
    if width >= 205. && offset == [0., 0.] {
        pad = pad.child(
            row()
                .absolute(0., 42.)
                .w_full()
                .px(7.)
                .items_center()
                .child(title(hint, 10., 520., MUTED))
                .child(el().grow(1.))
                .child(title(if custom_keys { "Edit Set · Hotkeys" } else { "W / S   Fly" }, 10., 520., MUTED)),
        );
    }
    pad.child(
        el().size(19., 19.)
            .radius(9.5)
            .center()
            .offset(offset[0], offset[1])
            .border(1.2, color(MINT))
            .fill(color(PANEL))
            .child(el().size(5., 5.).radius(2.5).fill(color(MINT))),
    )
    .on_drag(move |s: &mut Studio, d, _| {
        let x = (d.w / 2. - 13.).max(0.);
        let offset = [d.dx.clamp(-x, x), d.dy.clamp(-17., 17.)];
        drag(s, d, &drag_target, camera, offset, |_| {
            (d.dx != 0. || d.dy != 0.).then(|| mode.motion(d.dx, d.dy))
        });
    })
    .on_key_preview(move |s: &mut Studio, event, tx| {
        if custom_keys {
            return hotkeys::press(s, event, tx);
        }
        if event.mods.cmd || event.mods.alt || event.mods.ctrl || s.viewpoint.gesture.is_some() {
            return false;
        }
        let step = if event.mods.shift { 15. } else { 3. };
        let travel = camera.distance() * step / 120.;
        let action = match &event.key {
            Key::Left => mode.motion(-step, 0.),
            Key::Right => mode.motion(step, 0.),
            Key::Up => mode.motion(0., -step),
            Key::Down => mode.motion(0., step),
            Key::Text(t) if t.eq_ignore_ascii_case("w") => Action::Fly { forward: travel },
            Key::Text(t) if t.eq_ignore_ascii_case("s") => Action::Fly { forward: -travel },
            _ => return false,
        };
        key_target.apply(s, action);
        true
    })
}

const KNOB: f32 = 11.;

fn slider_track(key: String, label: &'static str, help: &'static str, ratio: f32, spectrum: bool) -> El {
    let mut track = row()
        .key(key)
        .role("slider")
        .label(label)
        .help(help)
        .focusable(true)
        .focus_ring(2., 1., color(MINT))
        .cursor(rune::Cursor::ResizeEw)
        .h(23.)
        .min_w(0.)
        .w(0.)
        .grow(1.)
        .items_center();
    if spectrum {
        track = track.child(
            el().pin(Some(3.), Some(9.5), Some(3.), None)
                .h(4.)
                .radius(2.)
                .linear_gradient(
                    std::f32::consts::FRAC_PI_2,
                    [
                        (0., color(0x8d36fb)),
                        (0.2, color(0x1983ff)),
                        (0.4, color(0x30ff68)),
                        (0.6, color(0xe4c713)),
                        (0.8, color(0xff303d)),
                        (1., color(0x8d36fb)),
                    ],
                ),
        );
    }
    let rail = |size: f32, tint| {
        el().h(3.).w(0.).grow(size).radius(1.5).fill(if spectrum {
            Color::TRANSPARENT
        } else {
            color(tint)
        })
    };
    track
        .child(rail(ratio, MINT))
        .child(el().size(KNOB, KNOB).radius(KNOB / 2.).fill(color(TEXT)))
        .child(rail(1. - ratio, theme::SLIDER_RAIL_COMPACT))
}

fn slider_fraction(d: &mut Drag, ratio: f32) -> f32 {
    let span = (d.w - KNOB).max(1.);
    if d.phase == Phase::Down {
        let delta = d.x - (KNOB / 2. + span * ratio);
        d.data = if delta.abs() <= KNOB / 2. { delta } else { 0. };
    }
    ((d.x - d.data - KNOB / 2.) / span).clamp(0., 1.)
}

#[derive(Clone, Copy)]
enum Axis {
    Dolly,
    Lens,
}

impl Axis {
    fn value(self, camera: Camera) -> f32 {
        match self {
            Self::Dolly => camera.distance(),
            Self::Lens => camera.fov,
        }
    }

    fn action(self, origin: Camera, value: f32) -> Action {
        match self {
            Self::Dolly => Action::Dolly {
                factor: value / origin.distance(),
            },
            Self::Lens => Action::Lens {
                degrees: value - origin.fov,
            },
        }
    }

    fn slider(self, target: &Target, camera: Camera) -> El {
        let value = self.value(camera);
        let (label, help, lo, hi, step, display): (_, _, f32, f32, f32, _) = match self {
            Self::Dolly => (
                "Dolly",
                "Distance to the point in focus",
                0.05,
                1000.,
                (value * 0.02).max(0.001),
                format!("{value:.2}"),
            ),
            Self::Lens => (
                "Lens",
                "Vertical field of view",
                12.,
                110.,
                1.,
                format!("{value:.0}°"),
            ),
        };
        // Distance varies by orders of magnitude. Equal travel on the dolly
        // control yields equal ratios, retaining precision near the focus.
        let ratio = match self {
            Self::Dolly => (value / lo).ln() / (hi / lo).ln(),
            Self::Lens => (value - lo) / (hi - lo),
        }
        .clamp(0., 1.);
        let pointer = target.clone();
        let key = target.clone();
        let set = target.clone();
        let track = slider_track(format!("viewpoint-{label}"), label, help, ratio, false)
            .range_value(value.into(), lo.into(), hi.into())
            .range_step(step.into())
            .on_drag(move |s: &mut Studio, d, _| {
                let fraction = slider_fraction(d, ratio);
                let next = match self {
                    Self::Dolly => lo * (hi / lo).powf(fraction),
                    Self::Lens => lo + (hi - lo) * fraction,
                };
                drag(s, d, &pointer, camera, [0., 0.], |origin| {
                    let current = self.value(origin);
                    ((next - current).abs() > current * 0.00001).then(|| self.action(origin, next))
                });
            })
            .on_step(move |s: &mut Studio, delta, _| {
                key.apply(
                    s,
                    self.action(camera, (value + step * delta as f32).clamp(lo, hi)),
                );
            })
            .on_set_value(move |s: &mut Studio, next, _| {
                if next.is_finite() {
                    set.apply(s, self.action(camera, (next as f32).clamp(lo, hi)));
                }
            });
        row()
            .w_full()
            .items_center()
            .gap(5.)
            .child(title(label, 11., 550., TEXT).w(32.).help(help))
            .child(track)
            .child(row().w(45.).justify_end().child(title(display, 11., 580., MUTED)))
    }
}

fn camera_cue(s: &Studio, target: Target, width: f32, with_stage: bool) -> El {
    let hint = |message: String| {
        row()
            .key("viewpoint-cue-hint")
            .w_full()
            .min_h(25.)
            .items_center()
            .px(3.)
            .child(title(message, 11., 500., MUTED).w(0.).grow(1.).wrap())
    };
    if s.viewpoint.cue.is_some() {
        return hint("Saving cue…".into());
    }
    let snap = &s.live.as_ref().unwrap().snapshot;
    let cue = match snap.camera_cue(&s.nle) {
        Ok(cue) => cue,
        Err(reason) => return hint(reason.to_string()),
    };
    let action = if cue.update { "Update" } else { "Add" };
    let time = format!("{}.{:03}", show_clock((cue.ms / 1000) as f64), cue.ms % 1000);
    let label = if width < 198. || with_stage {
        format!("{action} cue")
    } else {
        format!("{action} camera cue")
    };
    let what = if with_stage {
        "viewpoint, lighting, graphic and reveal"
    } else {
        "viewpoint"
    };
    let when = if cue.opening {
        "the opening".to_owned()
    } else {
        time.clone()
    };
    let help = format!("{action} the {what} at {when} for this segment and its repeats");
    let available =
        s.viewpoint.pending.is_none() && s.viewpoint.gesture.is_none() && !s.viewpoint.stage.busy();
    let line = row()
        .key("viewpoint-cue")
        .w_full()
        .h(26.)
        .px(7.)
        .gap(4.)
        .items_center()
        .role("button")
        .focusable(true)
        .label(format!("{action} cue at {time} for {what}"))
        .help(help)
        .focus_ring(2., 1., color(MINT))
        .radius(frame::CONTROL)
        .fill(color(SURFACE))
        .hover_fill(color(theme::GRIP_HOVER))
        .press_fill(color(theme::ROW))
        .child(title(label, 11., 600., TEXT).w(0.).grow(1.))
        .child(title(time, 11., 550., MINT));
    if !available {
        return line.disabled(true).opacity(0.55);
    }
    line.on_press(move |s: &mut Studio| {
        if !target.selected(s) || s.viewpoint.cue.is_some() {
            return;
        }
        let Some(live) = &s.live else { return };
        match live.handle.submit(RoomCommand::SetCameraCue(cue.clone())) {
            Ok(reply) => s.viewpoint.cue = Some((cue.clone(), reply)),
            Err(error) => s.error = error.to_string(),
        }
    })
}

fn views(target: &Target, camera: Camera, saved: [Option<Camera>; 6], width: f32) -> El {
    let save = target.clone();
    let caption = if width >= 245. { "Save shot" } else { "Save" };
    let mut line = row().w_full().items_center().gap(3.).child(
        el().key("viewpoint-save")
            .role("button")
            .focusable(true)
            .label("Save shot")
            .help("Save this viewpoint for the selected layout")
            .focus_ring(2., 1., color(MINT))
            .radius(frame::CONTROL)
            .px(5.)
            .h(24.)
            .center()
            .fill(color(SURFACE))
            .hover_fill(color(theme::GRIP_HOVER))
            .press_fill(color(theme::ROW))
            .child(title(caption, 11., 600., TEXT))
            .on_press_tx(move |_: &mut Studio, tx| {
                let mut menu = rune::PopupMenu::new();
                for (index, view) in saved.iter().enumerate() {
                    let verb = if view.is_some() { "Replace" } else { "Save" };
                    menu = menu.item(rune::PopupItem::new(
                        index.to_string(),
                        format!("{verb} shot {}", index + 1),
                    ));
                }
                let save = save.clone();
                tx.popup_menu(menu, "viewpoint-save", move |s: &mut Studio, choice, _| {
                    if let Some(slot) = choice.and_then(|id| id.parse().ok()) {
                        save.apply(s, Action::Save { slot });
                    }
                });
            }),
    );
    for (i, view) in saved.into_iter().enumerate() {
        let slot = i as u8;
        let recall = target.clone();
        let label = if view.is_some() {
            format!("Recall shot {}", i + 1)
        } else {
            format!("Shot {} is empty", i + 1)
        };
        let active = view == Some(camera);
        let key = format!("viewpoint-shot-{}", i + 1);
        let control = if view.is_some() {
            button(key, (i + 1).to_string(), active, move |s| {
                recall.apply(s, Action::Recall { slot });
            })
            .checked(active)
            .border(1., if active { color(MINT) } else { Color::TRANSPARENT })
        } else {
            el().key(key)
                .role("button")
                .center()
                .disabled(true)
                .radius(frame::CONTROL)
                .border(1., color(theme::SEAM))
                .child(title((i + 1).to_string(), 11., 480., MUTED))
        };
        line = line.child(
            control
                .label(label.clone())
                .help(label)
                .w(0.)
                .min_w(0.)
                .grow(1.)
                .h(24.)
                .px(0.),
        );
    }
    line
}

pub(super) fn panel(s: &Studio, selection: &SetControlTarget<'_>, width: f32) -> Option<El> {
    let snapshot = &s.live.as_ref()?.snapshot;
    let project = &snapshot.project;
    let set = &selection.key;
    let layout = &selection.pair;
    let base = snapshot.set_camera(set, layout)?;
    if !snapshot.can_move_set_camera(set, layout) {
        let hint = if snapshot.previewing {
            "Close the set preview to move the viewpoint."
        } else if selection.show_id.is_some() {
            "Take the show to move the viewpoint."
        } else {
            "Take the set to move the viewpoint."
        };
        return Some(title(hint, 11., 500., MUTED).wrap());
    }
    let target = Target {
        set: set.clone(),
        layout: layout.clone(),
    };
    let state = &s.viewpoint;
    let drag = state.gesture.as_ref().filter(|g| g.target == target);
    let pending = state
        .pending
        .as_ref()
        .map(|(g, _)| g)
        .filter(|g| g.target == target);
    let flight = state.flight.as_ref().map(|f| &f.gesture).filter(|g| g.target == target);
    let camera = drag.or(flight).or(pending).map_or(base, |g| g.pose);
    let fold = format!("viewpoint/{set}");
    let open = !s.controller_folds.contains(&fold);
    let detail = if !open {
        format!("{:.0}°", camera.fov)
    } else {
        String::new()
    };
    let heading = set_accordion_header("viewpoint-toggle", "Viewpoint", &detail, open, move |s| {
        if open {
            s.controller_folds.insert(fold.clone());
        } else {
            s.controller_folds.remove(&fold);
        }
    })
    .w(0.)
    .grow(1.);
    let reset = target.clone();
    let header = row().w_full().gap(3.).items_center().child(heading).child(
        tool(
            "viewpoint-reset",
            "restart",
            "Reset to the authored viewpoint and motion",
            false,
            move |s| reset.apply(s, Action::Home),
        )
        .size(26., 26.),
    );
    let mut body = col().key("viewpoint").w_full().min_w(0.).gap(4.).child(header);
    if open {
        let offset = drag.map_or([0., 0.], |g| g.reticle);
        let custom_keys = !project.production.sets[set].camera_hotkeys.is_empty();
        let saved = std::array::from_fn(|index| project.set_camera_view(set, layout, index as u8));
        let movement = col()
            .gap(4.)
            .min_w(0.)
            .child(navigation(state.mode))
            .child(pad(&target, camera, state.mode, offset, width, custom_keys));
        let optics = col()
            .gap(2.)
            .min_w(0.)
            .child(Axis::Dolly.slider(&target, camera))
            .child(Axis::Lens.slider(&target, camera))
            .child(views(&target, camera, saved, width));
        body = if width >= 435. {
            body.child(
                row()
                    .w_full()
                    .gap(10.)
                    .items_center()
                    .child(movement.w(0.).grow(1.))
                    .child(optics.w(0.).grow(1.)),
            )
        } else {
            body.child(movement.w_full()).child(optics.w_full())
        };
    }
    let stage = stage::panel(s, &target, selection.show_id, width);
    let with_stage = stage.is_some();
    if let Some(controls) = stage {
        body = body.child(controls);
    }
    if selection.show_id.is_some() && (open || with_stage) {
        body = body.child(camera_cue(s, target, width, with_stage));
    }
    Some(body)
}

#[test]
fn viewpoint_controls_preview_once_and_follow_the_selected_layout() {
    let root = tempfile::tempdir().unwrap();
    let (handle, commands, _) = engine::initial_room(root.path()).unwrap();
    let mut snapshot = handle.snapshot();
    let design = json!({
        "op":"authorSet","id":"test-room",
        "looks":[
            {"id":"stage","material":"stage","layers":[]},
            {"id":"flat","layers":[{"id":"still","landscape":[0,0,1,1],"vertical":[0,0,1,1],"content":{"kind":"group"}}]}
        ],
        "materials":{"stage":{"kind":"dimensionalDisplay","sources":[],"scene":{
            "camera":[{"seconds":0,"eye":[0,0,3],"target":[0,0,0],"fov":40},
                {"seconds":1,"eye":[0,0,3],"target":[0,0,0],"fov":40}],
            "lightColor":[1,1,1],"lightDirection":[0,0,1],"ambient":[0.1,0.2,0.3],
            "objects":[{"id":"orb","mesh":"sphere","scale":[1,1,1],"rotation":[0,0,0],
                "position":[0,0,0],"color":[0.2,0.5,1],"metallic":0.8,"roughness":0.1}]
        }}}
    });
    let p = &mut snapshot.project;
    crate::authored_set::prepare(p, design)
        .unwrap()
        .install(p)
        .unwrap();
    let stage = SetLayoutPair {
        landscape: "stage-landscape".into(),
        vertical: "stage-vertical".into(),
    };
    let show = p.production.shows.get_mut("native-show").unwrap();
    show.set = "test-room".into();
    show.segments[0].landscape = stage.landscape.clone();
    show.segments[0].vertical = stage.vertical.clone();
    p.enter_segment("native-show", "teaching").unwrap();
    let camera = p.set_camera("test-room", &stage).unwrap();
    p.move_set_camera_from("test-room", &stage, Action::Save { slot: 0 }, camera)
        .unwrap();
    snapshot.program_kind = "show".into();
    snapshot.program_playing = false;
    snapshot.program_segment = p.playing_segment.clone();
    snapshot.program_layout = Some(stage.clone());
    snapshot.previewing = false;
    let mut state = Studio::new(root.path().into());
    assert!(state.nle.follow_show(&snapshot.project, true));
    state.nle.visible = true;
    state.nle.position = 0;
    state.live = Some(Live {
        handle,
        snapshot,
        performance: StudioPerformance::new(0),
        clip_view: None,
        broadcast_view: Default::default(),
        surfaces: std::array::from_fn(|_| NativeSurface::new()),
        guest_thumbnail: NativeSurface::new(),
        worker: None,
        reviewing: Default::default(),
        previewing: Default::default(),
        guest_view: Default::default(),
        updated: Instant::now(),
    });
    let mut rt = rune::Runtime::new(
        state,
        |s, cx| {
            let t = set_control_target(s, &s.live.as_ref().unwrap().snapshot).unwrap();
            let mut view = col().key("app").w_full().padding(6.).fill(color(PANEL));
            let width = cx.layout_size("app").map_or(260., |v| v[0]);
            if let Some(camera) = panel(s, &t, width - 12.) {
                view = view.child(camera);
            }
            view
        },
        (260., 256.),
        rune::Env::default(),
    );
    rune::render::cpu_boot::attach_text(&mut rt.text.atlas);
    for width in [148, 480, 260] {
        rt.set_viewport((width as f32, 256.), 1.);
        rt.frame(0.);
        rt.settle_all();
        rt.frame(0.);
        for key in [
            "viewpoint-Orbit",
            "viewpoint-Look",
            "viewpoint-Lens",
            "viewpoint-shot-6",
            "viewpoint-cue",
        ] {
            let (x, y) = rt.find(key).unwrap();
            assert!(
                x > 6. && x < width as f32 - 6. && y < 250.,
                "{key} at {x}, {y} on {width}"
            );
        }
        if let Some(path) = std::env::var_os("PRODUCER_TEST_VIEWPOINT_VIEWS") {
            test_capture::capture(
                &mut rt,
                width,
                256,
                &PathBuf::from(path).join(format!("viewpoint-{width}.png")),
            );
        }
    }
    let click = |rt: &mut rune::Runtime<Studio>, key| {
        let (x, y) = rt.find(key).unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.02);
    };
    rt.update(|s, _| s.live.as_mut().unwrap().snapshot.program_playing = true);
    rt.frame(0.02);
    assert!(rt.find("viewpoint-cue").is_none() && rt.find("viewpoint-cue-hint").is_some());
    rt.update(|s, _| s.live.as_mut().unwrap().snapshot.program_playing = false);
    rt.frame(0.02);
    click(&mut rt, "viewpoint-cue");
    let first = commands.try_recv().unwrap();
    assert!(matches!(first.command, RoomCommand::SetCameraCue(cue) if cue.opening && !cue.update));
    assert!(rt.state.nle.edit.show_run.as_ref().unwrap().segments[0]
        .cues
        .is_empty());
    // The marker must appear only after the room confirms that the cue was saved.
    let live = rt.state.live.as_ref().unwrap();
    let mut next = live.snapshot.clone();
    let saved = serde_json::from_value(json!({"layout":stage,"camera":camera,
        "fields":{},"visible":{},"zoom":[1,1],"pan":[0,0]}))
    .unwrap();
    next.project
        .show_cues
        .entry("native-show".into())
        .or_default()
        .entry("teaching".into())
        .or_default()
        .insert(0, saved);
    *live.handle.snapshot.lock().unwrap() = next;
    first.reply.unwrap().send(json!({"ok":true})).unwrap();
    rt.update(|s, _| assert!(poll(s)));
    rt.frame(0.02);
    assert_eq!(
        rt.state.nle.edit.show_run.as_ref().unwrap().segments[0]
            .cues
            .get(&0),
        Some(&0)
    );
    click(&mut rt, "viewpoint-cue");
    let update = commands.try_recv().unwrap();
    assert!(matches!(update.command, RoomCommand::SetCameraCue(cue) if cue.opening && cue.update));
    update.reply.unwrap().send(json!({"ok":true})).unwrap();
    rt.update(|s, _| assert!(poll(s)));
    rt.frame(0.02);
    click(&mut rt, "viewpoint-save");
    rt.resolve_popup(Some("5")).unwrap();
    rt.frame(0.02);
    assert!(matches!(
        commands.try_recv().unwrap().command,
        RoomCommand::SetCamera {
            action: Action::Save { slot: 5 },
            ..
        }
    ));
    click(&mut rt, "viewpoint-shot-1");
    assert!(matches!(
        commands.try_recv().unwrap().command,
        RoomCommand::SetCamera {
            action: Action::Recall { slot: 0 },
            ..
        }
    ));
    click(&mut rt, "viewpoint-pad");
    rt.key(rune::KeyEvent::from(Key::Text("w".into())));
    rt.frame(0.02);
    assert!(matches!(commands.try_recv().unwrap().command,
        RoomCommand::SetCamera { action: Action::Fly { forward }, .. } if forward > 0.));
    let (x, y) = rt.find("viewpoint-pad").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_move(x + 30., y);
    rt.frame(0.02);
    assert_ne!(rt.state.viewpoint.gesture.as_ref().unwrap().pose, camera);
    assert!(commands.try_recv().is_err());
    rt.cancel_pointer();
    rt.frame(0.02);
    assert!(rt.state.viewpoint.gesture.is_none() && commands.try_recv().is_err());

    rt.pointer_down(x, y);
    rt.pointer_move(x + 10., y);
    rt.frame(0.02);
    rt.pointer_move(x + 30., y);
    rt.frame(0.02);
    let pose = rt.state.viewpoint.gesture.as_ref().unwrap().pose;
    assert_ne!(pose.eye, camera.eye);
    assert_eq!(pose.target, camera.target);
    assert!(commands.try_recv().is_err());
    rt.pointer_up(x + 30., y);
    rt.frame(0.02);
    let commit = commands.try_recv().unwrap();
    assert!(
        matches!(commit.command, RoomCommand::SetCamera { action: Action::Pose { camera }, .. } if camera == pose)
    );
    assert!(commands.try_recv().is_err());

    rt.pointer_down(x, y);
    rt.pointer_move(x + 18., y);
    rt.frame(0.02);
    rt.update(|s, _| {
        let snap = &mut s.live.as_mut().unwrap().snapshot;
        snap.project.mounted_layout = Some(SetLayoutPair {
            landscape: "flat-landscape".into(),
            vertical: "flat-vertical".into(),
        });
        snap.program_layout = snap.project.mounted_layout.clone();
        poll(s);
    });
    rt.pointer_up(x + 18., y);
    rt.frame(0.02);
    assert!(rt.find("viewpoint").is_none());
    assert!(rt.state.viewpoint.gesture.is_none() && commands.try_recv().is_err());
}
