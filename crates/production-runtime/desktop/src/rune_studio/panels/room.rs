// Layout changes only affect the local desk. Program routing stays independent.
use super::*;
use crate::workspace::{CenterGrid, DockRect, RoomLayout, Workspace};

pub(super) fn set_layout(s: &mut Studio, layout: RoomLayout) {
    s.commit_resize(WorkspaceCommand::SetLayout { layout });
}

pub(super) fn inside(r: DockRect, x: f32, y: f32) -> bool {
    x >= r.x && y >= r.y && x < r.x + r.w && y < r.y + r.h
}
// Empty docks do not reserve an imaginary strip of workspace. Small
// targets inside the center serve both the add button and a drag release.
pub(super) fn edge_target(
    ws: &Workspace,
    bounds: crate::workspace::RoomBounds,
    edge: Edge,
) -> Option<DockRect> {
    let r = bounds.docks[edge as usize];
    if r.w > 0. && r.h > 0. {
        return None;
    }
    let mut c = bounds.center;
    let (cells, _) = ws.center_grid().geometry(c);
    let compact = compact_center(&cells);
    if compact {
        c.y += 28.;
        c.h = (c.h - 28.).max(1.);
    }
    let w = 78_f32.min((c.w * 0.42).max(1.));
    let h = 26_f32.min(c.h.max(1.));
    let mut x = match edge {
        Edge::Left => c.x + 5.,
        Edge::Right => c.x + c.w - w - 5.,
        _ => c.x + (c.w - w) * 0.5,
    };
    let mut y = match edge {
        Edge::Top => c.y + 5.,
        Edge::Bottom => c.y + (c.h - h - 41.).max(0.),
        _ => c.y + (c.h - h) * 0.5,
    };
    // A centered empty-edge target can sit over the settings and close
    // buttons of an adjoining grid cell. Shift along its edge to clear them.
    if !compact {
        for (_, cell) in cells {
            if x < cell.x + cell.w
                && x + w > cell.x + cell.w - 54.
                && y < cell.y + 31.
                && y + h > cell.y
            {
                if edge.side() {
                    y = (cell.y - h - 5.).max(c.y + 35.);
                } else {
                    x = (cell.x + cell.w - w - 56.).max(c.x + 5.);
                }
            }
        }
    }
    if edge.side() && c.w < 325. {
        y = c.y + 35.;
    }
    Some(DockRect { x, y, w, h })
}

fn compact_center(cells: &[(PanelId, DockRect)]) -> bool {
    cells.len() > 1 && cells.iter().any(|(_, r)| r.w < 194. || r.h < 122.)
}

fn edge_name(edge: Edge) -> &'static str {
    match edge {
        Edge::Left => "Left",
        Edge::Right => "Right",
        Edge::Top => "Top",
        Edge::Bottom => "Bottom",
    }
}

// The same visible spans drive painting, frosted tiles, drop targets and
// placement menus. A tab occupies the entire dock below the tab strip.
pub(super) fn spans(ws: &Workspace, edge: Edge, length: f32) -> Vec<(PanelId, f32, f32)> {
    let ids = ws.at(edge);
    let dock = &ws.docks[&edge];
    if ids.len() > 1 {
        if ws.layout.tabbed[edge as usize] && !dock.collapsed {
            let current = dock.active.filter(|p| ids.contains(p)).unwrap_or(ids[0]);
            return vec![(current, 0., length)];
        }
        // A collapsed shelf hides the Timeline unless it is the only panel.
        if dock.collapsed && ids.contains(&PanelId::Timeline) {
            let mut visible = ws.clone();
            visible.panels.get_mut(&PanelId::Timeline).unwrap().visible = false;
            return visible.panel_spans(edge, length, false);
        }
    }
    ws.panel_spans(edge, length, false)
}

