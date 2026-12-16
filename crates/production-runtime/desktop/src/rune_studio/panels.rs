use super::*;
mod room;
use super::panel_frame as frame;
pub(super) mod clips;
pub(super) mod scenes;
pub(super) use scenes::SceneUi;
mod desks;
mod viewer;
pub(super) mod sources;
pub(super) use sources::SourceDrag;
mod auxiliary;
pub(super) use desks::DeskUi;
use crate::workspace::DockControl;
use crate::platform::ScreenCaptureTarget;
use crate::studio_audio::{Bus, Command as Audio, DeckId, Kind};
pub(super) fn glyph(name: &str, size: f32, c: u32) -> El {
    rune::icon(super::glyphs::glyph(name), size).color(color(c))
}
pub(super) fn tool(id: &str, g: &str, label: &str, on: bool, act: impl Fn(&mut Studio) + 'static) -> El {
    let tint = if g == "record" {
        0xff5e69
    } else if on {
        TEXT
    } else {
        theme::TOOL_ICON
    };
    el().key(id.to_string())
        .role("button")
        .label(label.to_string())
        .help(label.to_string())
        .focusable(true)
        .size(33., 32.)
        .radius(8.)
        .center()
        .fill(if on { color(theme::TOOL_SELECTED) } else { Color::TRANSPARENT })
        .hover_fill(color(if on { theme::SELECTED_HOVER } else { 0x21303c }))
        .press_fill(color(theme::ROW)).focus_ring(2., 2., color(theme::SLIDER_VALUE))
        .child(glyph(g, 17., tint))
        .on_press(act)
}
pub(super) fn send_tool(id: &str, g: &str, label: &str, on: bool, c: RoomCommand) -> El {
    tool(id, g, label, on, move |s| s.send(c.clone()))
}
pub(super) fn copy_link(s: &mut Studio, kind: crate::room_share::LinkKind, panel: Option<PanelId>, anchor: &str) {
    let Some(live) = &s.live else { return };
    if matches!(kind, crate::room_share::LinkKind::Audience) && !super::people::audience_live(s) {
        return;
    }
    let guest = matches!(kind, crate::room_share::LinkKind::Guest);
    if guest && s.people.busy() {
        return;
    }
    if guest && live.snapshot.producer_rtc["linkReady"] == true {
        let handle = live.handle.clone();
        s.people.copy_invitation(move || {
            let reply = handle.request(RoomCommand::RtcLink)?;
            let link = reply["link"].as_str().ok_or_else(|| {
                anyhow::anyhow!("{}", reply["error"].as_str().unwrap_or("Guest link expired"))
            })?;
            crate::room_share::copy_url(&crate::rtc_signaling::browser_invitation(link)?)?;
            Ok("Guest invitation copied".into())
        });
        return;
    }
    if guest && super::people::start_direct_invitation(s) {
        return;
    }
    let live = s.live.as_ref().unwrap();
    let binding = live.handle.root.join("boomin/room-binding.json");
    let legacy = std::fs::read(binding).ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .is_some_and(|v| v["nativeAccount"] != true);
    if !legacy && s.settings.account.is_none() {
        s.pending_link = Some((kind, panel, anchor.into()));
        s.activity = false;
        return;
    }
    #[cfg(debug_assertions)]
    let registration = (s.base.clone(), live.snapshot.project.room.clone(),
        live.snapshot.project.production.title.clone());
    let show = (matches!(kind, crate::room_share::LinkKind::Room) && live.snapshot.program_kind == "show")
        .then(|| live.snapshot.program_segment.as_ref().map(|(show, _)| show.clone())).flatten();
    let copy = move |root: &std::path::Path| {
        if let Some(show) = &show {
            let url = crate::room_share::show_link(root, show)?;
            crate::room_share::copy_url(&url)?;
            return Ok("Show link copied".into());
        }
        #[cfg(debug_assertions)]
        crate::boomin_account::link_dev_room(&registration.0, root, &registration.1, &registration.2)?;
        let url = crate::room_share::link(root, kind)?;
        crate::room_share::copy_url(&url)?;
        Ok(kind.copied().into())
    };
    if guest {
        let root = live.handle.root.clone();
        s.people.copy_invitation(move || copy(&root));
    } else {
        s.room_task(copy);
    }
}
// Both recording entry points dispatch the same command and follow the engine's recording state.
fn record_button(key: &str, recording: bool, compact: bool) -> El {
    let label = if recording { "Stop recording" } else { "Start recording" };
    let mark = el().size(14., 14.).radius(7.).center()
        .border(1.4, color(0xff6672)).child(el().size(6., 6.)
            .radius(if recording { 1. } else { 3. }).fill(color(0xff6672)));
    let mut control = row().key(key.to_owned()).role("button").label(label).help(label)
        .focusable(true).items_center().justify_center().h(28.).px(9.).gap(6.)
        .radius(14.).continuous_corners().fill(color(theme::TOOL_SELECTED))
        .hover_fill(color(theme::SELECTED_HOVER)).press_fill(color(theme::ROW))
        .focus_ring(2., 2., color(theme::SLIDER_VALUE)).child(mark);
    if !compact {
        control = control.child(title(if recording { "Stop" } else { "Record" }, 12., 550., TEXT));
    }
    control.on_press(move |s: &mut Studio| s.send(RoomCommand::Record { enabled: !recording }))
}

fn broadcast_button(streaming: bool) -> El {
    let label = if streaming { "Live" } else { "Go live" };
    let mut control = row().key("broadcast").role("button").focusable(true)
        .label(if streaming { "Manage live broadcast" } else { "Go live" })
        .help("Broadcast controls").items_center().justify_center().px(11.).gap(5.).h(28.)
        .radius(14.).continuous_corners().fill(color(TEXT))
        .hover_fill(color(0xffffff)).press_fill(color(MUTED))
        .focus_ring(2., 2., color(theme::SLIDER_VALUE));
    if streaming {
        control = control.child(el().size(6., 6.).radius(3.).fill(color(0xc23542)));
    }
    control.child(title(label, 12., 650., BG)).on_press(|s| super::channels::Channels::open(s, false))
}

pub(super) fn toolbar_dropdown(key: &'static str, anchor: &'static str, align: rune::Align, width: f32) -> El {
    let gap = if anchor == "activity-trigger" { 8. } else { 6. };
    theme::overlay_surface(col()).key(key).anchored_fit(anchor, rune::Side::Bottom, align, gap)
        .focus_return(anchor).w(width).radius(10.).continuous_corners()
        .transition(rune::Transition::offset(0., -7.))
}
pub(super) fn panel_visible(s:&Studio, ws:&crate::workspace::Workspace, area:crate::workspace::DockRect, id: PanelId) -> bool {
    if ws.layout.maximized || !ws.visible(id) {return false;}
    if ws.centered(id) {
        let grid=ws.center_grid();
        let compact=grid.len()>1 && grid.geometry(area).0.iter().any(|(_,r)|r.w<194.||r.h<122.);
        if !compact {return true;}
        return s.desk_ui.center_focus.filter(|p|grid.index(*p).is_some())
            .or_else(||grid.ids().find(|p|*p==PanelId::Monitor))
            .or_else(||grid.ids().next()) == Some(id);
    }
    let edge=ws.panels[&id].edge;
    let dock=&ws.docks[&edge];
    if dock.hidden || dock.collapsed {return false;}
    let ids=ws.at(edge);
    !ws.layout.tabbed[edge as usize] || dock.active.filter(|p|ids.contains(p)).or_else(||ids.first().copied())==Some(id)
}

pub(super) fn desktop_bounds(s:&Studio, ws:&crate::workspace::Workspace, w:f32, h:f32)
    -> (crate::workspace::RoomBounds, bool, f32) {
    let mut bounds = ws.bounds(w, h, s.editing_docks);
    let assistant = &ws.panels[&PanelId::Assistant];
    let assistant_dock = &ws.docks[&assistant.edge];
    // Collapsed horizontal docks already have their own quick composer.
    let inline = !ws.layout.maximized && !ws.centered(PanelId::Assistant)
        && assistant.visible && !assistant.edge.side() && !assistant_dock.hidden && assistant_dock.collapsed;
    let quick_chat = !s.editing_docks && !inline
        && !panel_visible(s, ws, bounds.center, PanelId::Assistant);
    let studio_height = if quick_chat { h - 38. } else { h };
    if quick_chat { bounds = ws.bounds(w, studio_height, false); }
    (bounds, quick_chat, studio_height)
}

pub(super) fn workspace(s: &Studio, w: f32, h: f32) -> El {
    let l = s.live.as_ref().unwrap();
    let snap = &l.snapshot;
    let p = &snap.project;
    let mut ws = p.workspace.clone();
    if let Some((command, _)) = &s.pending_resize { let _ = ws.apply(command.clone()); }
    if let Some(c) = &s.resize {
        let _ = ws.apply(c.clone());
    }
    let (bounds, quick_chat, studio_height) = desktop_bounds(s, &ws, w, h);
    let layout = ws.layout;
    let maximized = layout.maximized && !s.editing_docks;
    let streaming = l.broadcast_view.0.active;
    let narrow_toolbar = w < if s.editing_docks { 940. } else { 740. };
    let room_title = p.production.title.as_str();
    let notice = if !s.error.is_empty() { Some(s.error.as_str()) } else { snap.error.as_deref() };
    let chrome = row()
        .key("studio-titlebar").w_full().fill(color(PANEL))
        .h(47.)
        .px(10.)
        .gap(if narrow_toolbar { 1. } else { 4. })
        .items_center()
        .child(el().w(if cfg!(target_os = "macos") { 64. } else { 0. }).h_full().window_drag())
        .child(tool("studios", "back", "Back to Studios", false, |s| {
            s.page = Page::Studios;
            s.desk_ui=Default::default();
        }).size(28.,28.))
        .child(desks::tabs(s,&ws,w))
        .child(if s.editing_docks {
            tool("panels-menu", "panels", "Add or hide panels", false, |s| {
                s.studio_panels = !s.studio_panels;
                s.panel_menu = None;
                s.moving_panel = None;
            })
        } else { el().size(0., 0.) })
        .child(if s.editing_docks {
            button("layout-theme", "Desk theme", false, super::settings::open_theme)
        } else { el().size(0., 0.) })
        .child(tool("studio-settings","settings","Studio settings",s.studio_settings.is_some(),super::settings::open_studio).size(28.,28.))
        .child(row().key("titlebar-drag-space").grow(1.).shrink().h_full().items_center()
            .justify_center().window_drag()
            .child(title(room_title, 14., 600., TEXT).shrink().help_when_truncated(room_title)))
        .child(tool("studio-browser", "browser", "Studio browser", s.browser_visible, |s| {
            if let Some(live) = &s.live { if cfg!(windows) && live.handle.monkey.browser_visible() {
                    unsafe { crate::monkey::nr_browser_collapse(); }
                } else { live.handle.monkey.open_browser(false); } }
        }))
        .child(tool("studio-invite", "profile", "Invite a guest", false, |s| {
            copy_link(s, crate::room_share::LinkKind::Guest, None, "studio-invite");
        }).disabled(s.people.busy()))
        .child(super::channels::indicators(s, w))
        .child(tool("channels", "channels", "Open channels", false, |s| {
            super::channels::Channels::open(s, true)
        }))
        .child(el().w(1.).h(18.).fill(color(0x263443)))
        .child(record_button("record", snap.recording, narrow_toolbar))
        .child(broadcast_button(streaming));
    // The host window also serves the translucent out-of-room sidebar. Paint this
    // entire room before laying out docks, including resize handles and unoccupied seams.
    let shell = col().key("studio-shell").w_full().h_full().fill(color(BG));
    let mut body = col().key("studio-dock-area").absolute(0., 48.)
        .w_full().h((studio_height - 74.).max(0.)).clip_rounded(0.).instant_changes();
    for edge in Edge::ALL {
        let rect = bounds.docks[edge as usize];
        if rect.w <= 0. || rect.h <= 0. { continue; }
        body = body.child(dock(s, edge, rect.w, rect.length(edge), &ws, [w, h], rect.h)
            .key(format!("studio-dock-{}", edge.key()))
            .absolute(rect.x, rect.y - 48.).size(rect.w, rect.h).clip_rounded(0.));
        if !s.editing_docks {
            let line = rect.divider(edge, 1.);
            body = body.child(el().key(format!("dock-divider-{}", edge.key()))
                .absolute(line.x, line.y - 48.).size(line.w, line.h).fill(color(theme::SEAM)));
        }
    }
    let expanded = s.studio_settings == Some(super::settings::StudioSheet::Preferences);
    body = room::center(body, s, &ws, bounds.center, [w,h]);
    let mode = if cfg!(debug_assertions) { "Native Dev" } else { "Producer" };
    let fps = l.performance.fps.map_or_else(|| "— fps".into(), |v| format!("{v:.0} fps"));
    let fps = if s.nle.private() { format!("Program {fps}") } else { fps };
    let cpu = l.performance.cpu.map_or_else(|| "CPU —".into(), |v| format!("CPU {v:.0}%"));
    let (health, ink) = super::channels::health(&l.broadcast_view.0);
    let seam = |y| el().absolute(0., y).w_full().h(1.).fill(color(theme::SEAM));
    let completed = shell.child(body).child(chrome.absolute(0., 0.))
        .child(seam(47.)).child(seam((h - 26.).max(0.))).child(
        theme::dock_surface(row()).key("studio-statusbar").absolute(0., (h - 25.).max(0.)).w_full()
            .h(25.)
            .px(10.)
            .items_center()
            .gap(10.)
            .child(desks::activity(s,w,notice))
            .child(if w>=940. {title(mode, 10., 600., MUTED)} else {el().size(0.,0.)})
            .child(if super::updates::available(s) {
                el().key("producer-update-live").size(26., 22.).center().role("button")
                    .label("Update available").help("Update available").focusable(true)
                    .radius(5.).hover_fill(color(theme::ROW))
                    .child(glyph("producer-update", 14., MINT)).on_press(super::updates::toggle)
            } else {
                el().size(0., 0.)
            })
            .child(title(if snap.recording { "Recording" } else { "Studio" }, 10., 550., if snap.recording { 0xff6672 } else { MUTED }))
            .child(el().grow(1.))
            .child(if s.nle.preparing_output() {
                row().items_center().gap(6.)
                    .child(title(if w < 640. { "Preparing…" } else { "Preparing timeline for output…" }, 11., 600., MINT))
                    .child(button("status-cancel-edit-output", "Cancel", false, |s| s.nle.cancel_output())
                        .h(20.).help("Cancel timeline output before switching Program"))
            } else {
                row().items_center().gap(10.)
                    .child(title(fps, 10., 550., TEXT).help("Measured program frames per second"))
                    .child(title(cpu, 10., 550., TEXT).help(format!("Process CPU, one core = 100% · Frame submission p99 {:.2} ms", snap.cpu_p99_ms)))
            })
            .child(el().grow(1.))
            .child(el().size(6.,6.).radius(3.).fill(color(ink)))
            .child(title(health, 10., 550., ink)),
    );
    let mut completed = completed;
    if quick_chat {
        let y = studio_height - 26.;
        completed = completed.child(seam(y)).child(
            theme::dock_surface(col()).key("studio-chat-bar")
                .absolute(0., y + 1.).w_full().h(37.).px(8.).justify_center()
                .child(super::chat::compact(s))
        );
    }
    if !s.editing_docks && !maximized {
        for edge in Edge::ALL {
            let size = bounds.extents[edge as usize];
            if size > 0. {
                let rect = bounds.docks[edge as usize];
                let handle = rect.divider(edge, 7.);
                let compact = !edge.side() && ws.at(edge).contains(&PanelId::Timeline);
                completed = completed.child(grip(edge, size, ws.docks[&edge].collapsed,
                    rect.length(edge), compact).absolute(handle.x, handle.y));
            }
        }
    }
    if s.source.is_none() && s.source_tools.popup && !panel_visible(s, &ws, bounds.center, PanelId::Inspector) {
        if let Some(hit) = super::source_tools::selected(s) {
            // Leave the opposite side of Program clickable, especially the
            // selected source's handles. This is deliberately non-modal.
            let width=(w-16.).clamp(160.,300.);
            let [x,_,width_fraction,_]=hit.current();
            let on_right=hit.target.output==1 ||
                (p.canvas.view!=CanvasView::Both && x+width_fraction*0.5>0.5);
            let left=if on_right {8.} else {(w-width-8.).max(0.)};
            let popover=theme::overlay_surface(col())
                .key("live-inspector-popout").role("group").label("Live source Inspector")
                .absolute(left,90.).size(width,(h-126.).clamp(100.,650.)).radius(9.).hit()
                .child(super::timeline::live_panel(s,&hit,width,true));
            completed = completed.child(popover);
        }
    }
    if expanded {
        let width = (w - 20.).clamp(120., 410.);
        // Leave the room title bar and the floating transport accessible on short windows.
        let height = (h - bounds.extents[Edge::Bottom as usize] - 132.).clamp(110., 390.);
        completed = completed.child(theme::overlay_surface(col()).key("expanded-quick-controller")
            .anchored_fit("studio-settings", rune::Side::Bottom, rune::Align::Start, 6.)
            .role("dialog").label("Studio settings").focus_return("studio-settings")
            .w(width).h(height).radius(12.).clip_rounded(12.)
            .continuous_corners()
            .child(super::settings::quick_settings(s, width - 2., height - 2.)));
    }
    if !s.editing_docks && !maximized {
        for edge in Edge::ALL {
            let dock = &ws.docks[&edge];
            if !ws.at(edge).is_empty() && (dock.hidden || (edge.side() && dock.collapsed)) {
                let restore = if edge.side() && dock.collapsed {
                    WorkspaceCommand::Collapse { edge, collapsed: false }
                } else {
                    WorkspaceCommand::HideDock { edge, hidden: false }
                };
                let [x, y, width, height] = bounds.restore(edge);
                completed = completed.child(
                    el().key(format!("reopen-dock-{}", edge.key()))
                        .instant_changes().transition_motion(rune::Anim::INSTANT, rune::Anim::INSTANT)
                        .role("button")
                        .label(format!("Open {} dock", edge.key()))
                        .help(format!("Open {} dock", edge.key()))
                        .focusable(true).focus_ring(2., 2., color(theme::SLIDER_VALUE))
                        .absolute(x, y)
                        .size(width, height)
                        .radius(5.)
                        .fill(color(0x0e1c27))
                        .center()
                        .child(
                            el().size(
                                if edge.side() { 3. } else { 32. },
                                if edge.side() { 32. } else { 3. },
                            )
                            .fill(color(0x64818f)),
                        )
                        .on_press(move |s: &mut Studio| s.commit_resize(restore.clone())),
                );
            }
        }
    }
    if let Some(ghost) = super::timeline::asset_overlay(s,w,h) { completed = completed.child(ghost); }
    let completed = if let Some((panel, [x, y])) = s.drag_tile {
        let hint = match panel_placement(&ws,panel,x,y,w,h) {
            Some(WorkspaceCommand::Place { edge, .. }) => format!("Move to {} dock",edge.key()),
            Some(WorkspaceCommand::PlaceCenter { .. }) if ws.centered(panel) => "Swap center panels".into(),
            Some(WorkspaceCommand::PlaceCenter { .. }) => "Move to center".into(),
            _ if panel==PanelId::Timeline => "Timeline needs a top or bottom dock".into(),
            _ if room::inside(bounds.center,x,y) => "Center is full · Move a panel out first".into(),
            _ => "Drag to a dock · Esc to cancel".into(),
        };
        completed.child(
            col()
                .key("dragged-panel")
                .absolute(
                    (x + 12.).min((w - 196.).max(0.)),
                    (y + 12.).min((h - 70.).max(0.)),
                )
                .w(190.)
                .padding(12.)
                .gap(4.)
                .radius(7.)
                .fill(color(PANEL))
                .border(1., color(MINT))
                .child(title(panel.label(), 14., 600., TEXT))
                .child(title(hint, 10., 500., MUTED)),
        )
    } else {
        completed
    };
    if let Some((_, panel, anchor)) = &s.pending_link {
        let side = panel.map_or(rune::Side::Bottom, |id| dock_popover_side(ws.panels[&id].edge));
        let mut dialog = col().key("boomin-connect").w(336.).radius(8.).fill(color(PANEL))
            .anchored_fit(anchor.clone(), side, rune::Align::Start, 6.)
            .max_h(h - 64.).padding(8.).gap(5.)
            .modal(true, |s: &mut Studio| s.pending_link = None)
            .child(super::settings::account(s).scroll(Default::default()));
        if !s.error.is_empty() {
            dialog = dialog.child(text(s.error.clone()).font(TextStyle::new(12., 500.)).color(color(TEXT)).wrap());
        }
        return completed.child(dialog.child(button("cancel-boomin-connect", "Close", false, |s| s.pending_link = None)));
    }
    if s.people_settings { return completed.child(super::people::popover(s,h)); }
    if s.activity {return completed.child(desks::feed(s,w,h,notice));}
    if let Some(which)=s.desk_ui.monitor_menu {return completed.child(viewer::popup(s,which,w,h));}
    if s.desk_ui.menu {return completed.child(desks::menu(s,&ws,h));}
    if s.editing_docks {
        if let Some(sheet) = dock_picker(s, &ws, [w, h], bounds) {
            return completed.child(sheet);
        }
    }
    if let Some(composer) = super::quick_controls::publish_popout(s, ws.panels[&PanelId::QuickControls].edge, w, h) {
        return completed.child(composer);
    }
    if let Some((source, owner, anchor)) = &s.source {
        let edge = ws.panels[owner].edge;
        let anchor = if *owner == PanelId::Controls
            && ws.docks[&edge].collapsed
            && s.compact_control.as_ref().is_some_and(|(_, section)| *section == DockControl::Sources)
        {
            DockControl::Sources.key()
        } else {
            anchor.as_str()
        };
        return completed.child(source_popout(s, source, edge, anchor, w, h));
    }
    if let Some(popover) = compact_set_popover(s, &ws, w, h) { return completed.child(popover); }
    if let Some(editor) = super::quick_controls::rail_editor(s, w, h) {
        return completed.child(editor);
    }
    if let Some(sheet) = super::channels::sheet(s, w) {
        completed.child(sheet)
    } else if let Some(panel) = super::people::compact_popout(s, &ws, w, h) {
        completed.child(panel)
    } else if let Some(panel) = super::chat::popout(s, quick_chat || ws.panels[&PanelId::Assistant].edge != Edge::Top, w, h) {
        completed.child(panel)
    } else {
        completed
    }
}
#[cfg(test)]
mod workbench_toolbar_tests {
    use super::*;

    #[test]
    fn side_dock_mixer_stacks_both_faders_within_a_narrow_panel() {
        for edge in [Edge::Left, Edge::Right] {
            let root = tempfile::tempdir().unwrap();
            let (handle, _commands, _) = engine::initial_room(root.path()).unwrap();
            let snapshot = handle.snapshot();
            let mut studio = Studio::new(root.path().into());
            studio.live = Some(Live {
                handle, snapshot, performance: StudioPerformance::new(0), clip_view: None,
                broadcast_view: Default::default(), surfaces: std::array::from_fn(|_| NativeSurface::new()),
                guest_thumbnail: NativeSurface::new(), worker: None, reviewing: Default::default(),
                previewing: Default::default(), guest_view: Default::default(), updated: Instant::now(),
            });
            studio.live.as_mut().unwrap().snapshot.project.workspace.panels.get_mut(&PanelId::Mixer).unwrap().edge = edge;
            let mut rt = rune::Runtime::new(studio, |s, _| {
                let edge = s.live.as_ref().unwrap().snapshot.project.workspace.panels[&PanelId::Mixer].edge;
                panel_body(s, PanelId::Mixer, edge, 150.)
            },
                (150., 340.), rune::Env::default());
            rt.frame(0.);
            let (movie_x, movie_y) = rt.find("gain-movie").unwrap();
            let (mic_x, mic_y) = rt.find("gain-microphone").unwrap();
            assert!((mic_x - movie_x).abs() < 1. && mic_y > movie_y + 26.);
            assert!(mic_x >= 48. && mic_x + 48. <= 150.);
        }
    }

