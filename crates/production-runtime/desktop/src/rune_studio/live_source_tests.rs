use super::*;
use crate::live_sources::{Controls, FrameEdits};
use crate::platform::Draw;
use producer_native_media::boundary::OutputSize;

const SIZE: OutputSize = OutputSize {
    width: 1920,
    height: 1080,
};

fn stage(s: &Studio) {
    let live = s.live.as_ref().unwrap();
    let snap = &live.snapshot;
    let controls = &live.handle.live_sources;
    let mut edits = FrameEdits::default();
    edits.begin(controls, &snap.project.active_scene, snap.program_revision);
    for output in 0..2 {
        let mut d = Draw::solid([0.25, 0.25, 0.5, 0.5], [1.; 4]);
        d.kind = 1;
        edits.apply(
            output,
            if output == 0 {
                SIZE
            } else {
                OutputSize {
                    width: 1080,
                    height: 1920,
                }
            },
            &format!("{output}/layout/host/camera").into(),
            16. / 9.,
            &mut d,
        );
    }
    edits.publish(controls);
}

fn fixture(root: &std::path::Path) -> (rune::Runtime<Studio>, mpsc::Receiver<engine::Envelope>) {
    let (handle, commands, _) = engine::initial_room(root).unwrap();
    let mut snapshot = handle.snapshot();
    snapshot.project.canvas.view = CanvasView::Both;
    for panel in snapshot.project.workspace.panels.values_mut() {
        panel.visible = false;
    }
    let mut state = Studio::new(root.into());
    state.page = Page::Studio;
    state.live = Some(Live {
        handle,
        snapshot,
        performance: StudioPerformance::new(0),
        clip_view: Some(Default::default()),
        broadcast_view: Default::default(),
        surfaces: std::array::from_fn(|_| NativeSurface::new()),
        guest_thumbnail: NativeSurface::new(),
        worker: None,
        reviewing: Default::default(),
        previewing: Default::default(),
        guest_view: Default::default(),
        updated: Instant::now(),
    });
    stage(&state);
    let mut ui = rune::Runtime::new(
        state,
        |s, _| {
            el().size(1120., 680.)
                .on_key_preview(timeline::preview_key)
                .child(panels::workspace(s, 1120., 680.))
        },
        (1120., 680.),
        rune::Env::default(),
    );
    ui.on_key = Some(panels::layout_key);
    ui.frame(0.);
    ui.settle_all();
    (ui, commands)
}
fn click(ui: &mut rune::Runtime<Studio>, key: &str) {
    let (x, y) = ui.find(key).unwrap_or_else(|| panic!("missing {key}"));
    ui.pointer_down(x, y);
    ui.pointer_up(x, y);
    ui.frame(0.02);
    ui.settle_all();
}
fn commit(
    ui: &mut rune::Runtime<Studio>,
    commands: &mpsc::Receiver<engine::Envelope>,
    root: &std::path::Path,
) -> Change {
    let RoomCommand::LiveSource(change) = commands.try_recv().expect("missing commit").command
    else {
        panic!("unexpected command");
    };
    assert!(commands.try_recv().is_err());
    ui.update(|s, _| {
        let live = s.live.as_mut().unwrap();
        let controls = &live.handle.live_sources;
        controls.save(&change, &mut live.snapshot, root).unwrap();
        controls.finish(
            change.token,
            Some(live.snapshot.project.live_sources.clone()),
        );
        stage(s);
    });
    ui.frame(0.02);
    change
}
#[test]
fn live_source_drag_preview_commit_reload_lock_and_reset() {
    let root = tempfile::tempdir().unwrap();
    let (mut ui, commands) = fixture(root.path());
    let (x, y) = ui.find("live-source-0-0").unwrap();
    ui.pointer_down(x, y);
    ui.pointer_move(x + 53., y - 20.);
    ui.frame(0.02);
    let before = visible(&ui.state);
    assert!(before[0].current()[0] > 0.30);
    assert_eq!(before[1].value, Transform::default());
    assert!(commands.try_recv().is_err());
    ui.pointer_up(x + 53., y - 20.);
    ui.frame(0.02);
    let c = commit(&mut ui, &commands, root.path());
    let (reopened, _, _) = engine::initial_room(root.path()).unwrap();
    assert_eq!(
        reopened.snapshot().project.live_sources[c.target.scene.as_ref()][c.target.path.as_ref()],
        before[0].value
    );
    if let Some(path) = std::env::var_os("PRODUCER_TEST_LIVE_TOOLS_PNG") {
        ui.settle_all();
        test_capture::capture(&mut ui, 1120, 680, std::path::Path::new(&path));
    }
    click(&mut ui, "live-reset");
    let c = commit(&mut ui, &commands, root.path());
    assert_eq!(c.value, Transform::default());
    assert!(ui
        .state
        .live
        .as_ref()
        .unwrap()
        .snapshot
        .project
        .live_sources
        .is_empty());
    click(&mut ui, "live-source-lock");
    assert!(ui.find("live-source-0-0").is_none());
    assert!(ui.find("live-source-1-1").is_none());
    click(&mut ui, "live-source-lock");
    click(&mut ui, "live-source-1-1");
    assert_eq!(ui.state.source_tools.selected.as_ref().unwrap().output, 1);
    assert!(commands.try_recv().is_err());
    ui.update(|s, _| s.live.as_mut().unwrap().snapshot.previewing = true);
    ui.frame(0.02);
    assert!(ui.find("live-handles").is_none());
}
#[test]
fn live_source_all_grips_cancel_crop_rotate_radius_and_keys() {
    let root = tempfile::tempdir().unwrap();
    let (mut ui, commands) = fixture(root.path());
    click(&mut ui, "live-source-0-0");
    assert!(commands.try_recv().is_err());
    for key in [
        "live-edge-left",
        "live-edge-top",
        "live-edge-right",
        "live-edge-bottom",
        "live-corner-0",
        "live-corner-1",
        "live-corner-2",
        "live-corner-3",
        "live-rotate",
        "live-radius",
    ] {
        let (x, y) = ui.find(key).unwrap_or_else(|| panic!("missing {key}"));
        ui.pointer_down(x, y);
        ui.pointer_move(x + 21., y + 17.);
        ui.frame(0.02);
        let draft = visible(&ui.state)[0].value.clone();
        assert!(
            match key {
                "live-radius" => draft.radius.is_some(),
                "live-rotate" => draft.rotation.is_some(),
                _ => draft.rect.is_some_and(|r| r[2] != 0.5 || r[3] != 0.5),
            },
            "{key} => {draft:?}"
        );
        ui.key(KeyEvent::from(Key::Escape));
        ui.pointer_up(x + 21., y + 17.);
        ui.frame(0.02);
        assert_eq!(visible(&ui.state)[0].value, Transform::default(), "{key}");
        assert!(commands.try_recv().is_err(), "{key}");
    }
    click(&mut ui, "live-crop");
    let (x, y) = ui.find("live-edge-left").unwrap();
    ui.pointer_down(x, y);
    ui.pointer_move(x + 43., y);
    ui.frame(0.02);
    ui.pointer_up(x + 43., y);
    ui.frame(0.02);
    let c = commit(&mut ui, &commands, root.path());
    assert!(c.value.uv.unwrap()[0] > 0.08);
    let rect = c.value.rect.unwrap();
    assert!((rect[0] + rect[2] - 0.75).abs() < 1e-5);
    ui.key(KeyEvent::from(Key::Right));
    ui.frame(0.02);
    let nudged = commit(&mut ui, &commands, root.path());
    assert!((nudged.value.rect.unwrap()[0] - rect[0] - 1. / 1920.).abs() < 1e-6);
}
#[test]
fn live_source_preview_is_fenced_against_late_saves_and_scene_changes() {
    let root = tempfile::tempdir().unwrap();
    let (ui, _) = fixture(root.path());
    let l = ui.state.live.as_ref().unwrap();
    let controls = &l.handle.live_sources;
    let mut snap = l.snapshot.clone();
    let hit = &controls.visible()[0];
    let mut change = Change {
        target: hit.target.clone(),
        value: framing(hit, Framing::Fill),
        token: 1,
    };
    controls.preview(change.clone());
    controls.save(&change, &mut snap, root.path()).unwrap();
    change.token = 2;
    change.value.radius = Some(54.);
    controls.preview(change.clone());
    controls.finish(1, Some(snap.project.live_sources.clone()));
    assert_eq!(controls.visible()[0].rounding(), 54.);
    snap.program_revision += 1;
    assert!(controls.save(&change, &mut snap, root.path()).is_err());
    controls.finish(2, None);
    let next = snap.project.add_scene().unwrap();
    assert_eq!(
        snap.project.live_sources[&next],
        snap.project.live_sources[&snap.project.active_scene]
    );
    snap.project.remove_scene(&next).unwrap();
    assert!(!snap.project.live_sources.contains_key(&next));
    assert!(!Transform {
        uv: Some([0., 0., 2., 1.]),
        ..Default::default()
    }
    .valid());
    assert!(!Transform {
        radius: Some(f32::NAN),
        ..Default::default()
    }
    .valid());
}
#[test]
fn live_source_bare_scene_draws_apply_before_output_and_preserve_portrait() {
    let root = tempfile::tempdir().unwrap();
    let mut project = crate::model::RoomProject::demo();
    project.mounted_set = None;
    let project = project.live_set().unwrap();
    let plan = project.compile().unwrap();
    let visuals = crate::visuals::VisualCache::for_inspection(root.path())
        .prepare(&project, &plan)
        .unwrap();
    let mut frames = std::array::from_fn(|_| None);
    // A CPU pixel buffer is enough to exercise the real Program draw list.
    // Never open a device or require an IOSurface for this geometry test.
    let mut pixel = std::ptr::null_mut();
    // SAFETY: pixel is a valid out pointer. Frame owns the returned +1 reference.
    let status = unsafe {
        objc2_core_video::CVPixelBufferCreate(
            None,
            320,
            180,
            u32::from_be_bytes(*b"BGRA"),
            None,
            std::ptr::NonNull::from(&mut pixel),
        )
    };
    assert_eq!(status, 0);
    frames[0] = Some(Arc::new(crate::platform::Frame {
        ptr: std::ptr::NonNull::new(pixel).unwrap().cast(),
        at: crate::platform::host_time(),
        generation: 1,
        width: 320,
        height: 180,
    }));
    frames[1] = frames[0].clone();
    let controls = Controls::default();
    let mut edits = FrameEdits::default();
    let mut render = || {
        edits.begin(&controls, &project.active_scene, 1);
        let mut result = Vec::new();
        for (i, (_, size)) in project.output_layouts().into_iter().enumerate() {
            let mut draws = Vec::new();
            visuals.draw_transition(
                &plan,
                &[],
                i,
                size,
                &frames,
                [true; 8],
                0.,
                0.,
                0.,
                false,
                &mut draws,
                None,
                None,
                0.5,
                [100; 3],
                None,
                None,
                Some(&mut edits),
                None,
                None,
            );
            result.push(draws);
        }
        edits.publish(&controls);
        result
    };
    let before = render();
    let layers = controls.visible();
    assert_eq!(layers.len(), 4);
    let h = layers
        .iter()
        .find(|h| h.target.output == 0 && h.target.path.ends_with("/camera"))
        .unwrap();
    assert!(h.rect[0] > 0.6);
    let value = Transform {
        rect: Some([0.1, 0.1, 0.3, 0.4]),
        uv: Some([0.25, 0., 0.5, 1.]),
        radius: Some(61.),
        rotation: Some(0.2),
        ..Default::default()
    };
    controls.preview(Change {
        target: h.target.clone(),
        token: 1,
        value: value.clone(),
    });
    let after = render();
    for i in 0..2 {
        for (base, edited) in before[i].iter().zip(&after[i]) {
            if i == 0 && edited.kind == 1 && edited.source == 0 {
                assert_eq!(edited.rect, value.rect.unwrap());
                assert_eq!(edited.uv, value.uv.unwrap());
                assert_eq!(edited.metrics[0], 61.);
                assert_eq!(edited.surface[2], 0.2);
            } else {
                assert_eq!(base.rect, edited.rect);
                assert_eq!(base.uv, edited.uv);
            }
        }
    }
}

