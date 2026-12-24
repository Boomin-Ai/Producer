//! Optional local Dev proof. Use the same handle, native surfaces and Rune
//! workspace as the window. Never send a command or save the preview layouts.
use super::*;
use crate::workspace::MonitorTarget;
use rune::render::{Gpu, Offscreen, Renderer, OFFSCREEN_FORMAT};

pub(super) fn capture(live: Live) -> Live {
    if std::env::var_os("PRODUCER_DEV_PANEL_DEMO").is_none()
        || std::env::var_os("PRODUCER_NO_AUTO_CAPTURE").is_none()
    {
        return live;
    }
    let Some(path) = std::env::var_os("PRODUCER_DEV_PANEL_PROOF").map(PathBuf::from)
        else { return live };
    if std::fs::remove_file(path.join("render.once")).is_err() {
        return live;
    }
    if live.snapshot.project.room=="aic-scrub-probe"
        && std::fs::remove_file(path.join("scrub.once")).is_ok() {
        let result=engine::show_preview::verify_scrub(&live.handle);
        let _=std::fs::write(path.join("result.txt"),format!("{result:?}"));
        return live;
    }
    if live.snapshot.project.room=="aic-follow-probe"
        && std::fs::remove_file(path.join("follow.once")).is_ok() {
        let result=crate::nle::show_run::verify_follow(&live.handle);
        let _=std::fs::write(path.join("result.txt"),format!("{result:?}"));
        return live;
    }
    if std::fs::remove_file(path.join("show.once")).is_ok() {
        let result = engine::show_preview::verify_run(&live.handle, &path);
        let _ = std::fs::write(path.join("result.txt"), format!("{result:?}"));
        return live;
    }
    let mut s = Studio::new(live.handle.root.clone());
    s.page = Page::Studio;
    // The headless path bypasses Studio::setup. Load filmstrips on the
    // same background threads as the native window.
    timeline::setup(Arc::new(|| {}));
    s.set_library.setup(Arc::new(|| {}));
    s.monitor_routes.sync_project(&live.snapshot.project, &live.handle.monitor_taps);
    if rehearsal::active_live(&live) {
        s.nle.attach(&live.handle.root);
    }
    s.live = Some(live);
    let mut rt = rune::Runtime::new(s, view, (1480., 880.), rune::Env::new(true, 1.));
    let result = render(&mut rt, &path);
    let _ = std::fs::write(path.join("result.txt"), format!("{result:?}"));
    let mut live = rt.state.live.take().unwrap();
    live.snapshot = live.handle.snapshot();
    live
}

