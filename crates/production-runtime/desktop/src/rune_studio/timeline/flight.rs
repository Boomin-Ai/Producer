//! Fly edits a Motion camera. Only the focused tool owns navigation, never
//! Program or text fields. A chord / monitor drag previews one title edit.
use super::*;
use inspector::creative::composition::{new_layer, set, unique_id};
use producer_production_contract::editorial::{put_key, MotionLayer};
use rune::{Key, KeyEvent};

const FOCUS: &str = "motion-fly";
const FORWARD: u16 = 1;
const BACK: u16 = 2;
const LEFT: u16 = 4;
const RIGHT: u16 = 8;
const RISE: u16 = 16;
const SINK: u16 = 32;
const TURN_L: u16 = 64;
const TURN_R: u16 = 128;
const UP: u16 = 256;
const DOWN: u16 = 512;
const SLOW: u16 = 1024;

pub(super) struct Pilot {
    timeline: String,
    title: String,
    revision: u64,
    frame: u64,
    last: Instant,
    held: u16,
    drag: Option<(f32, f32)>,
    dirty: bool,
}

fn key(event: &KeyEvent) -> Option<u16> {
    Some(match &event.key {
        Key::Left => TURN_L,
        Key::Right => TURN_R,
        Key::Up => UP,
        Key::Down => DOWN,
        Key::Text(t) if t.len() == 1 => match t.as_bytes()[0].to_ascii_lowercase() {
            b'w' => FORWARD,
            b's' => BACK,
            b'a' => LEFT,
            b'd' => RIGHT,
            b'e' => RISE,
            b'q' => SINK,
            b'z' => SLOW,
            _ => return None,
        },
        _ => return None,
    })
}

fn layer<'a>(t: &'a mut Title, kind: &str) -> Option<&'a mut MotionLayer> {
    let parts = &mut t.style.motion.as_mut()?.composition.as_mut()?.layers;
    if !parts
        .iter()
        .any(|l| matches!(l.kind.as_str(), "lightWheel" | "evolution"))
    {
        return None;
    }
    if !parts.iter().any(|l| l.kind == kind) {
        if parts.len() >= 16 {
            return None;
        }
        let mut item = new_layer(kind);
        unique_id(&mut item, parts);
        parts.push(item);
    }
    parts.iter_mut().find(|l| l.kind == kind)
}

fn navigate(l: &mut MotionLayer, at: u64, held: u16, dt: f64, dx: f64, dy: f64) {
    let axis =
        |positive, negative| f64::from((held & positive != 0) as i8 - (held & negative != 0) as i8);
    let yaw = (l.sample("angle", at) + dx + axis(TURN_R, TURN_L) * 68. * dt).clamp(-3600., 3600.);
    let pitch =
        ((l.sample("detail", at) - 0.5) * 180. + dy + axis(UP, DOWN) * 68. * dt).clamp(-89., 89.);
    let (sy, cy) = yaw.to_radians().sin_cos();
    let (sp, cp) = pitch.to_radians().sin_cos();
    let front = axis(FORWARD, BACK);
    let right = axis(RIGHT, LEFT);
    let up = axis(RISE, SINK);
    let step = dt * 2.4 / front.hypot(right).hypot(up).max(1.);
    let dx = step * (front * sy * cp + right * cy);
    let dy = step * (front * sp + up);
    let dz = step * (front * cy * cp - right * sy);
    for (prop, value) in [
        ("angle", yaw),
        ("detail", 0.5 + pitch / 180.),
        ("x", (l.sample("x", at) + dx / 10.).clamp(-1., 2.)),
        ("y", (l.sample("y", at) + dy / 10.).clamp(-1., 2.)),
        ("speed", (l.sample("speed", at) + dz).clamp(-10., 10.)),
        ("opacity", 1.),
    ] {
        if (value - l.sample(prop, at)).abs() > 1e-10 {
            set(l, prop, at, value);
        }
    }
}

fn held_rate(l: &mut MotionLayer, at: u64, value: f64) {
    put_key(&mut l.keys, "speed", at, value);
    if let Some(k) = l
        .keys
        .iter_mut()
        .find(|k| k.at == at && k.property == "speed")
    {
        k.easing = "hold".into();
    }
}

