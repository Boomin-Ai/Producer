use super::*;

#[test]
fn grid_resizes_and_strip_and_list_never_squeeze_columns() {
    let mut view = State::default();
    assert_eq!(geometry(208., &view, false).cols, 2);
    assert_eq!(geometry(194., &view, false).cols, 1);
    assert_eq!(geometry(320., &view, false).cols, 3);
    view.large = true;
    assert_eq!(geometry(320., &view, false).cols, 1);
    view.layout = Layout::Strip;
    assert_eq!(geometry(600., &view, false).cols, 1);
    assert!(geometry(600., &view, false).strip);
    assert!(!geometry(600., &view, true).strip);
    view.layout = Layout::List;
    assert_eq!(geometry(600., &view, true).cols, 1);
}

#[test]
fn blur_and_blur_transition_require_different_destinations() {
    let mut edit = Edit::default();
    edit.assets.insert("video".into(), Asset {
        id: "video".into(),
        video: true,
        ..Default::default()
    });
    edit.clips.push(Clip {
        asset: "video".into(),
        id: "original".into(),
        start: 10,
        duration: 55,
        lane: 1,
        ..Default::default()
    });
    assert!(preset_target(&edit, "Blur", 1, 30, 4, None).is_ok());
    assert!(preset_target(&edit, "Blur Transition", 1, 30, 4, None).is_err());
    assert!(preset_target(&edit, "Warm", -1, 30, 4, None).is_err());
    edit.lanes.entry(1).or_default().locked = true;
    assert!(preset_target(&edit, "Warm", 1, 30, 4, None).is_err());
}

#[test]
fn adjustment_drop_extends_to_end_but_rejects_a_sound_only_lane() {
    let mut edit = Edit::default();
    edit.fps = 30;
    edit.assets.insert("sound".into(), Asset {
        id: "sound".into(),
        audio: true,
        video: false,
        ..Default::default()
    });
    edit.clips.push(Clip {
        asset: "sound".into(),
        duration: 450,
        lane: 2,
        ..Default::default()
    });
    let (_, start, end) = preset_target(&edit, "Adjustment", 1, 30, 4, None).unwrap();
    assert_eq!((start, end), (30, 450));
    assert_eq!(preset_target(&edit, "Title", 1, 30, 4, None).unwrap().2, 120);
    assert!(preset_target(&edit, "Adjustment", 2, 30, 4, None).is_err());
    assert!(preset_target(&edit, "Blur", 2, 30, 4, None).is_err());
}

fn fixture() -> (tempfile::TempDir, rune::Runtime<Studio>) {
    let tmp = tempfile::tempdir().unwrap();
    let mut s = Studio::new(tmp.path().into());
    let edit = Arc::make_mut(&mut s.nle.edit);
    for (id, name, frames, video, audio) in [
        ("a", "A0001.MP4", 105, true, true),
        ("b", "A0002.MP4", 89, true, true),
        ("c", "lake.JPG", 90, true, false),
        ("d", "sound.wav", 135, false, true),
    ] {
        let asset = Asset {
            id: id.into(),
            name: name.into(),
            frames,
            video,
            audio,
            hash: id.repeat(64),
            width: if video { 1920 } else { 0 },
            height: if video { 1080 } else { 0 },
            ..Default::default()
        };
        edit.assets.insert(id.into(), asset);
    }
    let mut ui = rune::Runtime::new(
        s,
        |s, _| {
            let mut root = el()
                .size(580., 570.)
                .fill(color(PANEL))
                .child(el().size(224., 570.).child(browser(s, 224., 570.)))
                .child(
                    el().absolute(224., 356.)
                        .size(356., 214.)
                        .child(tracks::canvas(s, 356., 214.)),
                );
            if let Some(overlay) = asset_overlay(s, 580., 570.) {
                root = root.child(overlay);
            }
            root
        },
        (580., 570.),
        rune::Env::default(),
    );
    rune::render::cpu_boot::attach_text(&mut ui.text.atlas);
    ui.frame(0.);
    ui.settle_all();
    ui.frame(0.02);
    (tmp, ui)
}

