//! Use the real Rune hit targets, capture, redraw and cancellation path.
//! A released drag must match its preview and consume a single history step.
use super::*;
use producer_production_contract::editorial::Word;
use rune::{Key, KeyEvent, Runtime};

struct Desk {
    ui: Runtime<Studio>,
    _folder: tempfile::TempDir,
}

fn sequence() -> Edit {
    let mut edit = Edit {
        fps: 24,
        ..Edit::default()
    };
    let a = Asset {
        id: "media".into(),
        name: "Interview".into(),
        hash: "b".repeat(64),
        frames: 600,
        width: 1920,
        height: 1080,
        video: true,
        audio: true,
        words: (0..240)
            .map(|n| Word {
                text: format!("word{n}"),
                start: 2 * n,
                end: 2 * n + 2,
            })
            .collect(),
    };
    edit.assets.insert(a.id.clone(), a);
    edit.clips.push(Clip {
        id: "before".into(),
        asset: "media".into(),
        lane: 1,
        duration: 60,
        ..Clip::default()
    });
    edit.clips.push(Clip {
        id: "focus".into(),
        asset: "media".into(),
        lane: 1,
        start: 60,
        source_in: 15,
        duration: 360,
        crop: Crop {
            x: 0.1,
            y: 0.1,
            w: 0.7,
            h: 0.7,
        },
        ..Clip::default()
    });
    edit.validate().unwrap();
    edit
}

impl Desk {
    fn new(group: u32) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let mut studio = Studio::new(folder.path().into());
        studio.nle.edit = Arc::new(sequence());
        studio.nle.selected = Some("focus".into());
        studio.nle.seek(72);
        studio.nle.ui.folds = !(1 << group);
        studio.nle.ui.inspect_audio = matches!(group, 1 | 5);
        studio.nle.ui.inspect_page = usize::from(matches!(group, 2 | 7 | 8));
        let mut ui = Runtime::new(
            studio,
            |s, _| {
                row()
                    .w_full()
                    .h_full()
                    .child(el().size(276., 680.).child(inspector(s, 276., 680.)))
                    .child(overlay(s, el().size(320., 180.), false, 320., 180.))
                    .child(overlay(s, el().size(180., 320.), true, 180., 320.))
            },
            (776., 680.),
            rune::Env::default(),
        );
        ui.frame(0.);
        Self {
            ui,
            _folder: folder,
        }
    }
    fn frame(&mut self) {
        // Rune takes elapsed seconds per frame, including double-click timing.
        self.ui.frame(1. / 60.);
    }
    fn point(&self, key: &str) -> (f32, f32) {
        let (x, y) = self.ui.find(key).unwrap_or_else(|| panic!("missing {key}"));
        assert!(
            (0.0..776.).contains(&x) && (0.0..680.).contains(&y),
            "{key} off screen at {x},{y}"
        );
        (x, y)
    }
    fn click(&mut self, key: &str) {
        let (x, y) = self.point(key);
        self.ui.pointer_move(x, y);
        self.ui.pointer_down(x, y);
        self.ui.pointer_up(x, y);
        self.ui.settle_all();
        self.frame();
    }
    fn doc(&self) -> &Edit {
        &self.ui.state.nle.edit
    }
    fn clip(&self) -> &Clip {
        &self.doc().clips[1]
    }
    fn undo(&mut self) {
        self.ui.update(|s, _| s.nle.undo());
        self.frame();
    }
    fn slider(&mut self, label: &str) {
        self.drag(&format!("adjust-{label}"), if label == "Opacity" { -32. } else { 32. }, 0.);
    }
    fn drag(&mut self, key: &str, dx: f32, dy: f32) {
        // Cancel once and commit once. A frame between every move exposes
        // jumps caused by changing handlers, layout or using the last draft
        // instead of the original value as the gesture's starting point.
        for cancel in [true, false] {
            self.ui.settle_all();
            self.frame();
            let before = self.ui.state.nle.edit.clone();
            let (x, y) = self.point(key);
            self.ui.pointer_move(x, y);
            self.ui.pointer_down(x, y);
            self.frame();
            let mut previous = None;
            for amount in [0.45, 1.] {
                self.ui.pointer_move(x + dx * amount, y + dy * amount);
                self.frame();
                let n = &self.ui.state.nle;
                assert_eq!(n.edit, before, "{key} committed mid-drag");
                let visible = n.inspector_preview().unwrap_or_else(|| {
                    panic!(
                        "no preview for {key} at {x},{y} cancel={cancel}, op={:?} {} rev={:?}",
                        n.ui.changing, n.status, n.ui.revision
                    )
                });
                let expected = before
                    .apply(
                        before.revision,
                        std::slice::from_ref(n.ui.changing.as_ref().unwrap()),
                    )
                    .unwrap();
                assert_eq!(&expected, visible, "{key} did not reach the renderer");
                assert_ne!(
                    previous.as_ref(),
                    Some(visible),
                    "preview stayed frozen for {key}"
                );
                previous = Some(visible.clone());
            }
            if cancel {
                self.ui.cancel_pointer();
            } else {
                self.ui.pointer_up(x + dx, y + dy);
            }
            self.frame();
            let n = &self.ui.state.nle;
            assert!(
                n.inspector_preview().is_none() && n.ui.changing.is_none(),
                "{key} left a preview"
            );
            if cancel {
                assert_eq!(n.edit, before, "{key} committed on cancel");
            } else {
                assert_eq!(
                    self.doc(),
                    previous.as_ref().unwrap(),
                    "{key} changed on release"
                );
                assert_eq!(
                    self.doc().revision,
                    before.revision + 1,
                    "{key} too many commits"
                );
                self.undo();
                assert_eq!(self.doc().clips, before.clips, "{key} undo");
                assert_eq!(self.doc().titles, before.titles, "{key} undo");
                self.ui.update(|s, _| s.nle.redo());
                self.frame();
                assert_eq!(self.doc().clips, previous.as_ref().unwrap().clips);
                assert_eq!(self.doc().titles, previous.as_ref().unwrap().titles);
            }
        }
    }
}

#[test]
fn video_audio_fades_and_gain_preview_cancel_commit_undo_reset() {
    let mut d = Desk::new(0);
    for label in ["Video in", "Video out", "Audio in", "Audio out", "Gain"] {
        if label == "Audio in" {
            d.click("inspect-audio");
            d.click("inspector-group-1");
        }
        d.slider(label);
        let c = d.clip();
        let v = match label {
            "Video in" => c.video_in as f64,
            "Video out" => c.video_out as f64,
            "Audio in" => c.fade_in as f64,
            "Audio out" => c.fade_out as f64,
            _ => c.gain_db,
        };
        assert_ne!(v, 0., "{label}");
        d.click(&format!("reset-{label}"));
        assert_eq!(d.clip(), &sequence().clips[1], "{label}");
    }
}

#[test]
fn every_grade_slider_and_wheel_tracks_drag_then_resets() {
    let mut d = Desk::new(2);
    for label in ["Exposure", "Contrast", "Saturation", "Temp", "Tint"] {
        d.slider(label);
        let g = &d.clip().grade;
        assert!(
            match label {
                "Exposure" => g.exposure,
                "Contrast" => g.contrast,
                "Saturation" => g.saturation,
                "Temp" => g.warmth,
                _ => g.tint,
            } > 0.
        );
        d.click(&format!("reset-{label}"));
        assert_eq!(d.clip().grade, Grade::default());
    }
    for i in 0..3 {
        let key = format!("wheel-{i}");
        d.drag(&key, 14., 10.);
        let g = &d.clip().grade;
        let channels = [g.shadows, g.midtones, g.highlights];
        assert_ne!(channels[i], [0.; 3]);
        assert_eq!(channels[(i + 1) % 3], [0.; 3]);
        let (x, y) = d.point(&key);
        for _ in 0..2 {
            d.ui.pointer_move(x - 12., y);
            d.ui.pointer_down(x - 12., y);
            d.frame();
            d.ui.pointer_up(x - 12., y);
            d.frame();
        }
        assert_eq!(d.clip().grade, Grade::default(), "{key} double-click");
    }
    d.slider("Exposure");
    d.drag("wheel-1", 16., 4.);
    d.click("reset-grade");
    assert_eq!(d.clip().grade, Grade::default());
}

