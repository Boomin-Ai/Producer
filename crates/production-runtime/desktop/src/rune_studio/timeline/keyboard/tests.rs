use super::*;

fn fixture() -> rune::Runtime<Studio> {
    let root = tempfile::tempdir().unwrap();
    let (handle, _, _) = engine::initial_room(root.path()).unwrap();
    let mut snapshot = handle.snapshot();
    snapshot
        .project
        .workspace
        .apply_studio(WorkspaceCommand::EditDesk { enabled: true })
        .unwrap();
    let mut state = Studio::new(root.path().into());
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
    let n = &mut state.nle;
    let e = Arc::make_mut(&mut n.edit);
    let asset = Asset {
        id: "a".into(),
        name: "A".into(),
        hash: "a".repeat(64),
        video: true,
        audio: true,
        width: 1920,
        height: 1080,
        frames: 300,
        ..Default::default()
    };
    e.assets.insert(asset.id.clone(), asset);
    e.clips.push(Clip {
        id: "one".into(),
        asset: "a".into(),
        lane: 1,
        duration: 120,
        source_in: 20,
        gain_db: -4.,
        fade_in: 8,
        grade: Grade {
            exposure: 0.25,
            ..Default::default()
        },
        ..Default::default()
    });
    n.selected = Some("one".into());
    n.visible = true;
    n.seek(60);
    let mut rt = rune::Runtime::new(
        state,
        |s, _| desk_content(s, 1200., 760.),
        (1200., 760.),
        rune::Env::default(),
    );
    rt.on_key = Some(panels::layout_key);
    rt.frame(0.);
    rt.settle_all();
    rt
}

fn focus(rt: &mut rune::Runtime<Studio>, id: &str) {
    assert!(rt.find(id).is_some(), "missing control {id}");
    rt.update(|_, tx| tx.focus(id, false));
    rt.frame(0.);
    assert_eq!(rt.presented_focus_key(), Some(id));
}
fn press(rt: &mut rune::Runtime<Studio>, key: Key, shift: bool) {
    let cmd = matches!(key, Key::Command(_));
    rt.key(KeyEvent {
        key,
        mods: rune::Mods {
            cmd,
            shift,
            ..Default::default()
        },
    });
    rt.frame(0.);
}

#[test]
fn inspector_shortcuts_split_ripple_and_undo_without_firing_buttons() {
    let mut rt = fixture();
    focus(&mut rt, "inspector-group-0");
    press(&mut rt, Key::Command('b'), false);
    assert_eq!(rt.state.nle.edit.clips.len(), 2);
    press(&mut rt, Key::Command('z'), false);
    assert_eq!(rt.state.nle.edit.clips.len(), 1);
    press(&mut rt, Key::Command('z'), true);
    assert_eq!(rt.state.nle.edit.clips.len(), 2);
    press(&mut rt, Key::Home, false);
    press(&mut rt, Key::Text("d".into()), false);
    assert_eq!(rt.state.nle.selected.as_deref(), Some("one"));
    focus(&mut rt, "edit-delete");
    press(&mut rt, Key::Text(" ".into()), false);
    assert!(rt.state.nle.playing);
    assert_eq!(rt.state.nle.edit.clips.len(), 2);
    press(&mut rt, Key::Text("k".into()), false);
    assert!(!rt.state.nle.playing);
    press(&mut rt, Key::Backspace, true);
    assert_eq!(rt.state.nle.edit.clips.len(), 1);
    assert_eq!(rt.state.nle.edit.clips[0].start, 0);
    assert_eq!(rt.state.nle.edit.clips[0].source_in, 80);
}

#[test]
fn viewer_shortcuts_navigate_copy_and_paste_without_overwriting() {
    let mut rt = fixture();
    focus(&mut rt, "monitor-timeline");
    press(&mut rt, Key::Command('c'), false);
    press(&mut rt, Key::Command('v'), false);
    assert_eq!(rt.state.nle.edit.clips.len(), 2);
    let clip = &rt.state.nle.edit.clips[1];
    assert_eq!((clip.lane, clip.start, clip.source_in), (2, 60, 20));
    assert_eq!(
        (clip.gain_db, clip.grade.exposure, clip.fade_in),
        (-4., 0.25, 8)
    );
    press(&mut rt, Key::Command('z'), false);
    assert_eq!(rt.state.nle.edit.clips.len(), 1);
    press(&mut rt, Key::Command('k'), false);
    assert_eq!(rt.state.nle.edit.clips.len(), 2);
    press(&mut rt, Key::Right, true);
    assert_eq!(rt.state.nle.position, 70);
    press(&mut rt, Key::Up, false);
    assert_eq!(rt.state.nle.position, 60);
    press(&mut rt, Key::Down, false);
    assert_eq!(rt.state.nle.position, 120);
    press(&mut rt, Key::Text("=".into()), false);
    assert!(rt.state.nle.ui.zoom > 1.);
    press(&mut rt, Key::Text("Z".into()), true);
    assert_eq!(rt.state.nle.ui.zoom, 1.);
    press(&mut rt, Key::Text("?".into()), true);
    assert!(rt.find("edit-shortcuts").is_some());
    press(&mut rt, Key::Escape, false);
    assert!(rt.find("edit-shortcuts").is_none());
}

