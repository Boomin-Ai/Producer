//! Program navigation shares the pointer preview lane. One chord is one saved pose.
use super::*;
use producer_production_contract::CameraHotkey;
use rune::KeyEvent;
use std::collections::BTreeMap;

pub(super) struct Flight {
    pub(super) gesture: Gesture,
    revision: u64,
    held: BTreeMap<String, CameraHotkey>,
    focus: Option<String>,
    last: Instant,
}

fn key_name(event: &KeyEvent) -> Option<String> {
    match &event.key {
        Key::Left => Some("left".into()),
        Key::Right => Some("right".into()),
        Key::Up => Some("up".into()),
        Key::Down => Some("down".into()),
        Key::Text(t) if t.len() == 1 && t.as_bytes()[0].is_ascii_alphabetic() => {
            Some(t.to_ascii_lowercase())
        }
        Key::Command(c) if c.is_ascii_alphabetic() => Some(c.to_ascii_lowercase().to_string()),
        _ => None,
    }
}

fn allowed(s: &Studio, tx: &Tx) -> bool {
    s.page == Page::Studio
        && !s.nle.private()
        && !s.nle.source_preview()
        && s.editor.is_none()
        && s.room_transition.is_none()
        && s.source.is_none()
        && !s.show_chat
        && !s.editing_docks
        && !s.desk_ui.menu
        && s.desk_ui.monitor_menu.is_none()
        && !s.updates.open
        && !s.release_show.open
        && s.studio_settings.is_none()
        && !s.people_settings
        && !s.clip_settings
        && s.slot_picker.is_none()
        && !s.set_library.open
        && s.tour.is_none()
        && s.nle.dialog.is_none()
        && !s.activity
        && s.compact_control.is_none()
        && !quick_controls::publish_open(s)
        && !timeline::menu_open(s)
        && s.viewpoint.gesture.is_none()
        && !tx.focus_within("sequence")
        && !tx.focus_within("timeline-inspector")
        && !tx.focus_within("timeline-assets")
        && !tx.focus_within("live-tools")
        && !tx.focus_within("live-inspector")
        && !tx.focus_within("post-carousel")
}

fn active(s: &Studio, flight: &Flight) -> bool {
    s.live
        .as_ref()
        .is_some_and(|l| l.snapshot.program_revision == flight.revision)
        && flight.gesture.target.selected(s)
}

fn preview(live: &Live, flight: &Flight) {
    let g = &flight.gesture;
    live.handle
        .preview_set_camera(&g.target.set, &g.target.layout, Some(g.pose));
}

pub(in crate::rune_studio) fn finish(s: &mut Studio, save: bool) {
    let Some(flight) = s.viewpoint.flight.take() else {
        return;
    };
    let Some(live) = &s.live else { return };
    let save = save && active(s, &flight);
    let g = flight.gesture;
    if save && g.origin != g.pose {
        match live
            .handle
            .submit(g.target.command(Action::Pose { camera: g.pose }))
        {
            Ok(reply) => {
                s.viewpoint.pending = Some((g, reply));
                return;
            }
            Err(e) => s.error = e.to_string(),
        }
    }
    live.handle
        .preview_set_camera(&g.target.set, &g.target.layout, None);
}

// Called only after Rune's focused field and the studio's existing shortcuts.
pub(in crate::rune_studio) fn press(s: &mut Studio, event: &KeyEvent, tx: &mut Tx) -> bool {
    if event.key == Key::Escape && s.viewpoint.flight.is_some() {
        finish(s, false);
        return true;
    }
    if matches!(event.key, Key::Command(_))
        || event.mods.cmd
        || event.mods.ctrl
        || event.mods.alt
        || event.mods.logo
        || !allowed(s, tx)
    {
        return false;
    }
    let Some(key) = key_name(event) else {
        return false;
    };
    let Some(live) = s.live.as_ref() else {
        return false;
    };
    let snap = &live.snapshot;
    let Some(selected) = set_control_target(s, snap) else {
        return false;
    };
    let target = Target {
        set: selected.key,
        layout: selected.pair,
    };
    let Some(&action) = snap
        .project
        .production
        .sets
        .get(&target.set)
        .and_then(|set| set.camera_hotkeys.get(&key))
    else {
        return false;
    };
    if !snap.can_move_set_camera(&target.set, &target.layout) {
        return false;
    }
    if tx.key_repeat() {
        return true;
    }
    if action == CameraHotkey::Reset {
        finish(s, false);
        target.apply(s, Action::Home);
        return true;
    }
    if s.viewpoint.flight.as_ref().is_some_and(|f| !active(s, f)) {
        finish(s, false);
        return false;
    }
    let state = &mut s.viewpoint;
    let Some(camera) = state
        .pending
        .as_ref()
        .map(|(g, _)| g)
        .filter(|g| g.target == target)
        .map(|g| g.pose)
        .or_else(|| snap.set_camera(&target.set, &target.layout))
    else {
        return false;
    };
    let flight = state.flight.get_or_insert_with(|| Flight {
        gesture: Gesture {
            target,
            origin: camera,
            pose: camera,
            reticle: [0., 0.],
        },
        revision: snap.program_revision,
        held: BTreeMap::new(),
        focus: tx.focused().map(str::to_owned),
        last: Instant::now(),
    });
    if flight.held.insert(key, action).is_none() {
        let speed = if event.mods.shift { 4. } else { 1. };
        flight.gesture.pose = flight
            .gesture
            .pose
            .navigate(action, 2. * speed, 1.5 * speed);
        preview(live, flight);
    }
    tx.wake_after(Duration::from_millis(16));
    true
}

