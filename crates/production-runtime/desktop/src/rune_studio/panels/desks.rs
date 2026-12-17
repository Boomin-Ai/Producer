use super::*;
#[derive(Default)]
pub(in crate::rune_studio) struct DeskUi {
    // Only the newest receipt matters. Room commands still execute in FIFO order.
    selection: Option<mpsc::Receiver<Result<(), String>>>,
    pub menu: bool,
    pub center_focus: Option<PanelId>,
    pub name: TextEdit,
    pub confirm: bool,
    pub monitor_menu: Option<&'static str>,
    pub notices: std::collections::VecDeque<String>,
}

impl DeskUi {
    pub(super) fn switching(&self) -> bool {
        self.selection.is_some()
    }

    pub(in crate::rune_studio) fn pending_selection(&mut self, live: &mut Live, error: &mut String) -> bool {
        let Some(receipt) = &self.selection else { return false };
        match receipt.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return true,
            Ok(Ok(())) => {}
            Ok(Err(message)) => *error = message,
            Err(_) => *error = "Room controls stopped while switching workspaces.".into(),
        }
        self.selection = None;
        live.updated = Instant::now() - Duration::from_secs(1);
        false
    }

    pub(in crate::rune_studio) fn observe(&mut self, status: &str) {
        if !status.trim().is_empty() && self.notices.front().is_none_or(|last| last != status) {
            self.notices.truncate(23);
            self.notices.push_front(status.into());
        }
    }
}
fn change(s: &mut Studio, command: WorkspaceCommand) {
    s.desk_ui.menu = false;
    s.desk_ui.center_focus = None;
    s.desk_ui.monitor_menu = None;
    s.desk_ui.confirm = false;
    if s.show_chat {
        super::super::chat::close_popout(s);
    }
    let WorkspaceCommand::SelectDesk { id } = command else {
        s.send(RoomCommand::Workspace { command });
        return;
    };
    let Some(live) = &mut s.live else { return };
    let mut ws = live.snapshot.project.workspace.clone();
    if let Some((Some(resize), _)) = &s.pending_resize {
        // The queued resize belongs to the desk we're parking.
        let _ = ws.apply(resize.clone());
    }
    match ws.apply_studio(command).and_then(|()| live.handle.select_desk(id)) {
        Ok(receipt) => {
            s.resize = None;
            if let Some((resize, _)) = &mut s.pending_resize {
                *resize = None; // Still collect the original resize's success or error.
            }
            s.desk_ui.selection = Some(receipt);
            live.snapshot.project.workspace = ws;
        }
        Err(error) => s.error = error.to_string(),
    }
}
pub(super) fn tabs(s: &Studio, ws: &crate::workspace::Workspace, w: f32) -> El {
    let bar = row().items_center().gap(3.);
    if s.editing_docks {
        return bar
            .child(button("edit", "Done", true, toggle_docks).shortcut_hint("⌘E"))
            .child(command(
                "room-layout-reset",
                "Reset layout",
                false,
                RoomCommand::Workspace {
                    command: WorkspaceCommand::Reset,
                },
            ));
    }
    let mut tabs = row()
        .key("workspace-tabs")
        // The active settings target moves between tabs. Never let its
        // animated hit box intercept a press on another workspace.
        .instant_changes()
        .role("tablist")
        .label("Workspace")
        .items_center()
        .h(34.)
        .padding(3.)
        .radius(10.)
        .fill(color(BG))
        .border(1., color(theme::TAB_BORDER))
        .gap(1.)
        .max_w((w * 0.32).clamp(110., 475.))
        .scroll_x();
    for (id, name, active) in ws.desk_tabs() {
        let label = name.to_string();
        let name = label.clone();
        let abbreviated = w < 720. && label.chars().count() > 7;
        let text = if abbreviated && !active {
            label.chars().take(1).collect::<String>()
        } else {
            label.clone()
        };
        let key = if active {
            "desk-settings".to_string()
        } else {
            format!("desk-{id}")
        };
        let mut tab = el()
            .key(key)
            .label(label.clone())
            .center()
            .focusable(true)
            .focus_ring(2., 2., color(theme::SLIDER_VALUE))
            .press_fill(color(theme::ROW))
            // Reserve the disclosure's width on inactive tabs too. Rapid
            // selections shouldn't slide the next target under the pointer.
            .child(row().items_center().gap(4.)
                .child(title(text, 12., 580., if active { TEXT } else { MUTED }).shrink())
                .child(glyph("chevron-down", 10., TEXT).opacity(if active { 1. } else { 0. })))
            .on_press(move |s: &mut Studio| {
                if active {
                    s.desk_ui.menu = !s.desk_ui.menu;
                    s.desk_ui.confirm = false;
                    s.desk_ui.name = TextEdit::default();
                    s.desk_ui.name.text = name.clone();
                } else {
                    change(s, WorkspaceCommand::SelectDesk { id });
                }
            })
            .help(if active {
                format!("Customize {label} · ⌘E to edit layout")
            } else {
                format!("Open {label} workspace")
            })
            .role("tab")
            .h(26.)
            .min_w(if w < 780. { 50. } else { 64. })
            .px(7.)
            .radius(7.)
            .max_w(143.)
            .clip_rounded(6.);
        if active {
            tab = tab
                .fill(color(theme::TOOL_SELECTED))
                .border(1., color(theme::GRIP_HOVER));
        } else {
            tab = tab.hover_fill(color(SURFACE));
        }
        tabs = tabs.child(tab);
    }
    bar.child(tabs).child(
        tool(
            "add-desk",
            "plus",
            "Create a workspace from this layout",
            false,
            |s| change(s, WorkspaceCommand::AddDesk),
        )
        .size(24., 26.),
    )
}