#[test]
fn live_source_fit_fill_and_reset_preserve_the_other_output() {
    let root = tempfile::tempdir().unwrap();
    let (mut ui, commands) = fixture(root.path());
    click(&mut ui, "live-source-1-1");
    click(&mut ui, "live-fit");
    let fit = commit(&mut ui, &commands, root.path());
    let [x, y, w, h] = fit.value.rect.unwrap();
    assert_eq!((x, w), (0., 1.));
    assert!((y + h * 0.5 - 0.5).abs() < 0.0001);
    assert!((h - 0.31640625).abs() < 0.0001);
    click(&mut ui, "live-fill");
    let fill = commit(&mut ui, &commands, root.path());
    let [x, y, w, h] = fill.value.uv.unwrap();
    assert_eq!((y, h), (0., 1.));
    assert!((x + w * 0.5 - 0.5).abs() < 0.0001);
    assert!((w - 0.31640625).abs() < 0.0001);
    click(&mut ui, "live-reset");
    commit(&mut ui, &commands, root.path());
    assert!(visible(&ui.state)
        .iter()
        .all(|h| h.value == Transform::default()));
}

#[test]
fn live_source_snapping_proportions_and_crop_have_separate_math() {
    let view = [800., 450.];
    let rect = [0.25, 0.25, 0.5, 0.5];
    assert_eq!(shifted(rect, [3., 2.], view, true), rect);
    assert_ne!(shifted(rect, [3., 2.], view, false), rect);
    let hit = Hit {
        source: 0,
        target: Target {
            scene: "test".into(),
            path: "a".into(),
            revision: 1,
            output: 0,
        },
        rect,
        uv: [0., 0., 1., 1.],
        radius: 0.,
        angle: 0.,
        aspect: 16. / 9.,
        pixels: [1920., 1080.],
        value: Transform::default(),
    };
    let mut edit = Gesture {
        hit,
        view,
        action: Action::Resize(-1., -1.),
        token: 3,
        crop: false,
    };
    let scaled = edit.update([50., 0.], false, true).rect.unwrap();
    assert_eq!(scaled[2], scaled[3]);
    let stretched = edit.update([50., 0.], true, true).rect.unwrap();
    assert_eq!(stretched[3], 0.5);
    assert_eq!(stretched[2], 0.4375);
    edit.crop = true;
    let crop = edit.update([50., 0.], false, true);
    assert_eq!(crop.rect, Some(stretched));
    assert_eq!(crop.uv, Some([0.125, 0., 0.875, 1.]));
    edit.hit.value = crop.clone();
    edit.action = Action::Move;
    let pan = edit.update([50., 0.], false, true);
    assert_eq!(pan.rect, crop.rect);
    assert_eq!(pan.uv, Some([0., 0., 0.875, 1.]));
}