#[test]
fn landscape_and_portrait_crop_use_independent_controls_and_relink() {
    for portrait in [false, true] {
        for label in ["Width", "Height", "Left", "Top"] {
            let mut d = Desk::new(3);
            d.click(if portrait {
                "crop-portrait"
            } else {
                "crop-landscape"
            });
            let original = d.clip().crop;
            let field = match label { "Width" => "Crop width", "Height" => "Crop height", _ => label };
            d.slider(field);
            let read = |d: &Desk| {
                if portrait {
                    d.clip().portrait.unwrap()
                } else {
                    d.clip().crop
                }
            };
            let value = |c: Crop| match label {
                "Width" => c.w,
                "Height" => c.h,
                "Left" => c.x,
                _ => c.y,
            };
            assert_ne!(value(read(&d)), value(original));
            if portrait {
                assert_eq!(d.clip().crop, original);
            }
            d.click(&format!("reset-{field}"));
            assert_eq!(value(read(&d)), value(Crop::default()));
            d.click("reset-frame");
            assert_eq!(d.clip().portrait, None);
            assert_eq!(
                d.clip().crop,
                if portrait { original } else { Crop::default() }
            );
        }
    }
}

#[test]
fn pan_and_all_four_crop_handles_in_both_viewers() {
    for portrait in [false, true] {
        let mut d = Desk::new(3);
        assert!(d.ui.find("viewer-crop").is_none());
        if portrait {
            d.click("crop-portrait");
        }
        d.click("enable-crop");
        assert_eq!(d.point("viewer-crop").0 > 596., portrait);
        let read = |d: &Desk| d.clip().portrait.unwrap_or(d.clip().crop);
        let original = d.clip().crop;
        d.drag("viewer-crop", 18., 12.);
        assert_ne!(original, read(&d));
        for i in 0..4 {
            let start = read(&d);
            let dx = if i % 2 == 0 { 14. } else { -14. };
            let dy = if i < 2 { 14. } else { -14. };
            d.drag(&format!("crop-corner-{i}"), dx, dy);
            let new = read(&d);
            assert!(new.w < start.w && new.h < start.h, "corner {i}");
            assert!(
                new.x >= 0.
                    && new.y >= 0.
                    && new.x + new.w <= 1.000001
                    && new.y + new.h <= 1.000001
            );
        }
        if portrait {
            assert_eq!(d.clip().crop, original);
        }
        d.click("enable-crop");
        assert!(d.ui.find("viewer-crop").is_none());
    }
}

#[test]
fn transition_kinds_preview_lengths_and_handle_requirements() {
    let mut d = Desk::new(4);
    assert!(d.ui.find("adjust-Frames").is_none());
    d.ui.update(|s, _| select_cut(s, "focus"));
    d.frame();
    assert!(d.ui.find("inspect-video").is_none());
    for name in ["dissolve", "wipe", "dip", "slide", "zoom", "flash", "blur"] {
        d.click(&format!("fx-{name}"));
        let t = d.clip().transition.as_ref().unwrap();
        assert_eq!(t.kind, name);
        assert_eq!(t.frames, 12);
        d.slider("Frames");
        assert!(d.clip().transition.as_ref().unwrap().frames > 12);
        d.click("reset-Frames");
        assert_eq!(d.clip().transition.as_ref().unwrap().frames, 12);
    }
    d.click("fx-cut");
    assert_eq!(d.clip().transition, None);
    d.ui.update(|s, _| Arc::make_mut(&mut s.nle.edit).clips[0].source_in = 540);
    d.frame();
    assert!(d.ui.find("fx-wipe").is_none());
    d.ui.update(|s, _| s.nle.selected = Some("before".into()));
    d.frame();
    assert!(d.ui.find("fx-wipe").is_none());
}

#[test]
fn transcript_paging_and_seek_translate_trimmed_source_time() {
    let mut d = Desk::new(5);
    d.click("line-1");
    assert_eq!(d.ui.state.nle.position, 60 + 32 - 15);
    d.click("transcript-next");
    d.click("line-0");
    assert_eq!(d.ui.state.nle.position, 60 + 2 * (7 + 144) - 15);
    d.click("transcript-back");
    d.click("line-0");
    assert_eq!(d.ui.state.nle.position, 60);
    assert_eq!(d.doc().revision, 0);
}

#[test]
fn titles_and_captions_drag_edit_apply_style_delete_and_undo() {
    for caption in [false, true] {
        let mut d = Desk::new(0);
        d.ui.update(|s, _| titles::add(s, caption));
        d.frame();
        let original = d.doc().titles[0].clone();
        for label in ["Size", "Horizontal", "Vertical"] {
            d.slider(label);
            let read = |d: &Desk| {
                let t = &d.doc().titles[0];
                match label {
                    "Size" => t.size,
                    "Horizontal" => t.x,
                    _ => t.y,
                }
            };
            assert!(read(&d) > if label == "Size" { 0.09 } else { 0.5 });
            d.click(&format!("reset-{label}"));
            assert_eq!(d.doc().titles[0], original);
        }
        for (label, value) in [
            ("Mint", "#77E4BF"),
            ("White", "#FFFFFF"),
            ("Black", "#101010"),
            ("Yellow", "#FFDC46"),
            ("Orange", "#FF8046"),
            ("Blue", "#6FBCFF"),
        ] {
            d.click(&format!("ink-{label}"));
            assert_eq!(d.doc().titles[0].color, value);
        }
        d.click("title-bg");
        assert_eq!(d.doc().titles[0].background, !caption);
        d.click("Overlay text");
        d.ui.key(KeyEvent::from(Key::Command('a')));
        d.ui.key(KeyEvent::from(Key::Text("Opening\nCredits".into())));
        d.frame();
        assert_eq!(d.doc().titles[0].text, original.text);
        d.click("overlay-commit");
        assert_eq!(d.doc().titles[0].text, "Opening\nCredits");
        d.click("overlay-delete");
        assert!(d.doc().titles.is_empty());
        d.undo();
        assert_eq!(d.doc().titles[0].text, "Opening\nCredits");
    }
}

#[test]
fn locked_track_keeps_transcript_readable_but_blocks_edits_and_crop() {
    let mut d = Desk::new(0);
    d.ui.update(|s, _| {
        Arc::make_mut(&mut s.nle.edit)
            .lanes
            .entry(1)
            .or_default()
            .locked = true;
        s.nle.ui.crop_handles = true;
    });
    d.frame();
    let (x, y) = d.point("adjust-Video in");
    d.ui.pointer_down(x, y);
    d.ui.pointer_move(x + 16., y);
    d.frame();
    assert!(d.ui.state.nle.inspector_preview().is_none());
    assert!(d.ui.find("viewer-crop").is_none());
    d.ui.pointer_up(x + 16., y);
    d.frame();
    d.click("inspect-audio");
    d.click("inspector-group-5");
    d.click("line-0");
    assert_eq!(d.ui.state.nle.position, 60);
    assert_eq!(d.doc().revision, 0);
}

#[test]
fn click_does_not_bake_viewer_crop_or_unlink_portrait() {
    let mut d = Desk::new(3);
    d.click("crop-portrait");
    d.click("enable-crop");
    d.click("viewer-crop");
    d.click("crop-corner-1");
    assert_eq!(d.doc(), &sequence());
}

#[test]
fn competing_revision_cancels_held_gesture() {
    let mut d = Desk::new(2);
    let (x, y) = d.point("adjust-Exposure");
    d.ui.pointer_down(x, y);
    d.ui.pointer_move(x + 14., y);
    d.frame();
    assert!(d.ui.state.nle.inspector_preview().is_some());
    d.ui.update(|s, _| {
        s.nle.apply(vec![Op::Audio {
            id: "focus".into(),
            gain_db: -3.,
            muted: false,
        }])
    });
    d.frame();
    d.ui.pointer_up(x + 32., y);
    d.frame();
    assert_eq!(d.doc().revision, 1);
    assert_eq!(d.clip().grade, Grade::default());
    assert_eq!(d.clip().gain_db, -3.);
    assert!(d.ui.state.nle.inspector_preview().is_none());
}