    #[test]
    fn authored_text_apply_preserves_drafts_until_room_acknowledges() {
        use producer_production_contract::Value;
        let root = tempfile::tempdir().unwrap();
        let (handle, commands, _) = engine::initial_room(root.path()).unwrap();
        let snapshot = handle.snapshot();
        let mut studio = Studio::new(root.path().into());
        studio.live = Some(Live {
            handle, snapshot, performance: StudioPerformance::new(0), clip_view: None,
            broadcast_view: Default::default(), surfaces: std::array::from_fn(|_| NativeSurface::new()),
            guest_thumbnail: NativeSurface::new(), worker: None, reviewing: Default::default(),
            previewing: Default::default(), guest_view: Default::default(), updated: Instant::now(),
        });
        let key = "controller/desk/fields/topic";
        let mut rt = rune::Runtime::new(studio, |s, _| {
            let controller = serde_json::from_value(serde_json::json!({
                "fields":{"topic":{"label":"Topic","input":{"kind":"text","default":"Initial"}}},
                "sections":[{"id":"notes","label":"Notes","controls":["topic"]}]
            })).unwrap();
            authored_controls(s, "desk", &controller, None)
        }, (360.,200.), rune::Env::default());
        for (submitted, newer, ok) in [("First", None, true), ("Second", Some("Third"), true), ("Retry", None, false)] {
            rt.update(|s,_| { s.controller_edits.insert(key.into(), TextEdit::new(submitted)); });
            rt.invalidate();
            rt.frame(0.02);
            let (x,y) = rt.find(&format!("{key}/apply")).unwrap();
            rt.pointer_move(x,y);
            rt.pointer_down(x,y);
            rt.pointer_up(x,y);
            rt.frame(0.02);
            let command = commands.try_recv().unwrap_or_else(|e| panic!("Apply {submitted} at {x},{y}: {e}"));
            assert!(matches!(command.command, RoomCommand::ControllerValue { value: Value::Text(ref v), .. } if v == submitted));
            assert!(!poll_controller_text(&mut rt.state));
            assert_eq!(rt.state.controller_edits[key].text, submitted);
            if let Some(next) = newer {
                rt.state.controller_edits.insert(key.into(), TextEdit::new(next));
            }
            if ok {
                let live = rt.state.live.as_ref().unwrap();
                live.handle.snapshot.lock().unwrap().project.controller_values.entry("desk".into())
                    .or_default().insert("topic".into(), Value::Text(submitted.into()));
            }
            command.reply.unwrap().send(serde_json::json!({"ok":ok})).unwrap();
            assert!(poll_controller_text(&mut rt.state));
            assert_eq!(rt.state.controller_edits.get(key).map(|v| v.text.as_str()),
                if ok { newer } else { Some(submitted) });
            if ok {
                assert_eq!(rt.state.live.as_ref().unwrap().snapshot.project.controller_values["desk"]["topic"],
                    Value::Text(submitted.into()));
            }
        }
    }

    #[test]
    fn authored_slider_tracks_pointer_coalesces_previews_and_commits_release() {
        let root = tempfile::tempdir().unwrap();
        let (handle, commands, _) = engine::initial_room(root.path()).unwrap();
        let snapshot = handle.snapshot();
        let mut studio = Studio::new(root.path().into());
        studio.live = Some(Live {
            handle, snapshot, performance: StudioPerformance::new(0), clip_view: Some(Default::default()),
            broadcast_view: Default::default(), surfaces: std::array::from_fn(|_| NativeSurface::new()),
            guest_thumbnail: NativeSurface::new(), worker: None, reviewing: Default::default(),
            previewing: Default::default(), guest_view: Default::default(), updated: Instant::now(),
        });
        let mut rt = rune::Runtime::new(studio, |s, _| {
            let panel = serde_json::from_value(serde_json::json!({
            "fields":{"level":{"label":"Level","input":{"kind":"slider","min":0,"max":100,"default":20}}},
            "sections":[{"id":"mix","label":"Mix","controls":["level"]}]
        })).unwrap();
            authored_controls(s, "desk", &panel, None)
        }, (360.,200.), rune::Env::default());
        rt.frame(0.);
        let field_key = "controller/desk/fields/level";
        let (x,y) = rt.find(field_key).unwrap();
        let thumb = format!("{field_key}/thumb");
        let (start, _) = rt.find(&thumb).unwrap();
        rt.pointer_down(x,y);
        rt.frame(0.02);
        let preview = commands.try_recv().unwrap();
        assert!(matches!(preview.command, RoomCommand::ControllerScrub { .. }));
        rt.pointer_move(x+20.,y);
        rt.frame(0.02);
        let (moved, _) = rt.find(&thumb).unwrap();
        assert!(moved > start);
        assert!((moved - (x+20.)).abs() < 1.5, "thumb at {moved} for pointer {}", x+20.);
        assert!(commands.try_recv().is_err(), "an in-flight preview must coalesce later motion");
        preview.reply.unwrap().send(serde_json::json!({"ok":true})).unwrap();
        rt.pointer_move(400.,y);
        rt.frame(0.02);
        let latest = commands.try_recv().unwrap();
        assert!(matches!(latest.command, RoomCommand::ControllerScrub { value: producer_production_contract::Value::Number(100.), .. }));
        rt.pointer_up(400.,y);
        rt.frame(0.02);
        latest.reply.unwrap().send(serde_json::json!({"ok":true})).unwrap();
        rt.update(|s, _| { poll_controller_scrubs(s); });

        assert!(matches!(commands.try_recv().unwrap().command,
            RoomCommand::ControllerValue {set,field,value: producer_production_contract::Value::Number(100.)} if set=="desk" && field=="level"));
        let (end, _) = rt.find(&thumb).unwrap();
        assert!(end > moved && end <= 354., "thumb should remain inside the track at max, got {end}");
        let (x,y) = rt.find("controller/desk/sections/mix").unwrap();
        rt.pointer_down(x,y);
        rt.pointer_up(x,y);
        rt.frame(0.02);
        assert!(rt.find(field_key).is_none());
        assert!(commands.try_recv().is_err());
    }

    #[test]
    fn camera_hotplug_updates_sources_without_selecting_the_new_default() {
        let root = tempfile::tempdir().unwrap();
        let (handle, commands, _) = engine::initial_room(root.path()).unwrap();
        let mut snapshot = handle.snapshot();
        let host = serde_json::json!({"id":"host","name":"Host camera","default":false});
        let usb = serde_json::json!({"id":"usb","name":"USB camera","default":true});
        snapshot.captured_camera_id = Some("host".into());
        let mut state = Studio::new(root.path().into());
        state.live = Some(Live {
            handle, snapshot, performance: StudioPerformance::new(0), clip_view: Some(Default::default()),
            broadcast_view: Default::default(), surfaces: std::array::from_fn(|_| NativeSurface::new()),
            guest_thumbnail: NativeSurface::new(), worker: None, reviewing: Default::default(),
            previewing: Default::default(), guest_view: Default::default(), updated: Instant::now(),
        });
        let mut rt = rune::Runtime::new(state, |s, _| sources::panel(s, 360., 600.), (360., 600.), rune::Env::default());
        for (devices, usb_available, host_missing) in [
            (serde_json::json!([host]), false, false),
            (serde_json::json!([host, usb]), true, false),
            (serde_json::json!([usb]), true, true),
            (serde_json::json!([host]), false, false),
        ] {
            let snap = &mut rt.state.live.as_mut().unwrap().snapshot;
            snap.cameras = devices;
            assert_eq!(selected_device_id(snap, "camera", "camera"), Some("host"));
            assert_eq!(camera_reconnect(snap, "camera").unwrap().1, host_missing);
            rt.invalidate();
            rt.frame(0.05);
            assert_eq!(rt.find("available-camera-usb").is_some(), usb_available);
            assert!(rt.find("available-camera-host").is_none());
            assert!(commands.try_recv().is_err());
        }
    }

    #[test]
    fn dragging_a_panel_keeps_the_empty_dock_and_source_tile_fixed_until_release() {
        let root = tempfile::tempdir().unwrap();
        let (handle, commands, _plan) = engine::initial_room(root.path()).unwrap();
        let mut snapshot = handle.snapshot();
        for (id, panel) in &mut snapshot.project.workspace.panels {
            panel.visible = *id == PanelId::Sources;
        }
        let mut state = Studio::new(root.path().into());
        state.editing_docks = true;
        state.live = Some(Live {
            handle, snapshot, performance: StudioPerformance::new(0), clip_view: Some(Default::default()),
            broadcast_view: Default::default(), surfaces: std::array::from_fn(|_| NativeSurface::new()),
            guest_thumbnail: NativeSurface::new(), worker: None, reviewing: Default::default(),
            previewing: Default::default(), guest_view: Default::default(), updated: Instant::now(),
        });
        let mut rt = rune::Runtime::new(state, |s, _| workspace(s, 1320., 820.), (1320., 820.), rune::Env::default());
        rt.frame(0.);
        rt.settle_all();
        let bounds = |rt: &rune::Runtime<Studio>, key| rt.presented(key).unwrap().0;
        let source = bounds(&rt, "panel-placeholder-sources");
        let target = bounds(&rt, "add-panel-top");
        let (sx, sy) = rt.find("panel-placeholder-sources").unwrap();
        let (tx, ty) = rt.find("add-panel-top").unwrap();
        rt.pointer_down(sx, sy);
        rt.pointer_move(sx + 10., sy);
        rt.frame(0.05);
        rt.pointer_move(tx, ty);
        rt.frame(0.05);
        assert!(rt.find("dragged-panel").is_some());
        assert_eq!(bounds(&rt, "panel-placeholder-sources"), source);
        assert_eq!(bounds(&rt, "add-panel-top"), target);
        assert!(commands.try_recv().is_err());
        rt.pointer_up(tx, ty);
        rt.frame(0.05);
        assert!(rt.find("dragged-panel").is_none());
        assert!(matches!(commands.try_recv().unwrap().command, RoomCommand::Workspace {
            command: WorkspaceCommand::Place { panel: PanelId::Sources, edge: Edge::Top, before: None }
        }));
        assert!(commands.try_recv().is_err());
    }

    #[test]
    fn clicking_each_dock_grip_hides_only_its_dock() {
        let root = tempfile::tempdir().unwrap();
        let (handle, commands, _) = engine::initial_room(root.path()).unwrap();
        let mut snapshot = handle.snapshot();
        let workspace_state = &mut snapshot.project.workspace;
        for panel in workspace_state.panels.values_mut() {
            panel.visible = false;
        }
        for (edge, panel) in std::iter::zip(Edge::ALL, [
            PanelId::Sources, PanelId::Controls, PanelId::Mixer, PanelId::Clips,
        ]) {
            workspace_state.apply(WorkspaceCommand::Move { panel, edge }).unwrap();
            if !edge.side() {
                workspace_state.apply(WorkspaceCommand::Collapse { edge, collapsed: true }).unwrap();
            }
        }
        let mut state = Studio::new(root.path().into());
        state.live = Some(Live {
            handle, snapshot, performance: StudioPerformance::new(0), clip_view: Some(Default::default()),
            broadcast_view: Default::default(), surfaces: std::array::from_fn(|_| NativeSurface::new()),
            guest_thumbnail: NativeSurface::new(), worker: None, reviewing: Default::default(),
            previewing: Default::default(), guest_view: Default::default(), updated: Instant::now(),
        });
        let mut rt = rune::Runtime::new(state, |s, _| workspace(s, 1320., 820.), (1320., 820.), rune::Env::default());
        rt.frame(0.);
        rt.settle_all();
        rt.frame(0.);
        let click = |rt: &mut rune::Runtime<Studio>, key: &str| {
            let (x, y) = rt.find(key).unwrap();
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(0.05);
        };
        for edge in Edge::ALL {
            let initial_monitor = rt.presented("monitor-0").unwrap().0;
            let grip = format!("resize-{}", edge.key());
            let restore = format!("reopen-dock-{}", edge.key());
            click(&mut rt, &grip);
            assert!(rt.find(&grip).is_none());
            assert!(rt.find(&restore).is_some());
            assert!(matches!(commands.try_recv().unwrap().command, RoomCommand::Workspace {
                command: WorkspaceCommand::HideDock { edge: closed, hidden: true }
            } if closed == edge));
            assert!(commands.try_recv().is_err());
            rt.settle_all();
            rt.frame(0.);
            assert_ne!(rt.presented("monitor-0").unwrap().0, initial_monitor);

            click(&mut rt, &restore);
            assert!(rt.find(&grip).is_some());
            assert!(matches!(commands.try_recv().unwrap().command, RoomCommand::Workspace {
                command: WorkspaceCommand::HideDock { edge: reopened, hidden: false }
            } if reopened == edge));
            rt.settle_all();
            rt.frame(0.);
            assert_eq!(rt.presented("monitor-0").unwrap().0, initial_monitor);
        }
    }

    #[test]
    fn compact_people_popout_keeps_dock_and_program_geometry() {
        for edge in [Edge::Top, Edge::Bottom] {
            let root = tempfile::tempdir().unwrap();
            let (handle, commands, _) = engine::initial_room(root.path()).unwrap();
            let mut snapshot = handle.snapshot();
            let ws = &mut snapshot.project.workspace;
            for panel in ws.panels.values_mut() {
                panel.visible = false;
            }
            ws.apply(WorkspaceCommand::Move { panel: PanelId::People, edge }).unwrap();
            ws.apply(WorkspaceCommand::Collapse { edge, collapsed: true }).unwrap();
            let mut state = Studio::new(root.path().into());
            state.people.discord_roster.open = true;
            state.people.discord_roster.cameras.push(crate::discord::Camera {
                id: 17,
                name: "Discord guest".into(),
                audio: true,
            });
            state.live = Some(Live {
                handle, snapshot, performance: StudioPerformance::new(0), clip_view: Some(Default::default()),
                broadcast_view: Default::default(), surfaces: std::array::from_fn(|_| NativeSurface::new()),
                guest_thumbnail: NativeSurface::new(), worker: None, reviewing: Default::default(),
                previewing: Default::default(), guest_view: Default::default(), updated: Instant::now(),
            });
            let mut rt = rune::Runtime::new(state, |s, _| workspace(s, 960., 640.), (960., 640.), rune::Env::default());
            rt.frame(0.);
            rt.settle_all();
            let monitor = rt.presented("monitor-0").unwrap().0;
            let dock_key = format!("dock-{}-guests", edge.key());
            let dock = rt.presented(&dock_key).unwrap().0;
            let (x, y) = rt.find("compact-people-manage").unwrap();
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(0.05);
            let (_, popout_y) = rt.find("people-popout").unwrap();
            assert_eq!(popout_y > y, edge == Edge::Top);
            assert!(rt.find("discord-stage-17").is_some());
            assert_eq!(rt.presented("monitor-0").unwrap().0, monitor);
            assert_eq!(rt.presented(&dock_key).unwrap().0, dock);

            rt.state.people.discord_roster.staged[0] = Some(17);
            rt.invalidate();
            rt.frame(0.05);
            assert!(rt.find("people-popout").is_some());
            assert!(rt.find("discord-mute-17").is_some());

            rt.key(rune::KeyEvent::from(rune::Key::Escape));
            rt.frame(0.05);
            assert!(rt.find("people-popout").is_none());
            assert_eq!(rt.presented(&dock_key).unwrap().0, dock);
            assert!(commands.try_recv().is_err());
        }
    }

    #[test]
    fn horizontal_dock_grips_expand_continuously_across_redraws() {
        for (edge, direction) in [(Edge::Top, 1.), (Edge::Bottom, -1.)] {
            let root = tempfile::tempdir().unwrap();
            let (handle, commands, _) = engine::initial_room(root.path()).unwrap();
            let mut snapshot = handle.snapshot();
            let ws = &mut snapshot.project.workspace;
            for panel in ws.panels.values_mut() { panel.visible = false; }
            ws.apply(WorkspaceCommand::Place { panel: PanelId::QuickControls, edge, before: None }).unwrap();
            ws.apply(WorkspaceCommand::Collapse { edge, collapsed: true }).unwrap();
            let mut state = Studio::new(root.path().into());
            state.live = Some(Live {
                handle, snapshot, performance: StudioPerformance::new(0), clip_view: Some(Default::default()),
                broadcast_view: Default::default(), surfaces: std::array::from_fn(|_| NativeSurface::new()),
                guest_thumbnail: NativeSurface::new(), worker: None, reviewing: Default::default(),
                previewing: Default::default(), guest_view: Default::default(), updated: Instant::now(),
            });
            let mut rt = rune::Runtime::new(state, |s, _| workspace(s, 1320., 820.), (1320., 820.), rune::Env::default());
            rt.frame(0.);
            rt.settle_all();
            for name in ["inputs", "on-air", "publishing"] {
                assert!(rt.find(&format!("quick-section-auto-{name}")).is_some());
            }
            let key = format!("resize-{}", edge.key());
            let (x, y) = rt.find(&key).unwrap();
            rt.pointer_down(x, y);
            let mut previous = y;
            for distance in [14., 18., 25., 35.] {
                rt.pointer_move(x, y + distance * direction);
                rt.frame(0.05);
                let current = rt.find(&key).unwrap().1;
                assert!((current - previous) * direction > 0., "{edge:?} at {distance}: {previous} -> {current}");
                previous = current;
            }
            assert!(commands.try_recv().is_err());
            rt.pointer_up(x, y + 35. * direction);
            rt.frame(0.05);
            assert_eq!(rt.find(&key).unwrap().1, previous);
            assert!(matches!(commands.try_recv().unwrap().command, RoomCommand::Workspace {
                command: WorkspaceCommand::ResizeDock { collapsed: false, size, .. }
            } if (size - 183.).abs() < 0.01));
        }
    }