fn inspector_capture(ui: &mut rune::Runtime<Studio>, name: &str) {
    if let Some(dir) = std::env::var_os("PRODUCER_LIVE_CAPTURE_DIR") {
        std::fs::create_dir_all(&dir).unwrap();
        ui.settle_all();
        test_capture::capture(ui, 1120, 680, &std::path::Path::new(&dir).join(name));
    }
}

#[test]
fn live_inspector_follows_selection_and_dock_visibility() {
    let root = tempfile::tempdir().unwrap();
    let (mut ui, commands) = fixture(root.path());
    click(&mut ui, "live-source-0-0");
    assert!(ui.find("live-inspector-popout").is_some());
    assert!(ui.find("adjust-Exposure").is_some());
    assert!(ui.find("wheel-2").is_some());
    inspector_capture(&mut ui, "live-popup.png");
    click(&mut ui, "close-live-inspector");
    assert!(ui.find("live-inspector-popout").is_none());
    click(&mut ui, "live-inspect");
    assert!(ui.find("live-inspector-popout").is_some());
    ui.update(|s, _| {
        let ws = &mut s.live.as_mut().unwrap().snapshot.project.workspace;
        let p = ws.panels.get_mut(&PanelId::Inspector).unwrap();
        p.visible = true;
        p.edge = Edge::Right;
        let dock = ws.docks.get_mut(&Edge::Right).unwrap();
        dock.hidden = false;
        dock.collapsed = false;
        dock.size = 300.;
    });
    ui.frame(0.02);
    ui.settle_all();
    assert!(ui.find("live-inspector-popout").is_none());
    assert!(ui.find("adjust-Exposure").is_some());
    inspector_capture(&mut ui, "live-dock.png");
    ui.update(|s, _| {
        s.live
            .as_mut()
            .unwrap()
            .snapshot
            .project
            .workspace
            .docks
            .get_mut(&Edge::Right)
            .unwrap()
            .collapsed = true;
        panels::open_source(s, "camera", PanelId::Sources, "device-camera".into());
    });
    ui.frame(0.02);
    ui.settle_all();
    assert!(ui.find("live-inspector-popout").is_some());
    assert!(ui.find("source-popout").is_none());
    assert!(ui.state.source.is_none());
    click(&mut ui, "monitor-timeline");
    assert!(ui.find("live-inspector").is_none());
    assert!(ui.state.source_tools.selected.is_none());
    assert!(commands.try_recv().is_err());
}