// The first key extends backwards, so a first freeze needs its own origin.
// Keep the interval up to the cut playing, even on a previously unkeyed clip.
fn toggle_time(l: &mut MotionLayer, at: u64) {
    let previous = l.keys.iter().filter(|k| k.property == "speed" && k.at < at);
    let prior_rate = previous
        .clone()
        .filter(|k| k.value > 0.)
        .max_by_key(|k| k.at)
        .map_or(if l.speed > 0. { l.speed } else { 1. }, |k| k.value);
    let rate = if l.sample("speed", at) > 0. {
        0.
    } else {
        prior_rate
    };
    if at > 0 {
        let previous_key = previous.max_by_key(|k| k.at);
        let before = l.sample("speed", at - 1);
        if previous_key.is_none() {
            held_rate(l, 0, before);
        } else if previous_key.is_some_and(|k| k.easing != "hold") {
            held_rate(l, at - 1, before);
        }
    }
    held_rate(l, at, rate);
}

fn pose(l: &mut MotionLayer, at: u64) {
    for &prop in MotionLayer::wheel_properties("flight").unwrap() {
        let value = if prop == "opacity" {
            1.
        } else {
            l.sample(prop, at)
        };
        put_key(&mut l.keys, prop, at, value);
    }
}

fn reset(l: &mut MotionLayer, at: u64) {
    let origin = new_layer("flight");
    for &prop in MotionLayer::wheel_properties("flight").unwrap() {
        set(l, prop, at, origin.sample(prop, at));
    }
}

fn edit(s: &mut Studio, kind: &str, update: fn(&mut MotionLayer, u64)) {
    let Some(mut title) = titles::selected(s).cloned() else {
        return;
    };
    let frame = s.nle.position.clamp(title.start, title.end() - 1);
    let at = frame - title.start;
    let Some(part) = layer(&mut title, kind) else {
        s.nle.status = "Remove a layer to make room for this control.".into();
        return;
    };
    update(part, at);
    if part.keys.len() > 64 {
        s.nle.status = "Remove some keys before adding more to this layer.".into();
        return;
    }
    if s.nle.position != frame {
        s.nle.seek(frame);
    }
    if titles::selected(s) != Some(&title) {
        s.nle.apply(vec![Op::Title { value: title }]);
    }
}

fn allowed(s: &Studio) -> bool {
    s.page == Page::Studio
        && s.nle.private()
        && !s.nle.playing
        && !s.nle.source_preview()
        && s.nle.reviewed().is_none()
        && s.editor.is_none()
        && !s.editing_docks
        && !s.desk_ui.menu
        && s.desk_ui.monitor_menu.is_none()
        && s.room_transition.is_none()
        && !s.updates.open
        && !s.release_show.open
        && s.studio_settings.is_none()
        && s.slot_picker.is_none()
        && !s.people_settings
        && !s.clip_settings
        && !s.set_library.open
        && s.tour.is_none()
        && s.nle.dialog.is_none()
        && !s.activity
        && s.compact_control.is_none()
        && !menu_open(s)
        && s.nle.ui.revision.is_none()
        && s.nle.ui.gesture.is_none()
        && s.nle.ui.text_gesture.is_none()
}

pub(super) fn active(s: &Studio) -> bool {
    s.nle.ui.flight.as_ref().is_some_and(|p| {
        p.timeline == s.nle.timeline_id()
            && p.revision == s.nle.edit.revision
            && p.frame == s.nle.position
            && titles::selected(s).is_some_and(|t| p.title == t.id)
            && allowed(s)
    })
}

fn toggle(s: &mut Studio, tx: &mut Tx) {
    if active(s) {
        leave(s, true);
        return;
    }
    let Some(t) = titles::selected(s) else { return };
    let frame = s.nle.position.clamp(t.start, t.end() - 1);
    let title = t.id.clone();
    s.nle.end_source();
    if !s.nle.private() {
        s.nle.monitor(true);
    }
    s.nle.seek(frame);
    s.nle.ui.flight = Some(Pilot {
        timeline: s.nle.timeline_id().into(),
        title,
        frame,
        revision: s.nle.edit.revision,
        held: 0,
        last: Instant::now(),
        drag: None,
        dirty: false,
    });
    tx.focus(FOCUS, false);
}