    #[test]
    fn edit_desk_keeps_the_assistant_reachable_on_a_small_screen() {
        let root = tempfile::tempdir().unwrap();
        let (handle, commands, _) = engine::initial_room(root.path()).unwrap();
        let mut snapshot = handle.snapshot();
        snapshot.project.workspace.apply_studio(WorkspaceCommand::EditDesk { enabled: true }).unwrap();
        let mut state = Studio::new(root.path().into());
        state.live = Some(Live {
            handle, snapshot, performance: StudioPerformance::new(0), clip_view: Some(Default::default()),
            broadcast_view: Default::default(), surfaces: std::array::from_fn(|_| NativeSurface::new()),
            guest_thumbnail: NativeSurface::new(), worker: None, reviewing: Default::default(),
            previewing: Default::default(), guest_view: Default::default(), updated: Instant::now(),
        });
        let mut rt = rune::Runtime::new(state, |s, _| workspace(s, 580., 520.), (580., 520.), rune::Env::default());
        rt.frame(0.);
        rt.settle_all();
        for key in ["assistant-open", "assistant-quick", "asset-tools", "timeline-ruler", "monitor-timeline", "monitor-program"] {
            let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
            assert!((0. ..580.).contains(&x) && (0. ..520.).contains(&y), "{key} at {x}, {y}");
        }
        let mut t = 0.;
        for (key, expected) in [("monitor-timeline", true), ("monitor-program", false)] {
            let (x,y) = rt.find(key).unwrap();
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            t += 0.01;
            rt.frame(t);
            rt.settle_all();
            assert_eq!(rt.state.nle.private(), expected);
        }
        let (x, y) = rt.find("assistant-open").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.05);
        rt.settle_all();
        assert!(rt.find("assistant-input").is_some());
        assert!(commands.try_recv().is_err());
    }

    #[test]
    fn monitor_docks_and_menus_do_not_move_the_ruler_or_send_output() {
        use crate::rune_studio::test_capture;
        use producer_production_contract::editorial::{Asset,Clip};
        let root = tempfile::tempdir().unwrap();
        let (handle, commands, _) = engine::initial_room(root.path()).unwrap();
        let mut snapshot = handle.snapshot();
        snapshot.project.workspace.apply(WorkspaceCommand::EditDesk { enabled: true }).unwrap();
        snapshot.project.canvas.view = CanvasView::Landscape;
        let mut state = Studio::new(root.path().into());
        state.live = Some(Live {
            handle, snapshot, performance: StudioPerformance::new(0), clip_view: Some(Default::default()),
            broadcast_view: Default::default(), surfaces: std::array::from_fn(|_| NativeSurface::new()),
            guest_thumbnail: NativeSurface::new(), worker: None, reviewing: Default::default(),
            previewing: Default::default(), guest_view: Default::default(), updated: Instant::now(),
        });
        state.page=Page::Studio;
        let edit=Arc::make_mut(&mut state.nle.edit);
        edit.assets.insert("v".into(),Asset{id:"v".into(),name:"Rehearsal.mp4".into(),hash:"1".repeat(64),
          width:1920,height:1080,frames:300,video:true,audio:true,..Default::default()});
        edit.clips.push(Clip{id:"a".into(),asset:"v".into(),lane:1,duration:90,..Default::default()});
        test_capture::prepare_media(&mut state).unwrap();
        state.nle.monitor(true);
        state.nle.selected=Some(state.nle.edit.clips[0].id.clone());
        let mut rt=rune::Runtime::new(state,|s,_|workspace(s,1320.,820.),(1320.,820.),rune::Env::default());
        rune::render::cpu_boot::attach_text(&mut rt.text.atlas);
        rt.frame(0.);
        rt.settle_all();
        let shot=|rt:&mut rune::Runtime<Studio>,name:&str|{
            if let Some(dir)=std::env::var_os("PRODUCER_INSPECTOR_TEST_PNG_DIR"){
                let path=std::path::PathBuf::from(dir);
                std::fs::create_dir_all(&path).unwrap();
                for _ in 0..12 {
                    std::thread::sleep(std::time::Duration::from_millis(18));
                    rt.update(|_,_|{});
                    rt.frame(0.05);
                }
                rt.settle_all();
                test_capture::capture(rt,1320,820,&path.join(format!("desk-{name}.png")));
            }
        };
        let click=|rt:&mut rune::Runtime<Studio>,k:&str|{
            let (x,y)=rt.find(k).unwrap_or_else(||panic!("missing {k}"));
            assert!((0. ..1320.).contains(&x) && (0. ..820.).contains(&y),"{k} offscreen {x} {y}");
            rt.pointer_move(x,y);rt.pointer_down(x,y);rt.pointer_up(x,y);
            rt.frame(0.05);rt.settle_all();
        };
        let ruler=rt.presented("timeline-ruler").unwrap().0;
        for k in ["monitor-panel","monitor-quality","edit-play","previous-frame","next-frame","edit-menu","edit-export",
            "sequence-menu","desk-settings","activity-trigger","monitor-settings","edit-split"]{
            assert!(rt.find(k).is_some(),"missing {k}");
        }
        for hidden in ["copy-timeline","edit-title","edit-keys","edit-add-v","edit-add-a"] {
            assert!(rt.find(hidden).is_none(),"{hidden} should be hidden");
        }
        click(&mut rt,"inspect-animate");
        shot(&mut rt,"editor");
        click(&mut rt,"monitor-settings");
        click(&mut rt,"edit-keys");
        assert!(rt.find("edit-shortcuts").is_some());
        click(&mut rt,"close-edit-keys");
        if std::env::var("PRODUCER_CAPTURE_MEDIA").as_deref()==Ok("1") {
            click(&mut rt,"inspect-adjust");
            click(&mut rt,"inspector-group-2");
            click(&mut rt,"curve-s");
            for _ in 0..3 {click(&mut rt,"edit-out");}
            shot(&mut rt,"curves");
            click(&mut rt,"lane-options-1");
            shot(&mut rt,"lane-options");
            rt.update(|s,_|s.nle.ui.lane_menu=None);
            rt.frame(0.05);rt.settle_all();
        }
        for (key,control,name) in [("edit-menu","save-edit","file"),("monitor-quality","preview-original","quality"),
            ("sequence-menu","timeline-name","tabs"),("monitor-settings","viewer-portrait","config")] {
            click(&mut rt,key);
            shot(&mut rt,name);
            let (x,y)=rt.find(control).unwrap_or_else(||panic!("missing {control} after {key}"));
            assert!((0. ..1320.).contains(&x) && (0. ..820.).contains(&y),"{control} offscreen {x} {y}");
            assert_eq!(rt.presented("timeline-ruler").unwrap().0,ruler);
            rt.update(|s,_|s.desk_ui.monitor_menu=None);
            rt.frame(0.05);rt.settle_all();
        }
        for edge in Edge::ALL{
            rt.update(|s,_|{
                let ws=&mut s.live.as_mut().unwrap().snapshot.project.workspace;
                ws.apply(WorkspaceCommand::Move{panel:PanelId::Monitor,edge}).unwrap();
                ws.layout.tabbed[edge as usize]=true;
            });
            rt.frame(0.05);rt.settle_all();
            let dock=rt.presented(&format!("studio-dock-{}",edge.key())).unwrap().0;
            let area=rt.presented("monitor-panel").unwrap().0;
            assert!(area[0]>=dock[0]-1. && area[1]>=dock[1]-1. && area[0]+area[2]<=dock[0]+dock[2]+1. &&
                area[1]+area[3]<=dock[1]+dock[3]+1.,"{edge:?} monitor {area:?}, dock {dock:?}");
            assert!(rt.find("empty-center").is_some());
            if edge==Edge::Left{shot(&mut rt,"docked");}
        }
        rt.update(|s,_|s.live.as_mut().unwrap().snapshot.project.workspace.apply(WorkspaceCommand::CenterMonitor).unwrap());
        rt.frame(0.05);rt.settle_all();
        assert!(rt.find("monitor-panel").is_some() && rt.find("empty-center").is_none());
        assert!(commands.try_recv().is_err());
    }

    #[test]
    fn edit_desk_places_inspector_alongside_timeline_and_splits_only_private_surfaces() {
        let root = tempfile::tempdir().unwrap();
        let (handle, commands, _) = engine::initial_room(root.path()).unwrap();
        let mut snapshot = handle.snapshot();
        snapshot.project.workspace.apply(WorkspaceCommand::EditDesk { enabled: true }).unwrap();
        snapshot.project.canvas.view = CanvasView::Landscape;
        let mut state = Studio::new(root.path().into());
        state.live = Some(Live {
            handle, snapshot, performance: StudioPerformance::new(0), clip_view: Some(Default::default()),
            broadcast_view: Default::default(), surfaces: std::array::from_fn(|_| NativeSurface::new()),
            guest_thumbnail: NativeSurface::new(), worker: None, reviewing: Default::default(),
            previewing: Default::default(), guest_view: Default::default(), updated: Instant::now(),
        });
        state.nle.monitor(true);
        let mut rt = rune::Runtime::new(state, |s, _| workspace(s, 1320., 820.), (1320., 820.), rune::Env::default());
        for edge in [Edge::Bottom, Edge::Top] {
            rt.update(|s, _| {
                let ws = &mut s.live.as_mut().unwrap().snapshot.project.workspace;
                ws.apply(WorkspaceCommand::Move { panel: PanelId::Timeline, edge }).unwrap();
                ws.layout.pin_program = true;
            });
            rt.frame(0.01);
            rt.settle_all();
            let right = rt.presented("studio-dock-right").unwrap().0;
            let shelf = rt.presented(&format!("studio-dock-{}", edge.key())).unwrap().0;
            assert_eq!((right[1], right[3]), (48., 746.));
            assert!(shelf[0] + shelf[2] < right[0]);
            for key in ["monitor-0", "pinned-program-0", "monitor-timeline", "timeline-ruler"] {
                assert!(rt.find(key).is_some(), "missing {key}");
            }
        }
        for edge in Edge::ALL {
            rt.update(|s,_| {
                let layout = &mut s.live.as_mut().unwrap().snapshot.project.workspace.layout;
                layout.monitor = Some(edge);
                layout.pin_program = false;
            });
            rt.frame(0.02);
            rt.settle_all();
            let a = rt.presented("monitor-view-0").unwrap().0;
            let b = rt.presented("center-inspector").unwrap().0;
            assert!(rt.find("pinned-program-0").is_none());
            assert!(rt.find("monitor-split-handle").is_some());
            assert!(match edge {
                Edge::Left => a[0]+a[2] <= b[0],
                Edge::Right => b[0]+b[2] <= a[0],
                Edge::Top => a[1]+a[3] <= b[1],
                Edge::Bottom => b[1]+b[3] <= a[1],
            });
        }
        assert!(commands.try_recv().is_err());
    }

    #[test]
    fn four_monitor_feeds_have_independent_controls_and_emit_only_workspace_changes() {
        use crate::workspace::{MonitorRoute, MonitorTarget};
        let root = tempfile::tempdir().unwrap();
        let (handle, commands, _) = engine::initial_room(root.path()).unwrap();
        let mut snapshot = handle.snapshot();
        let ws = &mut snapshot.project.workspace;
        for panel in PanelId::AUX_MONITORS {
            ws.apply(WorkspaceCommand::PlaceCenter { panel, index: None }).unwrap();
        }
        let mut state = Studio::new(root.path().into());
        state.page = Page::Studio;
        state.live = Some(Live {
            handle, snapshot, performance: StudioPerformance::new(0), clip_view: Some(Default::default()),
            broadcast_view: Default::default(), surfaces: std::array::from_fn(|_| NativeSurface::new()),
            guest_thumbnail: NativeSurface::new(), worker: None, reviewing: Default::default(),
            previewing: Default::default(), guest_view: Default::default(), updated: Instant::now(),
        });
        state.nle.monitor(true);
        let mut rt = rune::Runtime::new(state, |s, _| workspace(s, 1320., 820.), (1320., 820.), rune::Env::default());
        rune::render::cpu_boot::attach_text(&mut rt.text.atlas);
        rt.frame(0.);
        rt.settle_all();
        let click = |rt: &mut rune::Runtime<Studio>, key: &str| {
            let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
            rt.pointer_move(x, y);
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(0.05);
            rt.settle_all();
        };
        for key in ["monitor-panel", "monitor2-panel", "monitor3-panel", "monitor4-panel", "edit-play", "monitor4-edit-play"] {
            assert!(rt.find(key).is_some(), "missing {key}");
        }
        let shot = |rt:&mut rune::Runtime<Studio>, name:&str| {
            if let Some(dir) = std::env::var_os("PRODUCER_INSPECTOR_TEST_PNG_DIR") {
                let path = std::path::PathBuf::from(dir);
                std::fs::create_dir_all(&path).unwrap();
                super::super::test_capture::capture(rt,1320,820,&path.join(format!("monitor-{name}.png")));
            }
        };
        shot(&mut rt,"grid");
        click(&mut rt, "monitor3");
        shot(&mut rt,"picker");
        click(&mut rt, "monitor3-preview");
        let change = commands.try_recv().unwrap().command;
        assert!(change.changes_workspace_only());
        assert!(matches!(change, RoomCommand::Workspace { command: WorkspaceCommand::RouteMonitor {
            panel: PanelId::Monitor3, route: MonitorRoute { target: MonitorTarget::Preview, .. }
        }}));
        click(&mut rt, "monitor2");
        click(&mut rt, "monitor2-timeline");
        assert!(matches!(commands.try_recv().unwrap().command, RoomCommand::Workspace {
            command: WorkspaceCommand::RouteMonitor {
                panel: PanelId::Monitor2, route: MonitorRoute { target: MonitorTarget::Timeline, .. }
            }
        }));
        assert!(rt.state.nle.private());
        assert!(commands.try_recv().is_err());
    }

    #[test]
    fn chrome_routes_recording_and_orientation_to_existing_engine_commands() {
        let root = tempfile::tempdir().unwrap();
        let (handle, commands, _plan) = engine::initial_room(root.path()).unwrap();
        let mut snapshot = handle.snapshot();
        for panel in snapshot.project.workspace.panels.values_mut() { panel.visible = false; }
        let mut state = Studio::new(root.path().into());
        state.live = Some(Live {
            handle, snapshot, performance: StudioPerformance::new(0), clip_view: Some(Default::default()),
            broadcast_view: Default::default(), surfaces: std::array::from_fn(|_| NativeSurface::new()),
            guest_thumbnail: NativeSurface::new(), worker: None, reviewing: Default::default(),
            previewing: Default::default(), guest_view: Default::default(), updated: Instant::now(),
        });
        let mut rt = rune::Runtime::new(state, |s, _| workspace(s, 580., 520.), (580., 520.), rune::Env::default());
        rt.frame(0.);
        rt.settle_all();
        rt.frame(0.15);
        let click = |rt: &mut rune::Runtime<Studio>, key: &str| {
            let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
            assert!((0.0..580.).contains(&x), "{key} escaped narrow window at {x}");
            rt.pointer_down(x, y); rt.pointer_up(x, y); rt.frame(0.05);
        };
        for key in ["record", "transport-record"] {
            click(&mut rt, key);
            assert!(matches!(commands.try_recv().unwrap().command, RoomCommand::Record { enabled: true }));
        }
        assert!(rt.find("stage-view-portrait").is_none());
        click(&mut rt, "studio-settings");
        click(&mut rt, "monitor-portrait");
        click(&mut rt, "quick-settings-close");
        let change = commands.try_recv().unwrap().command;
        assert!(matches!(change, RoomCommand::CanvasView { view: CanvasView::Vertical }));
        assert!(change.changes_workspace_only(), "Monitor selection must preserve the current program and private preview");
        click(&mut rt, "broadcast");
        assert!(rt.find("channels-sheet").is_some());
        assert!(commands.try_recv().is_err(), "Opening Go live should only present destination confirmation");
    }
}
pub(super) fn slot_ready(snap: &crate::engine::Snapshot, id: &str) -> bool {
    use producer_production_contract::{Role, Source};
    let p = &snap.project;
    match p.production.sources.get(id) {
        Some(Source::Live { role: Role::Guest }) => snap.stage_guest_video_ready(id),
        Some(Source::Graphics { .. }) => true,
        _ if !p.lanes.iter().any(|lane| lane.source == id) => false,
        Some(Source::Live { role: Role::Screen }) => snap.source_frames[1] > 0 && snap.frame_age_ms[1] >= 0.,
        Some(Source::Live { role: Role::HostCamera }) if id == "camera" =>
            snap.source_frames[0] > 0 && (0. ..1000.).contains(&snap.frame_age_ms[0]),
        Some(Source::Live { role: Role::Microphone }) if id == "microphone" => snap.microphone_ready,
        Some(Source::Live { .. }) => snap.input_status.get(id).is_some_and(|status| status.frames > 0 && (0. ..1000.).contains(&status.age_ms)),
        Some(Source::Player { .. }) => id == "movie" && snap.movie_loaded(),
        None => false,
    }
}
fn source_kind<'a>(p: &'a crate::model::RoomProject, source: &'a str) -> &'a str {
    use producer_production_contract::{Role, Source};
    match p.production.sources.get(source) {
        Some(Source::Live { role: Role::HostCamera }) => "camera",
        Some(Source::Live { role: Role::Microphone }) => "microphone",
        _ => source,
    }
}
pub(super) fn dock_popover_side(edge: Edge) -> rune::Side {
    match edge {
        Edge::Top => rune::Side::Bottom,
        Edge::Bottom => rune::Side::Top,
        Edge::Left => rune::Side::Right,
        Edge::Right => rune::Side::Left,
    }
}
pub(super) fn open_source(s: &mut Studio, source: &str, owner: PanelId, anchor: String) {
    if super::source_tools::inspect_source(s, source) { return; }
    s.source = Some((source.into(), owner, anchor));
    s.quick_controls.collapse();
    load_camera_info(s, source);
}

pub(super) fn selected_device_id<'a>(snap: &'a Snapshot, source: &str, kind: &str) -> Option<&'a str> {
    snap.input_device(source, kind)
}

fn device_used_elsewhere(snap: &Snapshot, source: &str, kind: &str, id: &str) -> bool {
    let p = &snap.project;
    p.inputs.iter().any(|(other, binding)| other != source && binding.kind == kind
        && selected_device_id(snap, other, kind) == Some(id))
        || (source != kind && !p.inputs.contains_key(kind) && p.lanes.iter().any(|lane| lane.source == kind)
            && selected_device_id(snap, kind, kind) == Some(id))
}

fn input_selection_locked(snap: &Snapshot) -> bool {
    snap.recording || snap.take.busy() || snap.program_kind == "timeline"
}

pub(super) fn camera_reconnect(snap: &Snapshot, source: &str) -> Option<(RoomCommand, bool)> {
    if source_kind(&snap.project, source) != "camera" || !snap.project.lanes.iter().any(|l| l.source == source)
        || slot_ready(snap, source) { return None; }
    let locked = input_selection_locked(snap);
    if let Some(id) = selected_device_id(snap, source, "camera") {
        let command = RoomCommand::ConfigureInput { source: source.into(), kind: "camera".into(), device: id.into() };
        return Some((command, locked || !snap.cameras.as_array().is_some_and(|list| list.iter().any(|d| d["id"] == id)) || device_used_elsewhere(snap, source, "camera", id)));
    }
    // A default camera can be plugged in after the studio's device list was loaded.
    (source == "camera").then_some((RoomCommand::Capture { camera: true, screen: false, mic: false }, locked))
}

pub(super) fn reconnect_camera(s: &mut Studio, source: &str) {
    let Some(live) = &s.live else { return };
    if let Some((command, false)) = camera_reconnect(&live.handle.snapshot(), source) {
        s.send(command);
    }
}

pub(super) fn load_camera_info(s: &mut Studio, source: &str) {
    s.camera_info = Default::default();
    let Some(l) = &s.live else { return; };
    if source_kind(&l.snapshot.project, source) == "camera" {
        if let Some(id) = selected_device_id(&l.snapshot, source, "camera") {
            s.camera_info = crate::platform::camera_controls(id, 0, 0);
        }
    }
}
fn source_popout(s: &Studio, source: &str, edge: Edge, anchor: &str, w: f32, h: f32) -> El {
    let snap = &s.live.as_ref().unwrap().snapshot;
    let p = &snap.project;
    let kind = source_kind(p, source);
    let heading = match kind {
        "camera" => "Camera settings",
        "microphone" => "Microphone settings",
        "screen" => "Screen share settings",
        "add" => "Add source",
        _ => "Source settings",
    };
    let width = 300_f32.min(w - 16.);
    let max_h = (h - 96.).clamp(96., 420.);
    let mut content = source_settings(s, source, false);
    if source == "microphone" {
        if let Some(controls) = super::mixer::shortcut_mic_controls(snap) {
            content = content.child(controls);
        }
    }
    theme::overlay_surface(col())
        .key("source-popout")
        .role("dialog")
        .label(heading)
        .anchored_fit(anchor.to_owned(), dock_popover_side(edge), rune::Align::Start, 6.)
        .modal(true, |s: &mut Studio| s.source = None)
        .w(width)
        .max_h(max_h)
        .padding(9.)
        .gap(6.)
        .radius(9.)
        .hit()
        .child(
            row()
                .items_center()
                .child(title(heading, 14., 600., TEXT))
                .child(el().grow(1.))
                .child(
                    button("close-source", "×", false, |s| s.source = None)
                        .label("Close source settings")
                        .size(24., 24.),
                ),
        )
        .child(content)
        .scroll(Default::default())
}

fn microphone_sync(s: &Studio, snap: &Snapshot, source: &str) -> El {
    let mut section = col().gap(4.).child(title("Audio sync", 12., 600., TEXT));
    let (Some(mic), Some(cam)) = (snap.input_device(source, "microphone"), snap.sync_camera()) else {
        return section.child(title("Select a microphone and host camera to set delay.", 11., 500., MUTED).wrap());
    };
    let name = snap.cameras.as_array().into_iter().flatten()
        .find(|d| d["id"].as_str() == Some(cam)).and_then(|d| d["name"].as_str()).unwrap_or(cam);
    section = section.child(title(format!("Mic delay for {name}"), 11., 500., MUTED).wrap());
    let ms = snap.project.mic_sync.get(mic).and_then(|p| p.get(cam)).copied().unwrap_or(0);
    let pair = (source.to_owned(), mic.to_owned(), cam.to_owned());
    let op = |ms| RoomCommand::MicSync { source: pair.0.clone(), microphone: pair.1.clone(), camera: pair.2.clone(), ms };
    let mut controls = row().items_center().gap(4.)
        .child(command("mic-sync-down", "−10", false, op(ms.saturating_sub(10))).disabled(ms == 0));
    if let Some((_, edit)) = s.mic_delay_edit.as_ref().filter(|(key, _)| key == &pair) {
        let apply = move |s: &mut Studio| {
            let Some((key, edit)) = &s.mic_delay_edit else { return };
            let Ok(ms) = edit.text.trim().parse::<u16>() else {return};
            if ms > crate::mic_sync::MAX_MS {return}
            let command = RoomCommand::MicSync {source:key.0.clone(), microphone:key.1.clone(), camera:key.2.clone(), ms};
            s.send(command);
            s.mic_delay_edit = None;
        };
        let valid = edit.text.trim().parse::<u16>().is_ok_and(|ms| ms <= crate::mic_sync::MAX_MS);
        return section.child(row().gap(4.).items_center()
            .child(field("Mic delay in milliseconds", edit, |s| &mut s.mic_delay_edit.as_mut().unwrap().1)
                .grow(1.).on_submit(move |s, _| apply(s)))
            .child(button("mic-sync-apply", "Apply", false, apply).disabled(!valid))
            .child(button("mic-sync-cancel", "Cancel", false, |s| s.mic_delay_edit = None)))
            .child(title("0–1000 ms", 10., 500., MUTED));
    }
    let edit_pair = pair.clone();
    controls = controls.child(button("mic-sync-value", format!("{ms} ms"), false, move |s| {
            s.mic_delay_edit = Some((edit_pair.clone(), TextEdit::new(ms.to_string())));
        }).label("Edit microphone delay in milliseconds"))
        .child(command("mic-sync-up", "+10", false, op((ms + 10).min(crate::mic_sync::MAX_MS))).disabled(ms >= crate::mic_sync::MAX_MS))
        .child(command("mic-sync-reset", "Reset", false, op(0)).disabled(ms == 0));
    section.child(controls)
}