#[test]
fn live_inspector_grade_preview_cancel_commit_and_bypass_stay_out_of_timeline() {
    let root = tempfile::tempdir().unwrap();
    let (mut ui, commands) = fixture(root.path());
    let revision = ui.state.nle.edit.revision;
    click(&mut ui, "live-source-0-0");
    click(&mut ui, "live-slog3");
    assert!(commit(&mut ui, &commands, root.path()).value.slog3);
    for key in [
        "wheel-0",
        "wheel-1",
        "wheel-2",
        "adjust-Exposure",
        "adjust-Contrast",
        "adjust-Saturation",
        "adjust-Temp",
        "adjust-Tint",
    ] {
        let (x, y) = ui.find(key).unwrap_or_else(|| panic!("missing {key}"));
        ui.pointer_down(x, y);
        ui.pointer_move(x + 17., y);
        ui.frame(0.02);
        let hits = visible(&ui.state);
        assert_ne!(hits[0].value.grade, Grade::default(), "{key} preview");
        assert_eq!(hits[1].value.grade, hits[0].value.grade);
        assert!(commands.try_recv().is_err());
        ui.key(KeyEvent::from(Key::Escape));
        ui.pointer_up(x + 17., y);
        ui.frame(0.02);
        assert_eq!(visible(&ui.state)[0].value.grade, Grade::default(), "{key}");
        assert!(commands.try_recv().is_err());
    }
    let (x, y) = ui.find("adjust-Exposure").unwrap();
    ui.pointer_down(x, y);
    ui.pointer_move(x + 24., y);
    ui.frame(0.02);
    let preview = visible(&ui.state)[0].value.grade.clone();
    ui.pointer_up(x + 24., y);
    ui.frame(0.02);
    let saved = commit(&mut ui, &commands, root.path());
    assert!(saved.value.grade.exposure > 0.);
    assert_eq!(saved.value.grade, preview);
    click(&mut ui, "live-bypass");
    let bypass = commit(&mut ui, &commands, root.path());
    assert!(bypass.value.grade_bypass && bypass.value.slog3);
    assert_eq!(bypass.value.grade, preview);
    click(&mut ui, "live-fill");
    commit(&mut ui, &commands, root.path());
    click(&mut ui, "live-reset");
    assert_eq!(commit(&mut ui, &commands, root.path()).value, bypass.value);
    assert_eq!(ui.state.nle.edit.revision, revision);
    assert!(!ui.state.nle.private());
}