#[test]
fn editing_text_reviewing_or_monitoring_program_never_cuts_media() {
    let mut rt = fixture();
    let (x, y) = rt.find("asset-tools").unwrap();
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.);
    for field in ["Find media", "assistant-input"] {
        if field == "assistant-input" {
            press(&mut rt, Key::Escape, false);
            rt.update(|s,_|{
                let ws=&mut s.live.as_mut().unwrap().snapshot.project.workspace;
                ws.apply(WorkspaceCommand::Move{panel:PanelId::Assistant,edge:Edge::Top}).unwrap();
                ws.docks.get_mut(&Edge::Top).unwrap().size=156.;
            });
            rt.frame(0.2);
            rt.settle_all();
        }
        focus(&mut rt, field);
        press(&mut rt, Key::Text("s".into()), false);
        press(&mut rt, Key::Text(" ".into()), false);
        press(&mut rt, Key::Command('b'), false);
        press(&mut rt, Key::Command('k'), false);
        assert_eq!(rt.state.nle.edit.revision, 0);
        assert!(!rt.state.nle.playing);
    }
    rt.update(|s, _| titles::add(s, true));
    rt.frame(0.);
    focus(&mut rt, "Overlay text");
    let revision = rt.state.nle.edit.revision;
    press(&mut rt, Key::Command('z'), false);
    press(&mut rt, Key::Delete, true);
    assert_eq!(rt.state.nle.edit.revision, revision);
    focus(&mut rt, "monitor-program");
    rt.update(|s, _| s.nle.monitor(false));
    press(&mut rt, Key::Delete, false);
    assert_eq!(rt.state.nle.edit.revision, revision);
    rt.update(|s, _| s.nle.review(Some(s.nle.edit.clone())));
    rt.frame(0.);
    focus(&mut rt, "sequence");
    press(&mut rt, Key::Command('z'), false);
    press(&mut rt, Key::Delete, true);
    assert_eq!(rt.state.nle.edit.revision, revision);
    press(&mut rt, Key::Left, false);
    assert_eq!(rt.state.nle.position, 0);
}

#[test]
fn timeline_routes_title_edits_and_shuttle_without_repeating_destructive_keys() {
    let mut rt = fixture();
    focus(&mut rt, "sequence");
    for key in ["j", "j", "k", "l", "l", "k"] {
        press(&mut rt, Key::Text(key.into()), false);
        assert_eq!(rt.state.nle.playing, key != "k");
    }
    rt.update(|s, _| titles::add(s, true));
    rt.frame(0.);
    focus(&mut rt, "sequence");
    press(&mut rt, Key::Text(".".into()), false);
    assert_eq!(rt.state.nle.edit.titles[0].start, 61);
    rt.repeat_key(KeyEvent {
        key: Key::Delete,
        mods: Default::default(),
    });
    rt.frame(0.);
    assert_eq!(rt.state.nle.edit.titles.len(), 1);
    press(&mut rt, Key::Command('x'), false);
    assert!(rt.state.nle.edit.titles.is_empty());
    press(&mut rt, Key::Home, false);
    press(&mut rt, Key::Command('v'), false);
    assert_eq!(rt.state.nle.edit.titles[0].start, 0);
    assert_eq!(rt.state.nle.edit.clips.len(), 1);
    press(&mut rt, Key::Text("n".into()), false);
    assert!(rt.state.nle.ui.free);
}

#[test]
fn auxiliary_timeline_transport_receives_nle_keys_while_live_controls_do_not() {
    let mut rt = fixture();
    rt.update(|s, _| {
        s.live.as_mut().unwrap().snapshot.project.workspace
            .apply_studio(WorkspaceCommand::PlaceCenter {
                panel: PanelId::Monitor4,
                index: None,
            }).unwrap();
        s.nle.monitor(false);
    });
    rt.frame(0.);
    rt.settle_all();
    for key in ["monitor-program", "monitor4"] {
        focus(&mut rt, key);
        press(&mut rt, Key::Command('b'), false);
        assert_eq!(rt.state.nle.edit.clips.len(), 1);
    }
    focus(&mut rt, "monitor4-edit-play");
    press(&mut rt, Key::Command('b'), false);
    assert_eq!(rt.state.nle.edit.clips.len(), 2);
}