#[test]
fn disabled_and_limited_ranges_respect_neighboring_fades_and_source_handles() {
    let mut d = Desk::new(0);
    d.ui.update(|s, _| {
        let edit = Arc::make_mut(&mut s.nle.edit);
        edit.clips[1].video_out = 360;
        edit.clips[0].source_in = 535;
        edit.clips[1].source_in = 0;
    });
    d.ui.settle_all();
    d.frame();
    d.click("adjust-Video in");
    assert_eq!(d.doc().revision, 0);
    d.ui.update(|s, _| select_cut(s, "focus"));
    d.frame();
    d.click("fx-dissolve");
    assert_eq!(d.clip().transition.as_ref().unwrap().frames, 5);
    d.click("adjust-Frames");
    d.click("reset-Frames");
    assert_eq!(d.clip().transition.as_ref().unwrap().frames, 5);
}

#[test]
fn compact_laptop_inspector_scrolls_to_all_sections_and_keeps_header() {
    let folder = tempfile::tempdir().unwrap();
    let mut studio = Studio::new(folder.path().into());
    studio.nle.edit = Arc::new(sequence());
    studio.nle.selected = Some("focus".into());
    let mut ui = Runtime::new(
        studio,
        |s, _| inspector(s, 246., 288.),
        (246., 288.),
        rune::Env::default(),
    );
    ui.frame(0.);
    for (tab, list_key, keys) in [
        (
            "inspect-basic",
            "clip-inspector",
            &["adjust-Video in", "enable-crop", "adjust-Top"][..],
        ),
        (
            "inspect-adjust",
            "clip-adjust",
            &["wheel-0", "adjust-Tint"][..],
        ),
        (
            "inspect-audio",
            "clip-audio",
            &["adjust-Gain", "line-0"][..],
        ),
    ] {
        let (x, y) = ui.find(tab).unwrap();
        ui.pointer_move(x, y);
        ui.pointer_down(x, y);
        ui.pointer_up(x, y);
        ui.settle_all();
        ui.frame(0.03);
        let list = ui.presented(list_key).unwrap().0;
        let mut visited = std::collections::BTreeSet::new();
        for _ in 0..24 {
            for &key in keys {
                if let Some((x, y)) = ui.find(key) {
                    if (list[0]..list[0] + list[2]).contains(&x)
                        && (list[1]..list[1] + list[3]).contains(&y)
                    {
                        visited.insert(key);
                    }
                }
            }
            if visited.len() == keys.len() {
                break;
            }
            ui.wheel(122., list[1] + list[3] * 0.5, -85.);
            ui.settle_all();
            ui.frame(0.03);
            assert_eq!(ui.presented(list_key).unwrap().0, list);
        }
        for &key in keys {
            assert!(visited.contains(key), "{key} not reachable by scrolling");
        }
    }
}

#[test]
fn clip_mute_is_independent_of_track_mute_and_preserves_gain_and_fades() {
    let mut d = Desk::new(1);
    d.ui.update(|s, _| {
        let c = &mut Arc::make_mut(&mut s.nle.edit).clips[1];
        c.muted = true;
        c.gain_db = -6.;
        c.fade_in = 3;
        c.fade_out = 5;
    });
    d.frame();
    let mut expected = d.clip().clone();
    assert!(!d.doc().audible(d.clip()));
    d.click("clip-mute");
    expected.muted = false;
    assert_eq!(d.clip(), &expected);
    assert!(d.doc().audible(d.clip()));
    assert!(d.doc().audible(&d.doc().clips[0]));
    d.undo();
    assert!(d.clip().muted);
    d.ui.update(|s, _| {
        Arc::make_mut(&mut s.nle.edit)
            .lanes
            .entry(1)
            .or_default()
            .muted = true;
    });
    d.frame();
    d.click("clip-mute");
    assert!(!d.clip().muted && !d.doc().audible(d.clip()));
    assert!(d.doc().lane(1).muted);
    d.click("clip-mute");
    assert!(d.clip().muted);
    d.ui.update(|s, _| {
        Arc::make_mut(&mut s.nle.edit)
            .lanes
            .get_mut(&1)
            .unwrap()
            .locked = true;
    });
    d.frame();
    let revision = d.doc().revision;
    d.click("clip-mute");
    assert_eq!(d.doc().revision, revision);
}

#[test]
fn selection_of_audio_asset_has_audio_controls_only() {
    let mut d = Desk::new(1);
    d.ui.update(|s, _| {
        let edit = Arc::make_mut(&mut s.nle.edit);
        edit.clips[1].lane = -1;
        s.nle.ui.folds = 0;
    });
    d.frame();
    for absent in ["adjust-Video in", "wheel-0", "enable-crop", "fx-cut"] {
        assert!(d.ui.find(absent).is_none());
    }
    d.click("clip-mute");
    assert!(d.clip().muted);
    d.click("clip-mute");
    assert!(!d.clip().muted);
    d.slider("Gain");
    assert!(d.clip().gain_db < 0.);
    d.click("line-1");
    assert_eq!(d.ui.state.nle.position, 77);
}

#[test]
fn transform_sliders_key_toggles_easing_and_balance_roundtrip() {
    let mut d = Desk::new(6);
    for label in [
        "Scale",
        "Position X",
        "Position Y",
        "Width",
        "Height",
        "Rotation",
        "Opacity",
    ] {
        d.slider(label);
        assert_ne!(d.clip().transform, Default::default(), "{label}");
        d.click(&format!("reset-{label}"));
        assert_eq!(d.clip().transform, Default::default(), "{label}");
    }
    d.click("frame-Fit");
    assert!(d.clip().transform.fit);
    d.click("frame-Fill");
    assert!(!d.clip().transform.fit);
    d.click("transform-flip-x");
    assert!(d.clip().transform.flip_x);
    d.click("transform-flip-y");
    assert!(d.clip().transform.flip_y);
    d.click("key-scale");
    assert_eq!(d.clip().transform.keys[0].at, 27);
    d.click("ease-scale-ease");
    assert_eq!(d.clip().transform.keys[0].easing, "ease");
    d.ui.update(|s, _| s.nle.seek(100));
    d.frame();
    d.slider("Scale");
    assert_eq!(d.clip().transform.keys.len(), 2);
    d.click("transform-reset");
    assert_eq!(d.clip().transform, Default::default());
    let mut audio = Desk::new(1);
    audio.slider("Balance");
    assert!(audio.clip().transform.pan > 0.);
}

#[test]
fn effect_stack_and_adjustment_are_independent() {
    let mut d = Desk::new(7);
    assert!(d.ui.find("fx-add-Mono").is_none());
    d.ui.update(|s, _| apply_preset(s, "Mono"));
    d.frame();
    d.slider("Amount 1");
    assert!(d.clip().transform.effects[0].amount < 1.);
    d.click("fx-off-0");
    assert!(d.clip().transform.effects[0].bypass);
    assert!(d.ui.find("fx-add-Warm").is_none());
    d.ui.update(|s, _| apply_preset(s, "Warm"));
    d.frame();
    d.click("fx-up-1");
    assert_eq!(d.clip().transform.effects[0].kind, "warm");
    d.click("fx-remove-1");
    assert_eq!(d.clip().transform.effects.len(), 1);
    d.ui.update(|s, _| titles::preset(s, "Adjustment", 75));
    d.frame();
    assert!(d.ui.find("fx-add-Cool").is_none());
    d.ui.update(|s, _| apply_preset(s, "Cool"));
    d.frame();
    assert_eq!(d.doc().titles[0].style.effects.len(), 1);
    d.click("fx-remove-0");
    assert!(d.doc().titles[0].style.effects.is_empty());
    assert_eq!(d.clip().transform.effects.len(), 1);
    d.click("overlay-delete");
    assert!(d.doc().titles.is_empty());
}