#[test]
fn live_curves_edit_four_channels_and_preserve_input_conversion() {
    let root = tempfile::tempdir().unwrap();
    let (mut ui, commands) = fixture(root.path());
    click(&mut ui, "live-source-0-0");
    click(&mut ui, "live-slog3");
    commit(&mut ui, &commands, root.path());
    click(&mut ui, "live-section-0");
    click(&mut ui, "live-section-1");
    for channel in ["Luma", "Red", "Green", "Blue"] {
        click(&mut ui, &format!("curve-{channel}"));
        let (x, y) = ui.find("tone-curve").unwrap();
        ui.pointer_down(x, y);
        ui.pointer_move(x + 9., y - 29.);
        ui.frame(0.02);
        let draft = visible(&ui.state)[0].value.grade.clone();
        assert!(commands.try_recv().is_err());
        ui.pointer_up(x + 9., y - 29.);
        ui.frame(0.02);
        assert_eq!(commit(&mut ui, &commands, root.path()).value.grade, draft);
    }
    let c = visible(&ui.state)[0].value.grade.curves.clone();
    assert!([c.luma, c.red, c.green, c.blue]
        .iter()
        .all(|v| v.len() == 3));
    let (x, y) = ui.find("tone-curve").unwrap();
    ui.wheel(x, y, -120.);
    ui.settle_all();
    ui.frame(0.03);
    inspector_capture(&mut ui, "live-curves.png");
    click(&mut ui, "curves-clear");
    let cleared = commit(&mut ui, &commands, root.path());
    assert_eq!(cleared.value.grade, Grade::default());
    assert!(cleared.value.slog3);
}

#[test]
fn source_drag_commits_once_in_rail_shelf_and_center_and_respects_sets() {
    check::<280,560>();
    check::<980,192>();
    check::<750,480>();
    fn check<const W:u16,const H:u16>() {
        let (w,h) = (W as f32,H as f32);
        let root = tempfile::tempdir().unwrap();
        let (base, commands) = fixture(root.path());
        let mut state = base.state;
        let snap = &mut state.live.as_mut().unwrap().snapshot;
        snap.project.mounted_set = None;
        snap.project.remember_scene_set();
        snap.program_kind = "room".into();
        let mut ui = rune::Runtime::new(state, |s, _| {
            let (w,h) = (W as f32,H as f32);
            el().size(w,h).child(panels::sources::panel(s,w,h))
        }, (w,h), rune::Env::default());
        ui.frame(0.);
        ui.settle_all();
        let (x,y) = ui.find("source-select-screen").expect("screen tile");
        let (a,b) = ui.find("source-select-camera").expect("camera tile");
        ui.pointer_down(x,y);
        ui.pointer_move(a,b);
        ui.frame(0.02);
        assert!(commands.try_recv().is_err());
        ui.pointer_up(a,b);
        ui.frame(0.02);
        let RoomCommand::SourceOrder { scene, before, after } = commands.try_recv().expect("missing reorder").command
            else { panic!("drag accidentally selected the input"); };
        assert!(commands.try_recv().is_err());
        assert_eq!(scene,"studio");
        assert_eq!(before,["camera","movie","screen"]);
        assert_eq!(after,["screen","camera","movie"]);
        ui.update(|s,_| s.live.as_mut().unwrap().snapshot.project.mounted_set = Some("studio".into()));
        ui.frame(0.02);
        ui.settle_all();
        ui.pointer_down(x,y);
        ui.pointer_move(a,b);
        ui.pointer_up(a,b);
        ui.frame(0.02);
        assert!(commands.try_iter().all(|c| !matches!(c.command,RoomCommand::SourceOrder{..})));
    }
}

