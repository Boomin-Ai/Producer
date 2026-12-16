// Layout changes only affect the local desk. Program routing stays independent.
use super::*;
use crate::workspace::{CenterGrid, DockRect, RoomLayout, Workspace};

pub(super) fn set_layout(s: &mut Studio, layout: RoomLayout) {
    s.commit_resize(WorkspaceCommand::SetLayout { layout });
}

pub(super) fn inside(r: DockRect, x: f32, y: f32) -> bool {
    x >= r.x && y >= r.y && x < r.x + r.w && y < r.y + r.h
}
pub(super) fn editing_area(mut r: DockRect) -> DockRect {
    r.y += 36.;
    r.h = (r.h - 36.).max(1.);
    r
}

fn open_picker(s: &mut Studio, target: PanelTarget) {
    if !s.editing_docks {
        toggle_docks(s);
    }
    s.moving_panel = None;
    s.studio_panels = false;
    s.panel_menu = Some(target);
}

pub(super) fn dock_controls(
    ws: &Workspace,
    edge: Edge,
    width: f32,
    length: f32,
    count: usize,
) -> El {
    let side = edge.side();
    let layout = ws.layout;

    let empty = count == 0;
    let mut group = if side && width >= 145. || empty && !side {
        row().h(28.)
    } else {
        col().w(76.)
    };
    group = group.items_center().justify_center().gap(3.);
    let name = match edge {
        Edge::Left => "Left",
        Edge::Right => "Right",
        Edge::Top => "Top",
        Edge::Bottom => "Bottom",
    };
    let add = button(
        format!("add-panel-{}", edge.key()),
        format!("+ {name}"),
        false,
        move |s| open_picker(s, PanelTarget::Dock(edge)),
    )
    .h(25.)
    .px(5.)
    .label(format!("Add panel to {name} dock"))
    .help(format!("Add panel to {name} dock"));
    let span_label = if side { "Full height" } else { "Full width" };
    let full = layout.spans(edge);
    let span = button(format!("span-{}", edge.key()), span_label, full, move |s| {
        let mut next = layout;
        next.toggle_span(edge);
        set_layout(s, next);
    })
    .h(25.)
    .px(5.)
    .label(format!("{name} dock · {span_label}"))
    .help(if full {
        "Release both ends of this dock"
    } else {
        "Extend this dock from edge to edge"
    });
    let mut group = group.child(add).child(span);
    if count > 1 {
        let tabs = layout.tabbed[edge as usize];
        let label = if tabs { "Tabs" } else { "Split" };
        let control = button(format!("tabbed-{}", edge.key()), label, tabs, move |s| {
            let mut next = layout;
            next.tabbed[edge as usize] ^= true;
            set_layout(s, next);
        })
        .h(25.)
        .px(5.)
        .help(if tabs {
            "Show panels side by side"
        } else {
            "Show one panel at a time in tabs"
        });
        group = group.child(control);
    }
    if side {
        if width >= 145. {
            group.w_full().scroll_x()
        } else {
            group
                .h((if empty { 56_f32 } else { 84. }).min(length))
                .scroll(Default::default())
        }
    } else if empty {
        group.max_w((width - 5.).max(1.)).scroll_x()
    } else {
        group.h_full().scroll(Default::default())
    }
}