#[test]
fn monitor_resize_snapshot_during_inspector_drag() {
    let mut d = Desk::new(6);
    rune::render::cpu_boot::attach_text(&mut d.ui.text.atlas);
    d.click("transform-handles");
    let (x, y) = d.point("adjust-Scale");
    d.ui.pointer_move(x, y);
    d.ui.pointer_down(x, y);
    d.frame();
    d.ui.pointer_move(x - 34., y);
    d.frame();
    assert!(d.ui.state.nle.inspector_preview().is_some());
    if let Some(dir) = std::env::var_os("PRODUCER_INSPECTOR_TEST_PNG_DIR") {
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        crate::rune_studio::test_capture::capture(
            &mut d.ui,
            776,
            680,
            &dir.join("monitor-resize.png"),
        );
    }
    d.ui.cancel_pointer();
    d.frame();
    assert_eq!(d.clip().transform.scale, 1.);
}

#[test]
fn monitor_resize_cursors_and_single_axis_edits() {
    for (key, cursor, dx, dy) in [
        ("corner-0", Cursor::ResizeNwse, 10., 10.),
        ("corner-1", Cursor::ResizeNesw, -10., 10.),
        ("corner-2", Cursor::ResizeNesw, 10., -10.),
        ("corner-3", Cursor::ResizeNwse, -10., -10.),
        ("edge-left", Cursor::ResizeEw, 16., 4.),
        ("edge-right", Cursor::ResizeEw, -16., 4.),
        ("edge-top", Cursor::ResizeNs, 4., 9.),
        ("edge-bottom", Cursor::ResizeNs, 4., -9.),
    ] {
        let mut d = Desk::new(6);
        d.ui.update(|s, _| Arc::make_mut(&mut s.nle.edit).clips[1].transform.scale = 0.5);
        d.frame();
        d.click("transform-handles");
        let grip = format!("motion-{key}");
        let (x, y) = d.point(&grip);
        d.ui.pointer_move(x, y);
        assert_eq!(d.ui.cursor(), cursor, "{key}");
        d.ui.pointer_down(x, y);
        d.ui.pointer_move(x + 30., y + 30.);
        d.frame();
        assert_eq!(d.ui.cursor(), cursor, "{key} during drag");
        d.ui.cancel_pointer();
        d.frame();
        d.drag(&grip, dx, dy);
        let m = &d.clip().transform;
        match cursor {
            Cursor::ResizeEw => {
                assert!((m.width - 0.9).abs() < 1e-6 && m.height == 1.);
                assert!((m.x - 0.5 - f64::from(dx) / 640.).abs() < 1e-6 && m.y == 0.5);
            }
            Cursor::ResizeNs => {
                assert!((m.height - 0.9).abs() < 1e-6 && m.width == 1.);
                assert!((m.y - 0.5 - f64::from(dy) / 360.).abs() < 1e-6 && m.x == 0.5);
            }
            _ => assert!(m.scale < 0.5),
        }
        let mut d = Desk::new(3);
        d.click("enable-crop");
        let grip = format!("crop-{key}");
        let (x, y) = d.point(&grip);
        d.ui.pointer_move(x, y);
        assert_eq!(d.ui.cursor(), cursor, "crop {key}");
        d.drag(&grip, dx, dy);
        let c = d.clip().crop;
        assert_eq!(c.w < 0.7, cursor != Cursor::ResizeNs);
        assert_eq!(c.h < 0.7, cursor != Cursor::ResizeEw);
    }
}

#[test]
fn monitor_transform_handles_preview_cancel_commit_and_undo() {
    let mut d = Desk::new(6);
    d.click("transform-handles");
    d.drag("motion-bounds", 16., 12.);
    assert!(d.clip().transform.x > 0.5);
    d.drag("motion-corner-3", -15., -12.);
    assert!(d.clip().transform.scale < 1.);
    d.drag("motion-rotate", 12., 0.);
    assert!(d.clip().transform.rotation > 0.);
}

#[test]
fn graphic_style_words_and_monitor_pick_keep_the_playhead() {
    let mut d = Desk::new(0);
    d.ui.update(|s, _| titles::preset(s, "Lower third", 70));
    d.frame();
    d.click("style-word-1");
    d.click("ink-Mint");
    d.click("word-Underline");
    assert_eq!(
        d.doc().titles[0].style.words[0].color.as_deref(),
        Some("#77E4BF")
    );
    assert!(d.doc().titles[0].style.words[0].underline);
    d.click("word-Clear");
    assert!(d.doc().titles[0].style.words.is_empty());
    d.ui.update(|s, _| s.nle.seek(94));
    d.frame();
    d.click("pick-landscape");
    assert_eq!(d.ui.state.nle.selected.as_deref(), Some("focus"));
    assert_eq!(d.ui.state.nle.position, 94);
    assert!(d.ui.state.nle.ui.motion_handles);
}

#[test]
fn tabs_follow_selection_and_preserve_video_audio_text_and_cut_context() {
    let mut d = Desk::new(6);
    assert!(d.ui.find("inspect-video").is_some());
    assert!(d.ui.find("inspect-audio").is_some());
    assert!(d.ui.find("fx-dissolve").is_none());
    d.click("inspect-adjust");
    assert!(d.ui.find("inspector-group-2").is_some());
    assert!(d.ui.find("inspector-group-6").is_none());
    d.click("inspect-animate");
    assert!(d.ui.find("clip-animate").is_some());
    d.click("inspect-audio");
    assert!(d.ui.find("inspector-group-1").is_some());
    assert!(d.ui.find("inspect-basic").is_none());
    d.ui.update(|s, _| {
        Arc::make_mut(&mut s.nle.edit)
            .assets
            .get_mut("media")
            .unwrap()
            .audio = false
    });
    d.frame();
    // A video-only asset goes straight to its edit pages. No one-option switch.
    assert!(d.ui.find("inspect-audio").is_none());
    assert!(d.ui.find("inspect-video").is_none());
    assert!(d.ui.find("inspect-animate").is_some());
    assert!(d.ui.find("clip-animate").is_some());
    d.ui.update(|s, _| {
        Arc::make_mut(&mut s.nle.edit)
            .assets
            .get_mut("media")
            .unwrap()
            .audio = true;
        titles::preset(s, "Title", 70);
    });
    d.frame();
    d.click("inspect-text-animate");
    assert!(d.ui.find("text-animate").is_some());
    d.click("inspect-text");
    assert!(d.ui.find("Overlay text").is_some());
    d.ui.update(|s, _| select_cut(s, "focus"));
    d.frame();
    d.click("fx-slide");
    d.click("wipe-Up");
    d.click("transition-Ease");
    d.click("align-End");
    d.click("transition-shorter");
    assert!(!d.clip().transition.as_ref().unwrap().audio_crossfade);
    let trim = (d.clip().source_in, d.clip().fade_in);
    d.click("transition-audio");
    assert_eq!((d.clip().source_in, d.clip().fade_in), trim);
    let t = d.clip().transition.as_ref().unwrap();
    assert!(t.audio_crossfade);
    assert_eq!(t.range(d.clip().start), 49..60);
    assert_eq!(format!("{:?}", t.direction), "Up");
    assert_eq!(format!("{:?}", t.curve), "Ease");
    d.click("inspect-clip");
    d.click("inspect-audio");
    d.click("inspector-group-1");
    assert!(d.ui.find("adjust-Audio in").is_none());
    assert!(d.ui.find("adjust-Audio out").is_some());
    d.click("fade-link-true");
    d.click("fx-cut");
    assert!(d.clip().transition.is_none());
    d.undo();
    assert_eq!(d.clip().transition.as_ref().unwrap().frames, 11);
    assert!(d.clip().transition.as_ref().unwrap().audio_crossfade);
}

