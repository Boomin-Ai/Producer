//! Independent video taps. Selecting feeds issues only workspace commands.
//! All timeline viewers share one playhead, decoder and audio transport.
use super::super::{monitor, timeline, panel_frame as frame};
use super::*;
use crate::workspace::{MonitorRoute, MonitorTarget, Workspace};

pub(super) fn add_button(ws: &Workspace) -> El {
    let Some(id) = ws.next_monitor() else {
        return el().size(0., 0.);
    };
    let full = ws.center_grid().len() == 4;
    button(
        "add-monitor",
        if full {
            "+ Monitor in right dock"
        } else {
            "+ Add monitor"
        },
        false,
        move |s| {
            s.desk_ui.monitor_menu = None;
            let command = if full {
                WorkspaceCommand::Move {
                    panel: id,
                    edge: Edge::Right,
                }
            } else {
                s.desk_ui.center_focus = Some(id);
                WorkspaceCommand::PlaceCenter {
                    panel: id,
                    index: None,
                }
            };
            s.send(RoomCommand::Workspace { command });
        },
    )
    .help("Watch another source, Program or Timeline without changing output")
}

fn feed_name(l: &Live, t: &MonitorTarget) -> String {
    match t {
        MonitorTarget::Program => "Program".into(),
        MonitorTarget::Preview => "Preview".into(),
        MonitorTarget::Timeline => "Timeline".into(),
        MonitorTarget::Source(key) => monitor::sources(l)
            .into_iter()
            .find(|(k, _)| k == key)
            .map(|(_, label)| label)
            .unwrap_or_else(|| "Missing source".into()),
    }
}

fn view_label(view: CanvasView) -> &'static str {
    match view {
        CanvasView::Landscape => "Landscape",
        CanvasView::Vertical => "Portrait",
        CanvasView::Both => "Both",
    }
}