pub(super) fn center(
    mut body: El,
    s: &Studio,
    ws: &Workspace,
    area: DockRect,
    viewport: [f32; 2],
) -> El {
    let layout = ws.layout;
    let grid = ws.center_grid();
    let n = grid.len();
    let editing = s.editing_docks;
    if layout.maximized && !editing {
        return body.child(viewer::panel(s, area.w, area.h, layout).absolute(area.x, area.y - 48.));
    }
    let region = if editing { editing_area(area) } else { area };
    let (cells, lines) = grid.geometry(region);
    if editing {
        let mut bar = row()
            .key("center-tools")
            .absolute(area.x + 2., area.y - 46.)
            .size((area.w - 4.).max(1.), 32.)
            .items_center()
            .gap(5.)
            .px(6.)
            .fill(color(PANEL))
            .radius(6.)
            .child(title("Center", 12., 620., TEXT))
            .child(title(format!("{n} / 4"), 11., 500., MUTED))
            .child(el().grow(1.));
        if matches!(n, 2 | 3) {
            for (stacked, label) in [(false, "Columns"), (true, "Rows")] {
                bar = bar.child(
                    button(
                        format!("center-{label}"),
                        label,
                        grid.stacked == stacked,
                        move |s| {
                            let mut next = layout;
                            let mut changed = grid;
                            changed.stacked = stacked;
                            next.set_grid(changed);
                            set_layout(s, next);
                        },
                    )
                    .h(24.)
                    .px(6.),
                );
            }
        }
        if n > 0 && n < 4 {
            bar = bar.child(
                button("add-panel-center", "+ Panel", false, |s| {
                    open_picker(s, PanelTarget::Center)
                })
                .h(24.)
                .label("Add panel to center"),
            );
        }
        body = body.child(bar.scroll_x());
    }
    if n == 0 {
        let empty = col()
            .key("empty-center")
            .absolute(region.x, region.y - 48.)
            .size(region.w, region.h)
            .center()
            .gap(6.)
            .fill(color(BG))
            .clip_rounded(0.)
            .child(
                button("add-panel-center", "+ Add panel", false, |s| {
                    open_picker(s, PanelTarget::Center)
                })
                .label("Add panel to center"),
            );
        body = body.child(empty);
    } else if !editing && n > 1 && cells.iter().any(|(_, r)| r.w < 194. || r.h < 122.) {
        // Keep every panel accessible at small window sizes without changing
        // the saved split or drawing two monitors.
        let active = s
            .desk_ui
            .center_focus
            .filter(|id| grid.index(*id).is_some())
            .or_else(|| grid.ids().find(|p| *p == PanelId::Monitor))
            .unwrap_or(cells[0].0);
        let mut tabs = row()
            .key("center-compact-tabs")
            .absolute(area.x, area.y - 48.)
            .size(area.w, 28.)
            .gap(3.)
            .items_center()
            .scroll_x();
        for id in grid.ids() {
            tabs = tabs.child(
                button(
                    format!("center-tab-{}", id.key()),
                    id.label(),
                    id == active,
                    move |s| s.desk_ui.center_focus = Some(id),
                )
                .h(24.),
            );
        }
        let r = DockRect {
            y: region.y + 28.,
            h: (region.h - 28.).max(1.),
            ..region
        };
        return body.child(tabs).child(surface(s, ws, active, r, viewport));
    } else {
        for (id, r) in cells {
            if editing {
                let selected = s
                    .drag_tile
                    .is_some_and(|(p, [x, y])| p != id && ws.centered(p) && inside(r, x, y));
                let mut tile = edit_tile(s, id, PanelTarget::Center, (r.w - 4.).max(1.), viewport)
                    .absolute(r.x + 2., r.y - 46.)
                    .size((r.w - 4.).max(1.), (r.h - 4.).max(1.))
                    .clip_rounded(6.);
                if selected {
                    tile = tile.border(2., color(MINT));
                }
                body = body.child(tile);
            } else {
                body = body.child(surface(s, ws, id, r, viewport));
            }
        }
        for (edge, rect) in lines {
            body = body.child(split_handle(layout, grid, edge, rect, region));
        }
    }
    if editing {
        if let Some((id, [x, y])) = s.drag_tile {
            if !ws.centered(id) && inside(area, x, y) && n < 4 && id != PanelId::Timeline {
                let mut preview = ws.clone();
                if preview
                    .apply(WorkspaceCommand::PlaceCenter {
                        panel: id,
                        index: None,
                    })
                    .is_ok()
                {
                    for (panel, r) in preview.center_grid().geometry(region).0 {
                        let new = panel == id;
                        body = body.child(
                            el().key(format!("center-drop-{}", panel.key()))
                                .absolute(r.x + 2., r.y - 46.)
                                .size((r.w - 4.).max(1.), (r.h - 4.).max(1.))
                                .center()
                                .radius(6.)
                                .border(
                                    if new { 2. } else { 1. },
                                    color(if new { MINT } else { theme::TAB_BORDER }),
                                )
                                .fill(color(if new { theme::TOOL_SELECTED } else { PANEL }))
                                .child(title(
                                    panel.label(),
                                    14.,
                                    600.,
                                    if new { MINT } else { TEXT },
                                )),
                        );
                    }
                }
            }
        }
    }
    body
}

