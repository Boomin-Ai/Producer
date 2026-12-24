//! The offline demo uses local video inputs and existing studio commands.
//! Never present sample participants as connected people in a real room.
use super::{Live, Studio};
use crate::model::RoomProject;

fn broadcast_project(project: &RoomProject) -> bool {
    cfg!(debug_assertions)
        && project.room == "broadcast-house"
        && std::env::var_os("PRODUCER_DEV_BROADCAST_HOUSE").is_some()
        && std::env::var_os("PRODUCER_DEV_OPEN_LOCAL_ROOM").is_some()
        && std::env::var_os("PRODUCER_DEV_PANEL_DEMO").is_some()
        && std::env::var_os("PRODUCER_NO_AUTO_CAPTURE").is_some()
}

pub(super) fn broadcast(s: &Studio) -> bool {
    s.live.as_ref().is_some_and(|live| broadcast_project(&live.snapshot.project))
}

/// Opt-in local rehearsal only. Cue the first show on its opening frame.
/// A returning director's selection always wins over the demo default.
#[cfg(all(debug_assertions, target_os = "macos"))]
pub(super) fn cue_broadcast(mut live: Live) -> Live {
    let project = &live.snapshot.project;
    if !broadcast_project(project) || live.snapshot.program_kind == "show"
        || project.mounted_set.as_deref() != Some("attention-is-currency")
    {
        return live;
    }
    let Some((show, segment)) = project.entry_show_for_set("attention-is-currency") else {
        return live;
    };
    let command = crate::engine::RoomCommand::RunSegment {
        show: show.to_string(), segment: segment.id.clone(), paused: true, restart: false, layout: None,
    };
    if let Err(error) = live.handle.send(command) {
        eprintln!("Could not cue rehearsal · {error}");
        return live;
    }
    for _ in 0..80 {
        std::thread::sleep(std::time::Duration::from_millis(35));
        live.snapshot = live.handle.snapshot();
        if live.snapshot.program_kind == "show" { break; }
    }
    live
}

pub(super) fn enabled(project: &RoomProject) -> bool {
    broadcast_project(project) || cfg!(debug_assertions)
        && project.room == "production-desk"
        && std::env::var_os("PRODUCER_DEV_PRODUCTION_DESK").is_some()
        && std::env::var_os("PRODUCER_DEV_PANEL_DEMO").is_some()
        && std::env::var_os("PRODUCER_NO_AUTO_CAPTURE").is_some()
}

pub(super) fn active_live(live: &Live) -> bool {
    enabled(&live.snapshot.project)
}

pub(super) fn active(s: &Studio) -> bool {
    s.live.as_ref().is_some_and(active_live)
}