pub(super) fn source_settings(s: &Studio, source: &str, inline: bool) -> El {
    let snap = &s.live.as_ref().unwrap().snapshot;
    let p = &snap.project;
    let kind = source_kind(p, source);
    let mut pick = col().gap(6.).min_w(0.);
    if matches!(kind, "camera" | "microphone") {
        pick = pick.child(title("Input device", 11., 500., MUTED));
    }
    if kind == "add" {
        for (kind, devices) in [("camera", &snap.cameras), ("microphone", &snap.microphones)] {
            for d in devices.as_array().into_iter().flatten() {
                if let (Some(id), Some(name)) = (d["id"].as_str(), d["name"].as_str()) {
                    if !device_used_elsewhere(snap, "", kind, id) {
                        let id = id.to_owned();
                        pick =
                            pick.child(button(format!("add-{kind}-{id}"), name, false, move |s| {
                                s.send(RoomCommand::AddInput {
                                    kind: kind.into(),
                                    device: id.clone(),
                                });
                                s.source = None;
                            }));
                    }
                }
            }
        }
    } else if matches!(kind, "microphone" | "camera") {
        let devices = if kind == "camera" {
            &snap.cameras
        } else {
            &snap.microphones
        };
        let has_source = p.lanes.iter().any(|lane| lane.source == source);
        let locked = input_selection_locked(snap);
        let mut available = false;
        if inline && locked {
            pick = pick.child(title("Device selection is unavailable during recording or timeline playback.", 11., 500., MUTED).wrap());
        }
        for d in devices.as_array().into_iter().flatten() {
            if let (Some(id), Some(name)) = (d["id"].as_str(), d["name"].as_str()) {
                let current = has_source && selected_device_id(snap, source, kind) == Some(id);
                let used = device_used_elsewhere(snap, source, kind, id);
                available |= !used;
                let reconnect = current && !slot_ready(snap, source);
                let disabled = used || locked || current && !reconnect;
                let restoring = !has_source && source == kind;
                let (source, kind, id) = (source.to_string(), kind.to_owned(), id.to_owned());
                let stopped = (source == "camera" && snap.primary_camera_stopped)
                    || (source == "microphone" && snap.audio_frames == 0);
                let label = if reconnect && stopped {
                    "Turn on"
                } else if reconnect {
                    "Reconnect"
                } else if current {
                    "Current"
                } else if used {
                    "In Sources"
                } else {
                    ""
                };
                pick = pick.child(
                    row()
                        .key(format!("input-device-{id}"))
                        .role("button")
                        .label(name)
                        .focusable(true)
                        .items_center()
                        .gap(6.)
                        .px(8.)
                        .h(32.)
                        .radius(5.)
                        .fill(color(if current { theme::ROW } else { SURFACE }))
                        .child(title(name, 12., 550., TEXT))
                        .child(el().grow(1.))
                        .child(title(label, 10., 500., if current { TEXT } else { MUTED }))
                        .opacity(if disabled && !current { 0.55 } else { 1. })
                        .hover_fill(color(if disabled { if current { theme::ROW } else { SURFACE } } else { theme::GRIP_HOVER }))
                        .disabled(disabled)
                        .on_press(move |s: &mut Studio| {
                            let command = if restoring {
                                RoomCommand::AddInput { kind: kind.clone(), device: id.clone() }
                            } else {
                                RoomCommand::ConfigureInput { source: source.clone(), kind: kind.clone(), device: id.clone() }
                            };
                            s.send(command);
                            if inline && kind == "camera" {
                                s.camera_info = crate::platform::camera_controls(&id, 0, 0);
                            } else if !inline {
                                s.source = None;
                            }
                        }),
                );
            }
        }
        if kind == "microphone" && has_source {
            pick = pick.child(microphone_sync(s, snap, source));
        }
        if (inline || kind == "microphone") && devices.as_array().is_none_or(Vec::is_empty) {
            pick = pick.child(title(if kind == "camera" { "No camera found" } else { "No microphone found" }, 11., 500., MUTED));
        } else if !available && kind == "camera" && source != kind {
            pick = pick.child(title("Connect another camera to use this input.", 11., 500., MUTED));
        }
    } else if kind == "screen" {
        for (label, target) in [
            ("Choose window", ScreenCaptureTarget::Window),
            ("Choose display", ScreenCaptureTarget::Display),
            ("Stop sharing", ScreenCaptureTarget::Stop),
        ] {
            let disabled = if matches!(target, ScreenCaptureTarget::Stop) {
                !slot_ready(snap, "screen")
            } else {
                inline && snap.program_kind == "timeline" && !p.lanes.iter().any(|lane| lane.source == "screen")
            };
            let item = button(label, label, false, move |s| {
                s.source = None;
                s.send(RoomCommand::ScreenCapture { target: target.clone() });
            });
            pick = pick.child(if disabled { item.opacity(0.55).disabled(true) }
                else { item.hover_fill(color(theme::GRIP_HOVER)) });
        }
    } else {
        pick = pick.child(
            el().role("button")
                .label("Import movie")
                .px(8.)
                .h(28.)
                .center()
                .fill(color(SURFACE))
                .child(title("Import movie", 12., 500., TEXT))
                .on_press_tx(|_: &mut Studio, tx| {
                    tx.open_file(
                        rune::FileDialogOptions::default().filter("Video", &["mov", "mp4", "m4v"]),
                        |s: &mut Studio, r, _| match r {
                            Ok(Some(path)) => s.send(RoomCommand::ImportMov { path }),
                            Ok(None) => {}
                            Err(e) => s.error = e.to_string(),
                        },
                    )
                }),
        );
    }
    if kind == "camera" {
        let info = &s.camera_info;
        if let Some(fmt) = info["format"].as_str() {
            pick = pick.child(
                row()
                    .items_center()
                    .child(title("Active format", 11., 500., MUTED))
                    .child(el().grow(1.))
                    .child(title(fmt, 12., 500., TEXT)),
            );
        }
        if let Some(id) = info["device"].as_str() {
            if let Some(rates) = info["rates"].as_array().filter(|r| !r.is_empty()) {
                let mut row = row()
                    .gap(4.)
                    .items_center()
                    .child(title("Frame rate", 12., 500., TEXT))
                    .child(el().grow(1.));
                for fps in rates.iter().filter_map(|v| v.as_i64()) {
                    let id = id.to_owned();
                    row = row.child(button(
                        format!("camera-fps-{fps}"),
                        format!("{fps} fps"),
                        info["fps"] == fps,
                        move |s| {
                            s.camera_info = crate::platform::camera_controls(&id, 4, fps as i32)
                        },
                    ));
                }
                pick = pick.child(row);
            }
            for (i, name) in ["Focus", "Exposure", "White balance"]
                .into_iter()
                .enumerate()
            {
                let mode = &info["modes"][i];
                if mode[0] != true || mode[1] != true {
                    continue;
                }
                let mut line = row()
                    .gap(4.)
                    .items_center()
                    .child(title(name, 12., 500., TEXT))
                    .child(el().grow(1.));
                for (auto, label, value) in [(true, "Auto", 2), (false, "Lock", 0)] {
                    let id = id.to_owned();
                    line = line.child(button(
                        format!("camera-{i}-{label}"),
                        label,
                        mode[2] == value,
                        move |s| {
                            s.camera_info = crate::platform::camera_controls(
                                &id,
                                (i + 1) as i32,
                                i32::from(auto),
                            )
                        },
                    ));
                }
                pick = pick.child(line);
            }
        }
        let grade = p.camera_grades.get(source).copied().unwrap_or_default();
        // A selected live picture has one set of grading controls in its
        // Inspector. Keep pre-existing hardware corrections reachable.
        if grade != Default::default() || !super::source_tools::selected(s)
            .is_some_and(|h|super::source_tools::id(&h)==source) {
            pick = pick.child(title("Lighting & color", 13., 650., TEXT));
            for (field, label, value, step, limit) in [
                ("exposure", "Exposure", grade.exposure, 25_i16, 200_i16),
                ("contrast", "Contrast", grade.contrast, 10, 100),
                ("saturation", "Saturation", grade.saturation, 10, 100),
                ("warmth", "Warmth", grade.warmth, 10, 100),
            ] {
                let display = if field == "exposure" { format!("{:+.2} EV", f32::from(value)/100.) } else { format!("{value:+}%") };
                let mut line = row().gap(4.).items_center().child(title(label, 12., 500., TEXT))
                    .child(el().grow(1.)).child(title(display, 11., 500., MUTED));
                for (sign, suffix, delta) in [("−","down",-step), ("+","up",step)] {
                    let mut next = grade;
                    let new_value = (value + delta).clamp(-limit, limit);
                    match field {
                        "exposure" => next.exposure = new_value,
                        "contrast" => next.contrast = new_value,
                        "saturation" => next.saturation = new_value,
                        _ => next.warmth = new_value,
                    }
                    line = line.child(command(format!("grade-{field}-{suffix}"), sign, false,
                        RoomCommand::CameraGrade { source: source.into(), grade: next })
                        .label(format!("{label} {suffix}")).disabled(new_value == value));
                }
                pick = pick.child(line);
            }
            pick = pick.child(command("reset-camera-grade","Reset lighting & color",false,
                RoomCommand::CameraGrade { source: source.into(), grade: Default::default() })
                .disabled(grade == Default::default()));
        }
        if let Some(msg) = info["error"].as_str() {
            pick = pick.child(title(msg, 11., 500., 0xff9b93));
        }
        pick = pick.child(button(
            "camera-effects",
            "Open macOS Video Effects",
            false,
            |_| crate::platform::camera_effects(),
        ));
    }
    if !inline && p.lanes.iter().any(|lane| lane.source == source) {
        let source = source.to_owned();
        pick = pick.child(
            button("remove-source", "Remove source", false, move |s| {
                s.send(RoomCommand::SourceRemove {
                    source: source.clone(),
                });
                s.source = None;
            })
            .disabled(snap.recording || snap.take.busy()),
        );
    }
    pick
}
fn p_mic(s: &Snapshot) -> (f32, bool) {
    s.project
        .lanes
        .iter()
        .find(|l| l.source == "microphone")
        .map_or((1., false), |l| (l.gain, l.muted))
}
pub(super) fn list_add(id: PanelId) -> El {
    (if id == PanelId::Scenes {
        send_tool(
            "add-scene",
            "plus",
            "Add scene",
            false,
            RoomCommand::SceneAdd,
        )
    } else {
        tool("add-source", "plus", "Add source", false, |s| {
            open_source(s, "add", PanelId::Sources, "add-source".into())
        })
    }
    ).size(24., 24.)
}
fn compact_set_strip(s: &Studio, snap: &Snapshot) -> El {
    let p = &snap.project;
    let mut rail = row().key("compact-set-strip").min_w(0.).items_center().h(32.).gap(5.);
    let Some(target) = set_control_target(s, snap) else {
        return rail.child(title("No set selected", 12., 500., MUTED));
    };
    let set = &p.production.sets[&target.key];
    let show = target.show_id.and_then(|id| p.production.shows.get(id).map(|show| (id, show)));
    let name = crate::model::set_label(target.show_id.unwrap_or(&target.key));
    rail = rail.child(tool("edit-set", "settings", "Edit set", false, super::editor::open).size(26., 28.))
        .child(title(format!("{} · {name}", if show.is_some() { "Show" } else { "Set" }), 12., 620., TEXT));
    for control in DockControl::ALL {
        if !p.workspace.dock_control_visible(&target.key, control) { continue; }
        match control {
            DockControl::PlayerOrLayouts => {
                if let Some((id, show)) = show {
                    if let Some(player) = show_player(s, snap, id, show, set, "rail-", true) {
                        rail = rail.child(player);
                    }
                } else {
                    rail = rail.child(layout_buttons(s, snap, &target, 120., LayoutPlacement::Rail));
                }
            }
            _ => {
                let owner = target.key.clone();
                let active = s.compact_control.as_ref().is_some_and(|(set, item)| set == &owner && *item == control);
                rail = rail.child(button(control.key(), control.label(), active, move |s| {
                    s.compact_control = Some((owner.clone(), control));
                    s.slot_picker = None;
                }).h(26.));
            }
        }
    }
    rail.scroll_x()
}

fn compact_set_popover(s: &Studio, ws: &crate::workspace::Workspace, w: f32, h: f32) -> Option<El> {
    let (owner, section) = s.compact_control.as_ref()?;
    let panel = &ws.panels[&PanelId::Controls];
    let dock = &ws.docks[&panel.edge];
    if s.editing_docks || !panel.visible || dock.hidden || !dock.collapsed || !ws.dock_control_visible(owner, *section) {
        return None;
    }
    let snap = &s.live.as_ref()?.snapshot;
    let target = set_control_target(s, snap)?;
    if &target.key != owner { return None; }
    let width = (w - 16.).clamp(1., 330.);
    let content = match section {
        DockControl::Sources => {
            let p = &snap.project;
            let slots = crate::set_slots::for_pair(p, &p.production.sets[owner], &target.pair);
            if slots.is_empty() && owner != "my-first-million" {
                title("No sources in this layout", 12., 500., MUTED)
            } else {
                super::set_sources::rows(s, owner, &target.pair, &slots)
            }
        }
        DockControl::PlayerOrLayouts => return None,
        _ => set_controls_body(s, Edge::Right, width - 16., Some(*section)),
    };
    let close = |s: &mut Studio| { s.compact_control = None; s.slot_picker = None; };
    Some(theme::overlay_surface(col()).key("compact-set-popover").role("dialog").label(section.label())
        .w(width).max_h((h - 90.).max(48.)).padding(8.).radius(8.).gap(5.)
        .anchored_fit(section.key(), dock_popover_side(panel.edge), rune::Align::Start, 4.)
        .focus_return(section.key()).modal(true, close)
        .child(content.min_h(0.).scroll(Default::default()))
        .child(button("compact-set-close", "Done", false, close).self_start()))
}

fn strip(s: &Studio, id: PanelId, edge: Edge) -> El {
    let l = s.live.as_ref().unwrap();
    let snap = &l.snapshot;
    let mut r = row().h(34.).items_center().gap(4.).min_w(0.);
    match id {
        PanelId::Sources => return sources::panel(s, 0., 34.),
        PanelId::Scenes => return scenes::panel(s, 0., 34.),
        PanelId::Timeline => return super::timeline::strip(s).scroll_x(),
        PanelId::Mixer => return super::mixer::channels(s, edge, true),
        PanelId::People => return super::people::compact(s),
        PanelId::Controls => return compact_set_strip(s, snap),
        PanelId::Assistant => return super::chat::compact(s),
        PanelId::QuickControls => return super::quick_controls::rail(s, l),
        PanelId::Clips => {
            if let Some((st, _)) = &l.clip_view {
                let name = format!("Save last {}s", st.settings.seconds);
                if st.ready {
                    r = r.child(command("save-clip", name, false, RoomCommand::ClipsSave));
                } else {
                    r = r.child(
                        el().px(8.)
                            .h(28.)
                            .center()
                            .border(1., color(0x243240))
                            .radius(5.)
                            .child(title(name, 11., 500., MUTED)),
                    );
                }
                r = r
                    .child(clip_switch("buffer-clips", st.enabled))
                    .child(title(
                        format!("Clips · {}", st.recent.len()),
                        11.,
                        500.,
                        TEXT,
                    ));
            }
        }
        PanelId::Sound => {
            let desk = &l.handle.studio_audio;
            r = r.child(send_tool(
                "sounds-stop",
                "stop",
                "Stop sounds",
                false,
                RoomCommand::StudioAudio {
                    command: Audio::StopSounds,
                },
            ));
            for item in desk.room_sounds("", 0, 256).items {
                r = r.child(command(
                    format!("sound-{}", item.id),
                    item.name,
                    false,
                    RoomCommand::StudioAudio {
                        command: Audio::Trigger {
                            id: item.id,
                            mode: None,
                        },
                    },
                ));
            }
        }
        PanelId::Publish if !edge.side() => return super::publish::compact(s, r, edge),
        PanelId::Publish => return r.child(super::publish::compact_new_post(s)),
        PanelId::Dj => return dj_strip(s, r),
        _ => {
            r = r.child(command(
                format!("expand-{}", id.key()),
                id.label(),
                false,
                RoomCommand::Workspace {
                    command: WorkspaceCommand::Collapse {
                        edge,
                        collapsed: false,
                    },
                },
            ))
        }
    }
    r.scroll_x()
}
fn dock(
    s: &Studio,
    edge: Edge,
    width: f32,
    length: f32,
    ws: &crate::workspace::Workspace,
    viewport: [f32; 2],
    height: f32,
) -> El {
    if s.editing_docks {
        return edit_dock(s, ws, edge, length, width, viewport);
    }
    let ids = ws.at(edge);
    if ws.layout.tabbed[edge as usize] && ids.len()>1 && !ws.docks[&edge].collapsed {
        let current=ws.docks[&edge].active.filter(|id|ids.contains(id)).unwrap_or(ids[0]);
        let mut single=ws.clone();
        single.layout.tabbed[edge as usize]=false;
        let mut tabs=row().w_full().h(28.).items_center().gap(3.).scroll_x();
        for id in ids {
            single.panels.get_mut(&id).unwrap().visible=id==current;
            tabs=tabs.child(command(format!("tab-{}",id.key()),id.label(),id==current,
                RoomCommand::Workspace{command:WorkspaceCommand::Activate{panel:id}}).h(24.));
        }
        let h=(height-28.).max(1.);
        return theme::dock_surface(col()).child(tabs).child(dock(s,edge,width,if edge.side(){h}else{length},&single,viewport,h).size(width,h));
    }
    let mut list = theme::dock_surface(if edge.side() { col() } else { row() });
    let mut visible = ws.clone();
    // A collapsed shelf reserves the timeline's space for the active controls.
    // Expanding the shelf reveals its transport. A dedicated timeline shelf keeps it.
    if ws.docks[&edge].collapsed
        && ws.at(edge).len() > 1
        && ws.panels[&PanelId::Timeline].edge == edge
    {
        visible.panels.get_mut(&PanelId::Timeline).unwrap().visible = false;
    }
    let spans = visible.panel_spans(edge, length, false);
    for (index, &(id, _, span)) in spans.iter().enumerate() {
        if index > 0 {
            let (first, _, before) = spans[index - 1];
            list = list.child(split_handle(
                edge,
                first,
                id,
                before / (before + span).max(1.),
                (before + span).max(1.),
            ));
        }
        let frame = &ws.panels[&id];
        let mut panel = super::panel_frame::surface(id, frame);
        if id.is_monitor() || matches!(id,
            PanelId::Scenes | PanelId::Mixer | PanelId::Sources | PanelId::Timeline
            | PanelId::Assets | PanelId::Inspector | PanelId::People | PanelId::Clips | PanelId::Assistant
        ) {
            let content = if ws.docks[&edge].collapsed {
                strip(s, id, edge)
            } else {
                let panel_width = if edge.side() { width } else { span };
                let panel_height = if edge.side() { span } else { height };
                match id {
                    PanelId::People => super::people::panel(s, panel_width, panel_height),
                    PanelId::Clips => clips::panel(s, panel_width, panel_height),
                    PanelId::Assistant => super::chat::desk(s, panel_width, panel_height),
                    PanelId::Scenes => scenes::panel(s, panel_width, panel_height),
                    PanelId::Mixer => super::mixer::panel(s, panel_width, panel_height),
                    PanelId::Sources => sources::panel(s, panel_width, panel_height),
                    PanelId::Monitor => viewer::panel(s,panel_width,panel_height,ws.layout),
                    _ if id.is_monitor() => auxiliary::panel(s, id, panel_width, panel_height),
                    PanelId::Timeline => super::timeline::panel(s, panel_width, panel_height),
                    PanelId::Assets => super::timeline::assets_panel(s, panel_width, panel_height),
                    _ => super::timeline::inspector(s, panel_width, panel_height),
                }
            };
            list = list.child(panel.padding(0.).gap(0.).child(content));
            continue;
        }
        let split_publish = !edge.side() && span >= 480.;
        let composing = id == PanelId::Publish && s.publish.composing && s.quick_controls.publish.is_none();
        if id == PanelId::QuickControls && !edge.side() {
            let live = s.live.as_ref().unwrap();
            let shortcuts = if !ws.docks[&edge].collapsed && !s.compact_view(id) {
                super::quick_controls::expanded_rail(s, live, edge)
            } else {
                super::quick_controls::rail(s, live)
            };
            list = list.child(panel.padding(3.).gap(0.).child(shortcuts));
            continue;
        }
        let inline_set_header = id == PanelId::Controls && (!edge.side() || width>=555.)
            && set_control_target(s, &s.live.as_ref().unwrap().snapshot).is_some();
        let inline_publish_header = id == PanelId::Publish && split_publish
            && s.publish.scope.is_some() && !s.publish.accounts_open;
        if !ws.docks[&edge].collapsed && !composing && !inline_set_header && !inline_publish_header {
            if let Some(header) = super::panel_frame::header(s, id, frame.header, split_publish) { panel = panel.child(header); }
        }
        if ws.docks[&edge].collapsed {
            if matches!(id, PanelId::Controls | PanelId::QuickControls) { panel = panel.padding(3.).gap(0.); }
            panel = panel.child(strip(s, id, edge));
        } else if composing {
            panel = panel.child(super::publish::inline_composer(s, split_publish));
        } else if id == PanelId::Publish && split_publish {
            panel = panel.child(super::publish::panel(s, col().gap(5.), true, frame.header == crate::workspace::HeaderMode::Hidden));
        } else {
            if id == PanelId::Network {
                if let Some(switcher) = super::network::switcher(s) {
                    panel = panel.child(switcher);
                }
            }
            let body = panel_body(s, id, edge, if edge.side() { width } else { span });
            panel = if inline_set_header {
                panel.child(body)
            } else {
                panel.child(super::panel_frame::scroll_body(id, body))
            };
        }
        list = list.child(panel);
    }
    list.min_h(0.).min_w(0.)
}
fn open_clip_path(path: &std::path::Path, reveal: bool) -> anyhow::Result<String> {
    if reveal {crate::desktop_os::reveal(path)?;} else {crate::desktop_os::open(path)?;}
    Ok(String::new())
}

fn clip_file_tool(id: &str, icon: &str, label: &str, path: PathBuf, reveal: bool) -> El {
    tool(id, icon, label, false, move |s| {
        let path = path.clone();
        s.room_task(move |_| open_clip_path(&path, reveal));
    }).size(26., 26.)
}

fn clip_toggle(key: impl Into<String>, label: &'static str, enabled: bool, command: RoomCommand) -> El {
    let track = row().size(32., 18.).px(2.).radius(9.).items_center()
        .fill(color(if enabled { MINT } else { MUTED }));
    let track = if enabled { track.justify_end() } else { track };
    row().key(key.into()).role("switch").label(label).checked(enabled).focusable(true)
        .h(24.).items_center().radius(4.).focus_ring(2., 2., color(theme::SLIDER_VALUE))
        .child(track.child(el().size(14., 14.).radius(7.).fill(color(BG))))
        .on_press(move |s: &mut Studio| s.send(command.clone()))
}

pub(super) fn clip_switch(key: &'static str, enabled: bool) -> El {
    clip_toggle(key, "Clips", enabled, RoomCommand::ClipsEnable { enabled: !enabled })
}

pub(super) fn clip_settings(s: &Studio, state: &crate::clips::Status, prefix: &str) -> El {
    let cfg = &state.settings;
    let locked = state.enabled || state.saving;
    let mut lengths = super::controls::segmented_group("Clip duration").w_full();
    for n in [15, 30, 60, 120] {
        let settings = crate::clips::Settings { seconds: n, ..cfg.clone() };
        lengths = lengths.child(super::controls::segment(
            format!("{prefix}clips-{n}"),
            &format!("{n}s"),
            cfg.seconds == n,
            move |s| s.send(RoomCommand::ClipsConfigure { settings: settings.clone() }),
        ).w(0.).h(24.).px(2.).disabled(locked));
    }
    let mut formats = super::controls::segmented_group("Clip output").w_full().flex_wrap();
    for output in [crate::clips::Output::Landscape, crate::clips::Output::Vertical, crate::clips::Output::Both] {
        let settings = crate::clips::Settings { output, ..cfg.clone() };
        formats = formats.child(super::controls::segment(
            format!("{prefix}clips-{}", output.label()),
            output.label(),
            cfg.output == output,
            move |s| s.send(RoomCommand::ClipsConfigure { settings: settings.clone() }),
        ).h(24.).px(4.).disabled(locked));
    }
    let root = s.live.as_ref().unwrap().handle.root.clone();
    let folder = cfg.directory(&root);
    let default_folder = cfg.folder.is_none();
    let path = folder.display().to_string();
    let initial_directory = folder.clone();
    let change = button(format!("{prefix}clips-folder"), "Change", false, |_| {})
        .label("Change clips folder")
        .h(22.)
        .help("Change clips folder")
        .disabled(locked)
        .on_press_tx(move |_: &mut Studio, tx| {
            let root = root.clone();
            let options = rune::FileDialogOptions {
                title: "Choose clips folder".into(),
                directory: Some(initial_directory.clone()),
                ..Default::default()
            };
            tx.open_folder(options, move |s: &mut Studio, result, _| {
                let Some(live) = s.live.as_ref().filter(|live| live.handle.root == root) else { return; };
                match result {
                    Ok(Some(folder)) => {
                        if let Some((status, _)) = &live.clip_view {
                            if !status.enabled && !status.saving {
                                let mut settings = status.settings.clone();
                                settings.folder = Some(folder);
                                s.send(RoomCommand::ClipsConfigure { settings });
                            }
                        }
                    }
                    Ok(None) => {}
                    Err(error) => s.error = error.to_string(),
                }
            });
        });
    let reveal = tool(&format!("{prefix}clips-show-folder"), "folder", "Open clips folder in Finder", false, move |s| {
        let folder = folder.clone();
        s.room_task(move |_| {
            if default_folder { std::fs::create_dir_all(&folder)?; }
            open_clip_path(&folder, false)
        });
    }).size(22., 22.);
    let queue = crate::clips::Settings { queue_for_publish: !cfg.queue_for_publish, ..cfg.clone() };
    let mut content = col().gap(4.).min_w(0.).padding(5.).radius(6.).fill(color(PANEL));
    if locked {
        let reason = if state.enabled { "Stop rolling to edit settings." } else { "Finish saving to edit settings." };
        content = content.child(title(reason, 10., 500., MUTED).wrap());
    }
    content
        .child(title("Duration", 11., 550., MUTED))
        .child(lengths.opacity(if locked { 0.65 } else { 1. }))
        .child(title("Output", 11., 550., MUTED))
        .child(formats.opacity(if locked { 0.65 } else { 1. }))
        .child(row().gap(4.).items_center()
            .child(title("Clips folder", 11., 550., MUTED).grow(1.))
            .child(reveal)
            .child(change.opacity(if locked { 0.65 } else { 1. })))
        .child(title(&path, 11., 500., TEXT).help(path.clone()))
        .child(row().items_center().gap(4.)
            .child(title("Local publish queue", 11., 550., MUTED).grow(1.))
            .child(clip_toggle(
                format!("{prefix}clips-local-queue"), "Local publish queue", cfg.queue_for_publish,
                RoomCommand::ClipsConfigure { settings: queue },
            ).disabled(locked).opacity(if locked { 0.65 } else { 1. })))
}