fn surface(s: &Studio, ws: &Workspace, id: PanelId, r: DockRect, viewport: [f32; 2]) -> El {
    if id == PanelId::Monitor {
        return viewer::panel(s, r.w, r.h, ws.layout).absolute(r.x, r.y - 48.);
    }
    if id.is_monitor() {
        return auxiliary::panel(s, id, r.w, r.h).absolute(r.x, r.y - 48.);
    }
    // Present as one expanded panel. The regular dock renderer continues to
    // own headers, input handling, scroll, accessibility, and sizing.
    let mut view = ws.clone();
    view.layout.set_grid(CenterGrid::default());
    for (&key, p) in &mut view.panels {
        p.visible = key == id;
    }
    let p = view.panels.get_mut(&id).unwrap();
    p.edge = Edge::Right;
    p.weight = 1.;
    view.docks.get_mut(&Edge::Right).unwrap().collapsed = false;
    dock(s, Edge::Right, r.w, r.h, &view, viewport, r.h)
        .key(format!("center-{}", id.key()))
        .absolute(r.x, r.y - 48.)
        .size(r.w, r.h)
        .clip_rounded(0.)
}

pub(super) fn pin(layout: RoomLayout) -> El {
    button(
        "monitor-pin",
        if layout.pin_program {
            "Pinned"
        } else {
            "Pin live"
        },
        layout.pin_program,
        move |s| {
            set_layout(
                s,
                RoomLayout {
                    pin_program: !layout.pin_program,
                    ..layout
                },
            );
        },
    )
    .help(if layout.pin_program {
        "Hide the live split during private preview"
    } else {
        "Keep Program visible next to a private Timeline or Source preview"
    })
}

pub(super) fn zoom(layout: RoomLayout) -> El {
    button(
        "monitor-zoom",
        if layout.actual_size { "Fit" } else { "100%" },
        layout.actual_size,
        move |s| {
            set_layout(
                s,
                RoomLayout {
                    actual_size: !layout.actual_size,
                    ..layout
                },
            );
        },
    )
    .help(if layout.actual_size {
        "Fit picture to Monitor"
    } else {
        "Inspect picture at canvas size"
    })
}

pub(super) fn maximize(layout: RoomLayout) -> El {
    tool(
        "monitor-maximize",
        if layout.maximized { "monitor-restore" } else { "monitor-expand" },
        if layout.maximized { "Restore Monitor" } else { "Maximize Monitor" },
        layout.maximized,
        move |s| {
            if s.editing_docks {
                toggle_docks(s);
            }
            set_layout(
                s,
                RoomLayout {
                    maximized: !layout.maximized,
                    ..layout
                },
            );
        },
    )
    .size(26., 23.).help(if layout.maximized {"Restore Monitor"}else{"Maximize Monitor"})
}