pub(in crate::rune_studio) fn tick(s: &mut Studio, tx: &mut Tx) -> bool {
    let Some(flight) = &s.viewpoint.flight else {
        return false;
    };
    let mods = tx.mods();
    if mods.cmd || mods.ctrl || mods.logo || mods.alt || flight.focus.as_deref() != tx.focused() {
        finish(s, true);
        return true;
    }
    if !allowed(s, tx) || !active(s, flight) {
        finish(s, false);
        return true;
    }
    let flight = s.viewpoint.flight.as_mut().unwrap();
    let now = Instant::now();
    let dt = (now - flight.last).as_secs_f32().min(0.05);
    flight.last = now;
    let step = dt * if mods.shift { 4. } else { 1. };
    for action in flight.held.values() {
        flight.gesture.pose = flight
            .gesture
            .pose
            .navigate(*action, 48. * step, 42. * step);
    }
    preview(s.live.as_ref().unwrap(), flight);
    tx.wake_after(Duration::from_millis(16));
    true
}

pub(in crate::rune_studio) fn release(s: &mut Studio, event: &KeyEvent, _: &mut Tx) -> bool {
    let Some(flight) = &mut s.viewpoint.flight else {
        return false;
    };
    if key_name(event)
        .and_then(|key| flight.held.remove(&key))
        .is_none()
    {
        return false;
    }
    if flight.held.is_empty() {
        finish(s, true);
    }
    true
}

#[test]
fn camera_hotkeys_hold_chords_commit_once_and_leave_text_and_shortcuts_alone() {
    let root = tempfile::tempdir().unwrap();
    let (handle, commands, _) = engine::initial_room(root.path()).unwrap();
    let mut snapshot = handle.snapshot();
    let layout = SetLayoutPair::default();
    let p = &mut snapshot.project;
    let set = p.production.sets.get_mut("studio").unwrap();
    set.camera_hotkeys = serde_json::from_value(json!({
        "w":"flyForward","right":"lookRight","r":"reset"
    }))
    .unwrap();
    set.graphs.insert(
        "pilot".into(),
        serde_json::from_value(json!({
            "profile":"producer.render/1",
            "passes":[{"kind":"fragment","id":"lens","shader":"return frame.cameraEye;"}]
        }))
        .unwrap(),
    );
    for id in layout.ids() {
        set.output_graphs.insert(id.into(), "pilot".into());
    }
    p.mounted_set = Some("studio".into());
    p.mounted_layout = Some(layout.clone());
    snapshot.program_kind = "set".into();
    snapshot.program_layout = Some(layout);
    snapshot.previewing = false;
    let mut state = Studio::new(root.path().into());
    state.page = Page::Studio;
    state.nle.monitor(false);
    state.name = TextEdit::new("");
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
        |s, _| {
            col()
                .w_full()
                .h_full()
                .on_key_up(release)
                .child(field("studio-name", &s.name, |s| &mut s.name))
        },
        (300., 200.),
        rune::Env::default(),
    );
    rt.on_key = Some(layout_key);
    rune::render::cpu_boot::attach_text(&mut rt.text.atlas);
    rt.frame(0.);
    let w = || KeyEvent::from(Key::Text("w".into()));
    let right = || KeyEvent::from(Key::Right);
    let mut modified = right();
    modified.mods.cmd = true;
    rt.key(modified);
    rt.frame(0.);
    assert!(rt.state.viewpoint.flight.is_none());
    rt.key(w());
    rt.repeat_key(w());
    rt.key(right());
    rt.frame(0.);
    let flight = rt.state.viewpoint.flight.as_ref().unwrap();
    assert_eq!(flight.held.len(), 2);
    assert_eq!(flight.gesture.pose.eye[2], 1.);
    assert!(flight.gesture.pose.target[0] > 0.);
    rt.update(|s, tx| {
        s.viewpoint.flight.as_mut().unwrap().last = Instant::now() - Duration::from_millis(30);
        assert!(tick(s, tx));
        assert!(s.viewpoint.flight.as_ref().unwrap().gesture.pose.eye[2] < 0.);
    });
    rt.key_up(right());
    rt.frame(0.);
    assert!(commands.try_recv().is_err());
    rt.key_up(w());
    rt.frame(0.);
    assert!(matches!(commands.try_recv().unwrap().command,
        RoomCommand::SetCamera { action: Action::Pose {camera}, .. } if camera.valid()));
    rt.key(KeyEvent::from(Key::Text("r".into())));
    rt.frame(0.);
    assert!(matches!(
        commands.try_recv().unwrap().command,
        RoomCommand::SetCamera {
            action: Action::Home,
            ..
        }
    ));
    let (x, y) = rt.find("studio-name").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.);
    rt.key(w());
    rt.key(right());
    rt.frame(0.);
    assert_eq!(rt.state.name.text, "w");
    assert!(rt.state.viewpoint.flight.is_none() && commands.try_recv().is_err());
}