pub(super) fn panel(s: &Studio, id: PanelId, width: f32, height: f32) -> El {
    let l = s.live.as_ref().unwrap();
    let p = &l.snapshot.project;
    let route = p.workspace.panels[&id]
        .route
        .as_ref()
        .expect("validated monitor");
    let key = id.key();
    let label = feed_name(l, &route.target);
    let timeline = route.target == MonitorTarget::Timeline;
    let source = matches!(route.target, MonitorTarget::Source(_));
    let program = route.target == MonitorTarget::Program;
    let status = if program && l.snapshot.recording {
        "REC"
    } else if program && l.broadcast_view.0.active {
        "LIVE"
    } else if timeline && !l.snapshot.edit_on_output {
        "Private"
    } else if source {
        "Input"
    } else {
        view_label(route.view)
    };
    let minimal = s.compact_view(id);
    let clean=s.panel_view(id)==crate::workspace::PanelView::Clean;
    let header = if clean {0.}else if minimal { 28. } else if height < 190. { 32. } else { frame::BAR };
    let mut head = row()
        .w_full()
        .h(header)
        .px(frame::GAP)
        .gap(frame::GAP)
        .items_center()
        .fill(color(PANEL))
        .child(
            row()
                .key(key)
                .role("button")
                .focusable(true)
                .label(format!("{} · {} · Choose feed", id.label(), label))
                .help(format!("{} · Change feed or orientation", id.label()))
                .h(24.)
                .px(7.)
                .gap(5.)
                .items_center()
                .min_w(0.)
                .shrink()
                .radius(frame::CONTROL)
                .fill(color(if s.desk_ui.monitor_menu == Some(key) {
                    theme::TOOL_SELECTED
                } else {
                    SURFACE
                }))
                .hover_fill(color(theme::GRIP_HOVER))
                .focus_ring(2., 2., color(theme::SLIDER_VALUE))
                .child(title(&label, 12., 590., TEXT).shrink())
                .child(title("▾", 11., 500., MUTED))
                .on_press(move |s: &mut Studio| s.desk_ui.monitor_menu = Some(key)),
        )
        .child(el().grow(1.));
    if timeline && s.nle.source_preview() {
        head = head.child(
            button(format!("{key}-source-return"), "Source  ×", true, |s| {
                s.nle.end_source()
            })
            .h(24.)
            .help("End source preview and restore the timeline playhead"),
        );
    } else if width >= 205. && (!minimal || matches!(status, "LIVE" | "REC" | "Private")) {
        head = head.child(title(
            status,
            10.,
            580.,
            match status {
                "REC" | "LIVE" => 0xff6672,
                "Private" => MINT,
                _ => MUTED,
            },
        ));
    }
    let mut body = col()
        .key(format!("{key}-panel"))
        .role("group")
        .label(id.label())
        .size(width, height)
        .clip_rounded(0.)
        .fill(color(BG));
    if !clean {body=body.child(head);}
    let controls = !clean && timeline && height >= 104.;
    let footer = if !controls { 0. } else if minimal { 28. } else { 33. };
    let h = (height - footer - header).max(1.);
    let both = route.indices().len() == 2;
    let split = if both {
        let wide = p.canvas.landscape.width as f32 / p.canvas.landscape.height.max(1) as f32;
        let tall = p.canvas.vertical.width as f32 / p.canvas.vertical.height.max(1) as f32;
        (width - 4.).max(1.) * wide / (wide + tall).max(f32::EPSILON)
    } else {
        width
    };
    for &i in route.indices() {
        let (x, w) = if both && i == 1 {
            (split + 4., width - split - 4.)
        } else {
            (0., split)
        };
        let mut picture = el()
            .key(format!("{key}-view-{i}"))
            .role("img")
            .label(format!("{} · {}", id.label(), label))
            .absolute(x, header)
            .size(w.max(1.), h)
            .clip_rounded(0.)
            .fill(Color::BLACK);
        if timeline {
            if let Some(preview) = timeline::precision::picture(s, i, w.max(1.), h) {
                body = body.child(picture.child(preview));
                continue;
            }
        }
        let surface = if timeline {
            Some(s.nle.surfaces[i].clone())
        } else {
            monitor::surface(l, &route.target, i)
        };
        picture = if let Some(surface) = surface {
            picture.native_surface(&surface, SurfaceFit::Fit)
        } else {
            let reason = match route.target {
                MonitorTarget::Preview => "No preview queued",
                MonitorTarget::Source(_) => "Waiting for input",
                _ => "Waiting for signal",
            };
            picture.center().child(title(reason, 12., 500., MUTED))
        };
        body = body.child(picture);
    }
    if controls {
        let mut bar = row()
            .key(format!("{key}-transport"))
            .absolute(0., height - footer)
            .size(width, footer)
            .items_center()
            .px(6.)
            .gap(5.)
            .fill(color(PANEL))
            .scroll_x()
            .child(timeline::transport_for(
                s,
                (width - 12.).max(0.),
                &format!("{key}-"),
            ));
        if s.expanded_view(id) && width>=415. {bar=bar.child(title(s.nle.monitor_readout(),11.,550.,MUTED));}
        if !minimal && width >= 290. {
            bar = bar.child(el().grow(1.)).child(title(
                s.nle.preview_badge(),
                11.,
                550.,
                MUTED,
            ));
        }
        body = body.child(bar);
    }
    if clean {
        body=body.child(el().absolute(5.,6.).padding(4.).radius(5.).fill(color(BG).alpha(0.8)).child(title(status,10.,600.,if timeline {MINT}else{TEXT}))).child(restore_monitor(id,width));
    }
    body
}

fn assign(s: &mut Studio, panel: PanelId, route: MonitorRoute) {
    s.desk_ui.monitor_menu = None;
    s.send(RoomCommand::Workspace {
        command: WorkspaceCommand::RouteMonitor { panel, route },
    });
}