#[test]
fn precision_keys_and_scrub_preferences_stay_private() {
    let mut rt = fixture();
    focus(&mut rt, "sequence");
    assert!(!precision::skim(&rt.state));
    assert!(!precision::audio(&rt.state));
    press(&mut rt, Key::Text("h".into()), false);
    assert!(precision::skim(&rt.state));
    let rect = rt.presented("tile-one-false").unwrap().0;
    rt.pointer_move(rect[0] + rect[2] * 0.30, rect[1] + rect[3] * 0.35);
    rt.frame(0.);
    assert!(precision::hover_frame(&rt.state).is_some());
    assert_eq!(rt.state.nle.position, 60);
    assert_eq!(rt.state.nle.edit.revision, 0);
    rt.pointer_move(0., 0.);
    rt.frame(0.);
    assert_eq!(precision::hover_frame(&rt.state), None);
    focus(&mut rt, "sequence");
    press(&mut rt, Key::Text("H".into()), true);
    assert!(precision::audio(&rt.state));
    assert!(precision::skim(&rt.state));
    rt.update(|s, _| {
        s.nle.monitor(false);
        precision::hover(s, 10);
    });
    assert_eq!(precision::hover_frame(&rt.state), None);
    assert!(!rt.state.nle.private());
    assert_eq!(rt.state.nle.position, 60);
}

#[test]
fn slip_and_ripple_are_undoable_single_edits() {
    let mut rt = fixture();
    focus(&mut rt, "sequence");
    press(&mut rt, Key::Text(">".into()), true);
    let c = &rt.state.nle.edit.clips[0];
    assert_eq!((c.source_in, c.start, c.duration), (21, 0, 120));
    press(&mut rt, Key::Text("q".into()), false);
    let c = &rt.state.nle.edit.clips[0];
    assert_eq!((c.source_in, c.start, c.duration), (81, 0, 60));
    assert_eq!(rt.state.nle.position, 0);
    press(&mut rt, Key::Command('z'), false);
    assert_eq!(rt.state.nle.edit.clips[0].duration, 120);
    rt.update(|s, _| s.nle.seek(75));
    press(&mut rt, Key::Text("w".into()), false);
    let c = &rt.state.nle.edit.clips[0];
    assert_eq!((c.source_in, c.start, c.duration), (21, 0, 75));
    assert_eq!(rt.state.nle.position, 75);
}

#[test]
fn group_shortcuts_move_and_delete_as_one_and_block_single_clip_edits() {
    let mut rt = fixture();
    focus(&mut rt, "sequence");
    press(&mut rt, Key::Text("s".into()), false);
    press(&mut rt, Key::Command('a'), false);
    assert!(tracks::groups::multiple(&rt.state));
    press(&mut rt, Key::Command('g'), false);
    assert_eq!(rt.state.nle.edit.groups.len(), 1);
    let rev = rt.state.nle.edit.revision;
    press(&mut rt, Key::Text(">".into()), true);
    assert_eq!(rt.state.nle.edit.revision, rev);
    press(&mut rt, Key::Text(".".into()), false);
    let clips = &rt.state.nle.edit.clips;
    assert_eq!((clips[0].start, clips[1].start), (1, 61));
    press(&mut rt, Key::Delete, false);
    assert!(rt.state.nle.edit.clips.is_empty());
    assert!(rt.state.nle.edit.groups.is_empty());
    press(&mut rt, Key::Command('z'), false);
    assert_eq!(rt.state.nle.edit.groups.len(), 1);
    assert_eq!(rt.state.nle.edit.clips.len(), 2);
    press(&mut rt, Key::Command('a'), false);
    press(&mut rt, Key::Command('g'), true);
    assert!(rt.state.nle.edit.groups.is_empty());
}

#[test]
fn display_and_cut_menus_protect_the_edit_and_escape_closes_without_deselecting() {
    let mut rt = fixture();
    focus(&mut rt, "sequence");
    for cut in [false, true] {
        rt.update(|s, _| {
            if cut {
                s.nle.ui.cut_menu = Some(("one".into(), s.nle.edit.revision));
            } else {
                s.nle.ui.view_menu = true;
            }
        });
        assert!(menu_open(&rt.state));
        press(&mut rt, Key::Command('b'), false);
        assert_eq!(rt.state.nle.edit.revision, 0);
        press(&mut rt, Key::Escape, false);
        assert!(!menu_open(&rt.state));
        assert_eq!(rt.state.nle.selected.as_deref(), Some("one"));
    }
}