pub(in crate::rune_studio) fn leave(s: &mut Studio, save: bool) {
    let valid = active(s);
    let Some(p) = s.nle.ui.flight.take() else {
        return;
    };
    if p.dirty
        && s.nle.ui.revision.is_none()
        && p.timeline == s.nle.timeline_id()
        && matches!(&s.nle.ui.changing, Some(Op::Title{value}) if value.id == p.title)
    {
        let op = s.nle.ui.changing.take().unwrap();
        if save && valid {
            s.nle.apply(vec![op]);
        } else if s.nle.edit.revision == p.revision {
            s.nle.preview(None);
        }
    }
}

// Commit one gesture, leaving the tool armed until Escape, a focus change or
// a transport change. The next keyboard chord becomes its own undo step.
pub(in crate::rune_studio) fn finish(s: &mut Studio) {
    if !active(s) {
        return;
    }
    let p = s.nle.ui.flight.as_mut().unwrap();
    p.drag = None;
    // A monitor press can start a look drag while movement keys remain held.
    // Focus change and key-up, rather than the press, release ownership.
    if !p.dirty {
        return;
    }
    p.dirty = false;
    if let Some(op) = s.nle.ui.changing.take() {
        s.nle.apply(vec![op]);
        if let Some(p) = s.nle.ui.flight.as_mut() {
            p.revision = s.nle.edit.revision;
        }
    }
}

fn advance(s: &mut Studio, dt: f64, dx: f64, dy: f64) {
    let p = s.nle.ui.flight.as_ref().unwrap();
    let mut title = match &s.nle.ui.changing {
        Some(Op::Title { value }) if p.dirty && value.id == p.title => value.clone(),
        None => titles::selected(s).unwrap().clone(),
        _ => return,
    };
    let at = p.frame - title.start;
    let Some(l) = layer(&mut title, "flight") else {
        return;
    };
    navigate(l, at, p.held, dt, dx, dy);
    // Once an entire pose is keyed, each later move anchors all channels.
    // A subsequent yaw key then starts here, not at a much earlier pose.
    if MotionLayer::wheel_properties("flight")
        .unwrap()
        .iter()
        .all(|prop| l.keys.iter().any(|k| k.property == *prop))
    {
        pose(l, at);
    }
    if l.keys.len() > 64 {
        s.nle.status = "Remove camera keys before adding a pose here.".into();
        return;
    }
    let op = Op::Title { value: title };
    if s.nle.ui.changing.as_ref() != Some(&op) {
        s.nle.ui.flight.as_mut().unwrap().dirty = true;
        s.nle.ui.changing = Some(op.clone());
        s.nle.preview(Some(op));
    }
}

pub(super) fn press(s: &mut Studio, event: &KeyEvent, tx: &mut Tx) -> bool {
    if !active(s) || tx.focused() != Some(FOCUS) {
        return false;
    }
    if event.key == Key::Escape {
        leave(s, false);
        tx.cancel_pointer();
        return true;
    }
    if event.mods.ctrl || event.mods.cmd || event.mods.logo || event.mods.alt {
        return false;
    }
    let Some(bit) = key(event) else { return false };
    if !tx.key_repeat() {
        let p = s.nle.ui.flight.as_mut().unwrap();
        let start = p.held & !SLOW == 0 && bit != SLOW;
        p.held |= bit;
        if start {
            // Dispatch even a very short tap before the first timer poll.
            let rate = if p.held & SLOW != 0 {
                0.15
            } else if event.mods.shift {
                3.
            } else {
                1.
            };
            p.last = Instant::now();
            advance(s, 0.008 * rate, 0., 0.);
        }
        tx.wake_after(Duration::from_millis(8));
    }
    true
}

pub(in crate::rune_studio) fn release(s: &mut Studio, event: &KeyEvent) -> bool {
    let (Some(p), Some(bit)) = (s.nle.ui.flight.as_mut(), key(event)) else {
        return false;
    };
    if p.held & bit == 0 {
        return false;
    }
    p.held &= !bit;
    if p.held & !SLOW == 0 && p.drag.is_none() {
        finish(s);
    }
    true
}