pub(super) fn popup(s: &Studio, id: PanelId, width: f32, height: f32) -> El {
    let l = s.live.as_ref().unwrap();
    let ws = &l.snapshot.project.workspace;
    let route = ws.panels[&id].route.as_ref().expect("validated monitor");
    let key = id.key();
    let view = route.view;
    let choice = |kind: &str, label: String, target: MonitorTarget| {
        let selected = route.target == target;
        row()
            .key(format!("{key}-{kind}"))
            .role("button")
            .label(label.clone())
            .focusable(true)
            .focus_ring(2., 2., color(theme::SLIDER_VALUE))
            .w_full()
            .h(29.)
            .px(8.)
            .items_center()
            .gap(5.)
            .radius(frame::CONTROL)
            .fill(color(if selected {
                theme::TOOL_SELECTED
            } else {
                SURFACE
            }))
            .hover_fill(color(theme::GRIP_HOVER))
            .child(
                title(&label, 12., 550., if selected { MINT } else { TEXT })
                    .grow(1.)
                    .shrink()
                    .help_when_truncated(label),
            )
            .child(title(if selected { "✓" } else { "" }, 12., 650., MINT))
            .on_press(move |s: &mut Studio| {
                assign(
                    s,
                    id,
                    MonitorRoute {
                        target: target.clone(),
                        view,
                    },
                );
            })
    };
    let mut content = col()
        .w_full()
        .gap(4.)
        .padding(10.)
        .child(title(format!("{} · Feed", id.label()), 13., 600., TEXT))
        .child(choice("program", "Program".into(), MonitorTarget::Program))
        .child(choice("preview", "Preview".into(), MonitorTarget::Preview))
        .child(choice(
            "timeline",
            "Timeline".into(),
            MonitorTarget::Timeline,
        ));
    let sources = monitor::sources(l);
    if !sources.is_empty() {
        content = content.child(title("Sources", 11., 600., MUTED).py(3.));
        for (i, (source, label)) in sources.into_iter().enumerate() {
            content = content.child(choice(
                &format!("source-{i}"),
                label,
                MonitorTarget::Source(source),
            ));
        }
    }
    if !matches!(route.target, MonitorTarget::Source(_)) {
        let mut options = row().w_full().gap(3.).flex_wrap();
        for selected in [
            CanvasView::Landscape,
            CanvasView::Vertical,
            CanvasView::Both,
        ] {
            let target = route.target.clone();
            let name = view_label(selected);
            options = options.child(
                button(format!("{key}-{name}"), name, selected == view, move |s| {
                    assign(
                        s,
                        id,
                        MonitorRoute {
                            target: target.clone(),
                            view: selected,
                        },
                    );
                })
                .px(6.),
            );
        }
        content = content
            .child(title("Orientation", 11., 600., MUTED).py(3.))
            .child(options);
    }
    content = content
        .child(el().w_full().h(1.).fill(color(theme::SEAM)))
        .child(add_button(ws))
        .child(
            button(format!("{key}-close"), "Remove monitor", false, move |s| {
                s.desk_ui.monitor_menu = None;
                s.send(RoomCommand::Workspace {
                    command: WorkspaceCommand::Visibility {
                        panel: id,
                        visible: false,
                    },
                });
            })
            .help("Remove this view from the current desk and keep the feed running"),
        );
    theme::overlay_surface(col())
        .key("monitor-menu")
        .role("dialog")
        .label(format!("{} feed", id.label()))
        .anchored_fit(key, rune::Side::Bottom, rune::Align::Start, 5.)
        .focus_return(key)
        .modal(true, |s: &mut Studio| s.desk_ui.monitor_menu = None)
        .w((width - 16.).clamp(180., 250.))
        .max_h((height - 86.).clamp(100., 445.))
        .radius(10.)
        .clip_rounded(10.)
        .child(content.scroll(Default::default()))
}