fn click(ui: &mut rune::Runtime<Studio>, key: &str) {
    let (x, y) = ui.find(key).unwrap_or_else(|| panic!("missing {key}"));
    ui.pointer_move(x, y);
    ui.pointer_down(x, y);
    ui.pointer_up(x, y);
    ui.frame(0.02);
    ui.settle_all();
    ui.frame(0.02);
}

fn scroll_tabs(ui: &mut rune::Runtime<Studio>, dx: f32, dy: f32) {
    let (x, y) = ui.find("asset-tabs").unwrap();
    ui.wheel_xy(x, y, dx, dy);
    ui.frame(0.02);
    ui.settle_all();
    ui.frame(0.02);
}

fn choose_tab(ui: &mut rune::Runtime<Studio>, index: usize) {
    let key = format!("assets-{index}");
    let (middle, _) = ui.find("asset-tabs").unwrap();
    let (x, _) = ui.find(&key).unwrap();
    if (x - middle).abs() > 66. {
        scroll_tabs(ui, middle - x, 0.);
    }
    click(ui, &key);
    assert_eq!(
        ui.state.nle.ui.library,
        index,
        "target {key} at {:?}",
        ui.find(&key)
    );
}

#[test]
fn assets_switch_layout_filter_sort_and_category_through_real_controls() {
    let (_tmp, mut ui) = fixture();
    let pos = |runtime: &rune::Runtime<Studio>, id: &str| {
        runtime.find(&format!("asset-drag-{id}")).unwrap()
    };
    let (ax, ay) = pos(&ui, "a");
    let (bx, by) = pos(&ui, "b");
    assert!(bx > ax && ay == by);
    click(&mut ui, "asset-view-Filmstrip");
    assert_eq!(ui.state.nle.ui.assets.layout, Layout::Strip);
    click(&mut ui, "asset-view-List");
    assert_eq!(ui.state.nle.ui.assets.layout, Layout::List);
    assert!(pos(&ui, "a").1 < pos(&ui, "b").1);
    click(&mut ui, "asset-sort");
    click(&mut ui, "asset-sort-Duration");
    assert!(pos(&ui, "d").1 < pos(&ui, "a").1);
    click(&mut ui, "asset-filter-Audio");
    assert!(ui.find("asset-drag-d").is_some());
    assert!(ui.find("asset-drag-a").is_none());
    click(&mut ui, "asset-filter-All");
    choose_tab(&mut ui, 5);
    assert!(ui.find("preset-Dissolve").is_some());
    assert!(ui.find("preset-Blur Transition").is_some());
    assert!(ui.find("asset-drag-d").is_none());
}

#[test]
fn drag_on_invalid_surface_shows_feedback_and_cancels_without_a_write() {
    let (_tmp, mut ui) = fixture();
    let (x, y) = ui.find("asset-drag-b").unwrap();
    let before = ui.state.nle.edit.clone();
    ui.pointer_move(x, y);
    ui.pointer_down(x, y);
    ui.frame(0.02);
    ui.pointer_move(390., 240.);
    ui.frame(0.02);
    assert!(ui.find("asset-carry").is_some());
    assert_eq!(ui.cursor(), Cursor::NotAllowed);
    assert!(ui.state.nle.ui.drop_hint.is_none());
    assert!(cancel_asset_drag(&mut ui.state));
    ui.pointer_up(390., 240.);
    ui.frame(0.02);
    assert!(ui.find("asset-carry").is_none());
    assert_eq!(ui.state.nle.edit, before);
}