pub(super) fn clip_actions(s: &Studio) -> Option<El> {
    let (state, _) = s.live.as_ref()?.clip_view.as_ref()?;
                let hint = if state.saving {
                    "Saving…".into()
                } else if state.enabled && state.ready {
                    format!("Rolling · {}:{:02}", state.elapsed / 60, state.elapsed % 60)
                } else if state.enabled {
                    "Buffering…".into()
                } else {
                    String::new()
                };
                Some(row()
                        .items_center()
                        .gap(4.)
                        .child(title(hint, 11., 500., MUTED))
                        .child(clip_switch("clips-enable", state.enabled))
                        .child(
                            tool(
                                "clip-settings",
                                "settings",
                                "Clips settings",
                                s.clip_settings,
                                |s| s.clip_settings = !s.clip_settings,
                            )
                            .size(26., 26.),
                        ),
                )
}
fn show_clock(seconds: f64) -> String {
    let seconds = seconds.max(0.) as u64;
    if seconds >= 3600 { format!("{}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60) }
    else { format!("{}:{:02}", seconds / 60, seconds % 60) }
}

pub(super) fn show_controller(s: &Studio, snap: &Snapshot, show_id: &str,
    show: &producer_production_contract::Show, set: &producer_production_contract::Set, prefix: &str) -> Option<El> {
    show_player(s, snap, show_id, show, set, prefix, false)
}

fn show_player(s: &Studio, snap: &Snapshot, show_id: &str, show: &producer_production_contract::Show,
    set: &producer_production_contract::Set, prefix: &str, compact: bool) -> Option<El> {
    let segments = &show.segments;
    let active = snap.program_kind == "show" && snap.project.playing_segment.as_ref()
        .is_some_and(|(id, _)| id == show_id);
    let entry = match snap.project.playing_segment.as_ref().filter(|_| active) {
        Some((_, id)) => Some(id.as_str()),
        None => snap.project.show_entry_segment(show_id).map(|segment| segment.id.as_str()),
    };
    let index = entry.and_then(|id| segments.iter().position(|part| part.id == id)).unwrap_or(0);
    let current = segments.get(index)?;
    let duration = snap.project.segment_duration(show_id, current);
    let elapsed = if !active { 0. } else if let Some(limit) = duration {
        snap.program_position.clamp(0., limit)
    } else { snap.segment_elapsed };
    let playing = active && snap.program_playing;
    let finished = active && index + 1 == segments.len() && duration.is_some_and(|d| elapsed >= d);
    let expanded = s.expanded_rundown.as_deref() == Some(show_id);
    let run = |i: usize, paused: bool, restart: bool| RoomCommand::RunSegment {
        show: show_id.to_owned(), segment: segments[i].id.clone(), paused, restart, layout: None,
    };
    let play = if !active || finished { run(if finished { 0 } else { index }, false, true) } else {
        RoomCommand::ShowPlayback { show: show_id.to_owned(), segment: current.id.clone(), playing: !playing }
    };
    let toggle = if playing { ("pause", "Pause show") } else if active && !finished {
        ("play", "Resume show")
    } else { ("play", "Play show") };
    let id = show_id.to_owned();
    let header = row().key(format!("{prefix}rundown-{show_id}")).role("button").focusable(true)
        .label(format!("{} rundown · {}", if expanded { "Collapse" } else { "Expand" }, current.title))
        .help(if expanded { "Hide other segments" } else { "Show all segments" })
        .items_center().gap(6.).px(8.).h(30.).radius(5.).hover_fill(color(theme::SELECTED_HOVER))
        .child(glyph("timeline", 14., MUTED)).child(title("Segments", 13., 650., TEXT).grow(1.))
        .child(title(format!("Segment {} of {}", index + 1, segments.len()), 10., 550., MUTED))
        .child(glyph(if expanded { "chevron-up" } else { "chevron-down" }, 13., MUTED))
        .on_press(move |s: &mut Studio| s.expanded_rundown = (!expanded).then(|| id.clone()));
    let status = if !active { "READY" } else if finished { "FINISHED" } else if playing { "PLAYING" } else { "PAUSED" };
    let mut summary = row().items_center().gap(7.);
    if let Some(image) = s.set_library.shot_image(s.live.as_ref().unwrap(), &show.set, set, None, &current.landscape, 54., 31.) { summary = summary.child(image); }
    summary = summary.child(col().min_w(0.).gap(2.).grow(1.)
        .child(title(status, 9., 650., if playing { MINT } else { MUTED }))
        .child(title(current.title.clone(), 13., 650., TEXT)));
    let mut timing = row().key(format!("{prefix}segment-time")).items_center().gap(7.);
    if let Some(limit) = duration {
        timing = timing.child(el().grow(1.).h(4.).radius(2.).clip_rounded(2.).fill(color(theme::SLIDER_RAIL_COMPACT))
            .child(el().h_full().w_frac((elapsed / limit.max(0.001)).clamp(0.,1.) as f32).fill(color(MINT))))
            .child(title(format!("{} / {}",show_clock(elapsed),show_clock(limit)), 11., 620., TEXT));
    } else {
        timing = timing.child(title("Open-ended", 10., 520., MUTED).grow(1.))
            .child(title(show_clock(elapsed), 11., 620., TEXT));
    }
    let control = |name: &str, icon: &str, label: &str, accent: bool, command: RoomCommand, available: bool| {
        send_tool(&format!("{prefix}show-{show_id}-{name}"), icon, label, accent, command)
            .size(30., 27.).opacity(if available { 1. } else { 0.32 }).disabled(!available)
    };
    let transport = row().items_center().gap(3.).h(31.)
        .child(control("previous", "previous", "Previous segment", false, run(index.saturating_sub(1), !playing, false), active && index > 0))
        .child(control("play-pause", toggle.0, toggle.1, true, play, true))
        .child(control("next", "next-track", "Next segment", false, run((index + 1).min(segments.len()-1), !playing, false), active && index + 1 < segments.len()))
        .child(control("restart", "restart", "Restart show from the first segment", false, run(0, false, true), active));
    if compact {
        return Some(row().items_center().gap(4.).child(transport)
            .child(title(current.title.clone(), 12., 600., TEXT))
            .child(title(show_clock(elapsed), 11., 500., MUTED)));
    }
    let transport = transport.child(el().min_w(0.).grow(1.))
        .child(col().gap(1.).child(title("Show time", 9., 550., MUTED))
            .child(title(show_clock(if active { snap.show_elapsed } else { 0. }), 11., 650., TEXT)));
    let mut player = col().gap(7.).px(7.).py(6.).min_w(0.).radius(6.)
        .fill(color(theme::TOOL)).child(summary).child(timing).child(transport);
    if prefix.is_empty() && show.set == "my-first-million" {
        player = player.child(host_direction_settings(s, snap, show_id, &current.id));
    }
    let mut panel = col().gap(3.).py(4.).min_w(0.).radius(8.)
        .border(1., color(theme::SLIDER_RAIL_COMPACT)).fill(color(SURFACE)).px(4.).child(header).child(player);
    if expanded {
        for (i, segment) in segments.iter().enumerate() {
            let is_current = i == index;
            let item = row().key(format!("{prefix}run-{show_id}-{}", segment.id)).role("button").focusable(true)
                .label(format!("{} · {}", if is_current && active { status } else { "Take" }, segment.title))
                .items_center().gap(7.).px(8.).h(29.).radius(4.)
                .fill(color(if is_current { theme::TOOL_SELECTED } else { SURFACE })).hover_fill(color(theme::SELECTED_HOVER))
                .child(title(format!("{:02}", i + 1), 10., 550., MUTED))
                .child(title(segment.title.clone(), 11., 600., if is_current { MINT } else { TEXT }).grow(1.).min_w(0.))
                .child(if is_current && active { el().size(6.,6.).radius(3.).fill(color(MINT)) } else { glyph("play", 10., MUTED) });
            let cmd = run(i, false, false);
            panel = panel.child(item.on_press(move |s: &mut Studio| {
                if !is_current || !active { s.send(cmd.clone()); }
            }));
        }
    }
    if expanded && current.sequence.is_some() {
        panel = panel.child(row().items_center().gap(4.).px(5.)
            .child(title("Timing", 10., 560., MUTED).grow(1.))
            .child(command(format!("{prefix}segment-timing-{show_id}"), if duration.is_some() { "Timed" } else { "Open-ended" },
                duration.is_some(), RoomCommand::SegmentTiming { show: show_id.into(), segment: current.id.clone(), timed: duration.is_none() })
                .help(if duration.is_some() { "Make this segment open-ended" } else { "Use the authored duration" })));
    }
    Some(panel)
}
fn host_direction_settings(s: &Studio, snap: &Snapshot, show: &str, segment: &str) -> El {
    let settings = &snap.project.mfm_direction;
    let enabled = snap.project.speaker_segments.get(show).is_some_and(|ids| ids.contains(segment));
    let configure = |enabled, settings| RoomCommand::MfmDirection { show: show.into(), segment: segment.into(), enabled, settings };
    let mut b = col().gap(4.).child(row().gap(4.).items_center()
        .child(glyph("waveform", 15., MUTED))
        .child(title("Follow active speaker", 12., 600., TEXT).grow(1.))
        .child(command(format!("auto-host-shots-{show}-{segment}"), if enabled { "On" } else { "Off" }, enabled,
            configure(!enabled, settings.clone())).help("Automatically follow Shaan and Sam during this segment")));
    let p = &snap.project;
    let missing = settings.microphones.iter().any(|id| if id == "rtc-guest" { !snap.guest_audio_received } else { !slot_ready(snap,id) });
    if enabled && missing {
        b = b.child(title("Assign both host microphones in Sources.", 11., 520., MUTED));
    } else if enabled && settings.microphones.iter().any(|id| p.lanes.iter().find(|l| &l.source == id).is_some_and(|l| l.muted || l.gain <= 0.)) {
        b = b.child(title("Unmute the host microphones in Mixer.", 11., 520., MUTED));
    }
    b
}
pub(super) fn edit_set_button() -> El {
    tool("edit-set", "settings", "Edit set", false, super::editor::open).size(22., 22.)
}

fn set_controls_header(snap: &Snapshot, show_id: Option<&str>, key: &str, pair: &crate::model::SetLayoutPair, on: bool, width: f32, shelf: bool) -> El {
    let project = &snap.project;
    let owner = key.to_owned();
    let picker = row().key("prepare-set").role("button").focusable(true)
        .label("Prepare another set").help("Select a set to prepare off air")
        .min_w(0.).grow(1.).items_center().gap(frame::GAP).h(26.).px(5.)
        .radius(frame::CONTROL).hover_fill(color(SURFACE))
        .child(title(crate::model::set_label(show_id.unwrap_or(key)), 14., 650., TEXT))
        .child(glyph("chevron-down",12.,MUTED))
        .on_press_tx(move |s:&mut Studio,tx| {
            let Some(live)=&s.live else {return};
            let mut menu=rune::PopupMenu::new();
            for id in live.snapshot.project.production.sets.keys().filter(|id| id.as_str()!="room-scene") {
                menu=menu.item(rune::PopupItem::new(id,crate::model::set_label(id)).checked(id==&owner));
            }
            tx.popup_menu(menu, "prepare-set", |s:&mut Studio,choice,_| {
                let (Some(id), Some(live))=(choice,&s.live) else {return};
                let p=&live.snapshot.project;
                if !p.production.sets.contains_key(id) {return;}
                s.slot_picker=None;
                s.set_selection = if p.mounted_set.as_deref()==Some(id) {None} else {
                    Some(super::editor::ControllerSelection::new(p.active_scene.clone(),id.to_owned(),
                        p.default_set_selection(id),None))
                };
            });
        });
    let mut heading = row().items_center().gap(frame::GAP).child(picker);
    heading = heading.child(tool("open-second-controller", "screen", "Open second controller", false,
        |s| super::second_controller::sync(s, true)).size(26., 26.));
    if shelf || !project.workspace.layout.panel_labels || project.workspace.panels[&PanelId::Controls].header == crate::workspace::HeaderMode::Hidden {
        heading = heading.child(edit_set_button());
    }

    let mut status = row().key("set-header-status").items_center().gap(5.);
    let active = snap.program_segment.as_ref()
        .filter(|_| snap.program_kind == "show")
        .and_then(|(id, segment)| {
            let show = project.production.shows.get(id)?;
            (show_id == Some(id.as_str()) && show.set == key).then_some((id, segment, show))
        });
    if let Some((show_id, current, show)) = active {
        let running = snap.program_playing;
        let finished = !running && show.segments.last().is_some_and(|last| {
            &last.id == current && project.segment_duration(show_id, last)
                .is_some_and(|duration| snap.program_position >= duration)
        });
        let label = if running { "Running" } else if finished { "Finished" } else { "Paused" };
        if running {
            status = status.child(el().size(6., 6.).radius(3.).fill(color(MINT)));
        }
        status = status
            .child(title(label, 11., 600., if running { MINT } else { TEXT }))
            .child(title(show_clock(snap.show_elapsed), 11., 600., TEXT).key("set-show-time"))
            .child(title("·", 11., 500., MUTED));
    } else if let Some(set) = project.production.sets.get(key) {
        let (dot, state) = LayoutStatus::for_pair(snap, set, pair).appearance();
        status = status.child(el().size(6., 6.).radius(3.).fill(color(dot)).label(state).help(state));
    }
    status = status.child(title(if on { "On output" } else { "Prepared" }, 10., 500., MUTED));

    let scene = project.active_scene.clone();
    let set_id = key.to_owned();
    let selected_show = show_id.map(str::to_owned);
    let opener = show_id.and_then(|id| project.show_entry_segment(id).map(|segment| (id.to_owned(), segment.id.clone())));
    let layouts = pair.clone();
    let action_label = if on { "Switch output to studio scene" } else { "Show set on output" };
    let mut action = row().key("control-set-output").role("button").focusable(true)
        .label(action_label).help(action_label).h(24.).px(6.).gap(4.).items_center().radius(5.)
        .fill(color(SURFACE)).hover_fill(color(theme::GRIP_HOVER))
        .child(glyph(if on { "back" } else { "studio" }, 12., MUTED));
    if shelf || width >= 245. {
        action = action.child(title(if on { "Studio scene" } else if show_id.is_some() { "Take show" } else { "Take set" }, 10., 580., TEXT));
    }
    action = action.on_press(move |s: &mut Studio| {
        s.set_selection = Some(super::editor::ControllerSelection::new(scene.clone(), set_id.clone(), layouts.clone(), selected_show.clone()));
        if !on {
            if let Some((show, first)) = &opener {
                s.send(RoomCommand::RunSegment { show: show.clone(), segment: first.clone(), paused: true, restart: true, layout: None });
                return;
            }
        }
        s.send(RoomCommand::SetMount {
            id: (!on).then(|| set_id.clone()),
            layout: (!on).then(|| layouts.clone()),
        });
    });
    let output = match snap.program_kind.as_str() {
        "timeline" => "Timeline on output".into(),
        "show" => "Show on output".into(),
        "set" => project.mounted_set.as_deref().map(|id| format!("On output · {}", crate::model::set_label(id)))
            .unwrap_or_else(|| "Studio scene on output".into()),
        _ => "Studio scene on output".into(),
    };
    let mut actions = row().items_center().h(24.).gap(3.);
    if !on && snap.program_kind == "set" && project.mounted_set.is_some() {
        actions = actions.child(tool("configure-output-set", "studio", "Configure set on output", false,
            |s| s.set_selection = None).size(22., 22.).help(output.clone()));
    }
    actions = actions.child(action);
    let status = status.min_w(0.).h(16.).help(output);
    if width >= 555. {
        return col().key("set-controls-header").w_full().gap(frame::GAP)
            .child(row().items_center().h(30.).gap(10.)
                .child(heading.min_w(0.).grow(1.)).child(status).child(actions))
            .child(el().key("set-header-divider").h(1.).w_full().fill(color(theme::SEAM)));
    }
    let header = col().key("set-controls-header").min_w(0.).gap(5.).child(heading.h(if shelf { 26. } else { 23. }));
    let header = if shelf {
        header.child(status).child(actions.self_start())
    } else {
        header.child(row().h(24.).items_center().gap(4.).child(status.grow(1.)).child(actions))
    };
    header.child(el().key("set-header-divider").h(1.).w_full().fill(color(theme::SEAM)))
}

fn set_disclosure(id: &str, name: &str, detail: &str, open: bool, toggle: impl Fn(&mut Studio) + 'static) -> El {
    row().key(id.to_owned()).label(format!("{} {name}", if open { "Collapse" } else { "Expand" }))
        .role("button").focusable(true).items_center().gap(5.).h(27.).px(5.).radius(5.)
        .hover_fill(color(SURFACE)).child(title(name, 12., 640., TEXT))
        .child(title(detail, 10., 500., MUTED).grow(1.))
        .child(glyph(if open { "chevron-up" } else { "chevron-down" }, 13., MUTED)).on_press(toggle)
}

pub(super) fn poll_controller_text(s: &mut Studio) -> bool {
    let Some(live) = &mut s.live else { return false };
    let mut changed = false;
    s.pending_controller_text.retain(|key, (submitted, reply)| {
        match reply.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return true,
            Ok(result) if result["ok"] == true => {
                live.snapshot = live.handle.snapshot();
                if s.controller_edits.get(key).is_some_and(|draft| draft.text == *submitted) {
                    s.controller_edits.remove(key);
                }
            }
            Ok(result) => s.error = result["error"].as_str().unwrap_or("Couldn’t save the field").into(),
            Err(_) => s.error = "The studio closed before the field was saved.".into(),
        }
        changed = true;
        false
    });
    changed
}

fn authored_controls(s: &Studio, set: &str, controller: &producer_production_contract::SetController, layouts: Option<&crate::model::SetLayoutPair>) -> El {
    use producer_production_contract::{FieldInput, Value};
    let values = s.live.as_ref().and_then(|l| l.snapshot.project.controller_values.get(set));
    let mut panel = col().w_full().gap(4.);
    let visible = |id: &String| controller.fields.get(id).is_some_and(|field|
        layouts.is_none_or(|pair| field.bindings.is_empty() || field.bindings.iter().any(|binding|
            binding.layouts.is_empty() || pair.ids().iter().any(|id| binding.layouts.iter().any(|layout| layout == id)))));
    for section in &controller.sections {
        if !section.controls.is_empty() && !section.controls.iter().any(visible) { continue; }
        let key = format!("controller/{set}/sections/{}", section.id);
        let open = section.collapsed == s.controller_folds.contains(&key);
        let toggle = key.clone();
        panel = panel.child(set_disclosure(&key, &section.label, "", open, move |s| {
            if !s.controller_folds.remove(&toggle) { s.controller_folds.insert(toggle.clone()); }
        }));
        if !open { continue; }
        for id in section.controls.iter().filter(|id| visible(id)) {
            let Some(spec) = controller.fields.get(id) else { continue; };
            let key = format!("controller/{set}/fields/{id}");
            let current = values.and_then(|v| v.get(id)).filter(|v| spec.input.accepts(v))
                .cloned().unwrap_or_else(|| spec.input.default_value());
            let set = set.to_owned();
            let field = id.clone();
            match (&spec.input, current) {
                (FieldInput::Text { .. }, Value::Text(text)) => {
                    let edit = key.clone();
                    let initial = TextEdit::new(text);
                    let draft = s.controller_edits.get(&key).unwrap_or(&initial);
                    let input = text_input(draft, TextStyle::new(13., 450.)).key(key.clone())
                        .label(spec.label.clone()).grow(1.).min_w(0.).h(32.).px(8.).radius(5.)
                        .fill(color(SURFACE)).color(color(TEXT)).focus_ring(2., 1., color(MINT))
                        .on_edit(move |s: &mut Studio| s.controller_edits.entry(edit.clone()).or_insert_with(|| initial.clone()));
                    let dirty = s.controller_edits.contains_key(&key) && !s.pending_controller_text.contains_key(&key);
                    panel = panel.child(title(&spec.label, 12., 550., TEXT)).child(row().gap(4.)
                        .child(input).child(button(format!("{key}/apply"), "Apply", false, move |s| {
                            let (Some(live), Some(draft)) = (&s.live, s.controller_edits.get(&key)) else { return };
                            let text = draft.text.clone();
                            match live.handle.submit(RoomCommand::ControllerValue {
                                set: set.clone(), field: field.clone(), value: Value::Text(text.clone()),
                            }) {
                                Ok(reply) => { s.pending_controller_text.insert(key.clone(), (text, reply)); }
                                Err(error) => s.error = error.to_string(),
                            }
                        }).disabled(!dirty)));
                }
                (FieldInput::Slider { min, max, .. }, Value::Number(value)) => {
                    let shown = s.controller_scrubs.get(&(set.clone(), field.clone())).map_or(value, |drag| drag.value);
                    panel = panel.child(title(format!("{}   {shown:.1}", spec.label), 12., 550., TEXT))
                        .child(controller_slider(&key, &spec.label, set, field, shown, *min, *max));
                }
                _ => {}
            }
        }
    }
    panel
}

fn layout_zoom_control(key: &str, label: &str, percent: u16, default: u16, op: impl Fn(u16) -> RoomCommand) -> El {
    let prefix = format!("shot-zoom-{key}");
    let step = |direction: &str, glyph: &str, next| {
        command(format!("{prefix}-{direction}"), glyph, false, op(next)).size(22., 23.).padding(0.)
            .label(format!("Zoom {label} {direction}")).disabled(next == percent)
    };
    row().w_full().items_center().gap(3.)
        .child(title(label, 11., 550., TEXT).grow(1.))
        .child(step("out", "−", percent.saturating_sub(10).max(100)))
        .child(command(format!("{prefix}-reset"), format!("{:.1}×", f32::from(percent)/100.), false, op(default))
            .size(32., 23.).padding(0.).help(format!("Reset {label} zoom")))
        .child(step("in", "+", (percent + 10).min(300)))
}

fn qa_question_control(s: &Studio, layout: &str, current: [&str; 2]) -> El {
    let base = col().w_full().gap(5.).child(title("Question", 12., 550., TEXT));
    let Some(draft) = &s.qa_question else {
        let lines = current.map(str::to_owned);
        return base.child(button("qa-edit-question", "Edit question", false, move |s| {
            s.qa_question = Some(lines.clone().map(TextEdit::new));
        }));
    };
    let layout = layout.to_owned();
    base
        .child(field("qa-line-one", &draft[0], |s| &mut s.qa_question.as_mut().unwrap()[0]))
        .child(field("qa-line-two", &draft[1], |s| &mut s.qa_question.as_mut().unwrap()[1]))
        .child(row().gap(5.)
            .child(button("qa-apply-question", "Apply question", false, move |s| {
                if let Some(draft) = &s.qa_question {
                    let lines = std::array::from_fn(|i| draft[i].text.clone());
                    s.send(RoomCommand::AicQuestion { layout: layout.clone(), lines });
                }
            }))
            .child(button("qa-close-question", "Done", false, |s| s.qa_question = None)))
}

pub(super) struct SetControlTarget<'a> {
    pub key: String,
    pub pair: crate::model::SetLayoutPair,
    pub show_id: Option<&'a str>,
    pub running: bool,
    pub set_on_output: bool,
}