fn split_handle(
    layout: RoomLayout,
    grid: CenterGrid,
    edge: Edge,
    monitor: DockRect,
    center: DockRect,
) -> El {
    let r = monitor.divider(edge, 7.);
    let span = (if edge.side() { center.w } else { center.h } - 1.).max(1.);
    let size = if edge.side() { monitor.w } else { monitor.h };
    let line = if edge.side() {
        el().w(1.).h_full()
    } else {
        el().h(1.).w_full()
    };
    el().key(if grid.len() == 2 {
        "monitor-split-handle"
    } else if edge.side() {
        "center-split-x"
    } else {
        "center-split-y"
    })
    .absolute(r.x, r.y - 48.)
    .size(r.w, r.h)
    .role("separator")
    .label("Resize center panels")
    .help("Drag to resize the center panels")
    .cursor(if edge.side() {
        rune::Cursor::ResizeEw
    } else {
        rune::Cursor::ResizeNs
    })
    .instant_changes()
    .center()
    .hit()
    .hover_fill(color(theme::GRIP_HOVER))
    .child(line.fill(color(theme::SEAM)))
    .on_drag(move |s: &mut Studio, d, _| {
        if d.cancelled() {
            s.resize = None;
            return;
        }
        if matches!(d.phase, rune::Phase::Down) {
            d.data = size;
            return;
        }
        let delta = match edge {
            Edge::Left => d.dx,
            Edge::Right => -d.dx,
            Edge::Top => d.dy,
            Edge::Bottom => -d.dy,
        };
        let percent = (100. * (d.data + delta) / span).round().clamp(25., 75.) as u8;
        let mut next = layout;
        let mut resized = grid;
        if edge.side() {
            resized.width = percent;
        } else {
            resized.height = percent;
        }
        next.set_grid(resized);
        if matches!(d.phase, rune::Phase::Up) {
            set_layout(s, next);
        } else {
            s.resize = Some(WorkspaceCommand::SetLayout { layout: next });
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rune_studio::test_capture;
    #[test]
    fn arrange_center_on_the_desk_and_reopen_without_touching_program() {
        let root = tempfile::tempdir().unwrap();
        let (handle, commands, _) = engine::initial_room(root.path()).unwrap();
        let mut snapshot = handle.snapshot();
        snapshot
            .project
            .workspace
            .apply(WorkspaceCommand::SelectDesk { id: 1 })
            .unwrap();
        snapshot.project.canvas.view = CanvasView::Landscape;
        let mut s = Studio::new(root.path().into());
        s.live = Some(Live {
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
        s.page = Page::Studio;
        s.nle.monitor(true);
        s.editing_docks = true;
        let mut rt = rune::Runtime::new(
            s,
            |s, _| workspace(s, 1320., 820.),
            (1320., 820.),
            rune::Env::default(),
        );
        rune::render::cpu_boot::attach_text(&mut rt.text.atlas);
        rt.frame(0.01);
        rt.settle_all();
        let snap = |ui: &mut rune::Runtime<Studio>, name: &str| {
            if let Some(dir) = std::env::var_os("PRODUCER_INSPECTOR_TEST_PNG_DIR") {
                let path = std::path::PathBuf::from(dir);
                std::fs::create_dir_all(&path).unwrap();
                for _ in 0..5 {
                    ui.frame(0.05);
                }
                ui.settle_all();
                test_capture::capture(ui, 1320, 820, &path.join(format!("room-{name}.png")));
            }
        };
        let update = |ui: &mut rune::Runtime<Studio>| {
            // Process the input before draining its workspace commands.
            ui.frame(0.02);
            while let Ok(env) = commands.try_recv() {
                let RoomCommand::Workspace { command } = env.command else {
                    panic!("unexpected program action")
                };
                ui.update(move |s, _| {
                    s.pending_resize = None;
                    s.live
                        .as_mut()
                        .unwrap()
                        .snapshot
                        .project
                        .workspace
                        .apply(command)
                        .unwrap();
                });
            }
            ui.frame(0.05);
            ui.settle_all();
            ui.frame(0.02);
        };
        let click = |ui: &mut rune::Runtime<Studio>, key: &str| {
            let (x, y) = ui.find(key).unwrap_or_else(|| panic!("missing {key}"));
            assert!(
                (0. ..1320.).contains(&x) && (0. ..820.).contains(&y),
                "{key} is outside the window at {x} {y}"
            );
            ui.pointer_move(x, y);
            ui.pointer_down(x, y);
            ui.pointer_up(x, y);
            update(ui);
        };
        let drag = |ui: &mut rune::Runtime<Studio>, key: &str, target: &str| {
            let (x, y) = ui.find(key).unwrap();
            let (tx, ty) = ui.find(target).unwrap();
            ui.pointer_move(x, y);
            ui.pointer_down(x, y);
            ui.pointer_move(x + 8., y);
            ui.frame(0.02);
            ui.pointer_move(tx, ty);
            ui.frame(0.02);
            ui.pointer_up(tx, ty);
            update(ui);
        };
        let ws = |ui: &rune::Runtime<Studio>| {
            ui.state
                .live
                .as_ref()
                .unwrap()
                .snapshot
                .project
                .workspace
                .clone()
        };
        assert!(rt.find("room-layout").is_none());
        snap(&mut rt, "default");
        click(&mut rt, "span-bottom");
        assert!(ws(&rt).layout.spans(Edge::Bottom));
        click(&mut rt, "span-right");
        assert!(ws(&rt).layout.spans(Edge::Right));
        click(&mut rt, "add-panel-right");
        snap(&mut rt, "picker");
        assert_eq!(ws(&rt).location(PanelId::Monitor), "Center");
        click(&mut rt, "add-right-monitor");
        assert_eq!(ws(&rt).center_grid().len(), 0);
        snap(&mut rt, "empty");
        click(&mut rt, "tabbed-right");
        assert!(ws(&rt).layout.tabbed[1]);
        click(&mut rt, "add-panel-center");
        assert!(rt.find("add-center-timeline").is_none());
        click(&mut rt, "add-center-monitor");
        assert!(ws(&rt).centered(PanelId::Monitor));
        drag(
            &mut rt,
            "panel-placeholder-inspector",
            "panel-placeholder-monitor",
        );
        assert_eq!(ws(&rt).center_grid().len(), 2);
        click(&mut rt, "center-Rows");
        assert!(ws(&rt).center_grid().stacked);
        snap(&mut rt, "rows");
        click(&mut rt, "center-Columns");
        click(&mut rt, "add-panel-center");
        click(&mut rt, "add-center-assets");
        assert!(ws(&rt).centered(PanelId::Assets));
        snap(&mut rt, "three");
        drag(
            &mut rt,
            "panel-placeholder-assistant",
            "panel-placeholder-monitor",
        );
        assert_eq!(ws(&rt).center_grid().len(), 4);
        assert!(rt.find("add-panel-center").is_none());
        drag(
            &mut rt,
            "panel-placeholder-monitor",
            "panel-placeholder-inspector",
        );
        assert_eq!(ws(&rt).center_grid().index(PanelId::Monitor), Some(1));
        snap(&mut rt, "four");
        click(&mut rt, "edit");
        assert!(rt.find("monitor-panel").is_some());
        assert!(rt.find("timeline-assets").is_some());
        assert!(rt.find("center-assistant").is_some());
        assert!(rt.find("center-inspector").is_some());
        assert!(rt.find("center-split-x").is_some() && rt.find("center-split-y").is_some());
        snap(&mut rt, "preview");
        // Resize both axes and verify the desk remembers the new split.
        for (key, dx, dy) in [("center-split-x", 64., 0.), ("center-split-y", 0., 42.)] {
            let (mut x, mut y) = rt.find(key).unwrap();
            if dx != 0. {
                y -= 56.;
            } else {
                x -= 56.;
            }
            rt.pointer_move(x, y);
            rt.pointer_down(x, y);
            rt.frame(0.01);
            rt.pointer_move(x + dx, y + dy);
            rt.frame(0.02);
            rt.pointer_up(x + dx, y + dy);
            update(&mut rt);
        }
        let saved = ws(&rt);
        assert!(
            saved.center_grid().width > 50 && saved.center_grid().height > 50,
            "{:?}",
            saved.center_grid()
        );
        click(&mut rt, "desk-0");
        assert!(!ws(&rt).editing());
        click(&mut rt, "desk-1");
        assert_eq!(saved.center_grid(), ws(&rt).center_grid());
        assert!(rt.state.nle.private());
    }
}