#[test]
fn drop_on_empty_timeline_then_drag_filter_onto_video_clip() {
    let (_tmp, mut ui) = fixture();
    let (x, y) = ui.find("asset-drag-a").unwrap();
    ui.pointer_move(x, y);
    ui.pointer_down(x, y);
    ui.frame(0.02);
    ui.pointer_move(414., 440.);
    ui.frame(0.02);
    assert_eq!(ui.state.nle.ui.drop_hint, Some((1, 0, 105)));
    assert_eq!(ui.cursor(), Cursor::Grabbing);
    ui.pointer_up(414., 440.);
    ui.frame(0.02);
    ui.settle_all();
    ui.frame(0.02);
    assert_eq!(ui.state.nle.edit.clips.len(), 1, "{}", ui.state.nle.status);
    assert!(ui.state.nle.ui.assets.drag.is_none());
    assert!(ui.state.nle.ui.drop_hint.is_none());
    let id = ui.state.nle.edit.clips[0].id.clone();
    choose_tab(&mut ui, 6);
    let (sx, sy) = ui.find("preset-Warm").unwrap();
    let (tx, ty) = ui.find(&format!("tile-{id}-false")).unwrap();
    ui.pointer_move(sx, sy);
    ui.pointer_down(sx, sy);
    ui.frame(0.02);
    ui.pointer_move(tx, ty);
    ui.frame(0.02);
    assert_eq!(ui.state.nle.ui.drop_hint, Some((1, 0, 105)));
    assert!(ui.state.nle.edit.clips[0].transform.effects.is_empty());
    ui.pointer_up(tx, ty);
    ui.frame(0.02);
    assert_eq!(ui.state.nle.edit.clips[0].transform.effects[0].kind, "warm");
}

#[test]
fn visual_asset_browser() {
    let Some(dir) = std::env::var_os("PRODUCER_INSPECTOR_TEST_PNG_DIR") else {
        return;
    };
    let dir = PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (_tmp, mut ui) = fixture();
    for (index, view, name) in [
        (0, Layout::Grid, "grid"),
        (0, Layout::List, "list"),
        (0, Layout::Strip, "strip"),
        (5, Layout::Grid, "transitions"),
        (6, Layout::Grid, "filters"),
        (3, Layout::Grid, "graphics"),
        (1, Layout::Grid, "titles"),
    ] {
        choose_tab(&mut ui, index);
        ui.update(move |s, _| {
            s.nle.ui.assets.layout = view;
        });
        ui.frame(0.02);
        ui.settle_all();
        for _ in 0..16 {
            ui.frame(0.05);
        }
        crate::rune_studio::test_capture::capture(
            &mut ui,
            580,
            570,
            &dir.join(format!("assets-{name}.png")),
        );
    }
    let (x, y) = ui.find("preset-Headline").unwrap();
    ui.pointer_move(x, y);
    ui.pointer_down(x, y);
    ui.frame(0.02);
    ui.pointer_move(265., 128.);
    ui.frame(0.02);
    ui.settle_all();
    for _ in 0..12 {
        ui.frame(0.05);
    }
    crate::rune_studio::test_capture::capture(&mut ui, 580, 570, &dir.join("assets-carry.png"));
    ui.cancel_pointer();
    ui.frame(0.02);
    scroll_tabs(&mut ui, -124., 0.);
    for _ in 0..12 {
        ui.frame(0.05);
    }
    crate::rune_studio::test_capture::capture(
        &mut ui,
        580,
        570,
        &dir.join("assets-categories.png"),
    );
}

#[test]
fn source_marks_and_combined_append_preserve_edit_order_and_undo() {
    let (_tmp, mut ui) = fixture();
    click(&mut ui, "asset-drag-a");
    assert_eq!(ui.state.nle.source_id(), Some("a"));
    ui.update(|s, _| {
        s.nle.seek(10);
        s.nle.mark(true);
        s.nle.seek(27);
        s.nle.mark(false);
        s.nle.ui.assets.selection = vec!["a".into(), "d".into()];
    });
    ui.frame(0.02);
    ui.settle_all();
    ui.frame(0.02);
    click(&mut ui, "assets-batch-append");
    let clips = &ui.state.nle.edit.clips;
    assert_eq!(clips.len(), 2, "{}", ui.state.nle.status);
    let video = clips.iter().find(|c| c.asset == "a").unwrap();
    let audio = clips.iter().find(|c| c.asset == "d").unwrap();
    assert_eq!((video.start, video.duration, video.source_in), (0, 18, 10));
    assert_eq!((audio.start, audio.lane), (18, -1));
    assert!(ui.state.nle.source_id().is_none());
    ui.update(|s, _| s.nle.undo());
    assert!(ui.state.nle.edit.clips.is_empty());
}