pub(super) fn set_control_target<'a>(s: &'a Studio, snap: &'a Snapshot) -> Option<SetControlTarget<'a>> {
    let p = &snap.project;
    let (key, pair) = super::editor::selection(s, p)?;
    let show_id = super::editor::controller_show(s, snap, &key);
    let running = snap.program_kind == "show" && snap.program_segment.as_ref().is_some_and(|(id, _)| Some(id.as_str()) == show_id);
    let same_set = p.mounted_set.as_deref() == Some(key.as_str());
    let set_on_output = show_id.is_none() && snap.program_kind == "set" && same_set;
    let pair = if running || (same_set && snap.active_host_shot.is_some()) {
        snap.program_layout.clone().unwrap_or(pair)
    } else if same_set && snap.program_kind == "set" {
        p.mounted_layout.clone().unwrap_or_else(|| p.default_set_selection(&key))
    } else {
        pair
    };

    Some(SetControlTarget { key, pair, show_id, running, set_on_output })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LayoutStatus {
    Ready,
    NeedsSource,
    GuestFailed,
    InvalidLayout,
}

impl LayoutStatus {
    pub(super) fn for_pair(snap: &Snapshot, set: &producer_production_contract::Set, pair: &crate::model::SetLayoutPair) -> Self {
        if !pair.exists_in(set) {
            return Self::InvalidLayout;
        }
        let mut status = Self::Ready;
        for slot in crate::set_slots::for_pair(&snap.project, set, pair) {
            if !slot_ready(snap, &slot.source) {
                if matches!(snap.project.production.sources.get(&slot.source), Some(
                    producer_production_contract::Source::Live { role: producer_production_contract::Role::Guest }
                )) && snap.producer_rtc["phase"] == "failed" {
                    return Self::GuestFailed;
                }
                status = Self::NeedsSource;
            }
        }
        status
    }

    fn appearance(self) -> (u32, &'static str) {
        match self {
            Self::Ready => (MINT, "Ready"),
            Self::NeedsSource => (0xe9b666, "Needs source"),
            Self::GuestFailed => (0xf27a78, "Guest connection failed"),
            Self::InvalidLayout => (0xf27a78, "Layout unavailable"),
        }
    }
}

// The outline identifies the selected layout. The dot reports readiness independently.
pub(super) fn layout_tile(
    id: String, name: &str, thumbnail: Option<El>, status: LayoutStatus, selected: bool,
    thumbnail_above: bool,
) -> El {
    let (dot, status_text) = status.appearance();
    let caption = row().min_w(0.).items_center().gap(5.)
        .child(title(name, 11., if selected { 620. } else { 500. }, TEXT).grow(1.).min_w(0.).truncate())
        .child(el().size(6., 6.).radius(3.).fill(color(dot)));
    let mut tile = if thumbnail_above { col() } else { row().items_center().h(34.) };
    if let Some(image) = thumbnail {
        tile = tile.child(image);
    }
    let description = format!("{name} · {status_text}");
    tile.key(id).role("button").label(&description).help(description)
        .focusable(true).checked(selected).focus_selected(selected)
        .min_w(0.).gap(5.).padding(4.).radius(frame::RADIUS)
        .fill(color(if selected {theme::TRACK_SELECTED} else {theme::TRACK}))
        .border(1., color(if selected { MINT } else { theme::SEAM }))
        .hover_fill(color(theme::GRIP_HOVER)).press_fill(color(theme::ROW))
        .focus_ring(2., 2., color(theme::SLIDER_VALUE))
        .child(if thumbnail_above { caption.w_full() } else { caption.grow(1.) })
}

#[derive(Clone, Copy)]
pub(super) enum LayoutPlacement { Panel, Shortcut(usize), Rail }

pub(super) fn layout_buttons(
    s: &Studio,
    snap: &Snapshot,
    target: &SetControlTarget<'_>,
    shot_area: f32,
    placement: LayoutPlacement,
) -> El {
    let p = &snap.project;
    let SetControlTarget { key, pair, show_id, running, set_on_output } = target;
    let (show_id, running, set_on_output) = (*show_id, *running, *set_on_output);
    let mounted = snap.program_kind == "set" && p.mounted_set.as_ref() == Some(key);
    let on = running || mounted;
    let set = &p.production.sets[key];
    let columns = ((shot_area + frame::GAP) / if shot_area >= 375. {168.} else {117.}).floor().clamp(1., 5.);
    let shot_width = ((shot_area - (columns - 1.) * frame::GAP) / columns).floor().clamp(50., 294.);
    let compact = !matches!(placement, LayoutPlacement::Panel);
    let thumb_width = if compact { 40. } else { shot_width - 10. };
    let in_rail = matches!(placement, LayoutPlacement::Rail);
    let prefix = if in_rail { "rail-" } else if compact { "quick-" } else { "" };
    let cards = p.set_layout_choices(key).into_iter().map(|layout| {
        let k = key.clone();
        let scene = p.active_scene.clone();
        let chosen = layout.pair;
        let show_segment = p.playing_segment.clone().filter(|_| running);
        let selected_show = show_id.map(str::to_owned);
        let active = chosen == *pair;
        let snap_directed = snap.active_host_shot.is_some();
        let name = if key == "my-first-million" && chosen.landscape == "landscape" { "Two hosts" } else { &layout.label };
        let rows = s.compact_view(if compact { PanelId::QuickControls } else { PanelId::Controls });
        let thumbnail = if rows { None } else {
            s.set_library.shot_image(s.live.as_ref().unwrap(), key, set, None, &chosen.landscape, thumb_width, thumb_width * 9. / 16.)
        };
        let status = LayoutStatus::for_pair(snap, set, &chosen);
        let mut item = layout_tile(format!("{prefix}layout-{}", chosen.landscape), name, thumbnail, status, active, !compact && !rows);
        if compact {
            item = item.disabled(active && !running && (!mounted || !snap_directed));
        } else {
            item = item.w(shot_width);
        }
        item.on_press(move |s: &mut Studio| {
                if let Some((show, segment)) = &show_segment {
                    s.send(RoomCommand::ShowLayout { show: show.clone(), segment: segment.clone(), layout: Some(chosen.clone()) });
                } else if mounted && !set_on_output && (!active || snap_directed) {
                    s.send(RoomCommand::MountedLayout { id: k.clone(), layout: chosen.clone() });
                } else if set_on_output && (!active || snap_directed) {
                    s.set_selection = None;
                    s.send(RoomCommand::SetMount {
                        id: Some(k.clone()),
                        layout: Some(chosen.clone()),
                    });
                } else if !on && !active {
                    s.set_selection = Some(super::editor::ControllerSelection::new(scene.clone(), k.clone(), chosen.clone(), selected_show.clone()));
                }
            })
    });
    if in_rail {
        return cards.fold(row().gap(4.).items_center(), |rail, card| rail.child(card.w(116.).min_w(116.).h(28.)));
    }
    let LayoutPlacement::Shortcut(columns) = placement else {
        return cards.fold(row().flex_wrap().gap(frame::GAP), |grid, card| grid.child(card));
    };

    // Size these cards against the actual inner width of the expanded editor.
    // The outer dock width includes padding and can make a wrapped card spill.
    let mut grid = col().w_full().min_w(0.).gap(5.);
    let mut cards = cards.peekable();
    while cards.peek().is_some() {
        let mut line = row().w_full().min_w(0.).gap(5.);
        for _ in 0..columns {
            let mut cell = col().w(0.).min_w(0.).grow(1.);
            if let Some(card) = cards.next() {
                cell = cell.child(card.w_full());
            }
            line = line.child(cell);
        }
        grid = grid.child(line);
    }
    grid
}

fn set_controls_body(s: &Studio, edge: Edge, width: f32, section: Option<DockControl>) -> El {
    let l = s.live.as_ref().unwrap();
    let snap = &l.snapshot;
    let p = &snap.project;
    let mut b = col().gap(4.).min_w(0.);
    if let Some(target) = set_control_target(s, snap) {
        let SetControlTarget { key, pair, show_id, running, set_on_output } = &target;
        let (show_id, running, set_on_output) = (*show_id, *running, *set_on_output);
        let on = running || set_on_output;
        let set = &p.production.sets[key];
        let wide = width >= 555. && section.is_none();
        let shelf = !edge.side() || wide;
        // Allow compact shelves to pan across the three panes once their controls
        // reach their minimum usable widths. Each pane scrolls vertically on its own.
        let padding = if theme::orbital() { 16. } else { 12. };
        let usable = (width - padding - 26.).max(0.); // two seams and four 6-point gaps
        let extra = (usable - 485.).max(0.);
        let overview_width = 150. + extra * 0.25;
        let center_width = 205. + extra * 0.35;
        let end_width = 130. + extra * 0.40;
        let header = set_controls_header(snap, show_id, key, pair, on, width, shelf);
        if section == Some(DockControl::SetControls) { return header; }
        let mut players = Vec::new();
        if let Some((id, show)) = show_id.and_then(|id| p.production.shows.get(id).filter(|show| &show.set == key).map(|show| (id, show))) {
            if let Some(player) = show_controller(s, snap, id, show, set, "") {
                players.push(player);
            }
        }
        let has_show = !players.is_empty();
        let dual = wide && !has_show;
        let center_width = if dual {((width-padding-13.) * 0.60).floor()} else {center_width};
        let end_width = if dual {width-padding-13.-center_width} else {end_width};
        b = b.gap(8.);
        let shots_open = !s.folded_shots.contains(key);
        let layout_open = section == Some(DockControl::LayoutControls) || s.expanded_layout_controls.contains(key);
        let choices = p.set_layout_choices(key);
        let active_shot = choices.iter().find(|choice| choice.pair == *pair)
            .map(|choice| if key == "my-first-million" && pair.landscape == "landscape" { "Two hosts" } else { &choice.label }).unwrap_or("");
        let owner = key.clone();
        let mut shot_heading = row().items_center().h(27.).gap(3.).child(set_disclosure("set-shots-toggle", "Layouts",
            if shots_open { "" } else { active_shot }, shots_open, move |s| {
                if shots_open { s.folded_shots.insert(owner.clone()); } else { s.folded_shots.remove(&owner); }
            }).grow(1.).min_w(0.));
        if let Some((show, segment)) = p.playing_segment.clone().filter(|_| running && p.shot_override.is_some()) {
            shot_heading = shot_heading.child(send_tool("follow-show-layout", "back", "Follow rundown", false,
                RoomCommand::ShowLayout { show, segment, layout: None }).size(23., 23.));
        }
        let mut shots = col().min_w(0.).gap(4.).child(shot_heading);
        let shot_area = if shelf {
            if has_show { end_width } else { center_width }
        } else { width - 20. };
        let slots = crate::set_slots::for_pair(p, set, pair);
        if shots_open {
            shots = shots.child(layout_buttons(s, snap, &target, shot_area, LayoutPlacement::Panel));
        }
        let mut sources = super::set_sources::rows(s,key,pair,&slots);
        if let Some(cues) = super::show_cues::rows(key, set, on, snap) {
            let owner = key.clone();
            let open = !s.folded_global_controls.contains(key);
            let mut global = col().gap(4.).min_w(0.).child(set_disclosure(
                "set-global-toggle", "Global", "", open, move |s| {
                    if open { s.folded_global_controls.insert(owner.clone()); }
                    else { s.folded_global_controls.remove(&owner); }
                },
            ));
            if open { global = global.child(cues); }
            sources = col().gap(8.).min_w(0.).child(global).child(sources);
        }
        let mut b = col().gap(5.);
        let uses = |uniform: &str| {
            on && pair.ids().iter().any(|id|set.output_graphs.get(*id).and_then(|g|set.graphs.get(g)).is_some_and(|g|g.passes.iter().any(|pass|matches!(pass,producer_production_contract::GraphPass::Fragment{shader,..} if shader.contains(uniform)))))
        };
        let cam = f32::from_bits(l.handle.host_zoom.load(Ordering::Relaxed));
        let screen = f32::from_bits(l.handle.screen_zoom.load(Ordering::Relaxed));
        if uses("frame.controls.x") {
            b = b.child(slider("Camera zoom", (cam - 1.) / 2., |s, v| {
                if let Some(l) = &s.live {
                    l.handle
                        .host_zoom
                        .store((1. + v * 2.).to_bits(), Ordering::Relaxed);
                }
            }));
        }
        if uses("frame.controls.z") {
            b = b.child(slider("Screen Share zoom", (screen - 1.) / 2., |s, v| {
                if let Some(l) = &s.live {
                    l.handle
                        .screen_zoom
                        .store((1. + v * 2.).to_bits(), Ordering::Relaxed);
                }
            }));
        }
        if uses("frame.screenPan") {
            let [x, y] = l.handle.screen_pan();
            let controls_width = if !shelf { width } else if has_show { overview_width } else { end_width };
            let size = (controls_width - 24.).clamp(84., 144.);
            let marker = size * 0.21;
            let mut pad = el()
                .key("window-position")
                .role("slider")
                .label("Window position").help("Click to position or drag the square")
                .cursor(rune::Cursor::Crosshair)
                .size(size, size).min_h(size).min_w(size)
                .fill(color(SURFACE))
                .border(1., color(0x344758));
            for n in 1..4 {
                let pos = n as f32 * size / 4.;
                let grid = if n == 2 { theme::GRIP } else { 0x23333e };
                pad = pad
                    .child(el().absolute(pos, 0.).size(1., size).fill(color(grid)))
                    .child(el().absolute(0., pos).size(size, 1.).fill(color(grid)));
            }
            let place = move |v: f32| (v.clamp(-2., 2.) + 2.) * 0.25 * (size - marker);
            b = b.child(title(format!("Window position   X {:+.0}%   Y {:+.0}%", x*100., y*100.), 11., 500., MUTED))
                .child(
                    pad.child(
                        el().key("window-position-marker").absolute(place(x), place(y))
                            .size(marker, marker)
                            .radius(4.).border(1.,color(MINT))
                            .fill(color(0x419b86)),
                    )
                    .on_drag(move |s: &mut Studio, d, _| {
                        if let Some(l) = &s.live {
                            let current = l.handle.screen_pan();
                            if matches!(d.phase, rune::Phase::Down) {
                                let center = [place(current[0]) + marker/2., place(current[1]) + marker/2.];
                                let inside = (d.x-center[0]).abs() <= marker/2. && (d.y-center[1]).abs() <= marker/2.;
                                s.pan_grab = Some((current, if inside { [d.x-center[0], d.y-center[1]] } else { [0.,0.] }));
                            }
                            if let Some((initial, offset)) = s.pan_grab {
                                let axis = |at: f32| 4. * ((at-marker/2.)/(size-marker)).clamp(0.,1.) - 2.;
                                l.handle.set_screen_pan(if d.cancelled() { initial } else {
                                    [axis(d.x-offset[0]), axis(d.y-offset[1])]
                                });
                            }
                            if matches!(d.phase, rune::Phase::Up) { s.pan_grab = None; }
                        }
                    }),
                )
                .child(button("center-window", "Center window", false, |s| {
                    if let Some(l) = &s.live {
                        l.handle.set_screen_pan([0., 0.]);
                    }
                }));
        }
        if on
            && pair
                .ids()
                .iter()
                .any(|id| crate::headline::supports(set, id))
        {
            let rev = snap.program_revision;
            let size = crate::headline::size(set);
            let wrap = crate::headline::wrap(set);
            let shown = crate::headline::visible(set);
            let update = |size, wrap| RoomCommand::Headline {
                id: key.clone(),
                revision: rev,
                text: None,
                size,
                wrap,
            };
            let k = key.clone();
            b = b
                .child(title("Headline", 12., 550., TEXT))
                .child(field("headline", &s.headline, |s| { s.headline_notice = None; &mut s.headline }))
                .child(
                    row()
                        .items_center()
                        .gap(6.)
                        .child(title("Text size", 12., 500., MUTED))
                        .child(command(
                            "headline-smaller",
                            "−",
                            false,
                            update(
                                Some(size.saturating_sub(4).max(crate::headline::MIN_SIZE)),
                                None,
                            ),
                        ))
                        .child(title(size.to_string(), 12., 500., TEXT))
                        .child(command(
                            "headline-larger",
                            "+",
                            false,
                            update(Some((size + 4).min(crate::headline::MAX_SIZE)), None),
                        )),
                );
            let mut wrapping = row().flex_wrap().gap(5.).items_center().child(title(
                "Portrait wrap",
                12.,
                500.,
                MUTED,
            ));
            for (id, label, opt) in [
                ("auto", "Auto", crate::headline::Wrap::Auto),
                ("one", "1 line", crate::headline::Wrap::OneLine),
                ("two", "2 lines", crate::headline::Wrap::TwoLines),
            ] {
                wrapping = wrapping.child(command(
                    format!("headline-wrap-{id}"),
                    label,
                    wrap == opt,
                    update(None, Some(opt)),
                ));
            }
            let stored = crate::headline::text(set).unwrap_or_default().to_owned();
            let mut actions = row().gap(5.).child(button(
                "headline-show",
                if shown { "Update" } else { "Show" },
                false,
                move |s| {
                    let draft = s.headline.text.trim();
                    let value = if draft.is_empty() { stored.as_str() } else { draft };
                    if value.trim().is_empty() || value.chars().count() > 96 {
                        s.headline_notice = Some((k.clone(), "Enter a headline of 1–96 characters."));
                        return;
                    }
                    let value = value.to_owned();
                    s.headline_notice = None;
                    s.send(RoomCommand::Headline {
                        id: k.clone(),
                        revision: rev,
                        text: Some(value),
                        size: None,
                        wrap: None,
                    })
                },
            ));
            if shown {
                actions = actions.child(command(
                    "headline-hide",
                    "Hide",
                    false,
                    RoomCommand::Headline {
                        id: key.clone(),
                        revision: rev,
                        text: None,
                        size: None,
                        wrap: None,
                    },
                ));
            }
            b = b.child(wrapping).child(actions);
            if let Some((owner, message)) = &s.headline_notice {
                if owner == key {
                    b = b.child(title(*message, 11., 500., 0xe9b666));
                }
            }
        }
        if set.theme.contains_key("marquee") {
            let owner = key.clone();
            b = b
                .child(title("Next marquee", 12., 550., TEXT))
                .child(field("marquee", &s.marquee, |s| &mut s.marquee))
                .child(button("marquee-cue", "Cue", false, move |s| {
                    s.marquee_cue = Some((owner.clone(), s.marquee.text.trim().into()))
                }));
            if let Some((_, cue)) = s.marquee_cue.as_ref().filter(|(id, _)| id == key) {
                if let Ok(lines) = crate::marquee::lines(cue) {
                    b = b.child(title(
                        if cue.is_empty() {
                            "Clear marquee".into()
                        } else {
                            lines.join(" ")
                        },
                        12.,
                        500.,
                        TEXT,
                    ));
                    if on {
                        b = b.child(command(
                            "marquee-reveal",
                            "Reveal",
                            false,
                            RoomCommand::MarqueeReveal {
                                id: key.clone(),
                                revision: snap.program_revision,
                                text: cue.clone(),
                            },
                        ));
                    }
                } else {
                    b = b.child(title(
                        "Shorten the cue to fit two lines.",
                        11.,
                        500.,
                        MUTED,
                    ));
                }
            }
        }
        if set.theme.contains_key("weather-desk") {
            if let Some(selected) = snap.forecast_view {
                let mut filters = row().gap(4.).flex_wrap();
                for (view, label) in crate::weather::View::CHOICES {
                    filters = filters.child(command(
                        format!("weather-{label}"),
                        label,
                        view == selected,
                        RoomCommand::ForecastView { view },
                    ));
                }
                b = b.child(title("Forecast", 12., 500., MUTED)).child(filters);
                for (slot, label) in [
                    (crate::weather::CitySlot::Primary, "City"),
                    (crate::weather::CitySlot::Comparison, "Compare with"),
                ] {
                    let name = snap.forecast_cities[slot as usize]
                        .as_deref()
                        .unwrap_or("Choose city");
                    b = b.child(button(
                        format!("city-slot-{label}"),
                        format!("{label}    {name}"),
                        false,
                        move |s| {
                            s.city_slot = if s.city_slot == Some(slot) {
                                None
                            } else {
                                Some(slot)
                            };
                            s.city_query = TextEdit::new("");
                            s.city_results.clear();
                            s.city_searched.clear();
                            s.city_worker = None;
                        },
                    ));
                    if s.city_slot == Some(slot) {
                        b = b
                            .child(field("city-query", &s.city_query, |s| {
                                &mut s.city_query
                            }))
                            .child(button("city-search", "Search", false, |s| {
                                let q = s.city_query.text.trim().to_owned();
                                let (tx, rx) = mpsc::channel();
                                s.city_worker = Some(rx);
                                s.city_searched = q.clone();
                                s.city_results.clear();
                                std::thread::spawn(move || {
                                    let _ = tx.send(crate::weather::search(&q));
                                });
                            }));
                        if s.city_query.text.trim() == s.city_searched {
                            for (i, place) in s.city_results.iter().enumerate() {
                                let loc = place.connection();
                                b = b.child(button(
                                    format!("city-result-{i}"),
                                    place.label(),
                                    false,
                                    move |s| {
                                        s.send(RoomCommand::ForecastCity {
                                            slot,
                                            location: loc.clone(),
                                        });
                                        s.city_slot = None;
                                    },
                                ));
                            }
                        }
                    }
                }
            }
            b = b.child(command(
                "camera-border-wave",
                format!(
                    "Camera border wave   {}",
                    if snap.camera_border_wave { "On" } else { "Off" }
                ),
                snap.camera_border_wave,
                RoomCommand::CameraBorderWave {
                    enabled: !snap.camera_border_wave,
                },
            ));
        }
        if on && pair.has_flythrough(set) {
            let playing = snap.set_motion_playing;
            b = b.child(command(
                "on-air-flythrough",
                if playing {
                    "Pause flythrough"
                } else {
                    "Play flythrough"
                },
                false,
                RoomCommand::SetMotion {
                    id: key.clone(),
                    layout: pair.clone(),
                    revision: snap.program_revision,
                    playing: !playing,
                },
            ));
        }
        if on && set.theme.contains_key("quiz") {
            let mut choices = row().flex_wrap().gap(4.);
            for (v, id, label) in [
                (0, "quiz-reset", "Reset"),
                (1, "quiz-yes", "Reveal Yes"),
                (-1, "quiz-no", "Reveal No"),
            ] {
                choices = choices.child(button(
                    id,
                    label,
                    l.handle.quiz_answer.load(Ordering::Relaxed) == v,
                    move |s| {
                        if let Some(l) = &s.live {
                            l.handle.quiz_answer.store(v, Ordering::Relaxed)
                        }
                    },
                ));
            }
            b = b.child(choices);
        }
        if set.theme.contains_key("ipo-chart") && uses("frame.controls.y") {
            let line = l.handle.ipo_line_chart.load(Ordering::Relaxed);
            b = b.child(button(
                "ipo-chart-mode",
                if line { "Chart: Lines" } else { "Chart: Bars" },
                line,
                |s| {
                    if let Some(l) = &s.live {
                        l.handle.ipo_line_chart.fetch_xor(true, Ordering::Relaxed);
                    }
                },
            ));
        }
        if !set.controller.sections.is_empty() {
            let controls = authored_controls(s, key, &set.controller, Some(&pair));
            if section == Some(DockControl::LayoutControls) {
                b = b.child(controls);
            } else {
                shots = shots.child(controls);
            }
        }
        let mfm = key == "my-first-million";
        let aic = key == crate::aic_layout::SET;
        let question = (aic && !set.controller.fields.contains_key("question-line-1")).then(|| crate::aic_layout::question(set, &pair.vertical)).flatten();
        let zoom_roles: Vec<_> = set.camera_roles.iter().filter(|(_, role)| role.adjustable_zoom
            && pair.ids().iter().filter_map(|id| set.layouts.get(*id)).any(|layout| role.source_in(&layout.root).is_some())).collect();
        let brand_review = super::brand_review::Target::for_pair(key, set, &pair);
        let layout_controls = !zoom_roles.is_empty() || brand_review.is_some() || question.is_some() || mfm || uses("frame.controls.x") || uses("frame.controls.z") || uses("frame.screenPan")
            || (on && pair.ids().iter().any(|id| crate::headline::supports(set, id)))
            || set.theme.contains_key("marquee") || set.theme.contains_key("weather-desk") || (on && pair.has_flythrough(set))
            || (on && set.theme.contains_key("quiz")) || (set.theme.contains_key("ipo-chart") && uses("frame.controls.y"));
        if layout_controls {
            if layout_open {
                if let Some(question) = question {
                    b = b.child(qa_question_control(s, &pair.vertical, question));
                }
                for (id, role) in zoom_roles {
                    let default = role.default_zoom(&pair.vertical);
                    let percent = p.camera_framing.get(key).and_then(|layouts| layouts.get(&pair.vertical))
                        .and_then(|roles| roles.get(id)).copied().unwrap_or(default);
                    b = b.child(layout_zoom_control(&format!("role-{id}"), &format!("{} zoom", role.label), percent, default, |percent| {
                        RoomCommand::CameraZoom { set: key.to_owned(), role: id.clone(), layout: pair.clone(), percent }
                    }));
                }
                if let Some(target) = brand_review {
                    b = b.child(super::brand_review::controls(s, set, target));
                }
            }
            if mfm && layout_open {
                use crate::model::MfmSubject;
                let framing = p.mfm_framing.get(&pair.landscape).copied().unwrap_or([100; 3]);
                for subject in [MfmSubject::Shaan, MfmSubject::Sam, MfmSubject::Screen] {
                    if slots.iter().any(|slot| MfmSubject::from_slot(&slot.name) == Some(subject)) {
                        b = b.child(layout_zoom_control(&subject.label().replace(' ', "-").to_lowercase(), subject.label(), framing[subject as usize], 100, |percent| {
                            RoomCommand::MfmZoom { layout: pair.clone(), subject, percent }
                        }));
                    }
                }
            }
            if section == Some(DockControl::LayoutControls) { return b; }
            let owner = key.clone();
            let mut sections = col().gap(4.).min_w(0.).child(set_disclosure("set-layout-toggle", "Layout controls", "",
                layout_open, move |s| {
                    if layout_open { s.expanded_layout_controls.remove(&owner); } else { s.expanded_layout_controls.insert(owner.clone()); }
                }));
            if layout_open { sections = sections.child(b); }
            shots = shots.child(el().w_full().h(1.).fill(color(theme::SEAM))).child(sections);
        }
        if section == Some(DockControl::LayoutControls) {
            if !set.controller.sections.is_empty() { return authored_controls(s, key, &set.controller, Some(&pair)); }
            return title("This layout has no adjustable controls.", 12., 500., MUTED);
        }
        if shelf {
            let pane = |key: &'static str, size: f32, content: El| {
                col().key(key).w(size).min_w(size).h_full().min_h(0.)
                    .child(content.w_full()).scroll(Default::default())
            };
            let seam = || el().w(1.).h_full().fill(color(theme::SEAM));
            let mut columns = row().key("set-control-columns").w_full().h(0.).min_h(0.).grow(1.).gap(frame::GAP);
            if wide {
                // Header stays reachable when scrolling either the rundown,
                // layout gallery, or the selected shot's inputs.
                if has_show {
                    let rundown = players.into_iter().fold(col().gap(frame::GAP), |column, player| column.child(player));
                    columns = columns.child(pane("set-segments-column", overview_width, rundown)).child(seam());
                }
                let mut detail = col().gap(9.).min_w(0.)
                    .child(title(if active_shot.is_empty() {"Selected layout"} else {active_shot}, 13., 620., TEXT));
                if slots.is_empty() {
                    detail=detail.child(title("No assignable inputs in this layout",11.,500.,MUTED).wrap());
                }
                columns = columns
                    .child(pane("set-shots-column", center_width, shots))
                    .child(seam()).child(pane("set-settings-column", end_width, detail.child(sources)));
                return col().h(0.).grow(1.).min_h(0.).w_full().gap(7.).child(header).child(columns.scroll_x());
            }
            if has_show {
                let rundown = players.into_iter().fold(col().gap(6.), |column, player| column.child(player));
                columns = columns
                    .child(pane("set-overview-column", overview_width, col().gap(8.).child(header).child(sources)))
                    .child(seam()).child(pane("set-segments-column", center_width, rundown))
                    .child(seam()).child(pane("set-shots-column", end_width, shots));
            } else {
                columns = columns
                    .child(pane("set-overview-column", overview_width, header))
                    .child(seam()).child(pane("set-shots-column", center_width, shots))
                    .child(seam()).child(pane("set-settings-column", end_width, sources));
            }
            return columns.scroll_x();
        }
        let stack = players.into_iter().fold(col().gap(8.).child(header), |column, player| column.child(player));
        return stack.child(shots).child(sources);
    } else {
        b = b.child(title(
            "No Sets in this studio",
            12.,
            500.,
            MUTED,
        ));
    }
    b
}