#[test]
fn select_resize_cancel_delete_and_undo_a_visible_cut() {
    let folder = tempfile::tempdir().unwrap();
    let mut studio = Studio::new(folder.path().into());
    studio.nle.edit = Arc::new(sequence());
    let mut ui = Runtime::new(
        studio,
        |s, _| {
            col()
                .size(980., 780.)
                .fill(color(CANVAS))
                .child(
                    row().w_full().h(600.).child(el().grow(1.)).child(
                        el().size(290., 600.)
                            .fill(color(SURFACE))
                            .child(inspector(s, 290., 600.)),
                    ),
                )
                .child(super::super::tracks::canvas(s, 980., 180.))
        },
        (980., 780.),
        rune::Env::default(),
    );
    let click = |ui: &mut Runtime<Studio>, key: &str| {
        let (x, y) = ui.find(key).unwrap_or_else(|| panic!("Missing {key}"));
        ui.pointer_move(x, y);
        ui.pointer_down(x, y);
        ui.pointer_up(x, y);
        ui.settle_all();
        ui.frame(0.04);
    };
    ui.frame(0.);
    click(&mut ui, "transition-focus");
    assert_eq!(ui.state.nle.ui.transition.as_deref(), Some("focus"));
    click(&mut ui, "fx-wipe");
    assert!(ui.state.nle.edit.clips[1].transition.is_some());
    let original = ui.state.nle.edit.clone();
    let width = ui.presented("transition-range-focus").unwrap().0[2];
    for cancel in [true, false] {
        let (x, y) = ui.find("transition-right-focus").unwrap();
        ui.pointer_move(x, y);
        ui.pointer_down(x, y);
        ui.frame(0.03);
        ui.pointer_move(x + 9., y);
        ui.frame(0.03);
        assert_eq!(ui.state.nle.edit, original);
        let preview = ui.state.nle.inspector_preview().unwrap().clone();
        assert!(preview.clips[1].transition.as_ref().unwrap().frames > 12);
        assert!(ui.presented("transition-range-focus").unwrap().0[2] > width);
        if cancel {
            ui.cancel_pointer();
            ui.frame(0.03);
            assert_eq!(ui.state.nle.edit, original);
        } else {
            ui.pointer_up(x + 9., y);
            ui.frame(0.03);
            assert_eq!(*ui.state.nle.edit, preview);
        }
        assert!(ui.state.nle.inspector_preview().is_none());
    }
    if let Some(dir) = std::env::var_os("PRODUCER_INSPECTOR_TEST_PNG_DIR") {
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (w, h) = (980, 780);
        for name in [
            "cut",
            "inspect-clip",
            "inspect-adjust",
            "inspect-animate",
            "inspect-audio",
        ] {
            if name != "cut" {
                click(&mut ui, name);
            }
            ui.settle_all();
            for _ in 0..18 {
                ui.frame(0.05);
            }
            crate::rune_studio::test_capture::capture(
                &mut ui,
                w,
                h,
                &dir.join(format!("inspector-{name}.png")),
            );
        }
        click(&mut ui, "transition-focus");
    }
    ui.update(|s, _| super::super::remove(s, true));
    ui.frame(0.03);
    assert_eq!(ui.state.nle.edit.clips.len(), 2);
    assert!(ui.state.nle.edit.clips[1].transition.is_none());
    ui.update(|s, _| s.nle.undo());
    ui.frame(0.03);
    assert!(ui.state.nle.edit.clips[1].transition.is_some());
    ui.update(|s, _| s.nle.undo());
    ui.frame(0.03);
    assert_eq!(ui.state.nle.edit.clips, original.clips);
}

#[test]
fn inspector_tabs_and_transition_controls_fit_narrow_and_full_height_panels() {
    check::<212, 270>();
    check::<246, 380>();
    check::<300, 690>();
    check::<420, 925>();
    fn check<const W: u32, const H: u32>() {
        let (width, height) = (W as f32, H as f32);
        let folder = tempfile::tempdir().unwrap();
        let mut s = Studio::new(folder.path().into());
        s.nle.edit = Arc::new(sequence());
        s.nle.selected = Some("focus".into());
        let mut ui = Runtime::new(
            s,
            |s, _| inspector(s, W as f32, H as f32),
            (width, height),
            rune::Env::default(),
        );
        ui.frame(0.);
        let fits = |ui: &Runtime<Studio>, keys: &[&str]| {
            let mut previous = 0.;
            for &key in keys {
                let [x, y, w, h] = ui
                    .presented(key)
                    .unwrap_or_else(|| panic!("missing {key}"))
                    .0;
                assert!(x>=previous-0.5&&x+w<=width+0.5&&y>=0.&&y+h<=height+0.5&&h>=17.&&w>=15.,
                    "{width}×{height} {key} at {x},{y} {w}×{h} collides or overflows, prior bound {previous}");
                previous = x + w;
            }
        };
        fits(&ui, &["inspect-video", "inspect-audio"]);
        fits(&ui, &["inspect-basic", "inspect-adjust", "inspect-animate"]);
        ui.update(|s, _| s.nle.ui.inspect_page = 1);
        ui.settle_all();
        ui.frame(0.04);
        fits(&ui, &["wheel-0", "wheel-1", "wheel-2"]);
        ui.update(|s, _| apply_preset(s, "Slide"));
        ui.settle_all();
        ui.frame(0.04);
        fits(&ui, &["align-Start", "align-Center", "align-End"]);
        fits(&ui, &["adjust-Frames", "reset-Frames"]);
        if height > 600. {
            fits(&ui, &["wipe-Right", "wipe-Left", "wipe-Down", "wipe-Up"]);
            fits(&ui, &["transition-Linear", "transition-Ease"]);
            fits(&ui, &["transition-audio"]);
            fits(&ui, &["fx-dissolve", "fx-wipe", "fx-dip"]);
        }
        ui.update(|s, _| titles::preset(s, "Title", 70));
        ui.settle_all();
        ui.frame(0.04);
        fits(&ui, &["inspect-text", "inspect-text-animate"]);
    }
}

#[test]
fn lower_third_plate_and_portrait_controls_preview_undo_and_relink() {
    let mut d = Desk::new(0);
    d.ui.update(|s, _| titles::preset(s, "Lower third", 70));
    d.frame();
    let original = d.doc().titles[0].clone();
    assert!(original.style.plate.is_some() && original.style.portrait.is_some());
    assert_eq!(d.ui.state.nle.position, 80);
    d.click("inspect-plate");
    d.click("plate-fill-Black");
    d.click("plate-accent-Gold");
    let colors = d.doc().titles[0].style.plate.as_ref().unwrap().clone();
    assert_eq!(colors.fill, "#101010");
    assert_eq!(colors.accent, "#FFDC46");
    if let Some(dir) = std::env::var_os("PRODUCER_INSPECTOR_TEST_PNG_DIR") {
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        crate::rune_studio::test_capture::capture(
            &mut d.ui,
            776,
            680,
            &dir.join("inspector-plate.png"),
        );
    }
    for label in ["Width", "Height", "Opacity"] {
        d.slider(label);
        assert_ne!(d.doc().titles[0].style.plate.as_ref().unwrap(), &colors);
        d.undo();
        assert_eq!(d.doc().titles[0].style.plate.as_ref().unwrap(), &colors);
    }
    d.click("toggle-plate");
    assert!(d.doc().titles[0].style.plate.is_none());
    d.undo();
    d.click("inspect-text");
    d.click("title-view-Portrait");
    for label in ["Size", "Horizontal", "Vertical"] {
        let before = d.doc().titles[0].style.portrait;
        if label == "Vertical" {
            d.drag("adjust-Vertical", -32., 0.);
        } else {
            d.slider(label);
        }
        let t = &d.doc().titles[0];
        assert_ne!(t.style.portrait, before);
        assert_eq!((t.x, t.y, t.size), (original.x, original.y, original.size));
        assert_eq!(t.style.animation, original.style.animation);
        assert_eq!(t.style.plate.as_ref().unwrap(), &colors);
    }
    d.click("title-link");
    assert!(d.doc().titles[0].style.portrait.is_none());
    d.undo();
    assert!(d.doc().titles[0].style.portrait.is_some());
}

