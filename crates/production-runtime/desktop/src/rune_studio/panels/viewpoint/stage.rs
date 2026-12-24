//! Per-layout controls for Set shaders that opt into stageLook.
use super::*;
mod carousel;
pub(in crate::rune_studio::panels) use carousel::strip as post_strip;
use crate::model::{StageLook, STAGE_LOOK_HOME};

struct Change {
    target: Target,
    origin: StageLook,
    look: StageLook,
}

#[derive(Default)]
pub(super) struct State {
    covers: std::cell::RefCell<carousel::Cache>,
    drag: Option<Change>,
    pending: Option<(Change, mpsc::Receiver<serde_json::Value>)>,
}

impl State {
    pub(super) fn busy(&self) -> bool {
        self.drag.is_some() || self.pending.is_some()
    }

    fn current(&self, target: &Target, snap: &Snapshot) -> Option<StageLook> {
        self.drag
            .as_ref()
            .or_else(|| self.pending.as_ref().map(|(c, _)| c))
            .filter(|c| c.target == *target)
            .map(|c| c.look)
            .or_else(|| snap.stage_look(&target.set, &target.layout))
    }
}

fn selected(s: &Studio, target: &Target) -> bool {
    // A carousel can opt into stage controls without a movable camera.
    s.live.as_ref().is_some_and(|live| {
        live.snapshot.can_move_stage_look(&target.set, &target.layout)
            && set_control_target(s, &live.snapshot)
                .is_some_and(|t| t.key == target.set && t.pair == target.layout)
    })
}

fn cancel(s: &mut Studio) {
    if let (Some(live), Some(change)) = (&s.live, s.viewpoint.stage.drag.take()) {
        live.handle
            .preview_stage_look(&change.target.set, &change.target.layout, None);
    }
}

pub(super) fn poll(s: &mut Studio) -> bool {
    if s.viewpoint
        .stage
        .drag
        .as_ref()
        .is_some_and(|c| !selected(s, &c.target))
    {
        cancel(s);
        return true;
    }
    let state = &mut s.viewpoint.stage;
    let loaded = state.covers.get_mut().poll();
    let Some((_, reply)) = &state.pending else {
        return loaded;
    };
    let result = reply.try_recv();
    if matches!(result, Err(mpsc::TryRecvError::Empty)) {
        return loaded;
    }
    let (change, _) = state.pending.take().unwrap();
    if let Some(live) = &mut s.live {
        if !matches!(&result, Ok(value) if value["ok"] == true) {
            if state.drag.is_none() {
                live.handle
                    .preview_stage_look(&change.target.set, &change.target.layout, None);
            }
            s.error = result
                .ok()
                .and_then(|v| v["error"].as_str().map(str::to_owned))
                .unwrap_or_else(|| "Stage update interrupted".into());
        }
        live.accept_snapshot(live.handle.snapshot(), s.desk_ui.switching());
    }
    true
}

// Apply just the edited channel against the latest look. Rapid changes to a
// second control must retain the first value while the room saves it.
fn change(s: &mut Studio, target: &Target, drag: Option<&Drag>, field: Option<(usize, f32)>) {
    if !selected(s, target) || drag.is_some_and(|d| d.cancelled()) {
        cancel(s);
        return;
    }
    let Some(live) = &s.live else { return };
    let state = &mut s.viewpoint.stage;
    if drag.is_some_and(|d| d.phase != Phase::Down)
        && !state.drag.as_ref().is_some_and(|c| c.target == *target)
    {
        cancel(s);
        return;
    }
    let Some(mut look) = state.current(target, &live.snapshot) else {
        return;
    };
    let origin = state.drag.as_ref().map_or(look, |drag| drag.origin);
    if let Some((i, value)) = field {
        look[i] = value;
    } else {
        look = STAGE_LOOK_HOME;
    }
    let update = Change {
        target: target.clone(),
        origin,
        look,
    };
    if drag.is_some_and(|d| d.phase != Phase::Up) {
        live.handle
            .preview_stage_look(&target.set, &target.layout, Some(look));
        state.drag = Some(update);
        return;
    }
    state.drag = None;
    if origin == look {
        live.handle.preview_stage_look(&target.set, &target.layout, None);
        return;
    }
    let command = RoomCommand::StageLook {
        set: target.set.clone(),
        layout: target.layout.clone(),
        look,
    };
    match live.handle.submit(command) {
        Ok(reply) => state.pending = Some((update, reply)),
        Err(e) => {
            live.handle.preview_stage_look(&target.set, &target.layout, None);
            s.error = e.to_string();
        }
    }
}

