//! Main interactive viewer. Auxiliary viewers subscribe independently.
//! Only explicit output actions may change what goes to the audience.
use super::super::{controls, source_tools, timeline, panel_frame as frame};
use super::*;
use crate::workspace::RoomLayout;

fn menu(s: &mut Studio, which: &'static str) {
    s.desk_ui.monitor_menu = Some(which);
}
pub(super) fn panel(s: &Studio, stage_width: f32, middle_height: f32, layout: RoomLayout) -> El {
    let l = s.live.as_ref().unwrap();
    let snap = &l.snapshot;
    let p = &snap.project;
    let timeline_preview = s.nle.private();
    let source_preview = timeline_preview && s.nle.source_preview();
    let layers = source_tools::visible(s);
    let mut body = col()
        .key("monitor-panel")
        .role("group")
        .label("Monitor")
        .size(stage_width, middle_height)
        .clip_rounded(0.)
        .fill(color(BG));
    let view = p.canvas.view;
    let minimal = s.compact_view(PanelId::Monitor);
    let clean=s.panel_view(PanelId::Monitor)==crate::workspace::PanelView::Clean;
    let expanded=s.expanded_view(PanelId::Monitor);
    let header = if clean {0.} else if minimal || middle_height < 190. { 32. } else { frame::BAR };
    let footer = header;
    let source_h = if !clean && source_preview && middle_height >= 150. {
        48.
    } else {
        0.
    };
    let available = (stage_width - 8.).max(32.);
    let aspect = |width: u32, height: u32| width as f32 / height.max(1) as f32;
    let ratios = [
        aspect(p.canvas.landscape.width, p.canvas.landscape.height),
        aspect(p.canvas.vertical.width, p.canvas.vertical.height),
    ];
    let total = match view {
        CanvasView::Landscape => ratios[0],
        CanvasView::Vertical => ratios[1],
        CanvasView::Both => ratios[0] + ratios[1],
    };

    let gap = if view == CanvasView::Both { 8. } else { 0. };
    let pin_live = layout.pin_program && timeline_preview;
    let viewer_height = (middle_height - header - footer - source_h).max(1.);
    let stack = pin_live && stage_width < viewer_height * 1.25;
    let pane_width = if pin_live && !stack {
        (stage_width - 4.) * 0.5
    } else {
        stage_width
    };
    let pane_height = if stack {
        (viewer_height - 4.) * 0.5
    } else {
        viewer_height
    };
    for watched in 0..=usize::from(pin_live) {
        let private = timeline_preview && watched == 0;
        let x = if stack {
            0.
        } else {
            watched as f32 * (pane_width + 4.)
        };
        let y = if stack {
            watched as f32 * (pane_height + 4.)
        } else {
            0.
        };
        let mut picture = col()
            .key(format!("monitor-view-{watched}"))
            .absolute(x, header + y)
            .size(pane_width, pane_height)
            .clip_rounded(0.)
            .instant_changes();
        let fit_height = ((pane_width - gap - 8.).max(1.) / total).min((pane_height - 8.).max(1.));
        let actual = layout.actual_size;
        let heights = [
            p.canvas.landscape.height as f32,
            p.canvas.vertical.height as f32,
        ];
        let frame_width = |i: usize| {
            if actual {
                heights[i] * ratios[i]
            } else {
                fit_height * ratios[i]
            }
        };
        let span = match view {
            CanvasView::Landscape => frame_width(0),
            CanvasView::Vertical => frame_width(1),
            CanvasView::Both => frame_width(0) + frame_width(1) + gap,
        };
        let mut monitor_x = (pane_width - span) / 2.;
        for (i, name) in ["Landscape output", "Portrait output"]
            .into_iter()
            .enumerate()
        {
            if matches!(
                (i, view),
                (0, CanvasView::Vertical) | (1, CanvasView::Landscape)
            ) {
                continue;
            }
            let width = frame_width(i);
            let frame_height = if actual { heights[i] } else { fit_height };
            let monitor_y = (pane_height - frame_height) / 2.;
            let show_frame=private && !source_preview && s.nle.show_picture.showing && s.nle.edit.show_run.is_some();
            let surface = if show_frame {
                &s.nle.show_picture.surfaces[i]
            } else if private {
                &s.nle.surfaces[i]
            } else {
                &l.surfaces[i]
            };
            let label = if private && source_preview {
                if i == 0 {
                    "Landscape source preview"
                } else {
                    "Portrait source preview"
                }
            } else if private {
                if i == 0 {
                    "Landscape timeline preview"
                } else {
                    "Portrait timeline preview"
                }
            } else {
                name
            };
            let key = if watched == 0 {
                format!("monitor-{i}")
            } else {
                format!("pinned-program-{i}")
            };
            let mut monitor = el()
                .key(key)
                .role("img")
                .label(label)
                .absolute(monitor_x, monitor_y)
                .size(width, frame_height)
                .fill(Color::BLACK);
            if private && !show_frame {
                if let Some(preview) = timeline::precision::picture(s, i, width, frame_height) {
                    picture = picture.child(monitor.child(preview));
                    monitor_x += width + gap;
                    continue;
                }
            }
            monitor = monitor.native_surface(surface, SurfaceFit::Fit);
            if !private && s.resize.is_none() && !s.editing_docks && !actual {
                monitor = monitor
                    .animated_changes()
                    .frame_motion(rune::Curve::tween(0.18, rune::Easing::EASE_OUT))
                    .transition_motion(rune::Anim::INSTANT, rune::Anim::INSTANT);
            }
            if !clean && private && !source_preview && !s.editing_docks {
                monitor = super::super::timeline::overlay(s, monitor, i == 1, width, frame_height);
            } else if !clean && !private && !s.editing_docks && watched == 0 {
                monitor = source_tools::overlay(s, monitor, &layers, i, [width, frame_height]);
                monitor = super::super::brand_review::monitor_tiles(
                    s,
                    monitor,
                    i == 1,
                    width,
                    frame_height,
                );
            }
            picture = picture.child(monitor);
            monitor_x += width + gap;
        }
        if pin_live || source_preview || clean {
            let label = if !private {
                if snap.previewing {
                    "Preview"
                } else {
                    "Program"
                }
            } else if source_preview {
                "Source · Private"
            } else {
                "Timeline · Private"
            };
            picture = picture.child(
                el().absolute(6., 6.)
                    .fill(color(BG).alpha(0.85))
                    .radius(5.)
                    .padding(4.)
                    .child(title(label, 10., 600., if private { MINT } else { TEXT })),
            );
        }
        body = body.child(picture);
    }
    if clean {return body.child(restore_monitor(PanelId::Monitor,stage_width));}
    let mic = p_mic(snap);
    let camera = (0. ..1000.).contains(&snap.frame_age_ms[0]);
    let sharing = snap.frame_age_ms[1] >= 0.;

    if source_h > 0. {
        body = body.child(
            timeline::source_ruler(s, stage_width, source_h).absolute(0., header + viewer_height),
        );
    }
    let mut bar = row()
        .key("monitor-controls")
        .absolute(0., 0.)
        .size(stage_width, header)
        .items_center()
        .gap(4.)
        .px(frame::GAP)
        .fill(color(PANEL));
    if s.header_label(PanelId::Monitor) && available >= 610. {
        bar = bar.child(title("Monitor", 12., 650., TEXT));
    }
    let program = !timeline_preview && !snap.previewing;
    let live = button(
        "monitor-program",
        if minimal || available < 545. {
            "Live"
        } else {
            "Live program"
        },
        program,
        |s| {
            if s.nle.source_preview() {
                s.nle.end_source();
            }
            s.nle.monitor(false);
            if s.live.as_ref().is_some_and(|l| l.snapshot.previewing) {
                s.send(RoomCommand::Monitor { preview: false });
            }
        },
    )
    .label("View live program")
    .help("View live program without changing output");
    let edit = button(
        "monitor-timeline",
        if minimal || available < 545. {
            "Timeline"
        } else {
            "Timeline preview"
        },
        timeline_preview && !source_preview,
        |s| {
            if s.nle.source_preview() {
                s.nle.end_source();
            }
            source_tools::clear(s);
            if !s.nle.private() {
                s.nle.monitor(true);
            }
        },
    )
    .label("Private timeline preview")
    .help("Preview edits privately without changing output");
    let segment = |button: El, active| button.h(25.).radius(frame::CONTROL)
        .px(if available < 310. { 5. } else { 9. })
        .fill(color(if active { theme::TOOL_SELECTED } else { BG }));
    let toggle = frame::segments().key("monitor-switch")
        .child(segment(live, program))
        .child(segment(edit, timeline_preview && !source_preview));

    // Keep settings pinned when the desk becomes a narrow column.
    let mut actions = row().items_center().gap(4.).min_w(0.).w(0.).grow(1.);

    actions = actions.child(toggle);
    if let Some(action) = crate::rune_studio::motion_cue::monitor(s) {
        actions = actions.child(action);
    }
    if source_preview && available >= 265. {
        actions = actions.child(
            button("source-return", "Source  ×", true, |s| s.nle.end_source())
                .help("Return to Timeline"),
        );
    }
    if timeline_preview && !snap.edit_on_output && available >= 405. && !source_preview {
        actions = actions.child(title("Private", 11., 600., MINT).px(4.));
    }
    actions = actions.child(el().grow(1.));
    if source_tools::available(s) {
        actions = actions.child(source_tools::toolbar(s, &layers, available));
    }
    if timeline_preview && s.nle.reviewed().is_none() {
        let name = s.nle.project_name().to_owned();
        let text = if available >= 640. {
            format!("{}  ▾", name.chars().take(20).collect::<String>())
        } else {
            "File ▾".into()
        };
        actions = actions.child(
            button(
                "edit-menu",
                text,
                s.desk_ui.monitor_menu == Some("project"),
                |s| menu(s, "project"),
            )
            .h(24.)
            .label("Project menu")
            .help(format!("{name} · Open, save, import and export")),
        );
        if available >= 480. {
            actions = actions.child(
                button("edit-export", "Export", false, |s| s.nle.export())
                    .h(24.)
                    .disabled(s.nle.edit.duration() == 0),
            );
        }
    }
    bar = bar.child(actions.scroll_x());
    bar = bar.child(
        tool(
            "monitor-settings",
            "settings",
            "Configure Monitor",
            false,
            |s| menu(s, "config"),
        )
        .size(25., 25.),
    );
    body = body.child(bar);
    let bar = row()
        .key("program-transport")
        .absolute(0., (middle_height - footer).max(header))
        .size(stage_width, footer)
        .items_center()
        .gap(4.)
        .px(6.)
        .fill(color(PANEL))
        .scroll_x();
    let mut bar = if timeline_preview {
        let mut transport = bar.child(timeline::transport(s, available)).child(el().grow(1.));
        // Keep real Monitor timing visible on a portrait side rail. The
        // adjacent quality control already identifies the requested tier.
        if available >= 310. {
            // Movie still timings are unrelated to the dedicated show surfaces.
            let show = s.nle.show_picture.showing;
            let reading = if show {
                s.nle.show_picture.readout()
            } else {
                s.nle.monitor_readout()
            };
            let compact = minimal || (!expanded && available < 615.);
            let display = if compact {
                reading.split(" · ").next().unwrap_or_default()
            } else { reading.as_str() };
            transport = transport.child(
                title(display.to_owned(), if compact { 10. } else { 11. }, 550., MUTED)
                    .key("monitor-performance")
                    .px(4.)
                    .help(if show {
                        "Time to publish both show previews after the last segment or cue change."
                    } else {
                        "Monitor draws over the last second or time from input to draw. Open playback quality for details."
                    }),
            );
        }
        transport.child(timeline::quality(s))
    } else {
        let mut bar = bar;
        if !minimal && available >= 445. {
            let size = match view {
                CanvasView::Vertical => p.canvas.vertical,
                _ => p.canvas.landscape,
            };
            let spec = if view == CanvasView::Both { "Dual output".to_owned() }
                else { format!("{} × {}", size.width, size.height) };
            let spec=if let (true,Some(fps))=(expanded,l.performance.fps){format!("{spec} · {fps:.0} fps")}else{spec};
            bar = bar.child(title(spec, 11., 550., MUTED).key("program-format")
                .help("Program canvas · Change orientation in Monitor settings"));
        }
        bar.child(el().grow(1.))
            .child(send_tool(
                "mic",
                if snap.audio_frames > 0 && !mic.1 {
                    "mic"
                } else {
                    "mic-off"
                },
                if snap.audio_frames == 0 {
                    "Enable microphone"
                } else if mic.1 {
                    "Unmute microphone"
                } else {
                    "Mute microphone"
                },
                snap.audio_frames > 0 && !mic.1,
                if snap.audio_frames == 0 {
                    RoomCommand::Capture {
                        camera: false,
                        screen: false,
                        mic: true,
                    }
                } else {
                    RoomCommand::Gain {
                        source: "microphone".into(),
                        gain: mic.0,
                        muted: !mic.1,
                    }
                },
            ))
            .child(send_tool(
                "connect-camera",
                "camera",
                if camera {
                    "Turn camera off"
                } else {
                    "Turn camera on"
                },
                camera,
                if camera {
                    RoomCommand::StopCamera
                } else {
                    RoomCommand::Capture {
                        camera: true,
                        screen: false,
                        mic: false,
                    }
                },
            ))
            .child(send_tool(
                "screen",
                "screen",
                if sharing {
                    "Stop sharing screen"
                } else {
                    "Share screen"
                },
                sharing,
                RoomCommand::ScreenCapture {
                    target: if sharing {
                        ScreenCaptureTarget::Stop
                    } else {
                        ScreenCaptureTarget::Any
                    },
                },
            ))
            .child(record_button(
                "transport-record",
                snap.recording,
                available < 310.,
            ))
            .child(el().grow(1.))
    };

    if snap.edit_on_output {
        bar = bar.child(button("edit-return", "Return to live", true, |s| {
            s.nle.return_output()
        }));
    } else if snap.previewing && !timeline_preview {
        bar = bar.child(command(
            "take",
            "Send timeline to output",
            false,
            timeline::send_to_output(),
        ));
    }
    if available >= 575. {
        bar = bar.child(room::zoom(layout));
    }
    if available >= 290. && !timeline_preview || available >= 510. || layout.maximized {
        bar = bar.child(room::maximize(layout));
    }
    body.child(bar)
}