#[test]
fn typed_query_follows_replacement_transcript_even_with_same_id() {
    let (_tmp, mut ui) = fixture();
    ui.update(|s, _| s.nle.ui.query = TextEdit::new("Grand Mesa"));
    ui.frame(0.02);
    ui.settle_all();
    assert!(ui.find("asset-drag-b").is_none());
    ui.update(|s, _| {
        let edit = Arc::make_mut(&mut s.nle.edit);
        let asset = edit.assets.get_mut("b").unwrap();
        for (n, word) in ["Grand", "Mesa"].into_iter().enumerate() {
            asset
                .words
                .push(producer_production_contract::editorial::Word {
                    text: word.into(),
                    start: n as u64,
                    end: n as u64 + 1,
                });
        }
    });
    ui.frame(0.02);
    ui.settle_all();
    ui.frame(0.02);
    assert!(ui.find("asset-drag-b").is_some());
    assert!(ui.find("asset-drag-a").is_none());
}

#[test]
#[ignore = "private PRODUCER_MONITOR_FIXTURE, PRODUCER_INSPECTOR_TEST_PNG_DIR and LIVE_TEST_FFMPEG"]
fn private_assets_media_capture() -> anyhow::Result<()> {
    use crate::rune_studio::test_capture;
    anyhow::ensure!(
        std::env::var("PRODUCER_CAPTURE_MEDIA").as_deref() == Ok("1"),
        "Set PRODUCER_CAPTURE_MEDIA=1"
    );
    let dest = std::env::var_os("PRODUCER_INSPECTOR_TEST_PNG_DIR")
        .map(PathBuf::from)
        .expect("choose a private PNG destination");
    std::fs::create_dir_all(&dest)?;
    let (_tmp, mut ui) = fixture();
    test_capture::prepare_media(&mut ui.state)?;
    let ids = ui
        .state
        .nle
        .edit
        .assets
        .values()
        .filter(|a| a.video && ui.state.nle.online(&a.id))
        .map(|a| a.id.clone())
        .collect::<Vec<_>>();
    anyhow::ensure!(!ids.is_empty(), "No linked footage");
    for (view, name) in [
        (Layout::Grid, "grid"),
        (Layout::List, "list"),
        (Layout::Strip, "strip"),
    ] {
        ui.update(move |s, _| {
            s.nle.ui.assets.layout = view;
        });
        ui.frame(0.02);
        ui.settle_all();
        // The production thumbnail path dispatches work to Rune's loader.
        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        let mut settled = 0;
        while Instant::now() < deadline {
            let decoded = ids
                .iter()
                .all(|id| tracks::thumbnail(&ui.state, id, 0).is_some_and(|p| p.size().0 > 0));
            if decoded {
                settled += 1;
                if settled >= 12 {
                    break;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
            ui.update(|_, _| {});
            ui.frame(0.05);
        }
        anyhow::ensure!(settled > 0, "Thumbnail decode timed out");
        test_capture::capture(
            &mut ui,
            580,
            570,
            &dest.join(format!("assets-private-{name}.png")),
        );
    }
    Ok(())
}

#[test]
fn transition_drag_is_cut_specific_and_rejects_a_stale_target() {
    let (_tmp, mut ui) = fixture();
    ui.update(|s, _| {
        let edit = Arc::make_mut(&mut s.nle.edit);
        for (asset, start) in [("a", 0), ("b", 60)] {
            edit.clips.push(Clip {
                asset: asset.into(),
                id: format!("cut-{asset}"),
                lane: 1,
                start,
                duration: 60,
                source_in: 15,
                ..Default::default()
            });
        }
        edit.validate().unwrap();
    });
    ui.frame(0.02);
    ui.settle_all();
    choose_tab(&mut ui, 5);
    for stale in [true, false] {
        let (x, y) = ui.find("preset-Blur Transition").unwrap();
        let (tx, ty) = ui.find("transition-cut-b").unwrap();
        ui.pointer_move(x, y);
        ui.pointer_down(x, y);
        ui.frame(0.02);
        ui.pointer_move(tx, ty);
        ui.frame(0.02);
        let (lane, start, end) = ui.state.nle.ui.drop_hint.unwrap();
        assert!(lane == 1 && start < 60 && end > 60);
        assert!(ui.state.nle.edit.clips[1].transition.is_none());
        if stale {
            ui.update(|s, _| {
                s.nle.apply(vec![Op::Rename {
                    name: "Revision".into(),
                }])
            });
            ui.frame(0.02);
        }
        ui.pointer_up(tx, ty);
        ui.frame(0.02);
        ui.settle_all();
        let n = &ui.state.nle;
        assert!(n.ui.drop_hint.is_none() && n.ui.assets.drag.is_none());
        let clip = &n.edit.clips[1];
        assert!(clip.transform.effects.is_empty());
        if stale {
            assert!(clip.transition.is_none());
        } else {
            let t = clip.transition.as_ref().expect("applied transition");
            assert_eq!(t.kind, "blur");
            assert_eq!(t.range(clip.start), start..end);
            assert_eq!(n.ui.transition.as_deref(), Some("cut-b"));
        }
    }
}

#[test]
fn narrow_rail_can_select_every_asset_tab_in_both_directions() {
    let (_tmp, mut ui) = fixture();
    for i in (0..GROUPS.len()).chain((0..GROUPS.len()).rev()) {
        choose_tab(&mut ui, i);
        let (x, _) = ui.find(&format!("assets-{i}")).unwrap();
        assert!((20. ..204.).contains(&x));
    }
    assert!(ui.find("assets-prev").is_none() && ui.find("assets-next").is_none());
}

#[test]
fn tabs_follow_small_wheels_and_mouse_drags_without_changing_category() {
    let (_tmp, mut ui) = fixture();
    let tab = |ui: &rune::Runtime<Studio>| ui.find("assets-2").unwrap().0;
    let thumb = |ui: &rune::Runtime<Studio>| ui.find("assets-thumb").unwrap().0;
    ui.update(|s, _| {
        s.nle.ui.query = TextEdit::new("A0001");
        s.nle.ui.assets.selection = vec!["a".into()];
    });
    ui.frame(0.02);
    let (start, left) = (tab(&ui), thumb(&ui));
    scroll_tabs(&mut ui, -7., 0.);
    assert!(
        (tab(&ui) - start + 7.).abs() < 1.,
        "start={start} now={}",
        tab(&ui)
    );
    assert!(thumb(&ui) > left);
    scroll_tabs(&mut ui, 0., -9.);
    assert!(
        (tab(&ui) - start + 16.).abs() < 1.,
        "start={start} now={}",
        tab(&ui)
    );
    let (x, y) = ui.find("assets-2").unwrap();
    ui.pointer_move(x, y);
    ui.pointer_down(x, y);
    ui.frame(0.01);
    for dx in [8., 23., 80., 17.] {
        ui.pointer_move(x - dx, y);
        ui.frame(0.016);
        assert!(
            (tab(&ui) - (x - dx)).abs() < 1.,
            "dx={dx} x={x} actual={}",
            tab(&ui)
        );
    }
    ui.pointer_up(x - 17., y);
    ui.frame(0.02);
    assert_eq!(ui.state.nle.ui.library, 0);
    assert_eq!(ui.state.nle.ui.query.text, "A0001");
    assert_eq!(ui.state.nle.ui.assets.selection, ["a"]);
    click(&mut ui, "assets-2");
    assert_eq!(ui.state.nle.ui.library, 2);
    assert!((tab(&ui) - (x - 17.)).abs() < 1.);
}

#[test]
fn scrub_bar_jumps_to_either_end_and_tracks_the_grab_point() {
    let (_tmp, mut ui) = fixture();
    let (x, y) = ui.find("assets-scrub").unwrap();
    let (left, _) = ui.find("assets-thumb").unwrap();
    let pos = |ui: &rune::Runtime<Studio>| ui.find("assets-thumb").unwrap().0;
    ui.pointer_down(left + 18., y);
    ui.frame(0.01);
    assert!((pos(&ui) - left).abs() < 1.);
    ui.pointer_move(left + 58., y);
    ui.frame(0.02);
    assert!(
        (pos(&ui) - left - 40.).abs() < 1.,
        "{} versus {left}",
        pos(&ui)
    );
    ui.pointer_up(left + 58., y);
    ui.frame(0.02);
    for end in [x + 87., x - 87.] {
        ui.pointer_move(end, y);
        ui.pointer_down(end, y);
        ui.pointer_up(end, y);
        ui.frame(0.02);
        ui.settle_all();
        ui.frame(0.02);
        let want = if end > x { 2. * x - left } else { left };
        assert!(
            (pos(&ui) - want).abs() < 1.,
            "expected {want}, got {}",
            pos(&ui)
        );
        assert_eq!(ui.state.nle.ui.library, 0);
    }
}

#[test]
fn partially_visible_tab_reveals_itself_and_scrub_bar_accepts_trackpad() {
    let (_tmp, mut ui) = fixture();
    scroll_tabs(&mut ui, -24., 0.);
    let (x, y) = ui.find("assets-3").unwrap();
    assert!(x < 187. && x + 33. > 187.);
    click(&mut ui, "assets-3");
    assert_eq!(ui.state.nle.ui.library, 3);
    let (visible, _) = ui.find("assets-3").unwrap();
    assert!(visible + 33. <= 187., "Graphics clipped at x={visible}");
    let (bar_x, bar_y) = ui.find("assets-scrub").unwrap();
    assert!(bar_y > y);
    ui.wheel_xy(bar_x, bar_y, -13., 0.);
    ui.frame(0.02);
    ui.settle_all();
    ui.frame(0.02);
    assert!((ui.find("assets-3").unwrap().0 - visible + 13.).abs() < 1.);
}

#[test]
fn compact_tabs_restore_selected_category_on_resize() {
    let root = tempfile::tempdir().unwrap();
    let mut state = Studio::new(root.path().into());
    state.nle.ui.library = GROUPS.len() - 1;
    let mut ui = rune::Runtime::new(
        state,
        |s, _| {
            let width = if s.nle.ui.favorite_only { 218. } else { 610. };
            el().size(620., 80.).child(menus::header(s, width))
        },
        (620., 80.),
        rune::Env::default(),
    );
    rune::render::cpu_boot::attach_text(&mut ui.text.atlas);
    ui.frame(0.02);
    ui.settle_all();
    assert!(ui.find("assets-scrub").is_none());
    assert!(ui.find("assets-8").unwrap().0 > 500.);
    ui.update(|s, _| s.nle.ui.favorite_only = true);
    for _ in 0..3 {
        ui.frame(0.02);
        ui.settle_all();
    }
    assert!(ui.find("assets-scrub").is_some());
    let x = ui.find("assets-8").unwrap().0;
    assert!((38. ..=152.).contains(&x), "Templates at {x}");
}

#[test]
fn asset_tools_float_above_rows_and_keep_search_when_dismissed() {
    let (_tmp, mut ui) = fixture();
    let row = ui.find("asset-drag-a").unwrap();
    let toggle = ui.find("asset-tools").unwrap();
    assert!(ui.find("Find media").is_none());
    assert!(ui.find("edit-import").is_none());
    assert!(toggle.0 > ui.find("assets-2").unwrap().0);
    assert_eq!(toggle.1, ui.find("assets-0").unwrap().1);
    click(&mut ui, "asset-tools");
    for key in [
        "Find media",

        "edit-import",
    ] {
        let (x, y) = ui.find(key).unwrap_or_else(|| panic!("missing {key}"));
        assert!((0. ..224.).contains(&x) && y > toggle.1, "{key} {x},{y}");
    }
    assert_eq!(row, ui.find("asset-drag-a").unwrap());
    if let Some(dir) = std::env::var_os("PRODUCER_INSPECTOR_TEST_PNG_DIR") {
        crate::rune_studio::test_capture::capture(
            &mut ui,
            580,
            570,
            &PathBuf::from(dir).join("asset-tools.png"),
        );
    }
    click(&mut ui, "Find media");
    ui.paste("A0001");
    ui.frame(0.02);
    assert_eq!(ui.state.nle.ui.query.text, "A0001");
    assert!(ui.find("asset-drag-b").is_none());
    ui.key(rune::KeyEvent::from(rune::Key::Escape));
    ui.frame(0.02);
    assert!(ui.find("Find media").is_none());
    assert_eq!(ui.state.nle.ui.query.text, "A0001");
    click(&mut ui, "asset-tools");
    click(&mut ui, "assets-clear");
    assert!(ui.find("asset-drag-b").is_some());
    click(&mut ui, "asset-tools");
    click(&mut ui, "asset-favorites");
    assert!(ui.state.nle.ui.favorite_only);
    assert!(ui.find("Find media").is_none());
    click(&mut ui, "asset-tools");
    click(&mut ui, "edit-import");
    assert!(ui.state.nle.dialog.is_some());
    assert!(ui.state.nle.ui.assets.menu.is_none());
}

#[test]
fn takes_stay_in_folders_and_open_in_capture_order() {
    let (_tmp,mut ui)=fixture();
    let first=1797180800000000000_u64;
    let second=first+120000000000;
    let key=|stamp:u64,frame:u64|format!("take-{stamp}-{frame:010}-{}", "a".repeat(20));
    ui.update(|s,_| {
        let doc=Arc::make_mut(&mut s.nle.edit);
        for (stamp,at) in [(first,0),(second,0),(first,60),(first,120)] {
            let id=key(stamp,at);
            let mut a=doc.assets["a"].clone();
            a.id=id.clone();
            a.frames=60;
            a.name=format!("Program · 00:00:{:02}",at/30);
            doc.assets.insert(id,a);
        }
    });
    ui.frame(0.02);
    ui.settle_all();
    let shot=format!("asset-drag-{}",key(first,0));
    assert!(ui.find(&shot).is_none());
    assert!(ui.find("asset-drag-a").is_some());
    click(&mut ui,"recordings-bin");
    assert!(ui.find("asset-drag-a").is_none());
    let folder=format!("recording-{first}");
    assert_eq!(ui.state.nle.ui.assets.filter,Filter::Recordings);
    if let Some(dir)=std::env::var_os("PRODUCER_LIVE_PNG_DIR") {
        crate::rune_studio::test_capture::capture(&mut ui,580,570,&std::path::PathBuf::from(dir).join("recordings.png"));
    }
    assert!(ui.find(&format!("recording-{second}")).is_some());
    click(&mut ui,&folder);
    assert!(ui.find(&shot).is_some());
    assert!(ui.find(&format!("asset-drag-{}",key(first,60))).is_some());
    assert!(ui.find(&format!("asset-drag-{}",key(second,0))).is_none());
    click(&mut ui,"recording-back");
    click(&mut ui,"asset-filter-All");
    assert!(ui.find("asset-drag-a").is_some());
    assert!(ui.find(&shot).is_none());
}

#[test]
fn motion_assets_copy_between_timelines_and_keep_their_keys_independent() {
    let (_tmp, mut ui) = fixture();
    choose_tab(&mut ui, 3);
    click(&mut ui, "preset-motion/Solar tide");
    assert_eq!(ui.state.nle.edit.titles.len(), 1, "{}", ui.state.nle.status);
    ui.update(|s, _| {
        let mut value = s.nle.edit.titles.first().unwrap().clone();
        let layers = &mut value.style.motion.as_mut().unwrap().composition.as_mut().unwrap().layers;
        producer_production_contract::editorial::put_key(&mut layers[1].keys, "size", 4, 0.3);
        s.nle.apply(vec![Op::Title{value}]);
    });
    let source = ui.state.nle.edit.titles[0].clone();
    let key = format!("motion/{}/{}",ui.state.nle.timeline_id(),source.id);
    ui.update(|s, _|s.nle.add_tab(false));
    ui.frame(0.02);
    choose_tab(&mut ui, 3);
    assert!(ui.state.nle.edit.titles.is_empty());
    if let Some(dir) = std::env::var_os("PRODUCER_INSPECTOR_TEST_PNG_DIR") {
        let thumbnail = motion::pixels(&source, ui.state.nle.edit.fps);
        for _ in 0..40 {
            if thumbnail.size().0 != 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        ui.frame(0.02);
        crate::rune_studio::test_capture::capture(
            &mut ui, 580, 570, &std::path::PathBuf::from(dir).join("motion-shelf.png")
        );
    }
    click(&mut ui,&format!("preset-{key}"));
    let copy = &ui.state.nle.edit.titles[0];
    assert_ne!(source.id,copy.id);
    assert_eq!(source.style,copy.style);
    ui.update(|s,_|s.nle.undo());
    assert!(ui.state.nle.edit.titles.is_empty());
    assert_eq!(motion::resolve(&ui.state,&key), Some(source));
}