fn render(rt: &mut rune::Runtime<Studio>, path: &std::path::Path) -> anyhow::Result<()> {
    if std::fs::remove_file(path.join("monitor.once")).is_ok() {
        let result = monitor::verify_monitor_history();
        std::fs::write(path.join("Monitor.txt"), format!("{result:?}"))?;
    }
    let gpu = Gpu::headless();
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let target = Offscreen::new(&gpu.device, 1480, 880);
    let live = rt.state.live.as_ref().unwrap();
    let broadcast = rehearsal::broadcast(&rt.state);
    let ids = live.snapshot.project.source_stack();
    let start = Instant::now();
    let mut ready = Vec::new();
    while start.elapsed() < Duration::from_secs(6) {
        ready = ids.iter().map(|id| {
            monitor::surface(live, &MonitorTarget::Source(id.clone()), 0).is_some()
        }).collect();
        if ready.iter().all(|&r| r) && live.surfaces[0].latest().is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    let mut routes = engine::monitor_taps::Routes::default();
    live.handle.monitor_taps.read_into(&mut routes);
    let feeds = routes.feeds.values().map(|t| (t.input.is_some(),t.surface.latest().is_some(),
        t.thumbnail_only,t.surface.last_error())).collect::<Vec<_>>();
    std::fs::write(path.join("feeds.txt"), format!("Input, picture, thumbnail only, error: {feeds:?}"))?;
    let desks = live.snapshot.project.workspace.desk_tabs().map(|(id, _, _)| id).collect::<Vec<_>>();
    // The four review grids exist solely in the proof snapshot. They must
    // never become extra desk tabs or overwrite an operator's active layout.
    let mut shots: Vec<_> = desks.into_iter().map(|id|(format!("Studio-{id}"),Some(id),None)).collect();
    if broadcast && std::fs::remove_file(path.join("panels.once")).is_ok() {
        use crate::workspace::PanelId::*;
        use crate::workspace::PanelView::*;
        for (name, grid) in [
            ("Inputs", [(Sources,Tiles),(Scenes,Gallery),(People,Stage),(Mixer,Meters)]),
            ("Operator", [(Controls,Director),(QuickControls,Expanded),(Sound,Expanded),(Dj,Player)]),
            ("Editing", [(Assets,Filmstrip),(Monitor,Auto),(Timeline,Waveform),(Inspector,Focus)]),
            ("Delivery", [(Clips,Auto),(Publish,Expanded),(Network,Directory),(Assistant,Auto)]),
        ] {
            shots.push((name.to_owned(),None,Some(grid)));
        }
    }
    for (name, desk, grid) in shots {
        let id = desk.unwrap_or(u32::MAX);
        let l = rt.state.live.as_mut().unwrap();
        l.snapshot = l.handle.snapshot();
        let ws = &mut l.snapshot.project.workspace;
        if let Some(grid) = grid {
            ws.layout.set_grid(crate::workspace::CenterGrid::default());
            for p in ws.panels.values_mut() { p.visible = false; }
            for (panel, view) in grid {
                ws.apply(WorkspaceCommand::PlaceCenter { panel, index: None })?;
                ws.apply(WorkspaceCommand::SetPanelView { panel, view })?;
            }
            ws.validate()?;
            if ws.centered(PanelId::Dj) { rehearsal::prepare_decks(l); }
        } else {
            ws.apply_studio(WorkspaceCommand::SelectDesk { id })?;
        }
        rt.state.monitor_routes.sync_project(&l.snapshot.project, &l.handle.monitor_taps);
        let rehearsal = rehearsal::active_live(l);
        if rehearsal {
            l.clip_view = l.handle.media.lock().unwrap().as_ref().and_then(|m| m.clips.try_view());
        }
        if grid.is_some() {
            let edit = l.snapshot.project.workspace.centered(PanelId::Inspector);
            rt.state.nle.monitor(edit);
            if edit { rt.state.nle.selected = rt.state.nle.edit.clips.first().map(|clip| clip.id.clone()); }
        } else if l.snapshot.project.workspace.panel_mounted(PanelId::Inspector) {
            source_tools::inspect_source(&mut rt.state, "camera");
        }
        rt.invalidate();
        rt.frame(0.);
        // Allow the same asynchronous poster decoder used by the window to finish.
        for step in 0..120 {
            std::thread::sleep(Duration::from_millis(45));
            if rt.state.set_library.poll() { rt.invalidate(); }
            if rehearsal {
                let l = rt.state.live.as_ref().unwrap();
                rt.state.nle.tick(l.handle.clone(), &l.snapshot);
                panels::clips::poll(&mut rt.state);
                if broadcast && super::publish::poll(&mut rt.state) { rt.invalidate(); }
            }
            if broadcast && step % 5 == 0 { rt.invalidate(); }
            rt.frame(0.045);
            let ready = !rehearsal || (panels::clips::posters_ready(&rt.state)
                && timeline::posters_ready(&rt.state));
            if step >= (if broadcast && id == 0 { 90 } else if broadcast { 36 } else { 5 }) && ready {
                break;
            }
        }
        if broadcast && name == "Editing" {
            anyhow::ensure!(timeline::posters_ready(&rt.state), "Timeline filmstrips are still loading");
        }
        let l = rt.state.live.as_mut().unwrap();
        if let Some(media) = l.handle.media.lock().unwrap().as_ref() {
            l.performance.update([3,4].map(|i|media.counts[i].load(Ordering::Relaxed)));
        }
        rt.invalidate();
        rt.frame(0.);
        rt.settle_all();
        rt.frame(0.04);
        renderer.render_runtime_to_offscreen(&gpu.device, &gpu.queue, &target, rt);
        let pixels = target.read(&gpu.device);
        rune::render::write_png(&path.join(format!("{name}.png")),1480,880,&pixels)?;
        // Show where the replay display choices live. Edit only the proof snapshot.
        if rehearsal && !broadcast && id == 0 {
            let ws = &rt.state.live.as_ref().unwrap().snapshot.project.workspace;
            if ws.visible(PanelId::Clips) {
                let placement = if ws.centered(PanelId::Clips) { panels::PanelTarget::Center }
                    else { panels::PanelTarget::Dock(ws.panels[&PanelId::Clips].edge) };
                rt.state.editing_docks = true;
                rt.state.moving_panel = Some(PanelId::Clips);
                rt.state.panel_menu = Some(placement);
                rt.invalidate();
                rt.frame(0.);
                rt.settle_all();
                rt.frame(0.04);
                anyhow::ensure!(rt.find("panel-view-gallery").is_some(), "Missing Clips view choices");
                renderer.render_runtime_to_offscreen(&gpu.device, &gpu.queue, &target, rt);
                rune::render::write_png(&path.join("Settings.png"),1480,880,&target.read(&gpu.device))?;
                rt.state.editing_docks = false;
                rt.state.moving_panel = None;
                rt.state.panel_menu = None;
            }
        }
        // Render the undocked variant against a snapshot. Never change the saved desk.
        if rehearsal && !broadcast && id == 0 {
            let ws = &mut rt.state.live.as_mut().unwrap().snapshot.project.workspace;
            ws.apply(WorkspaceCommand::Visibility { panel: PanelId::Assistant, visible: false })?;
            rt.invalidate();
            rt.frame(0.);
            rt.settle_all();
            rt.frame(0.04);
            anyhow::ensure!(rt.find("assistant-quick").is_none(), "Unexpected studio chat");
            renderer.render_runtime_to_offscreen(&gpu.device, &gpu.queue, &target, rt);
            rune::render::write_png(&path.join("Panel-hidden.png"),1480,880,&target.read(&gpu.device))?;
        }
    }
    anyhow::ensure!(ready.iter().all(|&r| r), "Missing input pictures: {feeds:?}");
    Ok(())
}