/// Only the isolated local rehearsal can opt into a pre-cued playlist.
/// Loading these assets never starts playback or changes program gain.
#[cfg(debug_assertions)]
pub(super) fn prepare_decks(live:&Live){
    use crate::studio_audio::{Command,DeckId};
    if std::env::var_os("PRODUCER_DEV_PANEL_DEMO").is_none()
        || std::env::var_os("PRODUCER_NO_AUTO_CAPTURE").is_none()
        || std::env::var_os("PRODUCER_DEV_OPEN_LOCAL_ROOM").is_none(){return;}
    let Ok(name)=std::env::var("PRODUCER_DEV_CUE_PLAYLIST") else{return;};
    let audio=&live.handle.studio_audio;
    if !audio.playlists().iter().any(|(n,len)|n==&name && *len>=2){return;}
    // Never touch a deck that is already in use.
    let status=audio.status();
    if status.decks.iter().any(|d|d.id.is_some() || d.loading.is_some() || !d.queue.is_empty()){return;}
    let ids=audio.playlist_tracks(&name);
    for (deck,id) in [DeckId::A,DeckId::B].into_iter().zip(ids){
        if let Err(e)=audio.execute(Command::LoadDeck{deck,id,play:false}){
            eprintln!("Rehearsal deck {deck:?} unavailable · {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::*;

    fn runtime(
        project: crate::model::RoomProject,
        recent: Vec<crate::clips::Saved>,
    ) -> (
        tempfile::TempDir,
        rune::Runtime<Studio>,
        impl Fn() -> Option<RoomCommand>,
    ) {
        let root = tempfile::tempdir().unwrap();
        let (handle, commands, _) = engine::initial_room(root.path()).unwrap();
        let mut snapshot = handle.snapshot();
        snapshot.project = project;
        let mut state = Studio::new(root.path().into());
        state.live = Some(Live {
            handle,
            snapshot,
            performance: StudioPerformance::new(0),
            clip_view: Some((
                crate::clips::Status {
                    recent,
                    ..Default::default()
                },
                Default::default(),
            )),
            broadcast_view: Default::default(),
            surfaces: std::array::from_fn(|_| NativeSurface::new()),
            guest_thumbnail: NativeSurface::new(),
            worker: None,
            reviewing: Default::default(),
            previewing: Default::default(),
            guest_view: Default::default(),
            updated: Instant::now(),
        });
        let rt = rune::Runtime::new(
            state,
            |s, _| panels::workspace(s, 1320., 810.),
            (1320., 810.),
            rune::Env::default(),
        );
        (root, rt, move || {
            commands.try_recv().ok().map(|cmd| cmd.command)
        })
    }

    fn settle(rt: &mut rune::Runtime<Studio>) {
        rt.invalidate();
        rt.frame(0.04);
        rt.settle_all();
        rt.frame(0.);
    }

    /// Optional private GPU proof. All indexing and output stay in a disposable
    /// room. No layout or theme command goes to the operator's studio.
    #[test]
    #[cfg(all(target_os = "macos", debug_assertions))]
    #[ignore = "requires a GPU, PRODUCER_TEST_ROAD_TRIP, PRODUCER_ROAD_TIMELINE_PNG and LIVE_TEST_FFMPEG"]
    fn private_road_desk_palettes() -> anyhow::Result<()> {
        use crate::workspace::DeskTheme;
        use rune::render::{Gpu, Offscreen, Renderer, OFFSCREEN_FORMAT};
        let src = PathBuf::from(std::env::var_os("PRODUCER_TEST_ROAD_TRIP").unwrap());
        let out = PathBuf::from(std::env::var_os("PRODUCER_ROAD_TIMELINE_PNG").unwrap());
        let mut project = crate::model::RoomProject::demo();
        project.production.title = "Timeline Lab · Road trip".into();
        project.workspace.apply_studio(WorkspaceCommand::EditDesk { enabled: true })?;
        let (root, rt, next) = runtime(project, vec![]);
        let dir = root.path().join("Editorial");
        std::fs::create_dir_all(&dir)?;
        std::fs::copy(src.join("Editorial/current.json"), dir.join("current.json"))?;
        let mut s = rt.state;
        s.page = Page::Studio;
        timeline::setup(Arc::new(|| {}));
        s.nle.attach(root.path());
        assert!(s.nle.edit.clips.len() >= 2);
        s.nle.selected = Some(s.nle.edit.clips[1].id.clone());
        s.nle.seek(s.nle.edit.clips[1].start + 5);
        let mut rt = rune::Runtime::new(s, view, (1480., 880.), rune::Env::new(true, 1.));
        let gpu = Gpu::headless();
        let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
        let target = Offscreen::new(&gpu.device, 1480, 880);
        let start = Instant::now();
        loop {
            let s = &mut rt.state;
            let l = s.live.as_ref().unwrap();
            s.nle.tick(l.handle.clone(), &l.snapshot);
            settle(&mut rt);
            if timeline::posters_ready(&rt.state) && rt.state.nle.surfaces[0].latest().is_some()
                && start.elapsed() > Duration::from_secs(4) { break; }
            anyhow::ensure!(start.elapsed() < Duration::from_secs(75), "Waiting for source and poster frames · {}", rt.state.nle.status);
            std::thread::sleep(Duration::from_millis(60));
        }
        let original = rt.state.nle.edit.clone();
        theme::TEST_GLASS.set(true);
        for desk in DeskTheme::ALL {
            rt.state.live.as_mut().unwrap().snapshot.project.workspace.theme = desk;
            for (editing, suffix) in [(false, ""), (true, "-edit")] {
                rt.state.editing_docks = editing;
                settle(&mut rt);
                for _ in 0..12 { rt.frame(0.04); }
                renderer.render_runtime_to_offscreen(&gpu.device, &gpu.queue, &target, &mut rt);
                let file = out.join(format!("Desk-{desk:?}{suffix}.png"));
                rune::render::write_png(&file, 1480, 880, &target.read(&gpu.device))?;
                assert_eq!(rt.state.nle.edit, original);
            }
        }
        // Exercise the actual title bar and palette picker, then check that
        // only a local workspace command was produced.
        for key in ["layout-theme", "desk-theme-pink"] {
            let (x, y) = rt.find(key).unwrap_or_else(|| panic!("Missing {key}"));
            rt.pointer_move(x, y);
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            settle(&mut rt);
            if key == "layout-theme" {
                for _ in 0..12 { rt.frame(0.04); }
                renderer.render_runtime_to_offscreen(&gpu.device, &gpu.queue, &target, &mut rt);
                rune::render::write_png(&out.join("Themes.png"), 1480, 880, &target.read(&gpu.device))?;
            }
        }
        // The menu must be legible over the Monitor even in a short dock.
        rt.update(|s, _| {
            s.studio_settings = None;
            s.editing_docks = false;
            s.live.as_mut().unwrap().snapshot.project.workspace.theme = DeskTheme::Pink;
            timeline::select_all_for_rehearsal(s);
        });
        settle(&mut rt);
        let clip = format!("tile-{}-false", original.clips[1].id);
        let (x, y) = rt.find(&clip).expect("second clip in the road cut");
        rt.pointer_move(x, y);
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
        settle(&mut rt);
        for _ in 0..12 { rt.frame(0.04); }
        assert!(rt.find("timeline-context").is_some());
        assert_eq!(rt.state.nle.edit, original);
        renderer.render_runtime_to_offscreen(&gpu.device, &gpu.queue, &target, &mut rt);
        rune::render::write_png(&out.join("Desk-Pink-menu.png"), 1480, 880, &target.read(&gpu.device))?;
        theme::TEST_GLASS.set(false);
        assert!(matches!(next(), Some(RoomCommand::Workspace {
            command: WorkspaceCommand::SetTheme { theme: DeskTheme::Pink }
        })));
        assert!(next().is_none());
        Ok(())
    }

    #[test]
    fn rapid_desk_presses_keep_the_latest_geometry_and_unsent_question() -> anyhow::Result<()> {
        let mut project = crate::model::RoomProject::demo();
        for _ in 0..2 {
            project.workspace.apply(WorkspaceCommand::AddDesk)?;
        }
        project.workspace.apply(WorkspaceCommand::SelectDesk { id: 0 })?;
        let (_root, mut rt, next) = runtime(project, vec![]);
        rune::render::cpu_boot::attach_text(&mut rt.text.atlas);
        rt.state.page = Page::Studio;
        let question = "controller/desk/fields/first";
        let live = rt.state.live.as_ref().unwrap();
        live.handle.snapshot.lock().unwrap().project.workspace = live.snapshot.project.workspace.clone();
        let program = live.snapshot.program_revision;
        rt.state.controller_edits.insert(question.into(), TextEdit::new("Unsent question"));
        rt.state.commit_resize(WorkspaceCommand::ResizeDock {
            edge: Edge::Left, size: 317., collapsed: false,
        });
        settle(&mut rt);
        let ids = [1, 2, 3, 0, 3, 1, 2];
        for id in ids {
            let (x, y) = rt.find(&format!("desk-{id}")).unwrap();
            rt.pointer_move(x, y);
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(0.016);
            let live = rt.state.live.as_ref().unwrap();
            let ws = &live.snapshot.project.workspace;
            assert!(ws.desk_tabs().any(|(key, _, active)| active && key == id),
                "pressed {id} at ({x}, {y}), got {:?}, error {:?}", ws.desk_tabs().find(|t|t.2), rt.state.error);
            if id == 0 {
                assert_eq!(ws.docks[&Edge::Left].size, 317.);
            }
            assert_eq!(live.snapshot.program_revision, program);
        }
        // Deliberately deliver an old snapshot with every command still queued.
        let s = &mut rt.state;
        let live = s.live.as_mut().unwrap();
        live.updated = Instant::now() - Duration::from_secs(1);
        let pending = s.desk_ui.pending_selection(live, &mut s.error);
        assert!(pending);
        assert!(live.refresh(pending));
        assert!(live.snapshot.project.workspace.desk_tabs().any(|(id, _, a)| a && id == 2));
        let mut parked = live.snapshot.project.workspace.clone();
        parked.apply(WorkspaceCommand::SelectDesk { id: 0 })?;
        assert_eq!(parked.docks[&Edge::Left].size, 317.);
        assert_eq!(s.controller_edits[question].text, "Unsent question");
        assert!(matches!(next(), Some(RoomCommand::Workspace { command: WorkspaceCommand::ResizeDock { .. } })));
        for expected in ids {
            assert!(matches!(next(), Some(RoomCommand::Workspace {
                command: WorkspaceCommand::SelectDesk { id } }) if id == expected));
        }
        assert!(next().is_none());
        Ok(())
    }

    #[test]
    fn shortcut_groups_fit_their_dock_without_clipping_the_last_column() -> anyhow::Result<()> {
        use crate::workspace::{QuickControl as Pin, ShortcutSection};
        let mut p = crate::model::RoomProject::demo();
        p.remember_scene_set();
        let ws = &mut p.workspace;
        for panel in ws.panels.values_mut() {
            panel.visible = false;
        }
        ws.quick_controls.clear();
        let group = |name: &str, controls| ShortcutSection {
            id: uuid::Uuid::new_v4(),
            name: name.into(),
            controls,
        };
        ws.shortcut_sections = vec![
            group("Studio", vec![Pin::Camera, Pin::ScreenShare, Pin::Layouts]),
            group("Highlights", vec![Pin::SaveClip, Pin::Publish]),
            group(
                "Stings",
                vec![
                    Pin::Sound("glass".into()),
                    Pin::Sound("signal".into()),
                    Pin::Sound("bloom".into()),
                ],
            ),
        ];
        let (_root, mut rt, next) = runtime(p, vec![]);
        rune::render::cpu_boot::attach_text(&mut rt.text.atlas);
        rt.state.page = Page::Studio;
        for edge in [Edge::Bottom, Edge::Top] {
            for width in [496., 180., 315., 396., 760.] {
                let ws = &mut rt.state.live.as_mut().unwrap().snapshot.project.workspace;
                for panel in [PanelId::QuickControls, PanelId::Inspector] {
                    ws.apply(WorkspaceCommand::Place {
                        panel,
                        edge,
                        before: None,
                    })?;
                }
                // Placing a panel normalizes both weights. Size the split afterwards.
                ws.panels.get_mut(&PanelId::QuickControls).unwrap().weight = width / 658.;
                ws.panels.get_mut(&PanelId::Inspector).unwrap().weight = (1316. - width) / 658.;
                let dock = ws.docks.get_mut(&edge).unwrap();
                dock.size = 146.;
                dock.collapsed = false;
                settle(&mut rt);
                let elements = rt.elements();
                let rect = |key: &str| {
                    elements
                        .iter()
                        .find(|e| e.key.as_deref() == Some(key))
                        .unwrap_or_else(|| panic!("missing {key} at {width}"))
                        .rect
                };
                let [x, y, w, h] = rect("shortcut-columns");
                assert!((w + 51. - width).abs() < 8., "Expected a {width} pt dock, got {w} pt of content");
                let [tools, _, _, _] = rect("rail-add-shortcut");
                assert!(x + w <= tools && rect("rail-edit-shortcuts")[0] == tools);
                for key in [
                    "quick-camera",
                    "quick-clip-enable",
                    "quick-sound-glass",
                    "quick-sound-signal",
                    "quick-sound-bloom",
                ] {
                    let [a, b, c, d] = rect(key);
                    assert!(
                        a >= x - 1. && a + c <= x + w + 1. && c >= 64.,
                        "{edge:?} {width} {key} ({a}, {c}) outside ({x}, {w})"
                    );
                    if width >= 396. {
                        assert!(
                            b >= y - 1. && b + d <= y + h + 1.,
                            "{edge:?} {width} {key} ({b}, {d}) outside ({y}, {h})"
                        );
                    }
                }
                let stings = rect("quick-sound-glass");
                let first = rect("quick-camera");
                assert_eq!(stings[1] > first[1] + 1., width < 396.);
            }
        }
        assert!(next().is_none());
        Ok(())
    }

    #[test]
    fn show_controls_and_timeline_close_restore_program_before_the_next_snapshot() -> anyhow::Result<()> {
        let mut project = crate::model::RoomProject::demo();
        project.workspace.apply(WorkspaceCommand::CenterMonitor)?;
        project.workspace.layout.pin_program = false;
        let (_root, mut rt, next) = runtime(project, vec![]);
        let s = &mut rt.state;
        Arc::make_mut(&mut s.nle.edit).titles.push(serde_json::from_value(serde_json::json!({
            "id": "title", "text": "Private", "start": 0, "duration": 90
        }))?);
        for command in [
            RoomCommand::ShowPlayback {
                show: "native-show".into(), segment: "teaching".into(), playing: true,
            },
            RoomCommand::RunSegment {
                show: "native-show".into(), segment: "teaching".into(),
                paused: false, restart: true, layout: None,
            },
            RoomCommand::Workspace {
                command: WorkspaceCommand::Visibility { panel: PanelId::Timeline, visible: false },
            },
        ] {
            s.nle.seek(10);
            s.nle.toggle_play();
            assert!(s.nle.private() && s.nle.playing);
            let l = s.live.as_ref().unwrap();
            l.sync_monitor_outputs(true, false);
            assert_eq!(l.handle.monitor_outputs.load(Ordering::Acquire), 0);
            s.send(command);
            assert!(!s.nle.private() && !s.nle.playing);
            let l = s.live.as_ref().unwrap();
            assert_ne!(l.handle.monitor_outputs.load(Ordering::Acquire), 0);
            assert!(next().is_some() && next().is_none());
        }
        Ok(())
    }

    #[test]
    fn rundown_integrates_transport_and_take_without_double_dispatch() -> anyhow::Result<()> {
        use crate::workspace::PanelView;
        let mut p = crate::model::RoomProject::demo();
        p.remember_scene_set();
        let segments = &mut p.production.shows.get_mut("native-show").unwrap().segments;
        for id in ["interview", "outro"] {
            let mut segment = segments[0].clone();
            segment.id = id.into();
            segment.title = id.into();
            segments.push(segment);
        }
        p.enter_segment("native-show", "teaching")?;
        let (_root, mut rt, next) = runtime(p, vec![]);
        rune::render::cpu_boot::attach_text(&mut rt.text.atlas);
        rt.state.page = Page::Studio;
        let snap = &mut rt.state.live.as_mut().unwrap().snapshot;
        snap.program_kind = "show".into();
        snap.program_segment = snap.project.playing_segment.clone();
        snap.program_layout = snap.project.mounted_layout.clone();
        snap.program_playing = true;
        snap.program_position = 4.;
        let ws = &mut snap.project.workspace;
        for p in ws.panels.values_mut() {
            p.visible = false;
        }
        let panel = PanelId::Controls;
        ws.apply(WorkspaceCommand::Place {
            panel,
            edge: Edge::Left,
            before: None,
        })?;
        ws.apply(WorkspaceCommand::SetPanelView {
            panel,
            view: PanelView::Director,
        })?;
        let click = |rt: &mut rune::Runtime<Studio>, key: &str| {
            let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            settle(rt);
        };
        for width in [180., 285., 297., 390., 0.] {
            let ws = &mut rt.state.live.as_mut().unwrap().snapshot.project.workspace;
            if width > 0. {
                ws.docks.get_mut(&Edge::Left).unwrap().size = width;
            } else {
                ws.apply(WorkspaceCommand::PlaceCenter {
                    panel,
                    index: Some(0),
                })?;
            }
            settle(&mut rt);
            let elements = rt.elements();
            let bounds = |key: &str| {
                let mut matches = elements.iter().filter(|e| e.key.as_deref() == Some(key));
                let rect = matches
                    .next()
                    .unwrap_or_else(|| panic!("missing {key} at {width}"))
                    .rect;
                assert!(matches.next().is_none(), "duplicate {key}");
                rect
            };
            for (control, host) in [
                ("show-native-show-play-pause", "run-native-show-teaching"),
                ("segment-time", "run-native-show-teaching"),
                ("show-native-show-take-next", "run-native-show-interview"),
            ] {
                let [x, y, w, h] = bounds(control);
                let [l, t, a, b] = bounds(host);
                assert!(
                    w > 0.
                        && h > 0.
                        && x >= l - 1.
                        && y >= t - 1.
                        && x + w <= l + a + 1.
                        && y + h <= t + b + 1.,
                    "{control} outside {host} at width {width}"
                );
            }
            let [play_x, play_y, play_w, _] = bounds("show-native-show-play-pause");
            let [_, time_y, _, time_h] = bounds("segment-time");
            assert!(play_y >= time_y + time_h, "transport overlaps timer at {width}");
            let [prev_x, _, prev_w, _] = bounds("show-native-show-previous");
            let [next_x, _, _, _] = bounds("show-native-show-next");
            assert!(prev_x + prev_w <= play_x + 1. && play_x + play_w <= next_x + 1.);
            let [name_x, _, name_w, _] = bounds("set-header-title");
            let [tools_x, _, _, _] = bounds("set-tools");
            assert!(name_w > 0. && name_x + name_w <= tools_x + 1.);
            assert!(rt.find("prepare-set").is_none());
            assert!(rt.find("sets-library").is_none());
            drop(elements);
            click(&mut rt, "show-native-show-play-pause");
            assert!(
                matches!(next(),Some(RoomCommand::ShowPlayback {playing:false,segment,..}) if segment=="teaching")
            );
            assert!(next().is_none());
            click(&mut rt, "show-native-show-take-next");
            assert!(
                matches!(next(),Some(RoomCommand::RunSegment {segment,paused:false,restart:false,..}) if segment=="interview")
            );
            assert!(next().is_none());
            click(&mut rt, "rundown-native-show");
            assert!(rt.find("run-native-show-outro").is_none());
            assert!(rt.find("show-native-show-play-pause").is_some());
            assert!(rt.find("show-native-show-take-next").is_some());
            click(&mut rt, "rundown-native-show");
            assert!(rt.find("run-native-show-outro").is_some());
            assert!(next().is_none());
        }
        click(&mut rt, "segment-timing-native-show");
        assert!(
            matches!(next(),Some(RoomCommand::SegmentTiming {segment,timed:false,..}) if segment=="teaching")
        );
        click(&mut rt, "show-native-show-next");
        assert!(
            matches!(next(),Some(RoomCommand::RunSegment {segment,paused:false,..}) if segment=="interview")
        );
        click(&mut rt, "show-native-show-restart");
        assert!(
            matches!(next(),Some(RoomCommand::RunSegment {segment,restart:true,..}) if segment=="teaching")
        );
        let snap = &mut rt.state.live.as_mut().unwrap().snapshot;
        snap.program_segment = Some(("native-show".into(), "outro".into()));
        snap.program_playing = false;
        snap.program_position = 30.;
        settle(&mut rt);
        assert!(rt.find("show-native-show-take-next").is_none());
        click(&mut rt, "show-native-show-previous");
        assert!(
            matches!(next(),Some(RoomCommand::RunSegment {segment,paused:true,..}) if segment=="interview")
        );
        click(&mut rt, "show-native-show-play-pause");
        assert!(
            matches!(next(),Some(RoomCommand::RunSegment {segment,restart:true,..}) if segment=="teaching")
        );
        assert!(next().is_none());
        Ok(())
    }

    #[test]
    fn native_run_timeline_view() -> anyhow::Result<()> {
        let Some(dir)=std::env::var_os("PRODUCER_SHOW_LANE_CAPTURE").map(PathBuf::from) else { return Ok(()) };
        let root=dir.join("../Studio").canonicalize()?;
        let p:crate::model::RoomProject=serde_json::from_slice(&std::fs::read(root.join("room.json"))?)?;
        let (_root, rt, _next)=runtime(p,vec![]);
        let mut s=rt.state;
        s.nle.attach(&root);
        s.nle.disable_fixture_saves();
        s.nle.position=9*s.nle.edit.fps as u64;
        timeline::setup(Arc::new(||{}));
        let mut rt=rune::Runtime::new(s,|s,_|timeline::panel(s,1160.,205.),(1160.,205.),rune::Env::default());
        rune::render::cpu_boot::attach_text(&mut rt.text.atlas);
        settle(&mut rt);
        assert!(rt.find("sequence-tabs").is_some() && rt.find("timeline-ruler").is_some());
        assert!(rt.find("program-timeline").is_none());
        let (a,y)=rt.find("run-block-0").unwrap();
        let (b,_)=rt.find("run-block-1").unwrap();
        let (c,_)=rt.find("run-block-2").unwrap();
        assert!(a<b && b<c);
        let (edge,_)=rt.find("run-trim-1").unwrap();
        test_capture::capture(&mut rt,1160,205,&dir.join("timeline.png"));
        rt.pointer_down(edge,y-4.);
        rt.pointer_move(edge-60.,y-4.);
        rt.pointer_up(edge-60.,y-4.);
        settle(&mut rt);
        assert!(rt.state.nle.edit.show_run.as_ref().unwrap().segments[1].duration<900);
        rt.state.nle.undo();
        assert_eq!(rt.state.nle.edit.show_run.as_ref().unwrap().segments[1].duration,900);
        Ok(())
    }

    #[test]
    fn set_accordion_rehearsal() -> anyhow::Result<()> {
        let Some(dir) = std::env::var_os("PRODUCER_ACCORDION_CAPTURE").map(PathBuf::from) else {
            return Ok(());
        };
        let p: crate::model::RoomProject =
            serde_json::from_slice(&std::fs::read(dir.join("../Studio/room.json"))?)?;
        let (_root, mut rt, _next) = runtime(p, vec![]);
        rune::render::cpu_boot::attach_text(&mut rt.text.atlas);
        rt.state.page = Page::Studio;
        let snap = &mut rt.state.live.as_mut().unwrap().snapshot;
        snap.program_kind = "set".into();
        snap.program_layout = snap.project.mounted_layout.clone();
        let key = snap.project.scene.clone();
        rt.state.folded_shots.insert(key.clone());
        rt.state.folded_global_controls.insert(key.clone());
        rt.state.controller_folds.insert(format!("bindings/{key}"));
        for name in ["names", "question"] {
            rt.state.controller_folds.insert(format!("controller/{key}/sections/{name}"));
        }
        settle(&mut rt);
        test_capture::capture(&mut rt, 285, 472, &dir.join("set-closed.png"));
        for name in ["names", "question"] {
            let (x, y) = rt.find(&format!("controller/{key}/sections/{name}")).unwrap();
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            settle(&mut rt);
            if name == "names" {
                test_capture::capture(&mut rt, 285, 510, &dir.join("lower-thirds.png"));
            }
        }
        test_capture::capture(&mut rt, 285, 570, &dir.join("set-open.png"));
        Ok(())
    }

    // Optional local visual check. Use a copy in memory and never send a cue to Program.
    #[test]
    fn rundown_preview_at_operator_widths() -> anyhow::Result<()> {
        let Some(dir) = std::env::var_os("PRODUCER_RUNDOWN_CAPTURE").map(PathBuf::from) else {
            return Ok(());
        };
        let p: crate::model::RoomProject =
            serde_json::from_slice(&std::fs::read(dir.join("../Studio/room.json"))?)?;
        let (_root, mut rt, _next) = runtime(p, vec![]);
        rune::render::cpu_boot::attach_text(&mut rt.text.atlas);
        rt.state.page = Page::Studio;
        for width in [180, 285, 390] {
            let snap = &mut rt.state.live.as_mut().unwrap().snapshot;
            snap.program_kind = "show".into();
            snap.program_segment = Some(("attention-is-currency".into(), "opening-bell".into()));
            snap.program_layout = snap.project.mounted_layout.clone();
            snap.program_playing = true;
            snap.program_position = 30.;
            snap.show_elapsed = 30.;
            snap.project.workspace.docks.get_mut(&Edge::Left).unwrap().size = width as f32;
            settle(&mut rt);
            assert!(rt.find("run-attention-is-currency-opening-bell").is_some());
            test_capture::capture(&mut rt, 1320, 810, &dir.join(format!("header-{width}.png")));
            test_capture::capture(&mut rt, width as u32, 310, &dir.join(format!("dock-{width}.png")));
            if width == 285 {
                rt.state.live.as_mut().unwrap().snapshot.program_playing = false;
                settle(&mut rt);
                test_capture::capture(&mut rt, 1320, 810, &dir.join("header-paused.png"));
                test_capture::capture(&mut rt, 285, 310, &dir.join("dock-paused.png"));
            }
        }
        Ok(())
    }

    #[test]
    fn every_panel_keeps_its_surface_in_a_rail_shelf_and_center() -> anyhow::Result<()> {
        let mut p = crate::model::RoomProject::demo();
        p.remember_scene_set();
        let (_root, mut rt, next) = runtime(p, Vec::new());
        rune::render::cpu_boot::attach_text(&mut rt.text.atlas);
        let mut checked = 0;
        let mut types = 0;
        for panel in PanelId::ALL {
            if panel.is_monitor() && panel != PanelId::Monitor { continue; }
            types += 1;
            for edge in [Some(Edge::Left), Some(Edge::Bottom), None] {
                if edge.is_some_and(|e| !panel.accepts(e)) { continue; }
                for &view in panel.views() {
                    let ws = &mut rt.state.live.as_mut().unwrap().snapshot.project.workspace;
                    *ws = crate::workspace::Workspace::default();
                    for p in ws.panels.values_mut() { p.visible = false; }
                    let anchor = if let Some(edge) = edge {
                        ws.apply(WorkspaceCommand::Place {panel, edge, before: None})?;
                        ws.docks.get_mut(&edge).unwrap().size = if edge.side() {180.} else {204.};
                        format!("dock-{}-{}", edge.key(), panel.key())
                    } else {
                        ws.apply(WorkspaceCommand::PlaceCenter {panel,index:Some(0)})?;
                        if panel == PanelId::Monitor { "monitor-panel".to_string() }
                        else { format!("center-{}",panel.key()) }
                    };
                    ws.apply(WorkspaceCommand::SetPanelView { panel, view })?;
                    ws.validate()?;
                    settle(&mut rt);
                    let elements = rt.elements();
                    let [x,y,w,h] = elements.iter().find(|e|e.key.as_deref()==Some(&anchor))
                        .unwrap_or_else(||panic!("missing {anchor} for {panel:?} {view:?} {edge:?}")).rect;
                    assert!(w > 100. && h > 72. && x >= -1. && y >= -1. && x+w <= 1321. && y+h <= 811.,
                        "{panel:?} {view:?} {edge:?} at {x} {y} {w} {h}");
                    assert!(elements.iter().all(|e|e.rect.iter().all(|n|n.is_finite())));
                    assert!(rt.find("studio-chat-bar").is_none());
                    assert!(next().is_none(),"rendering {panel:?} changed program");
                    checked += 1;
                }
            }
        }
        assert_eq!(types, 16);
        eprintln!("{checked} panel placements and views");
        Ok(())
    }

    #[test]
    #[ignore = "Requires the local Broadcast House rehearsal"]
    fn validate_local_broadcast_house() -> anyhow::Result<()> {
        let dir = PathBuf::from(std::env::var_os("PRODUCER_TEST_DESK").unwrap());
        let mut p: crate::model::RoomProject =
            serde_json::from_slice(&std::fs::read(dir.join("room.json"))?)?;
        assert!(super::broadcast_project(&p));
        p.validate()?;
        let show = crate::aic_layout::SET;
        let segments = p.production.shows[show].segments.clone();
        assert_eq!(segments.len(),5);
        for seg in &segments {
            p.enter_segment(show,&seg.id)?;
            p.compile()?;
            p.live_set()?.compile()?;
        }
        p.enter_segment(show,&segments[0].id)?;
        let clips = serde_json::from_slice(&std::fs::read(dir.join("clip-library.json"))?)?;
        let (_root, mut rt, next) = runtime(p, clips);
        rune::render::cpu_boot::attach_text(&mut rt.text.atlas);
        let snap = &mut rt.state.live.as_mut().unwrap().snapshot;
        snap.program_kind = "show".into();
        snap.program_segment = snap.project.playing_segment.clone();
        snap.program_layout = snap.project.mounted_layout.clone();
        rt.state.page = Page::Studio;
        rt.state.nle.load_monitor_fixture(&dir)?;
        for (id, keys) in [
            (0, &["rundown-attention-is-currency","run-attention-is-currency-q-and-a","monitor-panel"][..]),
            (1, &["publish-local-columns","publish-assistant","assistant-composer","clips-desk","sequence"][..]),
            (2, &["network-rehearsal","network-switcher","sources-panel","people-panel"][..]),
        ] {
            let ws = &mut rt.state.live.as_mut().unwrap().snapshot.project.workspace;
            ws.apply_studio(WorkspaceCommand::SelectDesk {id})?;
            ws.validate()?;
            settle(&mut rt);
            for key in keys {
                assert!(rt.elements().iter().any(|e|e.key.as_deref()==Some(*key)), "desk {id} missing {key}");
            }
            assert!(rt.find("publish-submit").is_none());
            assert!(next().is_none());
            assert_eq!(rt.state.live.as_ref().unwrap().snapshot.program_segment.as_ref().unwrap().0, show);
        }
        Ok(())
    }

    #[test]
    fn shortcut_cues_dispatch_in_order_once_per_press() {
        use crate::studio_audio::Command as Audio;
        use crate::workspace::{Cue, QuickControl, ShortcutStyle};
        let mut p = crate::model::RoomProject::demo();
        p.remember_scene_set();
        let control = QuickControl::Sound("wind-whoosh".into());
        p.workspace
            .apply(WorkspaceCommand::PinControl {
                control: control.clone(),
            })
            .unwrap();
        p.workspace
            .apply(WorkspaceCommand::StyleShortcut {
                control,
                style: ShortcutStyle {
                    digit: 4,
                    cues: vec![Cue::PauseMusic, Cue::Sound("effect-002".into())],
                    ..Default::default()
                },
            })
            .unwrap();
        let (_root, mut rt, next) = runtime(p, vec![]);
        rt.state.page = Page::Studio;
        rt.state
            .live
            .as_mut()
            .unwrap()
            .snapshot
            .project
            .workspace
            .apply(WorkspaceCommand::PlaceCenter {
                panel: PanelId::QuickControls,
                index: Some(0),
            })
            .unwrap();
        settle(&mut rt);
        let (x, y) = rt.find("quick-sound-wind-whoosh").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        settle(&mut rt);
        assert!(
            matches!(next(),Some(RoomCommand::StudioAudio{command:Audio::Trigger{id,..}}) if id=="wind-whoosh")
        );
        assert!(matches!(
            next(),
            Some(RoomCommand::StudioAudio {
                command: Audio::PauseDeck { .. }
            })
        ));
        assert!(
            matches!(next(),Some(RoomCommand::StudioAudio{command:Audio::Trigger{id,..}}) if id=="effect-002")
        );
        assert!(next().is_none());
        let event = || rune::KeyEvent {
            key: rune::Key::Command('4'),
            mods: rune::Mods {
                cmd: true,
                alt: true,
                ..Default::default()
            },
        };
        rt.on_key = Some(panels::layout_key);
        rt.frame(0.);
        rt.key(event());
        rt.frame(0.05);
        assert!(next().is_some());
        assert!(next().is_some());
        assert!(next().is_some());
        rt.repeat_key(event());
        rt.frame(0.05);
        assert!(next().is_none());
    }

    #[test]
    fn show_control_panels_fit_center_shelf_and_narrow_dock() -> anyhow::Result<()> {
        use crate::studio_audio::{Command as Audio, DeckId};
        use crate::workspace::PanelView;
        let mut project = crate::model::RoomProject::demo();
        project.remember_scene_set();
        let (_root, mut rt, command) = runtime(project, vec![]);
        rune::render::cpu_boot::attach_text(&mut rt.text.atlas);
        let output = std::env::var_os("PRODUCER_PANEL_CAPTURE_DIR").map(PathBuf::from);
        let mut demo = false;
        let fixture = tempfile::tempdir()?;
        if let Some(dir) = &output {
            std::fs::create_dir_all(dir)?;
            let path = dir.join("../Studio");
            let live = rt.state.live.as_mut().unwrap();
            if path.join("room.json").is_file() {
                let mut p: crate::model::RoomProject =
                    serde_json::from_slice(&std::fs::read(path.join("room.json"))?)?;
                p.workspace.validate()?;
                for (id, _, _) in p.workspace.desk_tabs().collect::<Vec<_>>() {
                    let mut copy = p.workspace.clone();
                    copy.apply_studio(WorkspaceCommand::SelectDesk { id })?;
                    copy.validate()?;
                }
                p.workspace
                    .apply_studio(WorkspaceCommand::SelectDesk { id: 0 })?;
                p.compile()?;
                live.snapshot.project = p;
                timeline::setup(Arc::new(|| {}));
                let path = path.canonicalize()?;
                rt.state.nle.load_monitor_fixture(&path)?;
                rt.state.nle.selected = rt.state.nle.edit.clips.first().map(|clip| clip.id.clone());
                std::fs::copy(
                    path.join("studio-audio.json"),
                    fixture.path().join("studio-audio.json"),
                )?;
                live.handle = engine::initial_room(fixture.path())?.0;
                demo = true;
            }
        }
        let desk = &rt.state.live.as_ref().unwrap().handle.studio_audio;
        desk.execute(Audio::Mix { enabled: true })?;
        if !demo {
            for (index, id) in [
                "wind-whoosh",
                "effect-002",
                "effect-005",
                "effect-006",
                "effect-009",
                "effect-017",
            ]
            .into_iter()
            .enumerate()
            {
                desk.execute(Audio::SetSoundAdded {
                    id: id.into(),
                    added: true,
                })?;
                desk.execute(Audio::TagPad {
                    id: id.into(),
                    favorite: index == 1,
                    bank: if index < 3 { "FX" } else { "Hits" }.into(),
                })?;
            }
        } else {
            desk.execute(Audio::AppendPlaylist {
                deck: DeckId::A,
                name: "Interlude".into(),
            })?;
        }
        for deck in [DeckId::A, DeckId::B] {
            desk.execute(Audio::LoadDeck {
                deck,
                id: if demo {
                    format!("local-track-{}", deck.index())
                } else {
                    "waiting-in-case".into()
                },
                play: false,
            })?;
        }
        let start = Instant::now();
        while desk.status().decks.iter().any(|d| d.loading.is_some())
            && start.elapsed() < Duration::from_secs(8)
        {
            std::thread::sleep(Duration::from_millis(10));
        }
        for deck in [DeckId::A, DeckId::B] {
            assert!(!desk.status().decks[deck.index()].peaks.is_empty());
            desk.execute(Audio::SeekDeck {
                deck,
                seconds: if deck == DeckId::A { 12. } else { 4. },
            })?;
        }
        if let Some(dir) = output
            .as_ref()
            .filter(|d| d.join("../Studio/room.json").exists())
        {
            for (id, name) in ["Operator", "Soundboard", "Radio", "Edit"]
                .into_iter()
                .enumerate()
            {
                let ws = &mut rt.state.live.as_mut().unwrap().snapshot.project.workspace;
                ws.apply_studio(WorkspaceCommand::SelectDesk { id: id as u32 })?;
                rt.state.nle.monitor(id == 3);
                settle(&mut rt);
                if id==1 {
                    let (x,y)=rt.find("pad-edit-local-fx-0").expect("Demo pad settings");
                    rt.pointer_down(x,y);
                    rt.pointer_up(x,y);
                    settle(&mut rt);
                    assert!(rt.find("pad-gain").is_some());
                }
                assert!(rt.find("studio-chat-bar").is_none());
                test_capture::capture(&mut rt, 1320, 810, &dir.join(format!("{name}.png")));
            }
        }
        rt.state.audio_ui=Default::default();
        for (panel, key) in [
            (PanelId::QuickControls, "quick-add-shortcut"),
            (PanelId::Sound, "stop-sounds"),
            (PanelId::Dj, "play-0"),
            (PanelId::Monitor, "monitor-panel"),
            (PanelId::Assets, "timeline-assets"),
            (PanelId::Inspector, "timeline-inspector"),
            (PanelId::Timeline, "sequence"),
        ] {
            for pos in 0..3 {
                if pos == 0 && panel == PanelId::Timeline {
                    continue;
                }
                for &view in panel.views() {
                    let ws = &mut rt.state.live.as_mut().unwrap().snapshot.project.workspace;
                    *ws = crate::workspace::Workspace::default();
                    for p in ws.panels.values_mut() {
                        p.visible = false;
                    }
                    if pos == 2 {
                        ws.apply(WorkspaceCommand::PlaceCenter {
                            panel,
                            index: Some(0),
                        })?;
                    } else {
                        let edge = if pos == 0 { Edge::Left } else { Edge::Bottom };
                        ws.apply(WorkspaceCommand::Place {
                            panel,
                            edge,
                            before: None,
                        })?;
                        ws.docks.get_mut(&edge).unwrap().size = if pos == 0 { 180. } else { 204. };
                    }
                    ws.apply(WorkspaceCommand::SetPanelView { panel, view })?;
                    settle(&mut rt);
                    assert!(rt.find("studio-chat-bar").is_none());
                    if panel == PanelId::QuickControls && pos == 1 && view == PanelView::Auto {
                        assert!(rt.find("shortcut-columns").is_some());
                        continue;
                    }
                    if panel == PanelId::QuickControls && pos == 1 && view == PanelView::Compact {
                        assert!(rt.find("shortcut-rail").is_some());
                        continue;
                    }
                    assert!(rt.find(key).is_some(), "{panel:?} {pos} {view:?} {key}");
                    if panel == PanelId::Monitor && view == PanelView::Clean {
                        assert!(rt.find("monitor-controls").is_none());
                        assert!(rt.find("restore-monitor").is_some());
                    }
                }
            }
        }
        assert!(command().is_none());
        Ok(())
    }

    #[test]
    fn sound_controls_fold_without_changing_the_mix_or_disabling_pads() -> anyhow::Result<()> {
        use crate::studio_audio::Command as Audio;
        use crate::workspace::{PanelView, WorkspaceCommand as W};
        let demo = std::env::var_os("PRODUCER_SOUND_CAPTURE_DIR").map(PathBuf::from);
        let mut p = crate::model::RoomProject::demo();
        p.remember_scene_set();
        for panel in p.workspace.panels.values_mut() {
            panel.visible = false;
        }
        let clips = if let Some(dir) = &demo {
            std::fs::create_dir_all(dir)?;
            serde_json::from_slice(&std::fs::read(dir.join("../Studio/clip-library.json"))?)?
        } else {
            vec![]
        };
        let (_root, mut rt, next) = runtime(p, clips);
        rune::render::cpu_boot::attach_text(&mut rt.text.atlas);
        let fixture = tempfile::tempdir()?;
        let mut next: Box<dyn Fn() -> Option<RoomCommand>> = Box::new(next);
        if let Some(dir) = &demo {
            std::fs::copy(
                dir.join("../Studio/studio-audio.json"),
                fixture.path().join("studio-audio.json"),
            )?;
            let (handle, commands, _) = engine::initial_room(fixture.path())?;
            rt.state.live.as_mut().unwrap().handle = handle;
            next = Box::new(move || commands.try_recv().ok().map(|cmd| cmd.command));
        }
        let desk = &rt.state.live.as_ref().unwrap().handle.studio_audio;
        if demo.is_none() {
            for item in desk
                .catalog(Some(crate::studio_audio::Kind::Effect), "", 0, 8)
                .items
            {
                desk.execute(Audio::SetSoundAdded {
                    id: item.id,
                    added: true,
                })?;
            }
        }
        let id = desk.room_sounds("", 0, 8).items[0].id.clone();
        let pad = format!("sound-{id}");
        desk.execute(Audio::MonitorSound { enabled: true })?;
        let click = |rt: &mut rune::Runtime<Studio>, name: &str| {
            let (x, y) = rt.find(name).unwrap_or_else(|| panic!("Missing {name}"));
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            settle(rt);
        };
        for &(edge, width, view) in &[
            (Edge::Left, 180., PanelView::Auto),
            (Edge::Left, 265., PanelView::Compact),
            (Edge::Left, 340., PanelView::List),
            (Edge::Bottom, 180., PanelView::Compact),
            (Edge::Right, 0., PanelView::Expanded),
        ] {
            let live = rt.state.live.as_mut().unwrap();
            let ws = &mut live.snapshot.project.workspace;
            let panel = PanelId::Sound;
            if width == 0. {
                ws.apply(W::PlaceCenter {
                    panel,
                    index: Some(0),
                })?;
            } else {
                ws.apply(W::Place {
                    panel,
                    edge,
                    before: None,
                })?;
                ws.docks.get_mut(&edge).unwrap().size = width;
            }
            ws.apply(W::SetPanelView { panel, view })?;
            settle(&mut rt);
            let capture = |rt: &mut rune::Runtime<Studio>, view: &str| {
                if let Some(dir) = &demo {
                    test_capture::capture(
                        rt,
                        1320,
                        810,
                        &dir.join(format!("Sound-{edge:?}-{width}-{view}.png")),
                    );
                }
            };
            let bounds = |key: &str| {
                rt.elements()
                    .into_iter()
                    .find(|item| item.key.as_deref() == Some(key))
                    .unwrap_or_else(|| panic!("Missing {key}"))
                    .rect
            };
            let [x, y, w, h] = bounds(&format!("dock-{}-sound", edge.key()));
            for control in [
                "sound-controls",
                "sound-monitor",
                "gain-Sound",
                "stop-sounds",
                "sound-library",
                "import-sound",
                "sound-search",
                &pad,
            ] {
                let [cx, cy, cw, ch] = bounds(control);
                assert!(
                    cw >= 20.
                        && ch >= 18.
                        && cx >= x
                        && cx + cw <= x + w + 0.5
                        && cy >= y
                        && cy + ch <= y + h + 0.5,
                    "{control} {:?} outside {edge:?} {width} {:?}",
                    [cx, cy, cw, ch],
                    [x, y, w, h]
                );
            }
            let old_y = bounds(&pad)[1];
            capture(&mut rt, "Open");
            click(&mut rt, "sound-controls");
            for name in [
                "gain-Sound",
                "sound-monitor",
                "sound-library",
                "import-sound",
                "sound-search",
            ] {
                assert!(rt.find(name).is_none(), "Still visible {name}");
            }
            assert!(rt.find(&pad).is_some());
            assert!(
                rt.elements()
                    .into_iter()
                    .find(|item| item.key.as_deref() == Some(&pad))
                    .unwrap()
                    .rect[1]
                    <= old_y
            );
            capture(&mut rt, "Folded");
            assert!(next().is_none());
            click(&mut rt, &pad);
            assert!(
                matches!(next(), Some(RoomCommand::StudioAudio { command: Audio::Trigger { id: key, .. } }) if key == id)
            );
            click(&mut rt, "sound-controls");
            click(&mut rt, "sound-monitor");
            assert!(matches!(
                next(),
                Some(RoomCommand::StudioAudio {
                    command: Audio::MonitorSound { enabled: false }
                })
            ));
            assert!(next().is_none());
        }
        #[cfg(all(debug_assertions, target_os = "macos"))]
        if let Some(dir) = &demo {
            let live = rt.state.live.as_mut().unwrap();
            let path = dir.join("../Studio");
            live.snapshot.project = serde_json::from_slice(&std::fs::read(path.join("room.json"))?)?;
            let second = live.clip_view.as_ref().unwrap().0.recent[1].id;
            for (name, key) in [
                ("Latest", None),
                ("Selected", Some(format!("clip-select-{second}-0"))),
            ] {
                settle(&mut rt);
                if let Some(key) = key {
                    click(&mut rt, &key);
                }
                let start = Instant::now();
                while !panels::clips::posters_ready(&rt.state)
                    && start.elapsed() < Duration::from_secs(3)
                {
                    panels::clips::poll(&mut rt.state);
                    std::thread::sleep(Duration::from_millis(10));
                }
                settle(&mut rt);
                assert!(rt.find("clip-play").is_some());
                test_capture::capture(&mut rt, 1320, 810, &dir.join(format!("Review-{name}.png")));
                click(&mut rt, "sound-controls");
            }
        }
        Ok(())
    }

    #[test]
    fn dj_player_keeps_mix_local_and_transports_reachable() -> anyhow::Result<()> {
        use crate::studio_audio::{Command as Audio, DeckId};
        use crate::workspace::{PanelView, WorkspaceCommand as W};
        let demo = std::env::var_os("PRODUCER_DJ_CAPTURE_DIR").map(PathBuf::from);
        let mut p = crate::model::RoomProject::demo();
        p.remember_scene_set();
        for panel in p.workspace.panels.values_mut() {
            panel.visible = false;
        }
        let clips = if let Some(dir) = &demo {
            std::fs::create_dir_all(dir)?;
            serde_json::from_slice(&std::fs::read(dir.join("../Studio/clip-library.json"))?)?
        } else {
            Vec::new()
        };
        let (_root, mut rt, next) = runtime(p, clips);
        rune::render::cpu_boot::attach_text(&mut rt.text.atlas);
        let fixture = tempfile::tempdir()?;
        if let Some(dir) = &demo {
            std::fs::copy(
                dir.join("../Studio/studio-audio.json"),
                fixture.path().join("studio-audio.json"),
            )?;
            rt.state.live.as_mut().unwrap().handle = engine::initial_room(fixture.path())?.0;
        }
        let click = |rt: &mut rune::Runtime<Studio>, key: &str| {
            let (x, y) = rt.find(key).unwrap_or_else(|| panic!("Missing {key}"));
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            settle(rt);
        };
        for (width, dual, view) in [
            (420., false, PanelView::Auto),
            (180., true, PanelView::Auto),
            (300., true, PanelView::Player),
            (355., true, PanelView::Compact),
            (0., true, PanelView::Expanded),
        ] {
            let live = rt.state.live.as_mut().unwrap();
            let ws = &mut live.snapshot.project.workspace;
            if width == 0. {
                ws.apply(W::PlaceCenter {
                    panel: PanelId::Dj,
                    index: Some(0),
                })?;
            } else {
                ws.apply(W::Place {
                    panel: PanelId::Dj,
                    edge: Edge::Right,
                    before: None,
                })?;
                ws.docks.get_mut(&Edge::Right).unwrap().size = width;
            }
            ws.apply(W::SetPanelView {
                panel: PanelId::Dj,
                view,
            })?;
            let desk = &live.handle.studio_audio;
            desk.execute(Audio::Mix { enabled: dual })?;
            desk.execute(Audio::DuckMusic { enabled: true })?;
            if demo.is_some() {
                for deck in [DeckId::A, DeckId::B]
                    .into_iter()
                    .take(if dual { 2 } else { 1 })
                {
                    desk.execute(Audio::LoadDeck {
                        deck,
                        id: format!("local-track-{}", deck.index()),
                        play: false,
                    })?;
                    let start = Instant::now();
                    while desk.status().decks[deck.index()].loading.is_some()
                        && start.elapsed() < Duration::from_secs(8)
                    {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    desk.execute(Audio::SeekDeck {
                        deck,
                        seconds: if deck == DeckId::A { 9. } else { 15. },
                    })?;
                }
                ws.apply(W::Place {
                    panel: PanelId::Clips,
                    edge: Edge::Left,
                    before: None,
                })?;
                ws.docks.get_mut(&Edge::Left).unwrap().size = 253.;
                let start = Instant::now();
                #[cfg(all(debug_assertions, target_os = "macos"))]
                while !panels::clips::posters_ready(&rt.state)
                    && start.elapsed() < Duration::from_secs(2)
                {
                    panels::clips::poll(&mut rt.state);
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
            settle(&mut rt);
            let face = rt
                .elements()
                .into_iter()
                .find(|el| el.key.as_deref() == Some("dj-player"))
                .unwrap()
                .rect;
            if !dual {
                assert!(face[3] <= 106., "Player too tall {face:?}");
            }
            assert_eq!(
                rt.find("play-1").is_some(),
                dual && view != PanelView::Player
            );
            assert_eq!(rt.find("gain-Crossfade").is_some(), dual);
            assert!(rt.find("dj-config").is_none());
            assert!(rt.find("clip-scrub").is_none());
            let capture = |rt: &mut rune::Runtime<Studio>, name: &str| {
                if let Some(dir) = &demo {
                    test_capture::capture(rt, 1320, 810, &dir.join(format!("{name}-{width}.png")));
                }
            };
            capture(&mut rt, "Player");
            click(&mut rt, "dj-mix-settings");
            assert!(rt.find("dj-config").is_some());
            assert!(rt.find("music-search").is_some());
            let elements = rt.elements();
            let [x, y, w, h] = elements
                .iter()
                .find(|el| el.key.as_deref() == Some("dj-player"))
                .unwrap()
                .rect;
            for id in [
                "play-0",
                "loop-0",
                "gain-Music",
                "music-monitor",
                "music-mute",
                "mix",
                "duck-music",
                "gain-Duck",
                "dj-mix-settings",
            ] {
                let [l, t, r, b] = elements
                    .iter()
                    .find(|el| el.key.as_deref() == Some(id))
                    .unwrap()
                    .rect;
                assert!(
                    l >= x && t >= y && l + r <= x + w + 1. && t + b <= y + h + 1. && r > 15.,
                    "{width} {id} [{l} {t} {r} {b}] outside [{x} {y} {w} {h}]"
                );
            }
            capture(&mut rt, "Mix");
            click(&mut rt, "dj-mix-settings");
            assert!(next().is_none());
            assert!(rt.find("dj-config").is_none());
            if demo.is_none() {
                click(&mut rt, "loop-0");
                assert!(matches!(
                    next(),
                    Some(RoomCommand::StudioAudio {
                        command: Audio::LoopDeck {
                            deck: DeckId::A,
                            enabled: true
                        }
                    })
                ));
                click(&mut rt, "music-mute");
                assert!(matches!(
                    next(),
                    Some(RoomCommand::StudioAudio {
                        command: Audio::MuteMusic { .. }
                    })
                ));
            }
        }
        Ok(())
    }

    #[test]
    fn hidden_assistant_reclaims_space_and_keeps_history_and_unsent_text() {
        let mut project = crate::model::RoomProject::demo();
        project.remember_scene_set();
        let ws = &mut project.workspace;
        ws.apply(WorkspaceCommand::Visibility {
            panel: PanelId::Assistant,
            visible: false,
        })
        .unwrap();
        let (_root, mut rt, command) = runtime(project, vec![]);
        rt.state
            .chat
            .history
            .push(("assistant".into(), "Earlier reply".into()));
        settle(&mut rt);
        assert!(rt.find("assistant-quick").is_none());
        assert!(rt.find("assistant-input").is_none());
        assert!(rt.find("studio-chat-bar").is_none());
        rt.state.chat.input = TextEdit::new("What shot should follow?");
        for (hidden, collapsed, maximized) in [
            (false, false, false),
            (true, false, false),
            (false, true, false),
            (false, false, true),
        ] {
            let ws = &mut rt.state.live.as_mut().unwrap().snapshot.project.workspace;
            ws.apply(WorkspaceCommand::Move {
                panel: PanelId::Assistant,
                edge: Edge::Right,
            })
            .unwrap();
            let dock = ws.docks.get_mut(&Edge::Right).unwrap();
            dock.hidden = hidden;
            dock.collapsed = collapsed;
            ws.layout.maximized = maximized;
            settle(&mut rt);
            let quick = hidden || collapsed || maximized;
            assert!(rt.find("assistant-quick").is_none());
            assert_eq!(rt.find("assistant-input").is_some(), !quick);
            assert_eq!(rt.state.chat.input.text, "What shot should follow?");
            assert_eq!(rt.state.chat.history.len(), 1);
            assert!(!rt.state.chat.busy());
            assert!(command().is_none());
        }
    }

    #[test]
    fn change_panel_views_from_the_dock_and_center_without_program_commands() {
        use crate::workspace::{HeaderMode, PanelView};
        let mut project = crate::model::RoomProject::demo();
        project.remember_scene_set();
        let saved = crate::clips::Saved {
            id: 1_797_370_969_087,
            name: "Open road".into(),
            error: None,
            files: vec![crate::clips::File {
                path: "road.mp4".into(),
                output: crate::clips::Output::Landscape,
                duration_ms: 14_200,
            }],
        };
        let (_root, mut rt, command) = runtime(project, vec![saved]);
        let click = |rt: &mut rune::Runtime<Studio>, key: &str| {
            let (x, y) = rt.find(key).unwrap_or_else(|| panic!("Missing {key}"));
            assert!((0. ..1320.).contains(&x) && (0. ..810.).contains(&y));
            rt.pointer_move(x, y);
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            settle(rt);
            while let Some(c) = command() {
                let RoomCommand::Workspace { command } = c else {
                    panic!("Unexpected program action")
                };
                rt.state
                    .live
                    .as_mut()
                    .unwrap()
                    .snapshot
                    .project
                    .workspace
                    .apply(command)
                    .unwrap();
            }
            settle(rt);
        };
        for id in PanelId::ALL {
            let ws = &mut rt.state.live.as_mut().unwrap().snapshot.project.workspace;
            *ws = Default::default();
            let edge = if id == PanelId::Timeline {
                Edge::Bottom
            } else {
                Edge::Right
            };
            ws.apply(WorkspaceCommand::Move { panel: id, edge })
                .unwrap();
            rt.state.editing_docks = true;
            settle(&mut rt);
            click(&mut rt, &format!("move-{}", id.key()));
            click(&mut rt, "panel-view-compact");
            assert!(rt.state.compact_view(id), "{id:?}");
            click(&mut rt, "panel-header-hidden");
            assert_eq!(
                rt.state
                    .live
                    .as_ref()
                    .unwrap()
                    .snapshot
                    .project
                    .workspace
                    .panels[&id]
                    .header,
                HeaderMode::Hidden
            );
            assert!(rt.state.compact_view(id));
            click(&mut rt, "close-picker");
            rt.state.editing_docks = false;
            settle(&mut rt);
            if id == PanelId::Clips {
                assert!(rt.find("clip-preview").is_none());
                assert!(rt.find("clip-select-1797370969087-0").is_some());
                assert!(rt.find("clips-append").is_some());
            }
            if id == PanelId::Timeline {
                continue;
            }
            let ws = &mut rt.state.live.as_mut().unwrap().snapshot.project.workspace;
            ws.apply(WorkspaceCommand::PlaceCenter {
                panel: id,
                index: None,
            })
            .unwrap();
            settle(&mut rt);
            rt.state.editing_docks = true;
            settle(&mut rt);
            click(&mut rt, &format!("move-{}", id.key()));
            if id == PanelId::Clips {
                click(&mut rt, "panel-view-gallery");
                assert_eq!(rt.state.panel_view(id), PanelView::Gallery);
                click(&mut rt, "close-picker");
                rt.state.editing_docks = false;
                settle(&mut rt);
                assert!(rt.find("clip-thumb-1797370969087-0").is_some());
                rt.state.editing_docks = true;
                settle(&mut rt);
                click(&mut rt, "move-clips");
            }
            click(&mut rt, "panel-view-auto");
            assert_eq!(rt.state.panel_view(id), PanelView::Auto);
            click(&mut rt, "close-picker");
            rt.state.editing_docks = false;
            settle(&mut rt);
            if id == PanelId::Clips {
                assert!(rt.find("clip-preview").is_some());
                assert!(rt.find("clip-thumb-1797370969087-0").is_none());
            }
        }
    }

    #[test]
    fn redocking_the_three_tools_keeps_the_composer_and_program() {
        let mut project = crate::model::RoomProject::demo();
        project.remember_scene_set();
        let (root, mut rt, command) = runtime(project, vec![]);
        let captures = std::env::var_os("PRODUCER_INSPECTOR_TEST_PNG_DIR").map(PathBuf::from);
        if let Some(dir) = &captures {
            std::fs::create_dir_all(dir).unwrap();
            rune::render::cpu_boot::attach_text(&mut rt.text.atlas);
        }
        rt.state.chat.input = TextEdit::new("Draft the next segment".to_owned());
        for [center, rail, shelf] in [
            [PanelId::People, PanelId::Clips, PanelId::Assistant],
            [PanelId::Clips, PanelId::Assistant, PanelId::People],
            [PanelId::Assistant, PanelId::People, PanelId::Clips],
        ] {
            let ws = &mut rt.state.live.as_mut().unwrap().snapshot.project.workspace;
            for p in ws.panels.values_mut() {
                p.visible = false;
            }
            for dock in ws.docks.values_mut() {
                dock.active = None;
                dock.collapsed = false;
            }
            ws.layout = Default::default();
            ws.apply(WorkspaceCommand::Move {
                panel: PanelId::Monitor,
                edge: Edge::Left,
            })
            .unwrap();
            ws.apply(WorkspaceCommand::PlaceCenter {
                panel: center,
                index: None,
            })
            .unwrap();
            ws.apply(WorkspaceCommand::Move {
                panel: rail,
                edge: Edge::Right,
            })
            .unwrap();
            ws.apply(WorkspaceCommand::Move {
                panel: shelf,
                edge: Edge::Bottom,
            })
            .unwrap();
            ws.docks.get_mut(&Edge::Bottom).unwrap().size = 186.;
            ws.validate().unwrap();
            settle(&mut rt);
            for key in [
                "people-panel",
                "clips-desk",
                "assistant-header",
                "assistant-input",
            ] {
                let (x, y) = rt
                    .find(key)
                    .unwrap_or_else(|| panic!("Missing {key} with {center:?} centered"));
                assert!(
                    (0.0..1320.).contains(&x) && (0.0..810.).contains(&y),
                    "{key}: {x} {y}"
                );
            }
            if let Some(dir) = &captures {
                test_capture::capture(
                    &mut rt,
                    1320,
                    810,
                    &dir.join(format!("desk-{}.png", center.key())),
                );
            }
            assert_eq!(rt.state.chat.input.text, "Draft the next segment");
            assert!(command().is_none());
        }
        drop(rt);
        drop(root);
    }

    // The optional private fixture is never checked in. Load only its documents,
    // with a throwaway handle and a disconnected command queue.
    #[test]
    #[ignore = "requires a local Production Desk fixture"]
    fn validate_local_production_desk() {
        let dir = PathBuf::from(std::env::var_os("PRODUCER_TEST_DESK").unwrap());
        let project: crate::model::RoomProject =
            serde_json::from_slice(&std::fs::read(dir.join("room.json")).unwrap()).unwrap();
        assert!(super::enabled(&project));
        let recent: Vec<crate::clips::Saved> =
            serde_json::from_slice(&std::fs::read(dir.join("clip-library.json")).unwrap()).unwrap();
        for id in project.ordered_scenes() {
            let mut copy = project.clone();
            copy.select_scene(&id).unwrap();
            copy.live_set().unwrap().compile().unwrap();
        }
        let ids = project
            .workspace
            .desk_tabs()
            .map(|(id, _, _)| id)
            .collect::<Vec<_>>();
        // The operator may already have taken the road or guest shot.
        let from = project.active_scene.clone();
        let draft = if from == "route" {
            "assistant-draft-host"
        } else {
            "assistant-draft-route"
        };
        let (speaker, solo) = if from == "guest" {
            ("host", "people-take-host")
        } else {
            ("guest", "people-take-guest")
        };
        let second = &recent[1];
        let pick = format!("clip-select-{}-0", second.id);
        let expected = second.files[0].path.clone();
        let (root, mut rt, command) = runtime(project, recent);
        rt.state.nle.attach(root.path());
        let click = |rt: &mut rune::Runtime<Studio>, key: &str| {
            let (x, y) = rt.find(key).unwrap_or_else(|| panic!("Missing {key}"));
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            settle(rt);
        };
        for id in ids {
            let ws = &mut rt.state.live.as_mut().unwrap().snapshot.project.workspace;
            ws.apply_studio(WorkspaceCommand::SelectDesk { id })
                .unwrap();
            ws.validate().unwrap();
            settle(&mut rt);
            for key in [
                solo,
                "clips-desk",
                draft,
                "assistant-input",
                "assistant-attach",
                "send-turn",
            ] {
                assert!(rt.find(key).is_some(), "Missing {key} on desk {id}");
            }
            if id == 0 {
                click(&mut rt, &pick);
                click(&mut rt, "clip-trim");
                click(&mut rt, "clip-in");
            }
            click(&mut rt, draft);
            click(&mut rt, "review-edits");
            assert!(rt.find("apply-proposal").is_some());
            let (x, y) = rt
                .find("assistant-input")
                .expect("Chat while reviewing a shot");
            assert!((0.0..1320.).contains(&x) && (0.0..810.).contains(&y));
            click(&mut rt, "assistant-close-review");
            assert!(command().is_none());
        }
        // Selection and In point survive three layout switches and scene reviews.
        click(&mut rt, "clips-append");
        let start = Instant::now();
        while rt.state.nle.edit.clips.is_empty() {
            rt.state.nle.pump_import();
            panels::clips::poll(&mut rt.state);
            assert!(
                start.elapsed() < Duration::from_secs(12),
                "Import failed: {}",
                rt.state.nle.status
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        let edit = &rt.state.nle.edit;
        assert_eq!(edit.clips.len(), 1);
        let clip = &edit.clips[0];
        let asset = rt.state.nle.clip_asset(&expected).unwrap();
        assert_eq!(clip.asset, asset.id);
        assert!(clip.source_in > 0);
        assert_eq!(clip.source_in + clip.duration, asset.frames);
        assert!(command().is_none());
        click(&mut rt, solo);
        assert!(
            matches!(command(),Some(RoomCommand::SceneTake{from:origin,id,..}) if origin==from && id==speaker)
        );
        assert!(command().is_none());
    }
}
