use super::*;
#[derive(Default)]
pub(in crate::rune_studio) struct DeskUi {
    // Only the newest receipt matters. Room commands still execute in FIFO order.
    selection: Option<mpsc::Receiver<Result<(), String>>>,
    pub menu: bool,
    pub center_focus: Option<PanelId>,
    pub name: TextEdit,
    pub confirm: bool,
    renaming: bool,
    pub monitor_menu: Option<&'static str>,
    pub notices: std::collections::VecDeque<String>,
    unread: u8,
    last_status: String,
    last_notice: Option<String>,
    events: u64,
    last_issue: Option<String>,
    last_height: Option<u32>,
    last_proxy: Option<&'static str>,
    preference: Option<&'static str>,
    output: Option<(bool, &'static str, [u32; 4])>,
}

impl DeskUi {
    pub(in crate::rune_studio) fn switching(&self) -> bool {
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

    fn push_event(&mut self, status: &str, alert: bool) {
        if !status.trim().is_empty() && self.notices.front().is_none_or(|last| last != status) {
            self.events = self.events.wrapping_add(1);
            self.notices.truncate(23);
            self.notices.push_front(status.into());
            if alert { self.unread = (self.unread + 1).min(24); }
        }
    }

    // Sample on the studio tick. No formatting or allocations per frame unless
    // a state changes, and never publish an offscreen push as a quality change.
    pub(in crate::rune_studio) fn observe(
        &mut self, nle: &crate::nle::Session, canvas: &crate::model::CanvasSettings,
        recording: bool, stream: &'static str, open: bool, notice: Option<&str>,
    ) -> bool {
        let before = self.events;
        if self.last_notice.as_deref() != notice {
            self.last_notice = notice.map(str::to_owned);
            if let Some(text) = notice { self.push_event(text, true); }
        }
        if self.last_status != nle.status {
            self.last_status.clone_from(&nle.status);
            self.push_event(&nle.status, nle.status.starts_with("Export ready") || nle.status.starts_with("Save failed"));
        }
        if self.last_issue != nle.preview_issue {
            self.last_issue.clone_from(&nle.preview_issue);
            self.push_event(nle.preview_issue.as_deref().unwrap_or("Timeline preview restored"), true);
        }
        self.output_state(recording, stream,
            [canvas.landscape.width, canvas.landscape.height, canvas.vertical.width, canvas.vertical.height]);
        if nle.private() {
            self.preview_state(nle.preview_quality(), nle.moving_preview_height(), nle.held_quality());
        }
        if open { self.unread = 0; }
        before != self.events
    }

    fn preview_state(&mut self, request: &'static str, drawn: Option<u32>, proxy: Option<&'static str>) {
        if self.preference != Some(request) {
            self.preference = Some(request);
            self.last_height = None;
        }
        if self.last_proxy != proxy {
            self.last_proxy = proxy;
            if let Some(tier) = proxy {
                self.push_event(&format!("Original offline · Preview using {tier}. Relink before export."), true);
            }
        }
        let Some(h) = drawn else { return };
        if self.last_height == Some(h) { return; }
        let previous = self.last_height.replace(h);
        if matches!(request, "Auto" | "1080p") && (h < 1080 || previous.is_some_and(|p| p < 1080)) {
            self.push_event(&format!("Timeline preview · {request} → {h}p. Program and export unchanged."), true);
        }
    }

    fn output_state(&mut self, recording: bool, health: &'static str, size: [u32; 4]) {
        let before = self.output.replace((recording, health, size));
        if let Some((rec, _, old)) = before {
            if recording != rec {
                self.push_event(if recording { "Recording started" } else { "Recording stopped" }, true);
            }
            if size != old {
                self.push_event(&format!("Program size changed · {} × {} landscape · {} × {} portrait",
                    size[0], size[1], size[2], size[3]), true);
            }
        }
        let warning = matches!(health, "Stream interrupted" | "Stream degraded");
        if before.map_or(warning, |(_, prev, _)| prev != health) {
            self.push_event(health, warning || matches!(health, "Stream healthy" | "Stream offline"));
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
fn action(id: &str, icon: &str, text: &str, help: &str, act: impl Fn(&mut Studio) + 'static) -> El {
    let mut item = row()
        .key(id.to_owned())
        .role("button")
        .label(help.to_owned())
        .help(help.to_owned())
        .h(28.)
        .px(7.)
        .gap(5.)
        .items_center()
        .justify_center()
        .radius(frame::CONTROL)
        .focusable(true)
        .focus_ring(2., 2., color(theme::SLIDER_VALUE))
        .hover_fill(color(theme::GRIP_HOVER))
        .press_fill(color(theme::ROW))
        .on_press(act);
    if !icon.is_empty() {
        item = item.child(glyph(icon, 14., if id == "edit" { MINT } else { MUTED }));
    }
    item.child(title(
        text,
        12.,
        580.,
        if id == "edit" { MINT } else { TEXT },
    ))
}

fn divider() -> El {
    el().w(1.).h(18.).fill(color(theme::TAB_BORDER))
}

pub(super) fn titlebar(
    s: &Studio,
    ws: &crate::workspace::Workspace,
    w: f32,
    room_title: &str,
    recording: bool,
    streaming: bool,
) -> El {
    let compact = w < 860.;
    let mut chrome = theme::bar_surface(row())
        .key("studio-titlebar")
        .w_full()
        .h(47.)
        .px(if compact { 5. } else { 10. })
        .gap(if compact { 2. } else { 5. })
        .items_center()
        .child(
            el().w(if cfg!(target_os = "macos") { 64. } else { 0. })
                .h_full()
                .window_drag(),
        );
    if !s.editing_docks {
        chrome = chrome.child(
            tool("studios", "back", "Back to Studios", false, |s| {
                s.page = Page::Studios;
                s.desk_ui = Default::default();
            })
            .size(28., 28.),
        );
    }
    chrome = chrome.child(tabs(s, ws, w)).child(
        row()
            .key("titlebar-drag-space")
            .grow(1.)
            .min_w(0.)
            .shrink()
            .h_full()
            .items_center()
            .justify_center()
            .window_drag()
            .clip_rounded(0.)
            .child(
                title(room_title, 14., 600., TEXT)
                    .min_w(0.)
                    .shrink()
                    .help_when_truncated(room_title),
            ),
    );
    if !s.editing_docks {
        let settings = if w >= 1200. {
            action(
                "studio-settings",
                "settings",
                "Settings",
                "Studio settings",
                super::super::settings::open_studio,
            )
        } else {
            tool(
                "studio-settings",
                "settings",
                "Studio settings",
                s.studio_settings.is_some(),
                super::super::settings::open_studio,
            )
            .size(28., 28.)
        };
        chrome = chrome
            .child(if w >= 1050. {
                action("studio-library", "panels", "Library", "Sets and shows", super::super::set_library::open)
            } else {
                tool("studio-library", "panels", "Sets and shows", false, super::super::set_library::open).size(28.,28.)
            })
            .child(settings)
            .child(
                tool(
                    "studio-browser",
                    "browser",
                    "Studio browser",
                    s.browser_visible,
                    |s| {
                        if let Some(live) = &s.live {
                            live.handle.monkey.open_browser(false);
                        }
                    },
                )
                .size(28., 28.),
            )
            .child(
                tool("studio-invite", "profile", "Invite a guest", false, |s| {
                    copy_link(s, crate::room_share::LinkKind::Guest, None, "studio-invite");
                })
                .size(28., 28.)
                .disabled(s.people.busy()),
            );
    }
    // Budget status pills from the remaining space, after reserving both action groups.
    if w >= 1100. {
        chrome = chrome.child(super::super::channels::indicators(s, w - 758.));
    }
    chrome
        .child(
            tool("channels", "channels", "Open channels", false, |s| {
                super::super::channels::Channels::open(s, true)
            })
            .size(28., 28.),
        )
        .child(divider())
        .child(record_button("record", recording, compact))
        .child(broadcast_button(streaming))
}

fn tabs(s: &Studio, ws: &crate::workspace::Workspace, w: f32) -> El {
    if s.editing_docks {
        let mut bar = row().items_center().gap(3.).instant_changes();
        let name = ws
            .desk_tabs()
            .find(|(_, _, active)| *active)
            .map(|(_, name, _)| name)
            .unwrap_or("Layout");
        if w >= 770. {
            bar = bar
                .child(
                    title(format!("Layout  /  {name}"), 12., 600., TEXT)
                        .max_w(if w < 960. { 112. } else { 178. })
                        .help_when_truncated(name),
                )
                .child(el().w(5.));
        }
        let group = row()
            .role("group")
            .label("Layout tools")
            .items_center()
            .gap(2.)
            .h(34.)
            .padding(3.)
            .radius(10.)
            .fill(color(BG))
            .border(1., color(theme::TAB_BORDER))
            .child(action(
                "panels-menu",
                "panels",
                "Panels",
                "Add or hide panels",
                |s| {
                    s.studio_panels = !s.studio_panels;
                    s.panel_menu = None;
                    s.moving_panel = None;
                },
            ))
            .child(action(
                "layout-theme",
                "image",
                "Theme",
                "Change layout theme",
                super::super::settings::open_theme,
            ))
            .child(divider())
            .child(action(
                "room-layout-reset",
                "restart",
                "Reset",
                "Reset this layout",
                |s| change(s, WorkspaceCommand::Reset),
            ));
        return bar.child(group).child(
            action(
                "edit",
                "done",
                "Done",
                "Finish editing layout",
                toggle_docks,
            )
            .shortcut_hint("⌘E")
            .fill(color(theme::TOOL_SELECTED)),
        );
    }
    let mut tabs = row()
        .key("workspace-tabs")
        // The active settings target moves between tabs. Never let its
        // animated hit box intercept a press on another workspace.
        .instant_changes()
        .role("tablist")
        .label("Workspace")
        .items_center()
        .h(28.)
        .gap(1.)
        .max_w(
            (w * 0.32)
                .min(w - if w < 860. { 450. } else { 585. })
                .clamp(95., 475.),
        )
        .scroll_x();
    for (id, name, active) in ws.desk_tabs() {
        let label = name.to_string();
        let name = label.clone();
        let abbreviated = w < 720. && label.chars().count() > 7;
        let text = if abbreviated {
            format!("{}…", label.chars().take(6).collect::<String>())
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
                    s.desk_ui.renaming = false;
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
    // Only the tabs scroll. Keep the create button pinned inside the switch.
    row()
        .key("workspace-switch")
        .instant_changes()
        .role("group")
        .label("Layouts")
        .items_center()
        .h(34.)
        .padding(3.)
        .radius(10.)
        .fill(color(BG))
        .border(1., color(theme::TAB_BORDER))
        .gap(3.)
        .child(tabs)
        .child(divider())
        .child(
            tool("add-desk", "plus", "New layout from current layout", false, |s| {
                change(s, WorkspaceCommand::AddDesk)
            })
            .size(28., 26.)
            .radius(7.)
            .help("Create a layout from the current one"),
        )
}

fn layout_item(
    key: &'static str, icon: &str, text: &str, tint: u32,
    act: impl Fn(&mut Studio) + 'static,
) -> El {
    row().key(key).role("button").label(text.to_owned())
        .w_full().h(28.).px(8.).gap(9.).items_center()
        .radius(frame::CONTROL).focusable(true)
        .focus_ring(2., 1., color(theme::SLIDER_VALUE))
        .hover_fill(color(theme::GRIP_HOVER)).press_fill(color(theme::ROW))
        .child(glyph(icon, 14., if tint == TEXT { MUTED } else { tint }))
        .child(title(text, 12., 520., tint))
        .on_press(act)
}

fn save_desk_name(s: &mut Studio) {
    let name = s.desk_ui.name.text.trim().to_owned();
    if !name.is_empty() {
        change(s, WorkspaceCommand::RenameDesk { name });
    }
}

pub(super) fn menu(s: &Studio, ws: &crate::workspace::Workspace, h: f32) -> El {
    let layout = ws.layout;
    let count = ws.desk_tabs().count();
    let (index, (_, name, _)) = ws.desk_tabs().enumerate()
        .find(|(_, (_, _, active))| *active).expect("active layout");
    let rule = || el().w_full().h(1.).fill(color(theme::TAB_BORDER));
    let mut content = col().w_full().padding(5.).gap(2.).instant_changes();
    let mut header = row().w_full().h(30.).items_center().gap(2.).hover_group();
    if s.desk_ui.renaming {
        header = header.child(
            field("desk-name", &s.desk_ui.name, |s| &mut s.desk_ui.name)
                .label("Layout name").min_w(0.).grow(1.).h(27.).autofocus()
                .on_submit(|s: &mut Studio, _| save_desk_name(s)))
            .child(tool("rename-workspace", "done", "Save name", false, save_desk_name)
                .size(26., 26.).disabled(s.desk_ui.name.text.trim().is_empty()));
    } else {
        header = header.child(
            row().key("rename-layout").role("button").label("Rename layout").help("Rename layout")
                .min_w(0.).grow(1.).h(27.).px(7.).items_center().gap(6.)
                .radius(frame::CONTROL).focusable(true).focus_ring(2., 1., color(theme::SLIDER_VALUE))
                .hover_fill(color(theme::GRIP_HOVER))
                .child(title(name, 13., 620., TEXT).min_w(0.).shrink().help_when_truncated(name.to_owned()))
                .child(glyph("edit", 12., MUTED))
                .on_press(|s: &mut Studio| {
                    s.desk_ui.confirm = false;
                    s.desk_ui.renaming = true;
                }));
        // Rune also reveals the controls on keyboard focus. Leave no dead
        // arrow at either end, and never move the anchor while hovering.
        for (left, key, icon, label, possible) in [
            (true, "shift-desk-left", "chevron-left", "Move layout left", index > 0),
            (false, "shift-desk-right", "chevron-right", "Move layout right", index + 1 < count),
        ] {
            if possible {
                header = header.child(tool(key, icon, label, false, move |s| {
                    change(s, WorkspaceCommand::ShiftDesk { left });
                }).size(26., 26.).group_opacity(0., 1.));
            }
        }
    }
    content = content.child(header).child(rule())
        .child(layout_item("edit", "panels", "Edit layout", TEXT, |s| {
            s.desk_ui.menu = false;
            toggle_docks(s);
        }).child(el().grow(1.)).child(title("⌘E", 11., 500., MUTED)))
        .child(layout_item("desk-labels", if layout.panel_labels { "track-hidden" } else { "track-visible" },
            if layout.panel_labels { "Hide panel labels" } else { "Show panel labels" }, TEXT, move |s| {
                s.desk_ui.menu = false;
                room::set_layout(s, crate::workspace::RoomLayout {
                    panel_labels: !layout.panel_labels, ..layout
                });
            }));
    if super::super::onboarding::available(s) {
        content = content.child(layout_item("studio-tour", "studio", "Studio tour", TEXT,
            super::super::onboarding::start));
    }
    content = content.child(rule())
        .child(layout_item("reset-workspace", "restart", "Reset layout", TEXT, |s| {
            change(s, WorkspaceCommand::Reset)
        }));
    if count > 1 {
        if s.desk_ui.confirm {
            content = content.child(row().w_full().gap(4.)
                .child(button("cancel-delete-layout", "Cancel", false, |s| s.desk_ui.confirm = false).grow(1.))
                .child(button("delete-workspace", "Delete layout", false, |s| {
                    change(s, WorkspaceCommand::DeleteDesk)
                }).grow(1.)));
        } else {
            content = content.child(layout_item("delete-workspace", "remove-item", "Delete layout…", 0xff7078, |s| {
                s.desk_ui.renaming = false;
                s.desk_ui.confirm = true;
            }));
        }
    }
    toolbar_dropdown("desk-actions", "desk-settings", rune::Align::Start, 218.)
        .modal(true, |s: &mut Studio| s.desk_ui.menu = false)
        .max_h((h - 65.).max(100.))
        .child(content.scroll(Default::default()))
}

pub(super) fn activity(s: &Studio, w: f32, notice: Option<&str>) -> El {
    let issue = s.nle.preview_issue.as_deref();
    let status = notice.map(|_| "Studio alert").or(issue.map(|_| "Preview paused"))
        .or_else(|| s.desk_ui.notices.front().map(String::as_str))
        .unwrap_or("");
    let active = notice.is_some() || issue.is_some() || s.desk_ui.unread > 0;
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
        .child(title(if s.desk_ui.unread > 0 {
            format!("Activity · {}", s.desk_ui.unread)
        } else { "Activity".into() }, 11., 600., ink))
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
    let issue = s.nle.preview_issue.as_deref();
    if let Some(text) = issue {
        card = card.child(title(text, 12., 550., 0xf5b761).wrap());
        if s.nle.private() && !s.nle.playing {
            card = card.child(button("activity-retry-preview", "Retry preview", false,
                |s| s.nle.retry_preview()).h(25.));
        }
    }
    if let Some(choices) = crate::rune_studio::publish::export_choices(s, true) {
        card = card.child(choices);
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
        .filter(|v| Some(v.as_str()) != notice && Some(v.as_str()) != issue)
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

#[cfg(test)]
mod titlebar_tests {
    use super::*;

    #[test]
    fn layout_actions_stay_visible_and_separate_from_studio_settings() {
        check_width::<580>();
        check_width::<860>();
        check_width::<1100>();
        check_width::<1280>();
        check_width::<1720>();
        fn check_width<const WIDTH: u32>() {
            let w = WIDTH as f32;
            let root = tempfile::tempdir().unwrap();
            let (handle, commands, _plan) = engine::initial_room(root.path()).unwrap();
            let mut state = Studio::new(root.path().into());
            state.live = Some(Live {
                snapshot: handle.snapshot(),
                handle,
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
            let mut rt = rune::Runtime::new(
                state,
                |s, _| {
                    let w = WIDTH as f32;
                    let ws = &s.live.as_ref().unwrap().snapshot.project.workspace;
                    let chrome = titlebar(
                        s,
                        ws,
                        w,
                        "Broadcast House • Attention Is Currency • A long studio name",
                        false,
                        false,
                    );
                    let view = col().w_full().h_full().child(chrome);
                    if s.desk_ui.menu {
                        view.child(menu(s, ws, 540.))
                    } else {
                        view
                    }
                },
                (w, 540.),
                rune::Env::default(),
            );
            rune::render::cpu_boot::attach_text(&mut rt.text.atlas);
            rt.frame(0.);
            rt.update(|_, _| {});
            rt.frame(0.04);
            rt.settle_all();
            let click = |rt: &mut rune::Runtime<Studio>, key: &str| {
                let (x, y) = rt
                    .find(key)
                    .unwrap_or_else(|| panic!("missing {key} at {w}"));
                rt.pointer_move(x, y);
                rt.pointer_down(x, y);
                rt.pointer_up(x, y);
                rt.frame(0.04);
                rt.settle_all();
            };
            let check = |rt: &rune::Runtime<Studio>, keys: &[&str]| {
                let mut end = 0.;
                for &key in keys {
                    let [x, _, width, _] = rt
                        .presented(key)
                        .unwrap_or_else(|| panic!("missing {key} at {w}"))
                        .0;
                    assert!(
                        x >= end - 1. && width > 12. && x + width <= w + 1.,
                        "{key} at {x} + {width} after {end} in {w}"
                    );
                    end = x + width;
                }
            };
            check(
                &rt,
                &[
                    "workspace-tabs",
                    "add-desk",
                    "studio-library",
                    "studio-settings",
                    "channels",
                    "record",
                    "broadcast",
                ],
            );
            assert!(rt.find("edit-layout").is_none());
            let [left, top, width, height] = rt.presented("workspace-switch").unwrap().0;
            let [x, y, pw, ph] = rt.presented("add-desk").unwrap().0;
            assert!(x > left && y >= top && y + ph <= top + height);
            assert!((0.0..=5.0).contains(&(left + width - x - pw)));
            click(&mut rt, "add-desk");
            assert!(matches!(
                commands.try_recv().unwrap().command,
                RoomCommand::Workspace { command: WorkspaceCommand::AddDesk }
            ));
            click(&mut rt, "desk-settings");
            assert!(rt.state.desk_ui.menu);
            if let Some(dir) = std::env::var_os("PRODUCER_INSPECTOR_TEST_PNG_DIR") {
                let path = std::path::PathBuf::from(dir);
                std::fs::create_dir_all(&path).unwrap();
                crate::rune_studio::test_capture::capture(
                    &mut rt, WIDTH, 540, &path.join(format!("layout-menu-{WIDTH}.png")),
                );
            }
            assert!(rt.find("duplicate-workspace").is_none());
            assert!(rt.find("desk-name").is_none());
            assert!(rt.find("studio-tour").is_none());
            assert!(rt.find("shift-desk-left").is_none());
            assert!(rt.find("shift-desk-right").is_some());
            click(&mut rt, "rename-layout");
            assert!(rt.find("desk-name").is_some());
            rt.update(|s, _| s.desk_ui.name = TextEdit::new("Demo"));
            rt.frame(0.04);
            click(&mut rt, "rename-workspace");
            assert!(matches!(commands.try_recv().unwrap().command,
                RoomCommand::Workspace { command: WorkspaceCommand::RenameDesk { name } } if name == "Demo"));
            click(&mut rt, "desk-settings");
            click(&mut rt, "delete-workspace");
            click(&mut rt, "cancel-delete-layout");
            assert!(commands.try_recv().is_err());
            click(&mut rt, "edit");
            assert!(rt.state.editing_docks && !rt.state.desk_ui.menu);
            assert!(rt.find("studio-settings").is_none());
            check(
                &rt,
                &[
                    "panels-menu",
                    "layout-theme",
                    "room-layout-reset",
                    "edit",
                    "channels",
                    "record",
                    "broadcast",
                ],
            );
            click(&mut rt, "panels-menu");
            assert!(rt.state.studio_panels);
            click(&mut rt, "edit");
            assert!(!rt.state.editing_docks && !rt.state.studio_panels);
            assert!(commands.try_recv().is_err());
        }
    }
}

#[cfg(test)]
mod activity_tests {
    use super::DeskUi;

    #[test]
    fn activity_only_reports_real_preview_changes() {
        let mut desk = DeskUi::default();
        desk.preview_state("Auto", Some(1080), None);
        assert!(desk.notices.is_empty());
        desk.preview_state("Auto", Some(540), None);
        desk.preview_state("Auto", None, None);
        desk.preview_state("Auto", Some(540), None);
        assert_eq!(desk.unread, 1);
        assert!(desk.notices[0].contains("Program and export unchanged"));
        desk.preview_state("Auto", Some(1080), None);
        desk.preview_state("540p", Some(540), None);
        assert_eq!(desk.unread, 2);
        desk.preview_state("1080p", None, Some("540p proxy"));
        desk.preview_state("1080p", None, Some("540p proxy"));
        assert_eq!(desk.unread, 3);
    }

    #[test]
    fn activity_separates_output_from_monitor() {
        let mut desk = DeskUi::default();
        let size = [1920, 1080, 1080, 1920];
        desk.output_state(false, "Stream offline", size);
        assert_eq!(desk.unread, 0);
        desk.output_state(true, "Stream healthy", size);
        desk.output_state(true, "Stream degraded", size);
        desk.output_state(true, "Stream degraded", size);
        assert_eq!(desk.unread, 3);
        desk.output_state(true, "Stream healthy", [1280, 720, 720, 1280]);
        assert_eq!(desk.unread, 5);
        assert!(desk.notices[1].contains("1280 × 720"));
        for i in 0..40 { desk.push_event(&i.to_string(), true); }
        assert_eq!((desk.notices.len(), desk.unread), (24, 24));
    }
}