pub(in crate::rune_studio) fn tick(s: &mut Studio, tx: &mut Tx) -> bool {
    if s.nle.ui.flight.is_none() {
        return false;
    }
    let mods = tx.mods();
    if !active(s) || tx.focused() != Some(FOCUS) || mods.cmd || mods.ctrl || mods.logo || mods.alt {
        leave(s, true);
        return true;
    }
    let p = s.nle.ui.flight.as_mut().unwrap();
    if p.held & !SLOW == 0 {
        return false;
    }
    let speed = if p.held & SLOW != 0 {
        0.15
    } else if mods.shift {
        3.
    } else {
        1.
    };
    let dt = p.last.elapsed().as_secs_f64().min(0.05);
    if dt > 0.004 {
        p.last = Instant::now();
        advance(s, dt * speed, 0., 0.);
    }
    tx.wake_after(Duration::from_millis(16));
    dt > 0.004
}

pub(super) fn overlay(monitor: El, portrait: bool, width: f32, height: f32) -> El {
    monitor.child(
        el().key(if portrait {
            "portrait-look"
        } else {
            "landscape-look"
        })
        .absolute(0., 0.)
        .size(width, height)
        .cursor(Cursor::Crosshair)
        .on_drag(move |s: &mut Studio, d, tx| {
            if !active(s) {
                return;
            }
            if d.cancelled() {
                leave(s, false);
                return;
            }
            if d.phase == Phase::Down {
                tx.focus(FOCUS, false);
                s.nle.ui.flight.as_mut().unwrap().drag = Some((0., 0.));
                return;
            }
            let p = s.nle.ui.flight.as_mut().unwrap();
            let Some((x, y)) = p.drag.replace((d.dx, d.dy)) else {
                return;
            };
            let factor = if p.held & SLOW != 0 { 15. } else { 95. } / height.max(100.);
            if (d.dx, d.dy) != (x, y) {
                advance(
                    s,
                    0.,
                    ((d.dx - x) * factor).into(),
                    ((y - d.dy) * factor).into(),
                );
            }
            if d.phase == Phase::Up {
                let p = s.nle.ui.flight.as_mut().unwrap();
                p.drag = None;
                if p.held & !SLOW == 0 {
                    finish(s);
                }
            }
        }),
    )
}

pub(super) fn controls(s: &Studio, t: &Title) -> El {
    let flying = active(s);
    let at = s.nle.position.clamp(t.start, t.end() - 1) - t.start;
    let layers = &t
        .style
        .motion
        .as_ref()
        .unwrap()
        .composition
        .as_ref()
        .unwrap()
        .layers;
    let camera = layers.iter().find(|l| l.kind == "flight");
    let clock = layers.iter().find(|l| l.kind == "clock");
    let frozen = clock.is_some_and(|l| l.sample("speed", at) == 0.);
    let pose_here = camera.is_some_and(|l| {
        MotionLayer::wheel_properties("flight")
            .unwrap()
            .iter()
            .all(|prop| l.keys.iter().any(|k| k.at == at && k.property == *prop))
    });
    let mut body = col().w_full().gap(4.).child(
        row()
            .w_full()
            .gap(3.)
            .child(
                button(FOCUS, if flying { "Done" } else { "Fly" }, flying, |_| {})
                    .on_press_tx(toggle)
                    .grow(1.)
                    .disabled(camera.is_none() && layers.len() >= 16)
                    .help("Fly in the private timeline preview. Drag to aim, Esc to exit."),
            )
            .child(
                chip(
                    "flight-pose",
                    if pose_here { "◆ Pose" } else { "Key pose" },
                    pose_here,
                    |s| edit(s, "flight", pose),
                )
                .grow(1.)
                .disabled(camera.is_none() && layers.len() >= 16)
                .help("Key the camera here. Move the playhead and fly to create another pose."),
            )
            .child(
                chip(
                    "world-time",
                    if frozen {
                        "Resume world"
                    } else {
                        "Freeze world"
                    },
                    frozen,
                    |s| edit(s, "clock", toggle_time),
                )
                .grow(1.)
                .disabled(clock.is_none() && layers.len() >= 16)
                .help("Hold the world from this frame. Camera keys keep playing."),
            ),
    );
    if flying {
        body = body.child(
            title(
                "WASD move · Q/E down/up · Drag or arrows aim · Shift fast · Z slow · Esc exit",
                11.,
                500.,
                MINT,
            )
            .wrap(),
        );
    }
    body
}