fn slider(target: &Target, look: StageLook, i: usize, carousel: bool) -> El {
    let (key, label, help, max) = [
        ("stage-key", "Key light", "Adjust the main light intensity", 2.),
        (
            "stage-color",
            "Color",
            "Sweep through the full spectrum of panel colors",
            1.,
        ),
        (
            "stage-reveal",
            if carousel { "Rotate" } else { "Reveal" },
            if carousel { "Turn through all posts" } else { "Open the iris to reveal the selected graphic" },
            1.,
        ),
    ][i];
    let value = look[i];
    let position = value / max;
    let steps = if i == 1 { 360. } else { 100. };
    let pointer = target.clone();
    let keypress = target.clone();
    let accessible = target.clone();
    let set = move |s: &mut Studio, target: &Target, d: Option<&Drag>, v: f32| {
        if v.is_finite() {
            let next = (v.clamp(0., max) * steps).round() / steps;
            change(s, target, d, Some((i, next)));
        }
    };
    let rail = slider_track(key.into(), label, help, position, i == 1)
        .range_value(value.into(), 0., max.into())
        .range_step(1. / f64::from(steps))
        .on_drag(move |s: &mut Studio, d, _| {
            let next = slider_fraction(d, position) * max;
            set(s, &pointer, Some(d), next);
        })
        .on_step(move |s: &mut Studio, delta, _| set(s, &keypress, None, value + delta as f32 / steps))
        .on_set_value(move |s: &mut Studio, next, _| set(s, &accessible, None, next as f32));
    row()
        .w_full()
        .items_center()
        .gap(5.)
        .child(title(label, 11., 550., TEXT).w(47.).help(help))
        .child(rail)
        .child(
            row()
                .w(35.)
                .justify_end()
                .child(title(if i == 1 { format!("{:.0}°", value * steps) }
                    else { format!("{:.0}%", value * steps) }, 11., 580., MUTED)),
        )
}

// A matching opening graphic is the portable relationship between a segment
// title and a shader slot. Keep the numbers when there is no such assignment.
fn card_names(snap: &Snapshot, show: Option<&str>) -> [String; 6] {
    let mut names = std::array::from_fn(|i| {
        if i == 0 {
            "Off".into()
        } else {
            format!("Graphic {i}")
        }
    });
    let Some(id) = show else { return names };
    let p = &snap.project;
    let Some(show) = p.production.shows.get(id).filter(|s| s.segments.len() == 5) else {
        return names;
    };
    for (i, segment) in show.segments.iter().enumerate() {
        let card = engine::show_lane::lane(p, id, &segment.id)
            .and_then(|l| l.get(&0))
            .and_then(|c| c.stage_look)
            .map(|v| v[3] as usize);
        if card == Some(i + 1) && !segment.title.trim().is_empty() {
            names[i + 1] = format!("{} · {}", i + 1, segment.title);
        }
    }
    names
}

fn picker(target: &Target, names: [String; 6], index: usize, width: f32) -> El {
    let target = target.clone();
    let current = names[index].clone();
    let mut line = row().w_full().items_center().gap(5.);
    if width >= 190. {
        line = line.child(title("Graphic", 11., 550., TEXT).w(47.));
    }
    line.child(
        row()
            .key("stage-card")
            .role("button")
            .label(format!("Graphic · {current}"))
            .help("Choose a graphic, then adjust Reveal to bring it into view")
            .focusable(true)
            .focus_ring(2., 1., color(MINT))
            .w(0.)
            .grow(1.)
            .items_center()
            .h(25.)
            .px(6.)
            .gap(4.)
            .radius(frame::CONTROL)
            .fill(color(SURFACE))
            .hover_fill(color(theme::GRIP_HOVER))
            .child(
                title(
                    if width < 190. && index == 0 {
                        "Graphic off".to_owned()
                    } else {
                        current.clone()
                    },
                    11.,
                    600.,
                    TEXT,
                )
                .w(0.)
                .grow(1.)
                .help_when_truncated(current),
            )
            .child(glyph("more", 14., MUTED))
            .on_press_tx(move |_: &mut Studio, tx| {
                let menu = rune::PopupMenu::picker(
                    names
                        .iter()
                        .enumerate()
                        .map(|(i, name)| (i.to_string(), name.clone())),
                    &index.to_string(),
                );
                let target = target.clone();
                tx.popup_menu(menu, "stage-card", move |s: &mut Studio, choice, _| {
                    if let Some(slot) = choice.and_then(|v| v.parse::<u8>().ok()).filter(|&v| v <= 5) {
                        change(s, &target, None, Some((3, f32::from(slot))));
                    }
                });
            }),
    )
}