pub(super) fn edit_edges(
    mut body: El,
    s: &Studio,
    ws: &Workspace,
    bounds: crate::workspace::RoomBounds,
    viewport: [f32; 2],
) -> El {
    let placement = s
        .drag_tile
        .and_then(|(panel, [x, y])| panel_placement(ws, panel, x, y, viewport[0], viewport[1]));
    for edge in Edge::ALL {
        let ids = ws.at(edge);
        let insert = match &placement {
            Some(WorkspaceCommand::Place {
                edge: target,
                before,
                ..
            }) if *target == edge => Some(*before),
            _ => None,
        };
        let dock = &ws.docks[&edge];
        if let Some(r) = edge_target(ws, bounds, edge) {
            let empty = ids.is_empty();
            let hidden = dock.hidden && !(edge.side() && dock.collapsed);
            let label = if empty {
                format!("+ {}", edge_name(edge))
            } else {
                format!("Show {}", edge.key())
            };
            body = body.child(
                button(
                    format!("add-panel-{}", edge.key()),
                    label,
                    insert.is_some(),
                    move |s| {
                        if empty {
                            open_picker(s, PanelTarget::Dock(edge));
                        } else if hidden {
                            s.commit_resize(WorkspaceCommand::HideDock {
                                edge,
                                hidden: false,
                            });
                        } else {
                            s.commit_resize(WorkspaceCommand::Collapse {
                                edge,
                                collapsed: false,
                            });
                        }
                    },
                )
                .absolute(r.x, r.y - 48.)
                .size(r.w, r.h)
                .px(3.)
                .border(
                    1.,
                    color(if insert.is_some() {
                        MINT
                    } else {
                        theme::TRANSPORT_BORDER
                    }),
                ),
            );
            continue;
        }
        let r = bounds.docks[edge as usize];
        let tabbed = ws.layout.tabbed[edge as usize] && ids.len() > 1 && !dock.collapsed;
        let spans = spans(ws, edge, r.length(edge));
        for (i, &(id, offset, span)) in spans.iter().enumerate() {
            let mut cell = if edge.side() {
                DockRect {
                    y: r.y + offset,
                    h: span,
                    ..r
                }
            } else {
                DockRect {
                    x: r.x + offset,
                    w: span,
                    ..r
                }
            };
            if tabbed {
                cell.y += 28.;
                cell.h = (cell.h - 28.).max(1.);
            }
            let mut tile = edit_tile(s, id, PanelTarget::Dock(edge), cell.w, viewport)
                .absolute(cell.x, cell.y - 48.)
                .size(cell.w, cell.h)
                .clip_rounded(6.);
            let tail = insert == Some(None) && i + 1 == spans.len();
            if insert == Some(Some(id)) || tail {
                let marker = el().key("dock-insertion-mark").fill(color(MINT));
                tile = tile.child(if edge.side() {
                    marker
                        .absolute(0., if tail { cell.h - 3. } else { 0. })
                        .size(cell.w, 3.)
                } else {
                    marker
                        .absolute(if tail { cell.w - 3. } else { 0. }, 0.)
                        .size(3., cell.h)
                });
            }
            body = body.child(tile);
        }
        let width = (r.w - 8.).clamp(1., if ids.len() > 1 { 224. } else { 180. });
        let x = if r.h < 75. {
            r.x + 4.
        } else {
            r.x + (r.w - width) * 0.5
        };
        body = body.child(
            dock_controls(ws, edge, width, ids.len())
                .key(format!("edit-tools-{}", edge.key()))
                .absolute(x, r.y + r.h - 48. - 34.)
                .size(width, 30.)
                .radius(6.)
                .fill(color(PANEL).alpha(0.92))
                .border(1., color(theme::SEAM)),
        );
    }
    body
}

fn open_picker(s: &mut Studio, target: PanelTarget) {
    if !s.editing_docks {
        toggle_docks(s);
    }
    s.moving_panel = None;
    s.studio_panels = false;
    s.panel_menu = Some(target);
}

pub(super) fn dock_controls(ws: &Workspace, edge: Edge, width: f32, count: usize) -> El {
    let side = edge.side();
    let layout = ws.layout;

    let group = row().items_center().justify_center().gap(3.);
    let name = edge_name(edge);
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
    let span_label = if width < 188. && count > 1 {
        "Full"
    } else if side {
        "Full height"
    } else {
        "Full width"
    };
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
    group.scroll_x()
}