#[test]
fn animate_tabs_keep_clip_and_graphic_motion_independent() {
    let mut d = Desk::new(6);
    d.click("inspect-animate");
    d.click("motion-left");
    assert_eq!(
        d.clip().transform.animation.enter.as_ref().unwrap().kind,
        "left"
    );
    d.slider("Length");
    let intro = d.clip().transform.animation.enter.clone().unwrap();
    assert!(intro.frames > 12);
    d.click("motion-slot-1");
    d.click("motion-fade");
    d.click("motion-cue");
    let stop = d.clip().end() - d.clip().transform.animation.exit.as_ref().unwrap().frames;
    assert_eq!(d.ui.state.nle.position, stop);
    d.click("motion-slot-2");
    d.click("motion-float");
    d.slider("Period");
    let clip = d.clip().clone();
    assert_eq!(clip.transform.animation.enter.as_ref(), Some(&intro));
    assert!(clip.transform.animation.repeat.as_ref().unwrap().frames > 24);
    d.ui.update(|s, _| titles::preset(s, "Lower third", 70));
    d.frame();
    let prior = d.doc().titles[0].clone();
    d.click("inspect-text-animate");
    d.click("motion-slot-2");
    d.click("motion-pulse");
    if let Some(dir) = std::env::var_os("PRODUCER_INSPECTOR_TEST_PNG_DIR") {
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        d.ui.settle_all();
        d.frame();
        crate::rune_studio::test_capture::capture(
            &mut d.ui,
            776,
            680,
            &dir.join("inspector-text-animate.png"),
        );
    }
    let now = &d.doc().titles[0];
    assert_eq!(now.style.animation.repeat.as_ref().unwrap().kind, "pulse");
    assert_eq!(now.style.animation.enter, prior.style.animation.enter);
    assert_eq!(now.style.plate, prior.style.plate);
    assert_eq!(d.clip(), &clip);
    d.click("motion-none");
    assert_eq!(d.doc().titles[0], prior);
    d.undo();
    assert!(d.doc().titles[0].style.animation.repeat.is_some());
}

#[test]
fn animated_hover_is_local_to_the_tile_and_reverses_for_out() {
    use producer_production_contract::editorial::Animation;
    let mut d = Desk::new(6);
    d.ui.poll = Some(|s, _, tx| {
        s.nle.ui.tick_motion_preview(tx);
        false
    });
    rune::render::cpu_boot::attach_text(&mut d.ui.text.atlas);
    d.click("inspect-animate");
    let before = d.ui.state.nle.edit.clone();
    let at = d.ui.state.nle.position;
    let pose = |ui: &Runtime<Studio>, kind: &str| {
        let key = format!("motion-demo-{kind}");
        let tile = ui
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key.as_str()))
            .expect("hovered image");
        (
            tile.rect,
            tile.opacity,
            ui.presented_pose(&key).unwrap().rotation(),
        )
    };
    for tab in 0..3 {
        d.click(&format!("motion-slot-{tab}"));
        let names = if tab == 2 {
            Animation::LOOPS.as_slice()
        } else {
            Animation::EDGES.as_slice()
        };
        let mut signatures = std::collections::HashSet::new();
        for kind in names {
            let (x, y) = d.point(&format!("motion-{kind}"));
            d.ui.pointer_move(x, y);
            d.frame();
            d.frame();
            let first = pose(&d.ui, kind);
            for _ in 0..10 {
                d.frame();
            }
            let next = pose(&d.ui, kind);
            assert_ne!(first, next, "frozen {tab}/{kind}");
            if tab == 0 {
                assert!(next.1 > first.1, "{kind} did not enter");
            }
            if tab == 1 {
                assert!(next.1 < first.1, "{kind} did not exit");
            }
            let ([left, top, w, h], opacity, rotation) = next;
            let signature =
                [left - x, top - y, w, h, opacity, rotation].map(|v| (v * 100.).round() as i32);
            assert!(signatures.insert(signature), "duplicate pose {tab}/{kind}");
            assert_eq!(d.doc(), before.as_ref());
            assert_eq!(d.ui.state.nle.position, at);
            assert!(d.ui.state.nle.ui.changing.is_none());
            if tab == 0 && *kind == "left" {
                if let Some(dir) = std::env::var_os("PRODUCER_INSPECTOR_TEST_PNG_DIR") {
                    crate::rune_studio::test_capture::capture(
                        &mut d.ui,
                        776,
                        680,
                        &std::path::PathBuf::from(dir).join("motion-hover.png"),
                    );
                }
            }
        }
        let (x, y) = d.point("motion-none");
        d.ui.pointer_move(x, y);
        d.frame();
        assert!(d.ui.state.nle.ui.motion_preview.is_none());
        for kind in names {
            let (_, opacity, angle) = pose(&d.ui, kind);
            assert_eq!((opacity, angle), (1., 0.), "{kind} did not reset");
        }
    }
    d.ui.update(|s, _| titles::preset(s, "Lower third", 70));
    d.frame();
    d.click("inspect-text-animate");
    d.click("motion-slot-2");
    let graphic = d.ui.state.nle.edit.clone();
    let (x, y) = d.point("motion-spin");
    d.ui.pointer_move(x, y);
    d.frame();
    for _ in 0..10 {
        d.frame();
    }
    assert!(pose(&d.ui, "spin").2.abs() > 0.2);
    d.ui.pointer_move(530., 380.);
    d.frame();
    assert!(d.ui.state.nle.ui.motion_preview.is_none());
    assert_eq!(d.doc(), graphic.as_ref());
}