fn panel_body(s: &Studio, id: PanelId, edge: Edge, width: f32) -> El {
    let l = s.live.as_ref().unwrap();
    let snap = &l.snapshot;
    let p = &snap.project;
    let b = col().gap(4.).min_w(0.);
    match id {
        PanelId::Scenes => scenes::panel(s, width, 540.),
        PanelId::Sources => sources::panel(s, width, 600.),
        PanelId::Mixer => super::mixer::channels(s, edge, false),
        PanelId::QuickControls => super::quick_controls::panel(s, width),
        PanelId::Controls => set_controls_body(s, edge, width, None),
        // These panels manage their own scroll views directly inside dock().
        PanelId::Clips | PanelId::People | PanelId::Assistant
        | PanelId::Timeline | PanelId::Inspector | PanelId::Assets | PanelId::Monitor
        | PanelId::Monitor2 | PanelId::Monitor3 | PanelId::Monitor4 => b,
        PanelId::Network => super::network::panel(s, b),
        PanelId::Publish => super::publish::panel(s, b, false, p.workspace.panels[&id].header == crate::workspace::HeaderMode::Hidden),
        PanelId::Dj | PanelId::Sound => audio(s, id, b, edge, width),
    }
}
fn audio(s: &Studio, panel: PanelId, mut b: El, edge: Edge, width: f32) -> El {
    let desk = &s.live.as_ref().unwrap().handle.studio_audio;
    let status = desk.status();
    let compact = s.compact_view(panel);
    if compact { b = b.gap(2.); }
    let gain = |name: &'static str, value: f32, change: fn(&mut Studio, f32)| {
        if compact {
            row().w_full().items_center().gap(6.).h(24.)
                .child(title(name, 11., 550., MUTED))
                .child(col().min_w(0.).w(0.).grow(1.)
                    .child(compact_slider(&format!("gain-{name}"), name, value, change)))
                .child(title(format!("{:.0}%", value * 100.), 10., 550., TEXT))
        } else { slider(name, value, change) }
    };
    let cmd = |key: String, label: String, on: bool, c| {
        command(key, label, on, RoomCommand::StudioAudio { command: c })
    };
    if panel == PanelId::Sound {
        let selected = desk.room_sounds("", 0, 256);
        let mut top = row().gap(4.).items_center().child(send_tool(
            "stop-sounds",
            "stop",
            "Stop sounds",
            false,
            RoomCommand::StudioAudio {
                command: Audio::StopSounds,
            },
        ));
        top = top.child(button(
            "sound-library",
            if s.sound_library {
                "Close library"
            } else {
                "Add sounds"
            },
            s.sound_library,
            |s| s.sound_library = !s.sound_library,
        ));
        b = b
            .child(top)
            .child(gain("Sound", status.sound_gain, |s, v| {
                s.send(RoomCommand::StudioAudio {
                    command: Audio::Gain {
                        bus: Bus::Sound,
                        value: v,
                    },
                })
            }));
        if s.sound_library {
            b = b.child(
                field("sound-search", &s.sound_query, |s| &mut s.sound_query)
                    .placeholder("Search effects", color(MUTED)),
            );
            for item in desk
                .catalog(Some(Kind::Effect), &s.sound_query.text, 0, 256)
                .items
            {
                let added = selected.items.iter().any(|a| a.id == item.id);
                b = b.child(cmd(
                    format!("library-{}", item.id),
                    format!("{}  {}", if added { "✓" } else { "+" }, item.name),
                    added,
                    Audio::SetSoundAdded {
                        id: item.id,
                        added: !added,
                    },
                ));
            }
        } else {
            let mut items = selected.items.into_iter();
            let columns = if compact { (width / 110.).floor().clamp(1., 6.) as usize } else if edge.side() || width < 300. { 1 } else { 2 };
            while items.len() > 0 {
                let mut lane = row().min_w(0.).w_full().gap(3.);
                for item in items.by_ref().take(columns) {
                    lane = lane.child(
                        cmd(
                            format!("sound-{}", item.id),
                            item.name,
                            status.active_sounds.contains(&item.id),
                            Audio::Trigger {
                                id: item.id,
                                mode: None,
                            },
                        )
                        .w(0.)
                        .grow(1.),
                    );
                }
                b = b.child(lane);
            }
        }
        return b;
    }
    let audio_tool = |key: &str, g: &str, label: &str, on: bool, action| {
        send_tool(
            key,
            g,
            label,
            on,
            RoomCommand::StudioAudio { command: action },
        )
    };
    let wide = !edge.side() && width >= 400.;
    let mut decks = if edge.side() { col() } else { row() }.w_full().gap(4.);
    for deck in [DeckId::A, DeckId::B] {
        let i = deck.index();
        if i == 1 && !status.mixing {
            continue;
        }
        let d = &status.decks[i];
        let name =
            d.id.as_ref()
                .map(|id| desk.name(id))
                .unwrap_or_else(|| "Empty".into());
        let deck_view = row()
            .grow(1.)
            .min_w(0.)
            .items_center()
            .h(if compact {30.} else {38.})
            .px(3.)
            .gap(4.)
            .radius(6.)
            .border(1., color(theme::TRANSPORT_BORDER))
            .fill(color(theme::TRANSPORT))
            .child(audio_tool(
                &format!("play-{i}"),
                if d.playing { "pause" } else { "play" },
                if d.playing { "Pause" } else { "Play" },
                d.playing,
                if d.playing {
                    Audio::PauseDeck { deck }
                } else {
                    Audio::PlayDeck { deck }
                },
            ))
            .child(
                el().grow(1.)
                    .min_w(0.)
                    .role("button")
                    .label(format!("Select deck {deck:?}"))
                    .child(title(
                        name,
                        12.,
                        620.,
                        if d.id.is_some() { TEXT } else { MUTED },
                    ))
                    .on_press(move |s: &mut Studio| s.dj_deck = i),
            )
            .child(audio_tool(
                &format!("next-{i}"),
                "next-track",
                "Next track",
                false,
                Audio::NextTrack { deck },
            ))
            .child(audio_tool(
                &format!("stop-{i}"),
                "stop",
                "Stop",
                false,
                Audio::StopDeck { deck },
            ));
        decks = decks.child(deck_view);
    }
    b = b
        .child(decks)
        .child(gain("Music", status.music_gain, |s, v| {
            s.send(RoomCommand::StudioAudio {
                command: Audio::Gain {
                    bus: Bus::Music,
                    value: v,
                },
            })
        }))
        .child(gain("Duck", status.duck_amount, |s, v| {
            s.send(RoomCommand::StudioAudio {
                command: Audio::DuckAmount { amount: v },
            })
        }))
        .child(
            row()
                .items_center()
                .gap(3.)
                .h(29.)
                .radius(5.)
                .fill(color(theme::TRANSPORT))
                .child(cmd(
                    "mix".into(),
                    "Mix".into(),
                    status.mixing,
                    Audio::Mix {
                        enabled: !status.mixing,
                    },
                ))
                .child(audio_tool(
                    "monitor-music",
                    "headphones",
                    "Monitor music",
                    status.monitor,
                    Audio::Monitor {
                        enabled: !status.monitor,
                    },
                ))
                .child(audio_tool(
                    "duck-music",
                    "mic",
                    "Duck music",
                    status.duck_music,
                    Audio::DuckMusic {
                        enabled: !status.duck_music,
                    },
                )),
        );
    if status.mixing {
        b = b.child(gain("Crossfade", status.crossfade, |s, v| {
            s.send(RoomCommand::StudioAudio {
                command: Audio::Crossfade { value: v },
            })
        }));
    }
    let track_column = col().min_w(0.).gap(3.).child(
        row()
            .h(24.)
            .items_center()
            .child(title("Tracks", 11., 500., MUTED))
            .child(el().grow(1.))
            .child(
                el().key("import-track")
                    .role("button")
                    .label("Import track")
                    .size(24., 24.)
                    .center()
                    .child(glyph("plus", 14., MUTED))
                    .on_press_tx(|_: &mut Studio, tx| {
                        tx.open_file(
                            rune::FileDialogOptions::default()
                                .filter("Audio", &["mp3", "wav", "m4a", "aiff", "flac"]),
                            |s: &mut Studio, r, _| match r {
                                Ok(Some(path)) => s.send(RoomCommand::StudioAudio {
                                    command: Audio::Import {
                                        kind: Kind::Music,
                                        path,
                                    },
                                }),
                                Ok(None) => {}
                                Err(e) => s.error = e.to_string(),
                            },
                        )
                    }),
            ),
    );
    let deck = if status.mixing && s.dj_deck == 1 {
        DeckId::B
    } else {
        DeckId::A
    };
    let mut tracks = col().gap(2.);
    for item in desk.catalog(Some(Kind::Music), "", 0, 256).items {
        let selected = status.decks[deck.index()].id.as_ref() == Some(&item.id);
        tracks = tracks.child(
            row()
                .key(format!("track-{}", item.id))
                .role("button")
                .label(item.name.clone())
                .h(19.)
                .items_center()
                .px(6.)
                .radius(3.)
                .fill(color(if selected { theme::TRACK_SELECTED } else { theme::TRACK }))
                .child(title(item.name, 11., 500., TEXT))
                .on_press(move |s: &mut Studio| {
                    s.send(RoomCommand::StudioAudio {
                        command: Audio::LoadDeck {
                            deck,
                            id: item.id.clone(),
                            play: false,
                        },
                    })
                }),
        );
    }
    let tracks = track_column.child(tracks);
    if wide {
        row()
            .w_full()
            .gap(8.)
            .child(b.w(0.).grow(1.2))
            .child(tracks.w(0.).grow(1.))
    } else {
        b.child(tracks)
    }
}
fn dj_strip(s: &Studio, strip: El) -> El {
    let desk = &s.live.as_ref().unwrap().handle.studio_audio;
    let status = desk.status();
    let deck = if status.mixing && s.dj_deck == DeckId::B.index() { DeckId::B } else { DeckId::A };
    let track = &status.decks[deck.index()];
    let name = track.loading.as_ref().or(track.id.as_ref())
        .map_or_else(|| "No track loaded".into(), |id| desk.name(id));
    let ready = track.loading.is_none() && track.duration > 0.;
    let key = track.id.clone();
    let seek = move |s: &mut Studio, progress: f32| {
        let Some(live) = &s.live else { return };
        let current = &live.handle.studio_audio.status().decks[deck.index()];
        if current.id == key && current.loading.is_none() && current.duration > 0. {
            s.send(RoomCommand::StudioAudio { command: Audio::SeekDeck {
                deck, seconds: f64::from(progress) * current.duration,
            }});
        }
    };
    let progress = if ready { (track.seconds / track.duration) as f32 } else { 0. };
    let time = |seconds: f64| {
        let seconds = seconds as u64;
        format!("{}:{:02}", seconds / 60, seconds % 60)
    };
    let transport = |key, glyph, label, active, action| {
        send_tool(key, glyph, label, active, RoomCommand::StudioAudio { command: action }).size(24., 26.)
    };
    let volume = compact_slider("dj-volume", "DJ volume", status.music_gain, |s, gain| {
        s.send(RoomCommand::StudioAudio { command: Audio::Gain { bus: Bus::Music, value: gain } });
    }).w(46.).h(23.)
        .help(format!("DJ volume {:.0}% · Scroll to adjust", status.music_gain * 100.))
        .on_wheel(|s: &mut Studio, event, _| {
            if event.dy == 0. || event.dy.abs() < event.dx.abs() {
                return false;
            }
            if !event.momentum {
                let delta = if event.notch { -event.dy.signum() * 0.04 } else { (-event.dy / 500.).clamp(-0.12, 0.12) };
                s.send(RoomCommand::StudioAudio { command: Audio::AdjustMusicGain { delta } });
            }
            true
        });
    strip.w_full().key("dj-compact").gap(3.)
        .child(transport("dj-previous", "previous", "Previous track", false, Audio::PreviousTrack { deck }))
        .child(transport("dj-play", if track.playing { "pause" } else { "play" },
            if track.playing { "Pause track" } else { "Play track" }, track.playing,
            if track.playing { Audio::PauseDeck { deck } } else { Audio::PlayDeck { deck } }).disabled(!ready))
        .child(transport("dj-next", "next-track", "Next track", false, Audio::NextTrack { deck }))
        .child(col().w(0.).grow(1.).min_w(104.).justify_center().gap(0.)
            .child(title(&name, 11., 600., TEXT).help(name.clone()))
            .child(compact_slider("dj-seek", "Seek within track", progress, seek).disabled(!ready)
                .help(format!("{} / {}", time(track.seconds), time(track.duration)))))
        .child(transport("dj-mute", if status.music_muted { "volume-off" } else { "volume" },
            if status.music_muted { "Unmute DJ" } else { "Mute DJ" }, status.music_muted,
            Audio::MuteMusic { muted: !status.music_muted }))
        .child(volume)
        .scroll_x()
}

fn compact_slider(key: &str, label: &str, value: f32, set: impl Fn(&mut Studio, f32) + 'static) -> El {
    let value = value.clamp(0., 1.);
    let set = std::rc::Rc::new(set);
    let keyboard = set.clone();
    let accessible = set.clone();
    el().key(key.to_owned()).w_full().h(13.).center().padding(1.)
        .role("slider").label(label.to_owned()).range_value(value.into(), 0., 1.).range_step(0.02)
        .child(row().w_full().h(4.).radius(2.).clip_rounded(2.).fill(color(theme::SLIDER_RAIL_COMPACT))
            .child(el().h_full().w_frac(value).fill(color(MINT))))
        .on_drag(move |s: &mut Studio, d, _| {
            if !d.cancelled() && d.w > 0. {
                set(s, (d.x / d.w).clamp(0., 1.));
            }
        })
        .on_step(move |s, delta, _| keyboard(s, (value + delta as f32 * 0.02).clamp(0., 1.)))
        .on_set_value(move |s, value, _| accessible(s, value as f32))
}

/// A drag keeps its local display value until the final room acknowledgement.
pub(super) struct ControllerScrub {
    origin: f64,
    value: f64,
    finished: bool,
    submitted: Option<(f64, bool)>,
    reply: Option<mpsc::Receiver<serde_json::Value>>,
}

pub(super) fn poll_controller_scrubs(s: &mut Studio) -> bool {
    let Some(live) = &mut s.live else { return false };
    let mut changed = false;
    s.controller_scrubs.retain(|(set, field), drag| {
        if let Some(rx) = &drag.reply {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return true,
                Ok(reply) if reply["ok"] == true => {}
                result => {
                    s.error = result.ok().and_then(|r| r["error"].as_str().map(str::to_owned))
                        .unwrap_or_else(|| "Slider update interrupted".into());
                    changed = true;
                    return false;
                }
            }
            drag.reply = None;
        }
        let desired = (drag.value, drag.finished);
        if drag.submitted == Some(desired) {
            if drag.finished {
                live.snapshot = live.handle.snapshot();
                changed = true;
            }
            return !drag.finished;
        }
        let value = producer_production_contract::Value::Number(drag.value);
        let command = if drag.finished {
            RoomCommand::ControllerValue { set: set.clone(), field: field.clone(), value }
        } else {
            RoomCommand::ControllerScrub { set: set.clone(), field: field.clone(), value }
        };
        match live.handle.submit(command) {
            Ok(rx) => {
                drag.submitted = Some(desired);
                drag.reply = Some(rx);
                true
            }
            Err(e) if e.is::<engine::RoomQueueFull>() => true,
            Err(e) => { s.error = e.to_string(); changed = true; false }
        }
    });
    changed
}

fn controller_slider(key: &str, label: &str, set: String, field: String, value: f64, min: f64, max: f64) -> El {
    let position = ((value - min) / (max - min)).clamp(0., 1.) as f32;
    let update = std::rc::Rc::new(move |s: &mut Studio, next: f64, finished: bool, cancelled: bool| {
        let drag = s.controller_scrubs.entry((set.clone(), field.clone())).or_insert(ControllerScrub {
            origin: value, value, finished: false, submitted: None, reply: None,
        });
        if drag.finished { drag.origin = drag.value; }
        drag.value = if cancelled { drag.origin } else { next.clamp(min, max) };
        drag.finished = finished || cancelled;
        poll_controller_scrubs(s);
    });
    let keyboard = update.clone();
    let accessible = update.clone();
    let limit = update.clone();
    const THUMB: f32 = 14.;
    let step = (max - min) / 100.;
    row().key(key.to_owned()).w_full().h(28.).items_center()
        .role("slider").label(label.to_owned()).focusable(true).focus_ring(2., 1., color(MINT))
        .radius(5.).cursor(rune::Cursor::ResizeEw).range_value(value, min, max).range_step(step)
        .child(el().w(0.).grow(position).h(4.).radius(2.).fill(color(MINT)))
        .child(el().key(format!("{key}/thumb")).size(THUMB, THUMB).radius(THUMB/2.).fill(color(TEXT)))
        .child(el().w(0.).grow(1.-position).h(4.).radius(2.).fill(color(theme::SLIDER_RAIL_COMPACT)))
        .on_drag(move |s: &mut Studio, d, _| {
            if d.w <= THUMB { return; }
            if matches!(d.phase, rune::Phase::Down) {
                let offset = d.x - (THUMB/2. + position * (d.w - THUMB));
                d.data = if offset.abs() <= THUMB/2. { offset } else { 0. };
            }
            let frac = ((d.x - d.data - THUMB/2.) / (d.w - THUMB)).clamp(0., 1.);
            update(s, min + f64::from(frac) * (max - min), matches!(d.phase, rune::Phase::Up), d.cancelled());
        })
        .on_step(move |s, delta, _| keyboard(s, value + f64::from(delta)*step, true, false))
        .on_step_limit(move |s, upper, _| limit(s, if upper { max } else { min }, true, false))
        .on_set_value(move |s, value, _| accessible(s, value, true, false))
}

fn slider(label: &str, value: f32, set: impl Fn(&mut Studio, f32) + 'static) -> El {
    let frac = value.clamp(0., 1.);
    let track = el()
        .w_full()
        .h(14.)
        .center()
        .role("slider")
        .label(
            if label.is_empty() {
                "Microphone gain"
            } else {
                label
            }
            .to_owned(),
        )
        .child(
            row()
                .items_center()
                .w_full()
                .h(2.)
                .fill(color(theme::SLIDER_RAIL))
                .child(el().w_frac(frac).h(2.).fill(color(theme::SLIDER_VALUE)))
                .child(el().size(6., 6.).radius(3.).fill(color(theme::SLIDER_VALUE))),
        )
        .on_drag(move |s: &mut Studio, d, _| {
            if !d.cancelled() && d.w > 0. {
                set(s, (d.x / d.w).clamp(0., 1.));
            }
        });
    if label.is_empty() {
        return track.w(74.);
    }
    col()
        .gap(1.)
        .child(
            row()
                .w_full()
                .items_center()
                .child(title(label, 11., 500., MUTED))
                .child(el().grow(1.))
                .child(title(
                    if matches!(label, "Camera zoom" | "Screen Share zoom") {
                        format!("{:.2}×", 1. + 2. * frac)
                    } else {
                        format!("{:.0}%", frac * 100.)
                    },
                    11.,
                    500.,
                    MUTED,
                )),
        )
        .child(track)
}
fn split_handle(edge: Edge, first: PanelId, second: PanelId, ratio: f32, span: f32) -> El {
    let (rail, mark, cursor) = if edge.side() {
        (
            el().h(4.).w_full(),
            el().w_full().h(1.),
            rune::Cursor::ResizeNs,
        )
    } else {
        (
            el().w(4.).h_full(),
            el().w(1.).h_full(),
            rune::Cursor::ResizeEw,
        )
    };
    rail.key(format!("split-{}-{}", first.key(), second.key()))
        .role("separator")
        .label(format!("Resize {} and {}", first.label(), second.label()))
        .center()
        .hit()
        .cursor(cursor)
        .hover_fill(color(theme::GRIP_HOVER))
        .child(mark.fill(color(theme::SEAM)))
        .on_drag(move |s: &mut Studio, d, _| {
            if d.cancelled() {
                s.resize = None;
                return;
            }
            if matches!(d.phase, rune::Phase::Down) {
                d.data = ratio;
            }
            let delta = if edge.side() { d.dy } else { d.dx };
            let cmd = WorkspaceCommand::ResizeSplit {
                first,
                second,
                ratio: (d.data + delta / span).clamp(0.05, 0.95),
            };
            if matches!(d.phase, rune::Phase::Up) {
                s.commit_resize(cmd);
            } else {
                s.resize = Some(cmd);
            }
        })
}
fn grip(edge: Edge, size: f32, collapsed: bool, length: f32, compact: bool) -> El {
    let side = edge.side();
    let line = if side {
        el().w(2.).h(28.)
    } else {
        el().w(28.).h(2.)
    };
    let rail = if side {
        el().w(7.).h(length)
    } else {
        el().h(7.).w(length)
    };
    rail.key(format!("resize-{}", edge.key()))
        .instant_changes().transition_motion(rune::Anim::INSTANT, rune::Anim::INSTANT)
        .role("button")
        .label(format!("Hide {} dock", edge.key()))
        .help("Click to hide. Drag to resize.")
        .focusable(true).focus_ring(2., 2., color(theme::SLIDER_VALUE))
        .center().hit()
        .cursor(if side { rune::Cursor::ResizeEw } else { rune::Cursor::ResizeNs })
        .hover_fill(color(theme::GRIP_HOVER))
        .hover_group().child(line.radius(1.).fill(color(theme::GRIP)).group_opacity(0.45, 1.))
        .on_press(move |s: &mut Studio| {
            s.commit_resize(WorkspaceCommand::HideDock { edge, hidden: true });
        })
        .on_drag(move |s: &mut Studio, d, _| {
            if d.cancelled() {
                s.resize = None;
                return;
            }
            if matches!(d.phase, rune::Phase::Down) {
                // Capture the starting mode and extent across live redraws.
                d.data = if collapsed { -size } else { size };
                return;
            }
            let delta = match edge {
                Edge::Left => d.dx,
                Edge::Right => -d.dx,
                Edge::Top => d.dy,
                Edge::Bottom => -d.dy,
            };
            if s.resize.is_none() && delta.abs() <= 4. {
                return;
            }
            let c = if compact {
                crate::workspace::Workspace::drag_with_min(edge, d.data.abs(), d.data.is_sign_negative(), delta, 96.)
            } else {
                crate::workspace::Workspace::dock_drag(edge, d.data.abs(), d.data.is_sign_negative(), delta)
            };
            if matches!(d.phase, rune::Phase::Up) {
                s.commit_resize(c);
            } else {
                s.resize = Some(c);
            }
        })
}