pub(super) fn menu(s: &Studio, ws: &crate::workspace::Workspace, h: f32) -> El {
    let mut content = col()
        .w_full()
        .padding(9.)
        .gap(6.)
        .child(button("edit", "Edit layout     ⌘E", false, |s| {
            s.desk_ui.menu = false;
            toggle_docks(s);
        }))
        .child(button(
            "studio-tour", "Studio tour", false, super::super::onboarding::start,
        ).disabled(!super::super::onboarding::available(s)))
        .child(button(
            "duplicate-workspace",
            "Duplicate workspace",
            false,
            |s| change(s, WorkspaceCommand::AddDesk),
        ))
        .child(
            row()
                .items_center()
                .gap(5.)
                .child(
                    field("desk-name", &s.desk_ui.name, |s| &mut s.desk_ui.name)
                        .w(152.)
                        .h(28.),
                )
                .child(button("rename-workspace", "Rename", false, |s| {
                    change(
                        s,
                        WorkspaceCommand::RenameDesk {
                            name: s.desk_ui.name.text.clone(),
                        },
                    )
                })),
        )
        .child(
            row()
                .gap(4.)
                .child(
                    button("shift-desk-left", "← Move left", false, |s| {
                        change(s, WorkspaceCommand::ShiftDesk { left: true })
                    })
                    .grow(1.),
                )
                .child(
                    button("shift-desk-right", "Move right →", false, |s| {
                        change(s, WorkspaceCommand::ShiftDesk { left: false })
                    })
                    .grow(1.),
                ),
        );
    let layout = ws.layout;
    content = content
        .child(button(
            "desk-labels",
            if layout.panel_labels {
                "Hide panel labels"
            } else {
                "Show panel labels"
            },
            layout.panel_labels,
            move |s| {
                s.desk_ui.menu = false;
                room::set_layout(
                    s,
                    crate::workspace::RoomLayout {
                        panel_labels: !layout.panel_labels,
                        ..layout
                    },
                );
            },
        ))
        .child(button("reset-workspace", "Reset this layout", false, |s| {
            change(s, WorkspaceCommand::Reset)
        }))
        .child(
            button(
                "delete-workspace",
                if s.desk_ui.confirm {
                    "Confirm delete layout"
                } else {
                    "Delete workspace…"
                },
                false,
                |s| {
                    if s.desk_ui.confirm {
                        change(s, WorkspaceCommand::DeleteDesk);
                    } else {
                        s.desk_ui.confirm = true;
                    }
                },
            )
            .disabled(ws.desk_tabs().count() < 2),
        );
    toolbar_dropdown("desk-actions", "desk-settings", rune::Align::Start, 244.)
        .modal(true, |s: &mut Studio| s.desk_ui.menu = false)
        .max_h((h - 65.).max(100.))
        .child(content.scroll(Default::default()))
}

pub(super) fn activity(s: &Studio, w: f32, notice: Option<&str>) -> El {
    let status = notice
        .or_else(|| s.desk_ui.notices.front().map(String::as_str))
        .unwrap_or("");
    let active = notice.is_some();
    let ink = if active {
        0xf5b761
    } else if s.activity {
        MINT
    } else {
        MUTED
    };
    row()
        .key("activity-trigger")
        .focusable(true)
        .role("button")
        .label("Activity")
        .items_center()
        .gap(6.)
        .px(5.)
        .h(22.)
        .min_w(0.)
        .max_w((w * 0.31).max(85.))
        .radius(4.)
        .hover_fill(color(theme::ROW))
        .child(glyph("activity", 14., ink))
        .child(title("Activity", 11., 600., ink))
        .child(if w > 795. && !status.is_empty() {
            title(status, 10., 450., MUTED)
                .shrink()
                .help_when_truncated(status)
        } else {
            el().size(0., 0.)
        })
        .on_press(|s: &mut Studio| s.activity = !s.activity)
}
pub(super) fn feed(s: &Studio, w: f32, h: f32, notice: Option<&str>) -> El {
    let mut card = col().padding(12.).gap(9.).w_full().child(
        row()
            .items_center()
            .child(title("Activity", 14., 650., TEXT).grow(1.))
            .child(button("activity-close", "Done", false, |s| s.activity = false).h(23.)),
    );
    if let Some(text) = notice {
        card = card.child(title(text, 12., 550., 0xf5b761).wrap());
        if !s.error.is_empty() {
            card = card.child(button("dismiss-notice", "Dismiss notice", false, |s| {
                s.error.clear()
            }));
        }
    }
    if s.nle.private() {
        card = card
            .child(title(s.nle.preview_detail(), 11., 550., MINT).wrap())
            .child(title(s.nle.preview_stats(), 11., 450., MUTED).wrap());
    }
    if let Some(l) = &s.live {
        let frames = &l.snapshot.output_frames;
        card = card.child(title(
            format!(
                "{} landscape frames · {} portrait frames",
                frames[0], frames[1]
            ),
            11.,
            450.,
            MUTED,
        ));
    }
    for item in s
        .desk_ui
        .notices
        .iter()
        .filter(|v| Some(v.as_str()) != notice)
    {
        card = card
            .child(el().h(1.).fill(color(theme::SEAM)))
            .child(title(item, 12., 450., TEXT).wrap());
    }
    theme::overlay_surface(col())
        .key("activity-popover")
        .w((w - 22.).min(385.))
        .max_h((h - 80.).min(356.).max(120.))
        .anchored_fit("activity-trigger", rune::Side::Top, rune::Align::Start, 6.)
        .focus_return("activity-trigger")
        .radius(10.)
        .clip_rounded(10.)
        .modal(true, |s: &mut Studio| s.activity = false)
        .child(card.scroll(Default::default()))
}