pub(super) fn panel(s: &Studio, target: &Target, show: Option<&str>, width: f32) -> Option<El> {
    let snap = &s.live.as_ref()?.snapshot;
    if !snap.can_move_stage_look(&target.set, &target.layout) {
        return None;
    }
    let look = s.viewpoint.stage.current(target, snap)?;
    let names = card_names(snap, show);
    let card = look[3] as usize;
    let fold = format!("stage-look/{}", target.set);
    let open = !s.controller_folds.contains(&fold);
    let header = set_accordion_header(
        "stage-toggle",
        "Stage",
        if open { "" } else { &names[card] },
        open,
        move |s| {
            if open {
                s.controller_folds.insert(fold.clone());
            } else {
                s.controller_folds.remove(&fold);
            }
        },
    )
    .w(0.)
    .grow(1.);
    let reset = target.clone();
    let mut body = col().key("stage-look").w_full().min_w(0.).gap(3.).child(
        row().w_full().items_center().gap(3.).child(header).child(
            tool(
                "stage-reset",
                "restart",
                "Reset lighting, reveal and graphic",
                false,
                move |s| change(s, &reset, None, None),
            )
            .size(26., 26.),
        ),
    );
    if open {
        let carousel = snap.project.production.sets.get(&target.set)
            .and_then(|set| crate::post_carousel::for_pair(set, &target.layout)).is_some();
        let light = col()
            .gap(2.)
            .min_w(0.)
            .child(slider(target, look, 0, carousel))
            .child(slider(target, look, 1, carousel));
        let iris = col()
            .gap(2.)
            .min_w(0.)
            .child(slider(target, look, 2, carousel))
            .child(picker(target, names, card, width));
        body = if width >= 435. {
            body.child(
                row()
                    .w_full()
                    .gap(10.)
                    .child(light.w(0.).grow(1.))
                    .child(iris.w(0.).grow(1.)),
            )
        } else {
            body.child(light.w_full()).child(iris.w_full())
        };
    }
    Some(body)
}

