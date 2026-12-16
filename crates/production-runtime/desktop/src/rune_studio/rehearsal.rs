//! The offline demo uses local video inputs and existing studio commands.
//! Never present sample participants as connected people in a real room.
use super::{Live, Studio};
use crate::model::RoomProject;

pub(super) fn enabled(project: &RoomProject) -> bool {
    cfg!(debug_assertions)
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

    #[test]
    fn hidden_assistant_keeps_one_chat_field_history_and_unsent_text() {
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
        let click = |rt: &mut rune::Runtime<Studio>, key: &str| {
            let (x, y) = rt.find(key).unwrap_or_else(|| panic!("Missing {key}"));
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            settle(rt);
        };
        let (x, y) = rt.find("assistant-quick").unwrap();
        assert!(
            (0.0..1320.).contains(&x) && (746.0..784.).contains(&y),
            "Quick chat at {x} {y}"
        );
        assert!(rt.find("assistant-input").is_none());
        click(&mut rt, "assistant-quick");
        rt.paste("What shot should follow?");
        settle(&mut rt);
        click(&mut rt, "assistant-open");
        assert!(rt.find("assistant-quick").is_none());
        for key in [
            "assistant-message-0",
            "assistant-input",
            "assistant-attach",
            "send-turn",
        ] {
            let (x, y) = rt.find(key).unwrap_or_else(|| panic!("Missing {key}"));
            assert!((0.0..1320.).contains(&x) && (0.0..810.).contains(&y));
        }
        click(&mut rt, "close-chat");
        assert!(rt.find("assistant-quick").is_some());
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
            assert_eq!(rt.find("assistant-quick").is_some(), quick);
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