fn center_cell(
    s: &Studio,
    ws: &Workspace,
    id: PanelId,
    r: DockRect,
    viewport: [f32; 2],
    body: El,
) -> El {
    let content = surface(s, ws, id, r, viewport);
    if !s.editing_docks {
        return body.child(content);
    }
    let selected = s
        .drag_tile
        .is_some_and(|(p, [x, y])| p != id && ws.centered(p) && inside(r, x, y));
    let mut tile = edit_tile(s, id, PanelTarget::Center, r.w, viewport)
        .absolute(r.x, r.y - 48.)
        .size(r.w, r.h)
        .clip_rounded(6.);
    if selected {
        tile = tile.border(2., color(MINT));
    }
    body.child(content.inert()).child(tile)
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
    if layout.maximized {
        let monitor = viewer::panel(s, area.w, area.h, layout).absolute(area.x, area.y - 48.);
        if !editing {
            return body.child(monitor);
        }
        return body.child(monitor.inert()).child(
            theme::edit_frost(el())
                .key("edit-maximized")
                .absolute(area.x, area.y - 48.)
                .size(area.w, area.h)
                .center()
                .child(button(
                    "layout-restore-monitor",
                    "Restore layout",
                    true,
                    move |s| {
                        set_layout(
                            s,
                            RoomLayout {
                                maximized: false,
                                ..layout
                            },
                        );
                    },
                )),
        );
    }
    let region = area;
    let (cells, lines) = grid.geometry(region);
    let mut tools = None;
    if editing {
        let width = (area.w - 8.).clamp(
            1.,
            match n {
                2 | 3 => 324.,
                1 => 174.,
                _ => 100.,
            },
        );
        let mut bar = row()
            .key("center-tools")
            .absolute(area.x + (area.w - width) * 0.5, area.y + area.h - 84.)
            .size(width, 32.)
            .items_center()
            .gap(5.)
            .px(6.)
            .fill(color(PANEL).alpha(0.92))
            .radius(6.)
            .border(1., color(theme::SEAM))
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
        tools = Some(bar.scroll_x());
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
    } else if compact_center(&cells) {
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
        body = center_cell(s, ws, active, r, viewport, body.child(tabs));
    } else {
        for (id, r) in cells {
            body = center_cell(s, ws, id, r, viewport, body);
        }
        for (edge, rect) in lines {
            body = body.child(split_handle(layout, grid, edge, rect, region));
        }
    }
    if let Some(bar) = tools {
        body = body.child(bar);
    }
    if editing {
        if let Some((id, [x, y])) = s.drag_tile {
            if !ws.centered(id)
                && matches!(
                    panel_placement(ws, id, x, y, viewport[0], viewport[1]),
                    Some(WorkspaceCommand::PlaceCenter { .. })
                )
            {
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
                                .fill(
                                    color(if new { theme::TOOL_SELECTED } else { PANEL })
                                        .alpha(0.65),
                                )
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
        if layout.maximized {
            "monitor-restore"
        } else {
            "monitor-expand"
        },
        if layout.maximized {
            "Restore Monitor"
        } else {
            "Maximize Monitor"
        },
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
    .size(26., 23.)
    .help(if layout.maximized {
        "Restore Monitor"
    } else {
        "Maximize Monitor"
    })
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
    fn frost_preserves_maximized_collapsed_tabbed_and_actual_size_layouts() {
        let root = tempfile::tempdir().unwrap();
        let (handle, commands, _) = engine::initial_room(root.path()).unwrap();
        let mut snapshot = handle.snapshot();
        snapshot.project.canvas.view = CanvasView::Landscape;
        let ws = &mut snapshot.project.workspace;
        ws.apply(WorkspaceCommand::SelectDesk { id: 1 }).unwrap();
        ws.apply(WorkspaceCommand::Move {
            panel: PanelId::People,
            edge: Edge::Right,
        })
        .unwrap();
        ws.apply(WorkspaceCommand::Collapse {
            edge: Edge::Bottom,
            collapsed: true,
        })
        .unwrap();
        ws.apply(WorkspaceCommand::HideDock {
            edge: Edge::Left,
            hidden: true,
        })
        .unwrap();
        ws.layout.actual_size = true;
        ws.layout.tabbed[Edge::Right as usize] = true;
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
        let mut rt = rune::Runtime::new(
            s,
            |s, _| workspace(s, 1320., 820.),
            (1320., 820.),
            rune::Env::default(),
        );
        let settle = |rt: &mut rune::Runtime<Studio>| {
            rt.frame(0.02);
            rt.settle_all();
            rt.frame(0.02);
        };
        settle(&mut rt);
        rt.update(|_, tx| tx.focus("monitor-program", false));
        settle(&mut rt);
        assert_eq!(rt.presented_focus_key(), Some("monitor-program"));
        let original = [
            "monitor-0",
            "monitor-panel",
            "studio-dock-right",
            "dock-right-guests",
            "tab-inspector",
            "studio-dock-bottom",
            "dock-bottom-timeline",
        ]
        .map(|key| {
            (
                key,
                rt.presented(key)
                    .unwrap_or_else(|| panic!("missing {key}"))
                    .0,
            )
        });
        rt.update(|s, _| toggle_docks(s));
        settle(&mut rt);
        assert_ne!(rt.presented_focus_key(), Some("monitor-program"));
        for (key, rect) in original {
            assert_eq!(
                rt.presented(key).unwrap().0,
                rect,
                "{key} moved during edit"
            );
        }
        for (key, cover) in [
            ("dock-right-guests", "panel-placeholder-guests"),
            ("dock-bottom-timeline", "panel-placeholder-timeline"),
        ] {
            assert_eq!(rt.presented(key).unwrap().0, rt.presented(cover).unwrap().0);
        }
        assert!(rt.presented("panel-placeholder-inspector").is_none());
        assert!(rt.presented("panel-placeholder-assets").is_none());
        assert!(rt.presented("add-panel-left").is_some());
        rt.update(|s, _| {
            toggle_docks(s);
            s.live
                .as_mut()
                .unwrap()
                .snapshot
                .project
                .workspace
                .layout
                .maximized = true;
        });
        settle(&mut rt);
        let monitor = rt.presented("monitor-panel").unwrap().0;
        rt.update(|s, _| toggle_docks(s));
        settle(&mut rt);
        assert_eq!(rt.presented("monitor-panel").unwrap().0, monitor);
        assert_eq!(rt.presented("edit-maximized").unwrap().0, monitor);
        assert!(rt.presented("layout-restore-monitor").is_some());
        assert!(rt.presented("add-panel-left").is_none());
        assert!(commands.try_recv().is_err());
    }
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
        // The live content stays mounted. Entering layout mode must not
        // steal any pixels for add controls, even when the top is empty.
        rt.update(|s, _| s.editing_docks = false);
        update(&mut rt);
        snap(&mut rt, "before-frost");
        let normal = [
            "studio-dock-left",
            "studio-dock-right",
            "studio-dock-bottom",
            "monitor-panel",
            "timeline-assets",
        ]
        .map(|key| (key, rt.presented(key).unwrap().0));
        let program = rt.find("monitor-program").unwrap();
        let private = rt.state.nle.private();
        rt.update(|s, _| s.editing_docks = true);
        update(&mut rt);
        for (key, rect) in normal {
            assert_eq!(
                rt.presented(key).unwrap().0,
                rect,
                "{key} shifted in layout mode"
            );
        }
        let monitor = rt.presented("monitor-panel").unwrap().0;
        let frost = rt.presented("panel-placeholder-monitor").unwrap().0;
        assert_eq!(monitor, frost);
        assert!(rt.presented("panel-grip-monitor").is_some());
        rt.pointer_move(program.0, program.1);
        rt.pointer_down(program.0, program.1);
        rt.pointer_up(program.0, program.1);
        update(&mut rt);
        assert_eq!(
            rt.state.nle.private(),
            private,
            "the covered Monitor accepted input"
        );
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
        assert!(rt.find("add-center-timeline").is_some());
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
        click(&mut rt, "add-panel-center");
        click(&mut rt, "add-center-assistant");
        assert_eq!(ws(&rt).center_grid().len(), 4);
        assert!(rt.find("add-panel-center").is_none());
        drag(
            &mut rt,
            "panel-placeholder-monitor",
            "panel-placeholder-inspector",
        );
        assert_eq!(ws(&rt).center_grid().index(PanelId::Monitor), Some(1));
        for target in ["add-panel-top", "add-panel-left", "add-panel-right"] {
            let [x, y, w, h] = rt.presented(target).unwrap().0;
            for panel in ["inspector", "assets", "assistant", "monitor"] {
                for action in ["move", "hide"] {
                    let [a, b, c, d] = rt.presented(&format!("{action}-{panel}")).unwrap().0;
                    assert!(
                        x + w <= a || a + c <= x || y + h <= b || b + d <= y,
                        "{target} overlaps {action}-{panel}"
                    );
                }
            }
        }
        snap(&mut rt, "four");
        let cells = [
            "monitor-panel",
            "center-inspector",
            "center-assets",
            "center-assistant",
        ]
        .map(|key| (key, rt.presented(key).unwrap().0));
        click(&mut rt, "edit");
        for (key, rect) in cells {
            assert_eq!(
                rt.presented(key).unwrap().0,
                rect,
                "{key} shifted leaving layout mode"
            );
        }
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