#[test]
#[ignore = "opt-in private footage and private PNG destination"]
fn private_animate_tile_capture() -> anyhow::Result<()> {
    use crate::rune_studio::test_capture;
    anyhow::ensure!(std::env::var("PRODUCER_CAPTURE_MEDIA").as_deref() == Ok("1"));
    let dir =
        std::path::PathBuf::from(std::env::var_os("PRODUCER_INSPECTOR_TEST_PNG_DIR").unwrap());
    let mut d = Desk::new(6);
    test_capture::prepare_media(&mut d.ui.state)?;
    let n = &d.ui.state.nle;
    let clip = n
        .edit
        .clips
        .iter()
        .find(|c| c.lane > 0 && n.online(&c.asset))
        .expect("online clip")
        .clone();
    rune::render::cpu_boot::attach_text(&mut d.ui.text.atlas);
    d.ui.poll = Some(|s, _, tx| {
        s.nle.ui.tick_motion_preview(tx);
        false
    });
    d.ui.update(|s, _| {
        s.nle.selected = Some(clip.id.clone());
        s.nle.ui.inspect_audio = false;
        s.nle.ui.inspect_page = 2;
    });
    let thumb = || tracks::thumbnail(&d.ui.state, &clip.asset, clip.source_in + clip.duration / 2);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !thumb().is_some_and(|p| p.size().0 > 0) {
        anyhow::ensure!(std::time::Instant::now() < deadline, "Missing thumbnail");
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    d.ui.update(|_, _| {});
    d.frame();
    d.ui.settle_all();
    for name in ["left", "pop", "flip", "fade"] {
        let (x, y) = d.point(&format!("motion-{name}"));
        d.ui.pointer_move(x, y);
        for step in 0..38 {
            d.frame();
            if [3, 16, 37].contains(&step) {
                test_capture::capture(
                    &mut d.ui,
                    776,
                    680,
                    &dir.join(format!("private-motion-{name}-{step}.png")),
                );
            }
        }
    }
    Ok(())
}

#[test]
fn switch_overlay_graph_preserves_text_timing_and_undo() {
    let mut d = Desk::new(0);
    d.ui.update(|s, _| titles::preset(s, "Aerie", 70));
    d.frame();
    let original = d.doc().titles[0].clone();
    assert_eq!(original.text, "Alpine Pass");
    d.click("inspect-plate");
    d.click("dial-motion");
    assert!(
        d.doc().titles[0]
            .style
            .plate
            .as_ref()
            .unwrap()
            .graph
            .as_ref()
            .unwrap()
            .still
    );
    d.undo();
    assert_eq!(d.doc().titles[0], original);
    for name in ["Orbit", "Meridian", "Beacon", "Chapter", "Plain"] {
        d.click(&format!("design-{name}"));
        let changed = d.doc().titles[0].clone();
        assert_eq!(changed.text, original.text);
        assert_eq!(changed.start, original.start);
        assert_eq!(changed.style.animation, original.style.animation);
        assert_eq!(
            changed.style.plate.unwrap().graph,
            crate::render_graph::overlay::preset(name).and_then(|p| p.graph)
        );
        d.undo();
        assert_eq!(d.doc().titles[0], original);
    }
}

#[test]
fn curves_and_layer_controls_are_live_and_independent() {
    let mut d = Desk::new(8);
    d.drag("tone-curve", 18., -38.);
    assert_eq!(d.clip().grade.curves.luma.len(), 3);
    if let Some(dir) = std::env::var_os("PRODUCER_INSPECTOR_TEST_PNG_DIR") {
        rune::render::cpu_boot::attach_text(&mut d.ui.text.atlas);
        d.frame();
        crate::rune_studio::test_capture::capture(
            &mut d.ui,
            776,
            680,
            &std::path::PathBuf::from(dir).join("clip-curve.png"),
        );
    }
    d.click("curve-Red");
    d.click("curve-s");
    assert_eq!(d.clip().grade.curves.red.len(), 4);
    assert_eq!(d.clip().grade.curves.luma.len(), 3);
    d.click("curve-clear");
    assert!(d.clip().grade.curves.red.is_empty());
    let clip = d.clip().clone();
    d.ui.update(|s, _| titles::preset(s, "Adjustment", 70));
    d.frame();
    let style = &d.doc().titles[0].style;
    assert_eq!(style.grade, Grade::default());
    assert!(style.effects.is_empty());
    d.click("curve-Blue");
    d.drag("tone-curve", -23., 24.);
    assert_eq!(d.doc().titles[0].style.grade.curves.blue.len(), 3);
    d.click("curve-Green");
    d.click("curve-s");
    if let Some(dir) = std::env::var_os("PRODUCER_INSPECTOR_TEST_PNG_DIR") {
        crate::rune_studio::test_capture::capture(
            &mut d.ui,
            776,
            680,
            &std::path::PathBuf::from(dir).join("layer-curve.png"),
        );
    }
    d.drag("adjust-Mix", -20., 0.);
    assert!(d.doc().titles[0].style.opacity < 0.5);
    d.click("layer-bypass");
    assert!(d.doc().titles[0].style.bypass);
    d.click("layer-bypass");
    d.click("inspector-group-2");
    d.slider("Exposure");
    d.drag("wheel-0", 13., 8.);
    assert_ne!(d.doc().titles[0].style.grade.shadows, [0.; 3]);
    assert!(d.doc().titles[0].style.grade.exposure > 0.);
    assert_eq!(&clip, d.clip());
    let json = serde_json::to_string(d.doc()).unwrap();
    assert_eq!(&serde_json::from_str::<Edit>(&json).unwrap(), d.doc());
}

#[test]
fn motion_layer_inspector_changes_preview_and_keys_on_the_selected_layer() {
    let mut d = Desk::new(0);
    d.ui.update(|s, _| library::apply(s, "motion/Stardust", 70));
    d.frame();
    assert_eq!(d.doc().titles.len(), 1, "{}", d.ui.state.nle.status);
    let layers = |desk: &Desk| {
        desk.doc().titles[0].style.motion.as_ref().unwrap().composition.as_ref().unwrap().layers.clone()
    };
    assert_eq!(layers(&d).len(), 3);
    d.click("composition-add");
    d.click("composition-add-trail");
    assert_eq!(layers(&d)[3].kind, "trail");
    d.click("composition-copy");
    assert_eq!(layers(&d).len(), 5);
    assert_ne!(layers(&d)[3].id, layers(&d)[4].id);
    d.click("composition-back");
    assert_eq!(layers(&d)[4].id, "trail");
    d.click("composition-remove");
    assert_eq!(layers(&d).len(), 4);
    assert_eq!(layers(&d)[3].id, "trail");
    d.click("composition-tint-Color-#FFAD71");
    capture_motion(&mut d, "layers");
    for label in ["Position X", "Position Y", "Radius", "Orbit", "Opacity", "Aspect", "Turns/s", "Density"] {
        d.slider(label);
    }
    let original = layers(&d);
    assert_eq!(original[3].color, "#FFAD71");
    d.click("key-size");
    assert_eq!(layers(&d)[3].keys[0].at, 0);
    d.ui.update(|s, _| s.nle.seek(76));
    d.frame();
    d.drag("adjust-Radius", -27., 0.);
    let modified=layers(&d);
    assert_eq!(modified[3].keys.len(), 2);
    assert_eq!(modified[3].keys[1].at, 6);
    assert_ne!(modified[3].sample("size", 0),modified[3].sample("size", 6));
    assert_eq!(&original[..3],&modified[..3]);
    d.click("jump-size-‹");
    d.click("ease-size-hold");
    assert_eq!(layers(&d)[3].keys[0].easing,"hold");
    d.click("key-size");
    assert_eq!(layers(&d)[3].keys.len(),1);
    d.click("composition-tab-Layout");
    d.slider("Horizontal");
    d.click("composition-tab-Animate");
    d.click("motion-fade");
    assert_eq!(d.doc().titles[0].style.animation.enter.as_ref().unwrap().kind,"fade");
    d.click("delete-motion");
    assert!(d.doc().titles.is_empty());
    d.undo();
    assert_eq!(layers(&d).len(),4);
}

#[test]
fn motion_camera_inserts_sampled_pose_and_swaps_screen_video() {
    let mut d = Desk::new(0);
    d.ui.update(|s, _| {
        let mut alternate = s.nle.edit.assets["media"].clone();
        alternate.id = "studio".into();
        alternate.name = "Studio".into();
        alternate.hash = "c".repeat(64);
        Arc::make_mut(&mut s.nle.edit).assets.insert(alternate.id.clone(), alternate);
        library::apply(s, "motion/Stardust", 70);
        let mut value = s.nle.edit.titles[0].clone();
        let scene = value.style.motion.as_mut().unwrap();
        scene.inputs = vec!["media".into()];
        scene.world = Some(serde_json::from_value(serde_json::json!({
            "objects": [{
                "id":"screen", "mesh":"panel", "position":[0,0,0],
                "scale":[1,1,1], "rotation":[0,0,0], "color":[1,1,1],
                "roughness":0.3, "metallic":0, "input":0
            }],
            "camera":[
                {"seconds":0, "eye":[0,0,3],"target":[0,0,0],"fov":40},
                {"seconds":2, "eye":[2,0,3],"target":[0,0,0],"fov":50}
            ],
            "lightDirection":[0,1,0],"lightColor":[1,1,1],"ambient":[0.1,0.1,0.1]
        })).unwrap());
        s.nle.apply(vec![Op::Title { value }]);
        s.nle.seek(94);
    });
    d.frame();
    let camera = |desk: &Desk| desk.doc().titles[0].style.motion.as_ref().unwrap().world.as_ref().unwrap().camera.clone();
    d.click("camera-key-add");
    assert_eq!(camera(&d).len(), 3);
    assert_eq!(camera(&d)[1].eye, [1.,0.,3.]);
    assert_eq!(camera(&d)[1].fov, 45.);
    capture_motion(&mut d, "camera");
    for label in ["Eye X", "Eye Y", "Eye Z", "Target X", "Target Y", "Target Z", "Field of view"] {
        let dx = if label.starts_with("Target") { -32. } else { 32. };
        d.drag(&format!("adjust-{label}"), dx, 0.);
    }
    d.click("camera-shot-0");
    assert_eq!(d.ui.state.nle.position, 70);
    assert_eq!(camera(&d)[0].eye, [0.,0.,3.]);
    d.click("camera-shot-1");
    assert_eq!(d.ui.state.nle.position, 94);
    d.click("camera-key-remove");
    assert_eq!(camera(&d).len(), 2);
    d.click("screen-0");
    d.click("screen-0-studio");
    assert_eq!(d.doc().titles[0].style.motion.as_ref().unwrap().inputs, ["studio"]);
    d.undo();
    assert_eq!(d.doc().titles[0].style.motion.as_ref().unwrap().inputs, ["media"]);
}

fn capture_motion(d:&mut Desk, name:&str) {
    if let Some(dir) = std::env::var_os("PRODUCER_INSPECTOR_TEST_PNG_DIR") {
        rune::render::cpu_boot::attach_text(&mut d.ui.text.atlas);
        d.frame();
        crate::rune_studio::test_capture::capture(&mut d.ui,776,680,&std::path::PathBuf::from(dir).join(format!("motion-{name}.png")));
    }
}

#[test]
fn key_curve_drag_round_trips_and_only_commits_on_release() {
    let mut d = Desk::new(6);
    d.click("key-scale");
    d.ui.update(|s, _| s.nle.seek(100));
    d.frame();
    d.slider("Scale");
    assert_eq!(d.ui.state.nle.ui.key_lane.as_deref(), Some("scale"));
    d.click("ease-scale-graph");
    d.drag("bezier-scale", -20., -20.);
    assert!(d.clip().transform.keys[0].bezier().is_some());
    assert_eq!(d.clip().transform.keys[1].easing, "linear");
    d.click("bezier-scale-ease");
    assert_eq!(d.clip().transform.keys[0].easing, "ease");
}

#[test]
fn audio_curves_and_split_edits_are_individually_undoable() {
    use producer_production_contract::editorial::FadeCurve;
    let mut d = Desk::new(1);
    d.slider("Audio in");
    d.click("fade-true-Power");
    assert_eq!(d.clip().transform.fade_in_curve, FadeCurve::Power);
    let saved = d.doc().clips.clone();
    d.click("roll-audio-J");
    assert_eq!(d.doc().clips.len(), 4);
    assert!(d.clip().muted);
    let sound = d
        .doc()
        .clips
        .iter()
        .find(|c| c.lane < 0 && c.end() == 420)
        .unwrap();
    assert_eq!(sound.start, 48);
    assert_eq!(sound.transform.fade_in_curve, FadeCurve::Power);
    d.undo();
    assert_eq!(d.doc().clips, saved);
}

#[test]
fn transition_secondary_click_edits_only_the_selected_cut() {
    let folder = tempfile::tempdir().unwrap();
    let mut s = Studio::new(folder.path().into());
    s.nle.edit = Arc::new(sequence());
    let mut ui = Runtime::new(
        s,
        |s, _| {
            super::super::menus(s, col()
                .size(980., 450.)
                .child(el().h(240.))
                .child(super::super::tracks::canvas(s, 980., 210.)))
        },
        (980., 450.),
        rune::Env::default(),
    );
    ui.frame(0.);
    for key in ["dissolve", "crossfade", "remove"] {
        let (x, y) = ui.find("transition-focus").unwrap();
        ui.pointer_move(x, y);
        ui.secondary_down(x, y);
        ui.secondary_up(x, y);
        ui.settle_all();
        ui.frame(0.05);
        let (x, y) = ui.find(&format!("cut-menu-{key}")).unwrap();
        ui.pointer_move(x, y);
        ui.pointer_down(x, y);
        ui.pointer_up(x, y);
        ui.settle_all();
        ui.frame(0.05);
        assert!(ui.state.nle.ui.cut_menu.is_none());
        let t = ui.state.nle.edit.clips[1].transition.as_ref();
        match key {
            "dissolve" => assert_eq!(t.unwrap().kind, "dissolve"),
            "crossfade" => assert!(t.unwrap().audio_crossfade),
            _ => assert!(t.is_none()),
        }
    }
}

#[test]
fn geometry_exact_entry_is_guarded_and_keyable() {
    let mut d = Desk::new(6);
    let enter = |d: &mut Desk, text: &str, key: Key| {
        d.click("number-Position X");
        d.ui.key(KeyEvent::from(Key::Command('a')));
        d.ui.key(KeyEvent::from(Key::Text(text.to_owned())));
        d.frame();
        d.ui.key(KeyEvent::from(key));
        d.frame();
    };
    enter(&mut d, "63,2", Key::Enter);
    assert_eq!(d.clip().transform.x, 0.632);
    assert_eq!(d.doc().revision, 1);
    enter(&mut d, "7", Key::Escape);
    assert_eq!(d.doc().revision, 1);
    enter(&mut d, "120", Key::Enter);
    assert_eq!(d.doc().revision, 1);
    assert!(d.ui.find("type-Position X").is_some());
    d.ui.key(KeyEvent::from(Key::Escape));
    d.frame();
    d.click("key-x");
    enter(&mut d, "40", Key::Enter);
    assert_eq!(d.clip().transform.keys[0].value, 0.4);
    d.undo();
    assert_eq!(d.clip().transform.keys[0].value, 0.632);
    d.drag("rotation-ring", 25., 0.);
    assert_eq!(d.clip().transform.rotation, 25.);
    d.click("rotation-−90°");
    assert_eq!(d.clip().transform.rotation, -90.);
}

#[test]
fn responsive_geometry_and_grade_inspector() {
    fn check<const WIDTH: u32>() {
        let width = WIDTH;
        let folder = tempfile::tempdir().unwrap();
        let mut studio = Studio::new(folder.path().into());
        studio.nle.edit = Arc::new(sequence());
        studio.nle.selected = Some("focus".into());
        studio.nle.seek(72);
        let w = width as f32;
        let mut rt = Runtime::new(studio,
            |s, _| theme::with(crate::workspace::DeskTheme::Pink, || {
                let w = WIDTH as f32;
                el().size(w,780.).fill(color(PANEL)).child(inspector(s,w,780.))
            }),
            (w,780.),rune::Env::default());
        rune::render::cpu_boot::attach_text(&mut rt.text.atlas);
        for page in [0,1] {
            rt.update(|s,_| s.nle.ui.inspect_page = page);
            rt.frame(0.);
            rt.settle_all();
            rt.frame(1./60.);
            if page == 0 {
                let xy = ["number-Position X","number-Position Y"].map(|key| rt.find(key).unwrap());
                assert_eq!(xy[0].1 == xy[1].1, width >= 262);
                for key in ["key-x", "key-y", "rotation-ring", "number-Scale", "reset-Height", "key-opacity"] {
                    let (x,y) = rt.find(key).unwrap();
                    assert!(x > 0. && x < w && y < 780., "{key} at {x},{y} for {width}");
                }
            }
            if let Some(dir) = std::env::var_os("PRODUCER_INSPECTOR_TEST_PNG_DIR") {
                let dir = std::path::PathBuf::from(dir);
                std::fs::create_dir_all(&dir).unwrap();
                crate::rune_studio::test_capture::capture(
                    &mut rt, width, 780, &dir.join(format!("inspector-{width}-{page}.png")));
            }
        }
    }
    check::<180>();
    check::<246>();
    check::<276>();
    check::<320>();
    check::<540>();
}

#[test]
fn motion_precision_entry_and_retime() {
    let mut d = Desk::new(0);
    d.ui.update(|s, _| library::apply(s, "motion/Stardust", 70));
    d.frame();
    d.click("composition-add");
    d.click("composition-add-trail");
    d.click("key-x");
    d.click("number-Position X");
    d.ui.key(KeyEvent::from(Key::Command('a')));
    d.ui.key(KeyEvent::from(Key::Text("36.25".to_string())));
    d.frame();
    d.ui.key(KeyEvent::from(Key::Enter));
    d.frame();
    let key = |desk:&Desk| {
        desk.doc().titles[0].style.motion.as_ref().unwrap().composition.as_ref()
            .unwrap().layers[3].keys[0].clone()
    };
    assert!((key(&d).value - 0.3625).abs() < 1e-8);
    d.click("key-next-x");
    assert_eq!(key(&d).at,1);
    assert_eq!(d.ui.state.nle.position,71);
    d.click("key-time-x");
    d.ui.key(KeyEvent::from(Key::Command('a')));
    d.ui.key(KeyEvent::from(Key::Text("13".to_owned())));
    d.frame();
    d.ui.key(KeyEvent::from(Key::Enter));
    d.frame();
    assert_eq!(key(&d).at,13);
    assert_eq!(d.ui.state.nle.position,83);
    d.undo();
    assert_eq!(key(&d).at,1);
}