pub(super) fn popup(s: &Studio, which: &str, w: f32, h: f32) -> El {
    let p = &s.live.as_ref().unwrap().snapshot.project;
    let layout = p.workspace.layout;
    if let Some(id) = PanelId::AUX_MONITORS.into_iter().find(|id| id.key() == which) {
        return auxiliary::popup(s, id, w, h);
    }
    let (anchor, content) = match which {
        "project" => ("edit-menu", timeline::files(s)),
        #[cfg(all(debug_assertions, target_os = "macos"))]
        "capture" => ("edit-menu", super::super::studio_capture::menu(s)),
        "quality" => ("monitor-quality", timeline::quality_options(s)),
        "tabs" => ("sequence-menu", timeline::sequence_options(s)),
        _ => (
            "monitor-settings",
            col()
                .w_full()
                .gap(8.)
                .child(controls::monitor_orientations(
                    "viewer",
                    "Monitor",
                    p.canvas.view,
                ))
                .child(
                    row()
                        .gap(5.)
                        .flex_wrap()
                        .child(room::pin(layout).key("config-pin"))
                        .child(room::zoom(layout).key("config-zoom"))
                        .child(room::maximize(layout).key("config-maximize")),
                )
                .child(button("edit-keys","Timeline keyboard shortcuts",false,timeline::shortcuts)
                    .help("Keyboard shortcuts  ?"))
                .child(auxiliary::add_button(&p.workspace))
                .child(button("place-monitor", "Edit panel layout", false, |s| {
                    s.desk_ui.monitor_menu = None;
                    toggle_docks(s);
                }))
                .child(if p.workspace.centered(PanelId::Monitor) {
                    el().size(0.,0.)
                } else {
                    let full=p.workspace.center_grid().len()==4;
                    button("center-monitor",
                        if full {"Center full · move a panel first"} else {"Return Monitor to center"},
                        false, |s| {
                            s.desk_ui.monitor_menu=None;
                            s.send(RoomCommand::Workspace { command: WorkspaceCommand::CenterMonitor });
                        }
                    ).disabled(full)
                })
                .child(button(
                    "monitor-studio-settings",
                    "Studio settings…",
                    false,
                    |s| {
                        s.desk_ui.monitor_menu = None;
                        super::super::settings::open_studio(s);
                    },
                )),
        ),
    };
    theme::overlay_surface(col())
        .key("monitor-menu")
        .role("dialog")
        .label("Editor options")
        .anchored_fit(
            anchor,
            if which == "quality" {
                rune::Side::Top
            } else {
                rune::Side::Bottom
            },
            rune::Align::End,
            5.,
        )
        .focus_return(anchor)
        .modal(true, |s: &mut Studio| s.desk_ui.monitor_menu = None)
        .w((w - 16.).clamp(200., 315.))
        .max_h((h - 86.).clamp(100., 465.))
        .radius(10.)
        .clip_rounded(10.)
        .child(
            col()
                .w_full()
                .padding(11.)
                .child(content)
                .scroll(Default::default()),
        )
}