pub(super) fn guest_stage(s: &Studio) -> El {
    let l = s.live.as_ref().unwrap();
    let rtc = &l.snapshot.producer_rtc;
    let connected = rtc["phase"] == "connected";
    let tally = match (rtc["phase"].as_str(), rtc["stageTally"].as_bool()) {
        (Some("connected"), Some(true)) => "On stage",
        (Some("connected"), Some(false)) => "Backstage",
        (Some("connected"), _) => "Waiting for stage status",
        (Some("failed" | "ended" | "closed" | "disconnected"), _) => "Disconnected",
        _ => "Waiting for admission",
    };
    let mic = rtc["microphoneEnabled"].as_bool().unwrap_or(true);
    let camera = rtc["cameraEnabled"].as_bool().unwrap_or(true);
    let header = row()
        .items_center()
        .gap(6.)
        .h(46.)
        .child(title("Stage", 16., 650., TEXT))
        .child(title(
            tally,
            13.,
            500.,
            if connected { MINT } else { MUTED },
        ))
        .child(el().grow(1.))
        .child(command(
            "stage-mic",
            if mic { "Mute mic" } else { "Unmute mic" },
            !mic,
            RoomCommand::RtcMedia {
                microphone: Some(!mic),
                camera: None,
            },
        ))
        .child(command(
            "stage-camera",
            if camera { "Camera off" } else { "Camera on" },
            !camera,
            RoomCommand::RtcMedia {
                camera: Some(!camera),
                microphone: None,
            },
        ))
        .child(command(
            "stage-leave",
            "Leave stage",
            false,
            RoomCommand::RtcEnd,
        ));
    let mut screen = el().grow(1.).w_full().min_h(0.).center().fill(color(BG));
    if connected
        && l.handle
            .rtc_feed
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|g| g.frame().is_some())
    {
        screen = screen.native_surface(&l.surfaces[0], SurfaceFit::Fit);
    } else {
        screen = screen.child(title(
            rtc["reason"].as_str().unwrap_or(if connected {
                "Waiting for host picture"
            } else if tally == "Disconnected" {
                "The call has ended"
            } else {
                "The host will admit you to the studio"
            }),
            13.,
            500.,
            MUTED,
        ));
    }
    col()
        .key("guest-stage")
        .w_full()
        .h_full()
        .padding(14.)
        .child(el().w_full().h(24.).window_drag())
        .child(header)
        .child(screen)
}
fn toggle_docks(s: &mut Studio) {
    s.editing_docks = !s.editing_docks;
    s.drag_tile = None;
    s.studio_panels = false;
    s.panel_menu = None;
    s.moving_panel = None;
    s.resize = None;
    s.activity = false;
    s.source = None;
    super::people::dismiss_compact_popout(s);
}
fn panel_placement(
    ws: &crate::workspace::Workspace,
    panel: PanelId,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
) -> Option<WorkspaceCommand> {
    let bounds = ws.bounds(w, h, true);
    if room::inside(bounds.center, x, y) {
        if panel == PanelId::Timeline {
            return None;
        }
        let grid = ws.center_grid();
        let index = if grid.index(panel).is_some() {
            let slots = grid.geometry(room::editing_area(bounds.center)).0;
            Some(slots.iter().position(|(_, r)| room::inside(*r, x, y))?)
        } else {
            if grid.len() >= 4 {
                return None;
            }
            None
        };
        return Some(WorkspaceCommand::PlaceCenter { panel, index });
    }
    let edge = bounds.target(x, y)?;
    if !panel.accepts(edge) {
        return None;
    }
    let r = bounds.docks[edge as usize];
    let (coord, length) = (r.offset(edge, x, y), r.length(edge));
    Some(WorkspaceCommand::Place {
        panel,
        edge,
        before: ws.insertion_before(panel, edge, coord, length),
    })
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PanelTarget {
    Center,
    Dock(Edge),
}

fn edit_tile(
    s: &Studio,
    id: PanelId,
    target: PanelTarget,
    tile_width: f32,
    [w, h]: [f32; 2],
) -> El {
    let mut tile = el()
        .key(format!("panel-placeholder-{}", id.key()))
        .min_h(0.)
        .min_w(0.)
        .radius(6.)
        .fill(color(PANEL))
        .border(1., color(0x263443))
        .center()
        .child(
            row()
                .items_center()
                .gap(6.)
                .child(title("⠿", 14., 500., MUTED))
                .child(title(id.label(), 14., 500., TEXT)),
        )
        .help(format!("Drag {} to the center or a dock", id.label()))
        .cursor(rune::Cursor::Grab)
        .on_drag(move |s: &mut Studio, d, _| {
            if d.cancelled() {
                s.drag_tile = None;
                return;
            }
            if s.drag_tile.is_none() && d.dx.abs() + d.dy.abs() < 4. {
                return;
            }
            let [x, y] = d.window_point();
            s.drag_tile = Some((id, [x, y]));
            if matches!(d.phase, rune::Phase::Up) {
                s.drag_tile = None;
                let ws = &s.live.as_ref().unwrap().snapshot.project.workspace;
                if let Some(command) = panel_placement(ws, id, x, y, w, h) {
                    s.send(RoomCommand::Workspace { command });
                }
            }
        });
    if s.drag_tile.is_some_and(|(dragged, _)| dragged == id) {
        tile = tile
            .fill(color(theme::TOOL_SELECTED))
            .border(1., color(theme::SLIDER_VALUE));
    }

    let actions = row()
        .gap(2.)
        .absolute((tile_width - 50.).max(0.), 4.)
        .child(
            button(format!("move-{}", id.key()), "⋯", false, move |s| {
                s.studio_panels = false;
                s.moving_panel = if s.moving_panel == Some(id) {
                    None
                } else {
                    Some(id)
                };
                s.panel_menu = s.moving_panel.map(|_| target);
            })
            .label(format!("{} panel settings", id.label()))
            .help("Panel view, header and placement")
            .size(22., 22.)
            .px(0.),
        )
        .child(
            button(format!("hide-{}", id.key()), "×", false, move |s| {
                s.send(RoomCommand::Workspace {
                    command: WorkspaceCommand::Visibility {
                        panel: id,
                        visible: false,
                    },
                })
            })
            .label(format!("Hide {}", id.label()))
            .help(format!("Hide {}", id.label()))
            .size(22., 22.)
            .px(0.),
        );

    tile.child(actions)
}
fn edit_dock(
    s: &Studio,
    ws: &crate::workspace::Workspace,
    edge: Edge,
    length: f32,
    width: f32,
    [w, h]: [f32; 2],
) -> El {
    let side = edge.side();

    let mut content = if side { col() } else { row() }
        .padding(2.)
        .min_w(0.)
        .min_h(0.)
        .fill(color(PANEL));
    let placement = s
        .drag_tile
        .and_then(|(panel, [x, y])| panel_placement(ws, panel, x, y, w, h));
    let insert_before = match placement {
        Some(WorkspaceCommand::Place {
            edge: target,
            before,
            ..
        }) if target == edge => Some(before),
        _ => None,
    };
    let insertion_mark = || {
        let line = el()
            .key("dock-insertion-mark")
            .absolute(0., 0.)
            .fill(color(theme::SLIDER_VALUE));
        if side {
            line.w_full().h(3.)
        } else {
            line.w(3.).h_full()
        }
    };
    let spans = ws.panel_spans(edge, length, true);
    for (index, &(id, _, span)) in spans.iter().enumerate() {
        if index > 0 {
            let (prev, _, a) = spans[index - 1];
            content = content.child(split_handle(
                edge,
                prev,
                id,
                a / (a + span).max(1.),
                (a + span).max(1.),
            ));
        }
        let mut tile = edit_tile(
            s,
            id,
            PanelTarget::Dock(edge),
            if side { width - 4. } else { span },
            [w, h],
        )
        .grow(ws.panels[&id].weight);
        tile = if side { tile.h(0.) } else { tile.w(0.) };
        if insert_before == Some(Some(id)) {
            tile = tile.child(insertion_mark());
        }
        content = content.child(tile);
    }
    let add = room::dock_controls(ws, edge, width, length, spans.len());
    let add = if insert_before == Some(None) && !spans.is_empty() {
        add.child(insertion_mark())
    } else {
        add
    };
    if spans.is_empty() {
        content = content.center().border(1., color(0x14202a));
    } else {
        content = content.child(if side {
            el().h(4.).w_full()
        } else {
            el().w(4.).h_full()
        });
    }
    if insert_before.is_some() {
        content = content.border(1., color(theme::SLIDER_VALUE));
    }
    content.child(add)
}
fn dock_picker(
    s: &Studio,
    ws: &crate::workspace::Workspace,
    [w, h]: [f32; 2],
    bounds: crate::workspace::RoomBounds,
) -> Option<El> {
    if s.studio_panels {
        let mut menu = theme::overlay_surface(col())
            .key("studio-panels")
            .role("dialog")
            .label("Studio panels")
            .focus_return("panels-menu")
            .modal(true, |s: &mut Studio| s.studio_panels = false)
            .absolute(8., 48.)
            .w(260.)
            .max_h((h - 100.).max(64.))
            .padding(8.)
            .gap(3.)
            .radius(8.)
            .child(button(
                "close-studio-panels",
                "Studio panels   ×",
                false,
                |s| s.studio_panels = false,
            ));
        for id in PanelId::launch_panels() {
            let edge = ws.panels[&id].edge;
            let dock = &ws.docks[&edge];
            let shown = ws.centered(id)
                || (ws.visible(id) && !dock.hidden && !(edge.side() && dock.collapsed));
            menu = menu.child(button(
                format!("toggle-{}", id.key()),
                id.label(),
                shown,
                move |s| {
                    let command = if shown {
                        WorkspaceCommand::Visibility {
                            panel: id,
                            visible: false,
                        }
                    } else {
                        WorkspaceCommand::Move { panel: id, edge }
                    };
                    s.send(RoomCommand::Workspace { command });
                },
            ));
        }
        return Some(
            menu.child(command(
                "workspace-reset",
                "Reset studio layout",
                false,
                RoomCommand::Workspace {
                    command: WorkspaceCommand::Reset,
                },
            ))
            .scroll(Default::default()),
        );
    }
    let target = s.panel_menu?;
    let center = target == PanelTarget::Center;
    let edge = match target {
        PanelTarget::Center => Edge::Right,
        PanelTarget::Dock(edge) => edge,
    };
    let dest = if center { "center" } else { edge.key() };
    // Offer one fresh monitor at a time alongside the existing placed panels.
    let next_monitor = ws.next_monitor();
    let candidates = PanelId::launch_panels()
        .filter(|p| !PanelId::AUX_MONITORS.contains(p) || ws.visible(*p) || Some(*p) == next_monitor)
        .filter(|p| {
            if center {
                *p != PanelId::Timeline && !ws.centered(*p)
            } else {
                p.accepts(edge) && !ws.at(edge).contains(p)
            }
        })
        .collect::<Vec<_>>();
    let (_, mut r) = ws.panel_picker(
        edge,
        w,
        h,
        bounds.extents,
        if s.moving_panel.is_some() {
            3
        } else {
            candidates.len()
        },
    );
    if let Some(id) = s.moving_panel {
        r[2] = 258_f32.min((w - 12.).max(1.));
        let rect = bounds.docks[edge as usize];
        let length = rect.length(edge);
        if let Some((_, offset, span)) = ws
            .panel_spans(edge, length, true)
            .into_iter()
            .find(|(p, _, _)| *p == id)
        {
            let (x, y) = if edge.side() {
                (rect.x + 6., rect.y + offset + 28.)
            } else {
                (rect.x + offset + span - r[2], rect.y + 28.)
            };
            let height = 392_f32.min((h - 80.).max(80.));
            r = [
                x.clamp(6., (w - r[2] - 6.).max(6.)),
                y.clamp(48., (h - height - 24.).max(48.)),
                r[2],
                height,
            ];
        }
    }
    if center {
        let c = bounds.center;
        let (x, y) = if let Some(id) = s.moving_panel {
            let cell = ws
                .center_grid()
                .geometry(room::editing_area(c))
                .0
                .into_iter()
                .find(|(p, _)| *p == id)?
                .1;
            r[3] = 392_f32.min((h - 80.).max(80.));
            (cell.x + cell.w - r[2] - 4., cell.y + 28.)
        } else if ws.center_grid().len() == 0 {
            (c.x + (c.w - r[2]) / 2., c.y + (c.h - r[3]) / 2.)
        } else {
            (c.x + c.w - r[2], c.y + 36.)
        };
        r[0] = x.clamp(6., (w - r[2] - 6.).max(6.));
        r[1] = y.clamp(48., (h - r[3] - 26.).max(48.));
    }
    let origin = s.moving_panel.map_or_else(
        || format!("add-panel-{}", dest),
        |id| format!("move-{}", id.key()),
    );
    let mut pane = theme::overlay_surface(col())
        .key("dock-panel-picker")
        .role("dialog")
        .label("Dock placement")
        .focus_return(origin)
        .modal(true, |s: &mut Studio| {
            s.panel_menu = None;
            s.moving_panel = None;
        })
        .absolute(r[0], r[1])
        .w(r[2])
        .max_h(r[3])
        .padding(6.)
        .gap(4.)
        .radius(9.);
    let mut head = row()
        .items_center()
        .child(title(
            if s.moving_panel.is_some() {
                "Panel settings".to_string()
            } else if center {
                "Add to center".to_string()
            } else {
                format!("Add to {dest} dock")
            },
            14.,
            600.,
            TEXT,
        ))
        .child(el().grow(1.));
    head = head.child(button("close-picker", "×", false, |s| {
        s.panel_menu = None;
        s.moving_panel = None;
    }));
    pane = pane.child(head);
    if let Some(id) = s.moving_panel {
        {
            use crate::workspace::{HeaderMode, PanelView};
            use super::controls::{segment, segmented_group};
            let current = &ws.panels[&id];
            pane = pane.child(title(format!("{} view", id.label()), 11., 550., MUTED));
            let mut views = segmented_group("Panel view").w_full();
            for &view in id.views() {
                let (key, name) = match view {
                    PanelView::Auto => ("auto", if id == PanelId::Clips { "Review" } else { "Auto" }),
                    PanelView::Compact => ("compact", "Compact"),
                    PanelView::Gallery => ("gallery", "Gallery"),
                };
                views = views.child(segment(format!("panel-view-{key}"), name, current.view == view,
                    move |s| s.send(RoomCommand::Workspace {
                        command: WorkspaceCommand::SetPanelView { panel: id, view },
                    })).w(0.).h(25.).px(2.));
            }
            pane = pane.child(views);
            if id == PanelId::Clips {
                let detail = match current.view {
                    PanelView::Auto => "Time list with one selected preview",
                    PanelView::Compact => "Time list without thumbnails",
                    PanelView::Gallery => "Thumbnails for every clip",
                };
                pane = pane.child(title(detail, 11., 500., MUTED));
            }
            if current.view == PanelView::Compact {
                let hint = match id {
                    PanelId::Clips => None,
                    PanelId::Sources => Some("Indexed rows without camera previews"),
                    PanelId::Scenes => Some("Scene names and program status"),
                    PanelId::Controls => Some("Layout names without thumbnails"),
                    PanelId::People => Some("Guest names and stage controls"),
                    PanelId::Mixer => Some("Horizontal faders and meters"),
                    PanelId::QuickControls => Some("Small shortcuts and a single shelf"),
                    PanelId::Timeline => Some("Short lanes with optional filmstrips"),
                    PanelId::Assets => Some("List view with small previews"),
                    PanelId::Inspector => Some("Groups start closed. Click to expand."),
                    PanelId::Assistant => Some("Chat without a preview column"),
                    PanelId::Network => Some("Connection status without logos"),
                    PanelId::Publish => Some("Compact queue and vertical history"),
                    PanelId::Sound | PanelId::Dj => Some("Inline levels and playback controls"),
                    PanelId::Monitor | PanelId::Monitor2 | PanelId::Monitor3 | PanelId::Monitor4 =>
                        Some("Slim controls for more picture space"),
                };
                if let Some(hint) = hint { pane = pane.child(title(hint, 11., 500., MUTED)); }
            }
            pane = pane.child(title("Header", 11., 550., MUTED));
            let mut headers = segmented_group("Panel header").w_full();
            for (mode, name) in [
                (HeaderMode::Standard, "Standard"),
                (HeaderMode::Compact, "Compact"),
                (HeaderMode::Hidden, "Hidden"),
            ] {
                headers = headers.child(segment(format!("panel-header-{}", name.to_lowercase()),
                    name, current.header == mode, move |s| s.send(RoomCommand::Workspace {
                        command: WorkspaceCommand::SetHeader { panel: id, mode },
                    })).w(0.).h(25.).px(2.));
            }
            pane = pane.child(headers);
            let neighbors = if center { vec![] } else { ws.at(edge) };
            if neighbors.len() > 1 {
                if let Some(index) = neighbors.iter().position(|panel| *panel == id) {
                    let positions = if edge.side() {
                        ["Move up", "Move down"]
                    } else {
                        ["Move left", "Move right"]
                    };
                    let mut order = row().gap(3.);
                    for (earlier, label) in [(true, positions[0]), (false, positions[1])] {
                        let before = if earlier {
                            index.checked_sub(1).map(|i| neighbors[i])
                        } else {
                            neighbors.get(index + 2).copied()
                        };
                        let allowed = if earlier {
                            index > 0
                        } else {
                            index + 1 < neighbors.len()
                        };
                        order = order.child(
                            command(
                                format!("place-{}", if earlier { "earlier" } else { "later" }),
                                label,
                                false,
                                RoomCommand::Workspace {
                                    command: WorkspaceCommand::Place {
                                        panel: id,
                                        edge,
                                        before,
                                    },
                                },
                            )
                            .label(format!("{label} in the {} dock", edge.key()))
                            .disabled(!allowed)
                            .grow(1.),
                        );
                    }
                    pane = pane.child(order);
                }
            }
            pane = pane.child(title("Move to", 11., 550., MUTED));
        }
        if !center && id != PanelId::Timeline {
            pane = pane.child(
                button("move-to-center", "Center", false, move |s| {
                    s.send(RoomCommand::Workspace {
                        command: WorkspaceCommand::PlaceCenter {
                            panel: id,
                            index: None,
                        },
                    });
                    s.panel_menu = None;
                    s.moving_panel = None;
                })
                .disabled(ws.center_grid().len() == 4),
            );
        }
        for target in Edge::ALL {
            if (center || target != edge) && id.accepts(target) {
                pane = pane.child(button(
                    format!("move-to-{}", target.key()),
                    format!("{} dock", target.key()),
                    false,
                    move |s| {
                        s.send(RoomCommand::Workspace {
                            command: WorkspaceCommand::Move {
                                panel: id,
                                edge: target,
                            },
                        });
                        s.panel_menu = None;
                        s.moving_panel = None;
                    },
                ));
            }
        }
    } else {
        for id in candidates {
            let subtitle = ws.location(id);
            let placed = ws.visible(id);
            pane = pane.child(
                row()
                    .items_center()
                    .gap(4.)
                    .h(30.)
                    .px(7.)
                    .key(format!("add-{}-{}", dest, id.key()))
                    .role("button")
                    .label(format!("{} · {} · Add to {}", id.label(), subtitle, dest))
                    .focusable(true)
                    .focus_ring(2., 2., color(theme::SLIDER_VALUE))
                    .fill(color(SURFACE))
                    .hover_fill(color(theme::GRIP_HOVER))
                    .radius(5.)
                    .child(title(id.label(), 12., 550., TEXT))
                    .child(el().grow(1.))
                    .child(if placed {
                        title(subtitle, 11., 500., MINT)
                    } else {
                        glyph("plus", 14., MUTED)
                    })
                    .on_press(move |s: &mut Studio| {
                        let command = if center {
                            WorkspaceCommand::PlaceCenter {
                                panel: id,
                                index: None,
                            }
                        } else {
                            WorkspaceCommand::Move { panel: id, edge }
                        };
                        s.send(RoomCommand::Workspace { command });
                        s.panel_menu = None;
                        s.moving_panel = None;
                    }),
            );
        }
    }
    Some(pane.scroll(Default::default()))
}

pub(super) fn layout_key(s: &mut Studio, event: &rune::KeyEvent, tx: &mut rune::Tx) -> bool {
    if s.tour.is_some() && !s.release_show.open {
        if event.key == rune::Key::Escape { super::onboarding::close(s); return true; }
        return false;
    }
    if s.desk_ui.menu || s.desk_ui.monitor_menu.is_some() {
        if matches!(event.key,rune::Key::Escape) {
            s.desk_ui.menu=false;
            s.desk_ui.monitor_menu=None;
            return true;
        }
        return false;
    }
    if s.release_show.open {
        if matches!(event.key, rune::Key::Escape) { super::release_show::close(s); return true; }
        return false;
    }
    if s.updates.open && matches!(event.key, rune::Key::Escape) {
        s.updates.open = false;
        return true;
    }
    if s.studio_settings.is_some() {
        if matches!(event.key, rune::Key::Escape) {
            s.studio_settings = None;
            return true;
        }
        return false;
    }

    if super::quick_controls::publish_open(s) && matches!(event.key, rune::Key::Escape) {
        super::quick_controls::dismiss_publish(s);
        return true;
    }
    if s.source.is_some() && matches!(event.key, rune::Key::Escape) {
        s.source = None;
        return true;
    }
    if s.slot_picker.is_some() && matches!(event.key, rune::Key::Escape) { s.slot_picker=None; return true; }
    if s.show_chat && matches!(event.key, rune::Key::Escape) {
        super::chat::close_popout(s);
        return true;
    }
    if s.editor.is_some() {
        if matches!(event.key, rune::Key::Escape) {
            super::editor::escape(s);
            return true;
        }
        return false;
    }
    if s.page != Page::Studio || s.live.is_none() {
        return false;
    }
    if !s.editing_docks && !s.show_chat && s.source.is_none() && !super::quick_controls::publish_open(s)
        && (super::source_tools::key(s, event, tx) || super::timeline::key(s, event, tx))
    {
        return true;
    }
    if event.mods.cmd
        && !event.mods.alt
        && !event.mods.shift
        && matches!(event.key, rune::Key::Command('e'))
    {
        toggle_docks(s);
        return true;
    }
    if s.editing_docks && matches!(event.key, rune::Key::Escape) {
        if s.drag_tile.take().is_some() {
            tx.cancel_pointer();
            return true;
        }
        if s.panel_menu.take().is_some() || s.studio_panels {
            s.moving_panel = None;
            s.studio_panels = false;
            return true;
        }
        toggle_docks(s);
        return true;
    }
    false
}