#[test]
fn studio_panels_follow_center_membership_and_keep_selection() {
    let root = tempfile::tempdir().unwrap();
    let (mut ui, commands) = fixture(root.path());
    click(&mut ui, "live-source-0-0");
    for center in [PanelId::Sources, PanelId::Inspector, PanelId::Monitor] {
        ui.update(|s,_| {
            let ws = &mut s.live.as_mut().unwrap().snapshot.project.workspace;
            for (id,edge) in [(PanelId::Sources,Edge::Bottom), (PanelId::Inspector,Edge::Right), (PanelId::Monitor,Edge::Left)] {
                if id != center { ws.apply_studio(WorkspaceCommand::Move { panel: id, edge }).unwrap(); }
            }
            ws.apply_studio(WorkspaceCommand::PlaceCenter { panel: center, index: None }).unwrap();
        });
        ui.frame(0.02);
        ui.settle_all();
        assert!(ui.find("sources-panel").is_some());
        assert!(ui.find("monitor-controls").is_some());
        assert!(ui.find("live-inspector").is_some());
        assert!(ui.find("live-inspector-popout").is_none());
        assert!(ui.find("live-inspect").is_none());
        assert!(ui.find("device-camera").is_some());
        inspector_capture(&mut ui, &format!("center-{}.png",center.key()));
        assert!(commands.try_recv().is_err());
    }
}

#[test]
fn source_tile_opens_adjust_gear_opens_input_and_lock_protects_order() {
    let root = tempfile::tempdir().unwrap();
    let (mut ui, commands) = fixture(root.path());
    ui.update(|s, _| {
        let snap = &mut s.live.as_mut().unwrap().snapshot;
        snap.project.mounted_set = None;
        snap.project.remember_scene_set();
        snap.program_kind = "room".into();
        let ws = &mut snap.project.workspace;
        for (panel, edge) in [(PanelId::Sources, Edge::Left), (PanelId::Inspector, Edge::Right)] {
            ws.apply_studio(WorkspaceCommand::Move { panel, edge }).unwrap();
            ws.apply_studio(WorkspaceCommand::Visibility { panel, visible: true }).unwrap();
        }
    });
    ui.frame(0.02);
    ui.settle_all();
    click(&mut ui, "device-camera");
    assert!(ui.state.source_tools.input);
    assert!(ui.find("live-inspector").is_some());
    assert!(ui.find("live-inspector-popout").is_none());
    click(&mut ui, "source-select-camera");
    assert!(!ui.state.source_tools.input);
    assert!(ui.find("adjust-Exposure").is_some());
    click(&mut ui, "live-source-lock");
    let (x, y) = ui.find("source-select-screen").unwrap();
    let (a, b) = ui.find("source-select-camera").unwrap();
    ui.pointer_down(x, y);
    ui.pointer_move(a, b);
    ui.frame(0.02);
    assert!(ui.state.source_tools.reorder.is_none());
    ui.pointer_up(a, b);
    ui.frame(0.02);
    assert!(commands.try_iter().all(|c| !matches!(c.command, RoomCommand::SourceOrder { .. })));
}

#[test]
fn scenes_cue_privately_take_explicitly_and_reorder_without_switching() {
    fn run<const W:u16,const H:u16>() {
        let root=tempfile::tempdir().unwrap();
        let (base,commands)=fixture(root.path());
        let mut state=base.state;
        let snap=&mut state.live.as_mut().unwrap().snapshot;
        snap.project.add_scene().unwrap();
        snap.project.add_scene().unwrap();
        let ids=snap.project.ordered_scenes();
        let (w,h)=(W as f32,H as f32);
        let mut ui=rune::Runtime::new(state,|s,_| {
            let (w,h)=(W as f32,H as f32);
            el().size(w,h).child(panels::scenes::panel(s,w,h))
        },(w,h),rune::Env::default());
        ui.frame(0.);
        ui.settle_all();
        let key=|i:usize|format!("scene-{}",ids[i]);
        click(&mut ui,&key(1));
        click(&mut ui,"scenes-mix");
        assert!(commands.try_recv().is_err());
        click(&mut ui,"scenes-take");
        let RoomCommand::SceneTake {from,id,mix_ms}=commands.try_recv().unwrap().command else {panic!()};
        assert_eq!((&from,&id,mix_ms),(&ids[0],&ids[1],500));
        let (x,y)=ui.find(&key(0)).unwrap();
        let (a,b)=ui.find(&key(1)).unwrap();
        ui.pointer_down(x,y);
        ui.pointer_move(a,b);
        ui.frame(0.02);
        assert!(commands.try_recv().is_err());
        ui.pointer_up(a,b);
        ui.frame(0.02);
        let RoomCommand::SceneMove {before,from,to}=commands.try_recv().unwrap().command else {panic!()};
        assert!(commands.try_recv().is_err());
        assert_eq!((from,to),(0,1));
        let mut p=ui.state.live.as_ref().unwrap().snapshot.project.clone();
        let program=p.active_scene.clone();
        p.move_scene(&before,from,to).unwrap();
        assert!(p.move_scene(&before,from,to).is_err());
        assert_eq!(p.active_scene,program);
        let saved:crate::model::RoomProject=serde_json::from_slice(&serde_json::to_vec(&p).unwrap()).unwrap();
        assert_eq!(saved.ordered_scenes()[0],ids[1]);
    }
    run::<280,660>();
    run::<870,212>();
    run::<720,555>();
}