#[test]
fn stage_look_preview_card_and_shared_cue_follow_the_current_show() {
    let root = tempfile::tempdir().unwrap();
    let (handle, commands, _) = engine::initial_room(root.path()).unwrap();
    let mut snap = handle.snapshot();
    let pair = SetLayoutPair::default();
    let p = &mut snap.project;
    let set = p.production.sets.get_mut("studio").unwrap();
    set.graphs.insert(
        "lit".into(),
        serde_json::from_value(json!({
            "profile":"producer.render/1","passes":[
                {"kind":"fragment","id":"lights","shader":"return frame.cameraEye + frame.stageLook;"}
            ]
        }))
        .unwrap(),
    );
    for id in pair.ids() {
        set.output_graphs.insert(id.into(), "lit".into());
    }
    let show = p.production.shows.get_mut("native-show").unwrap();
    let first = show.segments[0].clone();
    show.segments.clear();
    for i in 1..=5 {
        let mut part = first.clone();
        part.id = format!("segment-{i}");
        part.title = format!("Scene {i}");
        let cue = serde_json::from_value(json!({"layout":pair,"stageLook":[1,0.25,0.5,i],
            "fields":{},"visible":{},"zoom":[1,1],"pan":[0,0]}))
        .unwrap();
        p.show_cues
            .entry("native-show".into())
            .or_default()
            .entry(part.id.clone())
            .or_default()
            .insert(0, cue);
        show.segments.push(part);
    }
    p.enter_segment("native-show", "segment-1").unwrap();
    let original = [1., 0.25, 0.5, 1.];
    p.restore_stage_look("studio", &pair, Some(original));
    snap.program_kind = "show".into();
    snap.program_layout = Some(pair.clone());
    snap.program_segment = p.playing_segment.clone();
    snap.program_playing = false;
    snap.previewing = false;
    assert_eq!(card_names(&snap, Some("native-show"))[4], "4 · Scene 4");
    assert_eq!(card_names(&snap, None)[4], "Graphic 4");
    let mut state = Studio::new(root.path().into());
    state.live = Some(Live {
        handle,
        snapshot: snap,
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
            let width = cx.layout_size("app").map_or(260., |v| v[0]);
            col()
                .key("app")
                .w_full()
                .padding(6.)
                .fill(color(PANEL))
                .child(super::panel(s, &t, width - 12.).unwrap())
        },
        (260., 410.),
        rune::Env::default(),
    );
    rune::render::cpu_boot::attach_text(&mut rt.text.atlas);
    for width in [148, 480, 260] {
        rt.set_viewport((width as f32, 410.), 1.);
        rt.frame(0.);
        rt.settle_all();
        rt.frame(0.);
        for key in [
            "stage-key",
            "stage-color",
            "stage-reveal",
            "stage-card",
            "viewpoint-cue",
        ] {
            let (x, y) = rt.find(key).unwrap();
            assert!(
                x > 6. && x < width as f32 - 6. && y < 404.,
                "{key} {x}, {y} at {width}"
            );
        }
        if let Some(path) = std::env::var_os("PRODUCER_TEST_VIEWPOINT_VIEWS") {
            test_capture::capture(
                &mut rt,
                width,
                410,
                &PathBuf::from(path).join(format!("stage-{width}.png")),
            );
        }
    }
    let click = |rt: &mut rune::Runtime<Studio>, key| {
        let (x, y) = rt.find(key).unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.02);
    };
    let (x, y) = rt.find("stage-color").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_move(x + 23., y);
    rt.frame(0.02);
    assert!(rt.state.viewpoint.stage.drag.as_ref().unwrap().look[1] > 0.5);
    assert!(commands.try_recv().is_err());
    rt.cancel_pointer();
    rt.frame(0.02);
    assert!(!rt.state.viewpoint.stage.busy() && commands.try_recv().is_err());

    let (x, y) = rt.find("stage-reveal").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_move(x + 32., y);
    rt.frame(0.02);
    assert!(commands.try_recv().is_err());
    rt.pointer_up(x + 32., y);
    rt.frame(0.02);
    let changed = commands.try_recv().unwrap();
    let RoomCommand::StageLook { look, .. } = changed.command else {
        panic!("Expected one stage edit")
    };
    assert!(look[2] > original[2]);
    assert_eq!([look[0], look[1], look[3]], [1., 0.25, 1.]);
    let live = rt.state.live.as_ref().unwrap();
    let mut next = live.snapshot.clone();
    next.project.restore_stage_look("studio", &pair, Some(look));
    *live.handle.snapshot.lock().unwrap() = next;
    changed.reply.unwrap().send(json!({"ok":true})).unwrap();
    rt.update(|s, _| assert!(super::poll(s)));
    rt.frame(0.02);
    click(&mut rt, "viewpoint-toggle");
    assert!(rt.find("viewpoint-pad").is_none() && rt.find("stage-card").is_some());
    click(&mut rt, "viewpoint-cue");
    let cue = commands.try_recv().unwrap();
    assert!(matches!(cue.command,RoomCommand::SetCameraCue(c) if c.opening && c.update));
    cue.reply.unwrap().send(json!({"ok":true})).unwrap();
    rt.update(|s, _| assert!(super::poll(s)));
    rt.frame(0.02);
    click(&mut rt, "stage-card");
    rt.resolve_popup(Some("4")).unwrap();
    rt.frame(0.02);
    let mut expected = look;
    expected[3] = 4.;
    assert!(
        matches!(commands.try_recv().unwrap().command,RoomCommand::StageLook {look,..} if look==expected)
    );
    assert!(commands.try_recv().is_err());
}