pub(super) fn reset_button() -> El {
    chip("flight-reset", "Reset to dolly", false, |s| {
        edit(s, "flight", reset)
    })
    .help("Return to the animated camera at this frame.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flight_is_relative_to_heading_and_preserves_prior_keyed_pose() {
        let mut l = new_layer("flight");
        pose(&mut l, 0);
        navigate(&mut l, 30, FORWARD, 1., 90., 0.);
        assert_eq!(l.sample("x", 0), 0.5);
        assert!((l.sample("x", 30) - 0.74).abs() < 1e-9);
        assert!(l.sample("speed", 30).abs() < 1e-9);
        navigate(&mut l, 30, RISE, 0.5, 0., 200.);
        assert!((l.sample("y", 30) - 0.62).abs() < 1e-9);
        assert!(l.sample("detail", 30) < 1.);
    }

    #[test]
    fn freeze_keeps_prior_motion_and_resumes_at_previous_rate() {
        let mut l = new_layer("clock");
        l.speed = 0.5;
        toggle_time(&mut l, 30);
        toggle_time(&mut l, 90);
        assert_eq!(l.sample("speed", 29), 0.5);
        assert_eq!(l.sample("speed", 89), 0.);
        assert_eq!(l.sample("speed", 90), 0.5);
        assert_eq!(l.wheel_travel(0, 60.), 15.);
        assert_eq!(l.wheel_travel(0, 120.), 30.);
    }

    #[test]
    fn inspector_flight_commits_once_and_returns_keyboard_focus() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = Studio::new(dir.path().into());
        state.page = Page::Studio;
        let mut item = library::motion::resolve(&state, "motion/Light Wheel").unwrap();
        item.id = "flight-test".into();
        let original = item.clone();
        Arc::make_mut(&mut state.nle.edit).titles.push(item);
        titles::select(&mut state, "flight-test");
        let revision = state.nle.edit.revision;
        let mut rt = rune::Runtime::new(
            state,
            |s, _| {
                col()
                    .w_full()
                    .h_full()
                    .on_key_preview(press)
                    .on_key_up(|s: &mut Studio, event, _| release(s, event))
                    .child(controls(s, titles::selected(s).unwrap()))
                    .child(field("flight-field", &s.name, |s| &mut s.name))
            },
            (360., 280.),
            rune::Env::default(),
        );
        rune::render::cpu_boot::attach_text(&mut rt.text.atlas);
        rt.frame(0.);
        let (x, y) = rt.find(FOCUS).unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.);
        assert_eq!(rt.presented_focus_key(), Some(FOCUS));
        let forward = || KeyEvent::from(Key::Text("w".into()));
        let right = || KeyEvent::from(Key::Right);
        rt.key(forward());
        rt.key(right());
        rt.frame(0.);
        rt.update(|s, tx| {
            s.nle.ui.flight.as_mut().unwrap().last = Instant::now() - Duration::from_millis(30);
            assert!(tick(s, tx));
        });
        rt.key_up(right());
        rt.frame(0.);
        assert_eq!(rt.state.nle.edit.revision, revision);
        assert!(rt.state.nle.inspector_preview().is_some());
        rt.key_up(forward());
        rt.frame(0.);
        assert_eq!(rt.state.nle.edit.revision, revision + 1);
        assert!(rt.state.nle.inspector_preview().is_none());
        let mut result = titles::selected(&rt.state).unwrap().clone();
        let camera = layer(&mut result, "flight").unwrap();
        assert!(camera.speed > 0. && camera.angle > 0.);
        rt.key(forward());
        rt.key(KeyEvent::from(Key::Escape));
        rt.key_up(forward());
        rt.frame(0.);
        assert!(!active(&rt.state));
        assert_eq!(rt.state.nle.edit.revision, revision + 1);
        rt.update(|_, tx| tx.focus("flight-field", false));
        rt.frame(0.);
        rt.key(forward());
        rt.key_up(forward());
        rt.frame(0.);
        assert_eq!(rt.state.name.text, "w");
        rt.state.nle.undo();
        assert_eq!(rt.state.nle.edit.titles[0], original);
    }
}