#[test]
fn mixer_listen_is_local_and_fx_targets_one_lane() {
    fn run<const W:u16,const H:u16>() {
        let root=tempfile::tempdir().unwrap();
        let (base,commands)=fixture(root.path());
        let mut state = base.state;
        if W==537 {
            let lanes=&mut state.live.as_mut().unwrap().snapshot.project.lanes;
            lanes.retain(|lane|matches!(lane.source.as_str(),"microphone"|"movie"));
            lanes.push(crate::model::Lane {
                id:"a2".into(),label:"Keys".into(),source:"take".into(),kind:"audio".into(),
                muted:false,gain:0.78,
            });
        }
        let mut ui=rune::Runtime::new(state,|s,_| {
            let (w,h)=(W as f32,H as f32);
            el().size(w,h).child(mixer::panel(s,w,h))
        },(W as f32,H as f32),rune::Env::default());
        ui.frame(0.);
        ui.settle_all();
        if W==537 {
            let (a,b)=ui.find("gain-microphone").unwrap();
            let (x,y)=ui.find("gain-take").unwrap();
            let (p,q)=ui.find("listen-@program").unwrap();
            assert!(a<x && x<p && p<W as f32 && q<b && (b-y).abs()<2.);
            assert!(ui.find("mute-take").unwrap().1 < H as f32-10.);
        }
        click(&mut ui,"listen-movie");
        assert_eq!(ui.state.live.as_ref().unwrap().handle.listen.lock().unwrap().as_deref(),Some("movie"));
        click(&mut ui,"stop-cue");
        assert!(ui.state.live.as_ref().unwrap().handle.listen.lock().unwrap().is_none());
        assert!(commands.try_recv().is_err());
        click(&mut ui,"fx-comp-movie");
        let RoomCommand::ChannelFx{source,fx}=commands.try_recv().unwrap().command else {panic!()};
        assert_eq!(source,"movie");
        assert!(fx.compress && !fx.low_cut);
        click(&mut ui,"mute-movie");
        assert!(matches!(commands.try_recv().unwrap().command,RoomCommand::Gain{source,..} if source=="movie"));
        click(&mut ui,"unity-movie");
        assert!(matches!(commands.try_recv().unwrap().command,RoomCommand::Gain{gain,..} if gain==1.0));
    }
    run::<260,610>();
    run::<537,329>();
    run::<890,192>();
    run::<720,550>();
}

#[test]
fn live_resonance_inspector_routes_controls_and_keeps_source_access() {
    let root = tempfile::tempdir().unwrap();
    let (mut ui, commands) = fixture(root.path());
    ui.update(|s, _| {
        let project = &mut s.live.as_mut().unwrap().snapshot.project;
        // The fixture hides all panels. Reconcile the dock selection before compiling.
        for dock in project.workspace.docks.values_mut() {
            dock.active = None;
        }
        let design = json!({
            "op":"authorSet", "id":"resonance", "resonance":{},
            "looks":[{"id":"solo","layers":[{
                "id":"host", "landscape":[0,0,1,1], "vertical":[0,0,1,1],
                "content":{"kind":"source","source":"camera","fit":"cover"}
            }]}]
        });
        crate::authored_set::prepare(project, design).unwrap().install(project).unwrap();
        crate::authored_set::motion::take_rehearsal_set(project, "resonance".into()).unwrap();
    });
    ui.frame(0.02);
    ui.settle_all();
    click(&mut ui, "open-resonance");
    let RoomCommand::Workspace { command } = commands.try_recv().unwrap().command else {
        panic!("expected an Inspector shortcut");
    };
    ui.update(|s, _| {
        let ws = &mut s.live.as_mut().unwrap().snapshot.project.workspace;
        ws.apply(command.clone()).unwrap();
        ws.docks.get_mut(&Edge::Right).unwrap().size = 330.;
    });
    ui.frame(0.02);
    ui.settle_all();
    inspector_capture(&mut ui, "resonance-inspector.png");
    let expect = |name: &str| {
        let RoomCommand::Resonance { key, value } = commands.try_recv().unwrap().command else {
            panic!("expected Resonance {name}");
        };
        assert_eq!(key, name);
        assert!(commands.try_recv().is_err());
        value
    };
    click(&mut ui, "resonance-palette-2");
    assert_eq!(expect("palette"), 2.);
    click(&mut ui, "resonance-camera-3");
    assert_eq!(expect("camera"), 3.);
    let (x, y) = ui.find("adjust-Light").unwrap();
    ui.pointer_down(x, y);
    ui.pointer_move(x + 18., y);
    ui.frame(0.02);
    let (key, value) = ui.state.source_tools.resonance_drag.unwrap();
    assert_eq!(key, "light");
    assert!(value > 1. && value < 2.);
    assert!(commands.try_recv().is_err());
    ui.pointer_up(x + 18., y);
    ui.frame(0.02);
    assert_eq!(expect("light"), value);
    click(&mut ui, "resonance-trigger");
    assert_eq!(expect("trigger"), 1.);
    click(&mut ui, "live-source-0-0");
    assert!(ui.find("adjust-Exposure").is_some());
    assert!(ui.find("live-resonance").is_none());
    assert!(ui.find("resonance-inspector").is_none());
    click(&mut ui, "monitor-timeline");
    assert!(ui.find("resonance-inspector").is_none());
    assert!(ui.find("live-resonance").is_none());
}

#[test]
fn live_inspector_keeps_authored_environment_out_of_camera_controls() {
    let root = tempfile::tempdir().unwrap();
    let (mut ui, commands) = fixture(root.path());
    if std::env::var_os("PRODUCER_LIVE_CAPTURE_DIR").is_some() {
        rune::render::cpu_boot::attach_text(&mut ui.text.atlas);
    }
    ui.update(|s, _| {
        let project = &mut s.live.as_mut().unwrap().snapshot.project;
        for dock in project.workspace.docks.values_mut() {
            dock.active = None;
        }
        let layer = json!({
            "kind": 1, "count": 80, "seed": 12, "x": 0, "y": 0, "z": 0,
            "scale": 1, "color": [0.2,0.5,0.7], "roughness": 0.35,
            "spread": 1, "twist": 0, "speed": 1, "glow": 1,
            "signal": 1, "target": 0, "amount": 1
        });
        let design = json!({
            "op":"authorSet", "id":"hall",
            "resonance":{"world":{"background":[0,0,0],"layers":[layer.clone(),layer]}},
            "looks":[{"id":"solo","layers":[{
                "id":"host", "landscape":[0,0,1,1], "vertical":[0,0,1,1],
                "content":{"kind":"source","source":"camera","fit":"cover"}
            }]}]
        });
        crate::authored_set::prepare(project, design).unwrap().install(project).unwrap();
        crate::authored_set::motion::take_rehearsal_set(project, "hall".into()).unwrap();
    });
    ui.frame(0.02);
    ui.settle_all();
    assert!(ui.find("open-resonance").is_none());
    click(&mut ui, "live-source-0-0");
    assert!(ui.find("live-inspector-popout").is_some());
    assert!(ui.find("live-resonance").is_none());
    assert!(ui.find("adjust-Exposure").is_some());
    ui.update(|s, _| {
        let ws = &mut s.live.as_mut().unwrap().snapshot.project.workspace;
        ws.apply(WorkspaceCommand::Activate { panel: PanelId::Inspector }).unwrap();
        ws.docks.get_mut(&Edge::Right).unwrap().size = 285.;
    });
    ui.frame(0.02);
    ui.settle_all();
    assert!(ui.find("live-inspector-popout").is_none());
    assert!(ui.find("live-resonance").is_none());
    assert!(ui.find("resonance-inspector").is_none());
    inspector_capture(&mut ui, "camera-adjust.png");
    click(&mut ui, "live-device");
    assert!(ui.state.source_tools.input);
    assert!(ui.find("adjust-Exposure").is_none());
    inspector_capture(&mut ui, "camera-input.png");
    click(&mut ui, "live-adjust");
    assert!(ui.find("adjust-Exposure").is_some());
    ui.update(|s, _| clear(s));
    ui.frame(0.02);
    ui.settle_all();
    assert!(ui.find("resonance-inspector").is_none());
    assert!(ui.find("world-slot-0").is_none());
    assert!(ui.find("inspect-stage").is_none());
    let project = &ui.state.live.as_ref().unwrap().snapshot.project;
    let values = crate::authored_set::motion::resonance_values(project).unwrap();
    assert_eq!(values["world"]["layers"].as_array().unwrap().len(), 2);
    assert!(commands.try_recv().is_err());
}
