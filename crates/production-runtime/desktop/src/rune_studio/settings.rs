use super::*;
use crate::boomin_account::{self, Account, Action, Login, Outcome};
pub(super) struct Settings {
    account_open: bool,
    activity_open: bool,
    notice_details_open: bool,
    profile_name: TextEdit,
    username: TextEdit,
    saving_profile: bool,
    profile_saved: bool,
    pub(super) created: Option<(String, boomin_account::RemoteRoom)>,
    pub(super) reference: String,
    section: Section,
    shortcuts: bool,
    avatar: Option<rune::Pixels>,
    email: TextEdit,
    code: TextEdit,
    code_sent: bool,
    pub(super) auth_error: String,
    workspace_name: TextEdit,
    pub(super) login_panel: PanelId,
    choosing_workspace: bool,
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    virtual_camera: CameraAvailability,
    pub(super) account: Option<Account>,
    pick: Option<(Login, Vec<(String, String)>)>,
    pending: Option<mpsc::Receiver<Result<Outcome, String>>>,
    wake: Option<Waker>,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            account_open: false,
            activity_open: false,
            notice_details_open: false,
            profile_name: TextEdit::new(""),
            username: TextEdit::new(""),
            saving_profile: false,
            profile_saved: false,
            created: None,
            reference: String::new(),
            section: Section::App,
            shortcuts: false,
            avatar: None,
            email: TextEdit::new(""),
            code: TextEdit::new(""),
            code_sent: false,
            auth_error: String::new(),
            workspace_name: TextEdit::new(""),
            login_panel: PanelId::Publish,
            choosing_workspace: false,
            #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
            virtual_camera: CameraAvailability::default(),
            account: None,
            pick: None,
            pending: None,
            wake: None,
        }
    }
}
impl Settings {
    pub(super) fn busy(&self) -> bool { self.pending.is_some() }
    pub fn restore(&mut self, base: PathBuf, wake: Waker) {
        self.wake = Some(wake);
        self.dispatch(base, Action::Restore);
    }
    pub(super) fn dispatch(&mut self, base: PathBuf, action: Action) {
        if self.pending.is_some() {
            return;
        }
        self.saving_profile = matches!(&action, Action::SaveProfile(..));
        self.profile_saved = false;
        self.auth_error.clear();
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        let wake = self.wake.clone();
        std::thread::spawn(move || {
            let result = boomin_account::run(&base, action).map_err(|e| e.to_string());
            let _ = tx.send(result);
            if let Some(w) = wake {
                w();
            }
        });
    }
    pub fn poll(&mut self, error: &mut String) -> bool {
        let Some(rx) = &self.pending else {
            return false;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(_) => Err("Boomin account operation interrupted".into()),
        };
        self.pending = None;
        let saving_profile = std::mem::take(&mut self.saving_profile);
        let result = result.map(|outcome| match outcome {
            Outcome::Created(a, id) => {
                self.created = a
                    .rooms
                    .iter()
                    .find(|r| r.id == id)
                    .map(|r| (a.login.brand.clone(), r.clone()));
                if self.created.is_none() {
                    *error = "Studio created. Refresh your workspace to open it.".into();
                }
                Outcome::Authenticated(a)
            }
            other => other,
        });
        match result {
            Ok(Outcome::Created(..)) => unreachable!(),
            Ok(Outcome::DeletedStudio(brand, id)) => {
                if let Some(account) = self.account.as_mut().filter(|a| a.login.brand == brand) {
                    account.rooms.retain(|room| room.id != id);
                }
            }
            Ok(Outcome::Authenticated(a)) => {
                self.avatar = a.avatar.as_ref().map(|img| {
                    let p = rune::Pixels::new();
                    p.set(img.width(), img.height(), img.as_raw().clone());
                    p
                });
                self.choosing_workspace = false;
                let workspace_name = a.brands.iter().find(|(slug, _)| slug == &a.login.brand)
                    .map_or(a.login.brand.as_str(), |(_, name)| name.as_str());
                self.profile_name = TextEdit::new(workspace_name);
                self.username = TextEdit::new(&a.login.brand);
                self.profile_saved = saving_profile;
                self.account = Some(a);
                self.pick = None;
                self.code_sent = false;
                self.code = TextEdit::new("");
            }
            Ok(Outcome::Pick(login, brands)) => {
                self.pick = Some((login, brands));
            }
            Ok(Outcome::CodeSent) => self.code_sent = true,
            Ok(Outcome::Local) => {
                self.choosing_workspace = false;
                self.avatar = None;
                self.account = None;
                self.pick = None;
                self.code_sent = false;
            }
            Err(e) => { self.auth_error = e.clone(); *error = e; }
        }
        true
    }
}
pub(super) fn account(s: &Studio) -> El {
    let prefs = &s.settings;
    let mut body = col().padding(12.).gap(8.);
    if prefs.pending.is_some() {
        body = body.child(title("Connecting…", 13., 450., MUTED));
    } else if let Some((login, brands)) = &prefs.pick {
        if brands.is_empty() {
            let login = login.clone();
            return body.child(title("Create your first workspace", 14., 600., TEXT))
                .child(field("workspace-name", &prefs.workspace_name, |s| &mut s.settings.workspace_name)
                    .placeholder("Workspace name", color(MUTED)))
                .child(button("create-first-workspace", "Create workspace", true, move |s| {
                    let name = s.settings.workspace_name.text.trim().to_owned();
                    s.settings.dispatch(s.base.clone(), Action::FirstWorkspace(login.clone(), name));
                }).disabled(prefs.workspace_name.text.trim().is_empty()));
        }
        for (id, name) in brands {
            let (login, id) = (login.clone(), id.clone());
            body = body.child(button(format!("brand-{id}"), name, false, move |s| {
                s.settings
                    .dispatch(s.base.clone(), Action::Switch(login.clone(), id.clone()))
            }));
        }
    } else if let Some(a) = &prefs.account {
        let active = a.brands.iter().find(|(slug, _)| slug == &a.login.brand)
            .map_or(a.login.brand.as_str(), |(_, name)| name.as_str());
        body = body.child(title(&a.email, 12., 450., MUTED))
            .child(title("Current workspace", 12., 500., MUTED))
            .child(button("workspace-picker", active, true, |s| {
                s.settings.choosing_workspace = !s.settings.choosing_workspace;
            }));
        if prefs.choosing_workspace {
            for (id, name) in a.brands.iter().filter(|(slug, _)| slug != &a.login.brand) {
                let login = a.login.clone();
                let id = id.clone();
                body = body.child(button(format!("brand-{id}"), name, false, move |s| {
                    s.settings.dispatch(s.base.clone(), Action::Switch(login.clone(), id.clone()));
                }));
            }
        }
        body = body.child(button("sign-out", "Sign out", false, |s| {
            s.settings.dispatch(s.base.clone(), Action::SignOut)
        }));
    } else {
        body = body.child(email_form(s));
    }
    body
}
fn email_form(s: &Studio) -> El {
    let prefs = &s.settings;
    let email = prefs.email.text.trim();
    let mut form = col().min_w(0.).gap(7.);
    if prefs.code_sent {
        form = form.child(title(format!("Code sent to {email}"), 12., 500., MUTED))
            .child(field("code", &prefs.code, |s| &mut s.settings.code)
                .placeholder("Verification code", color(MUTED)))
            .child(button("verify", "Verify email", true, |s| {
                s.settings.dispatch(s.base.clone(), Action::Verify(
                    s.settings.email.text.trim().into(), s.settings.code.text.trim().into()));
            }).disabled(prefs.code.text.trim().len() < 4))
            .child(button("change-signin-email", "Change email or resend", false, |s| {
                s.settings.code_sent = false;
                s.settings.code = TextEdit::new("");
                s.settings.auth_error.clear();
            }).self_start());
    } else {
        form = form.child(title("Sign in or create an account", 13., 600., TEXT))
            .child(field("email", &prefs.email, |s| &mut s.settings.email)
                .placeholder("Email address", color(MUTED)))
            .child(button("send-code", "Continue with email", true, |s| {
                s.settings.dispatch(s.base.clone(), Action::RequestCode(s.settings.email.text.trim().into()));
            }).disabled(!email.split_once('@').is_some_and(|(l,r)| !l.is_empty() && !r.is_empty()) || email.contains(char::is_whitespace)))
            .child(button("use-producer-login", "Use my Producer sign-in", false, |s| {
                s.settings.dispatch(s.base.clone(), Action::UseProducerLogin);
            }).self_start());
    }
    form
}

pub(super) fn account_form(s: &Studio) -> El {
    let mut form = account(s);
    if !s.settings.auth_error.is_empty() {
        form = form.child(text(s.settings.auth_error.clone()).color(color(TEXT)));
    }
    form
}

pub(super) fn panel_account(s: &Studio, panel: PanelId) -> El {
    if s.settings.login_panel != panel || s.pending_link.is_some() {
        return button(format!("{}-login", panel.key()), "Sign in or sign up", false, move |s| {
            s.settings.login_panel = panel;
        });
    }
    account_form(s).padding(9.).radius(8.).fill(color(theme::ROW))
        .border(1., color(theme::TAB_BORDER))
}
#[derive(Clone, Copy, PartialEq)]
pub(super) enum StudioSheet {
    Preferences,
    DeskTheme,
}

pub(super) fn open_theme(s: &mut Studio) {
    s.studio_settings = Some(StudioSheet::DeskTheme);
}

pub(super) fn open_studio(s: &mut Studio) {
    if s.studio_settings == Some(StudioSheet::Preferences) {
        s.studio_settings = None;
        return;
    }
    s.settings.section = Section::Output;
    s.studio_settings = Some(StudioSheet::Preferences);
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[derive(Default)]
struct CameraAvailability {
    pending: Option<mpsc::Receiver<(String, bool)>>,
    checked: Option<Instant>,
    current: Option<(String, bool)>,
    sender_state: (bool, String),
}

// The system-extension probe can enumerate devices and dispatch to AppKit. Keep it out of layout.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub(super) fn poll_camera(s: &mut Studio) -> bool {
    let visible = s.settings.section == Section::Output && (s.page == Page::Settings ||
        (s.page == Page::Studio && s.studio_settings == Some(StudioSheet::Preferences)));
    let probe = &mut s.settings.virtual_camera;
    let sender_changed = if visible {
        let next = (s.camera.active(), s.camera.status());
        let changed = next != probe.sender_state;
        probe.sender_state = next;
        changed
    } else { false };
    if let Some(rx) = &probe.pending {
        let result = match rx.try_recv() {
            Ok(status) => status,
            Err(mpsc::TryRecvError::Empty) => return sender_changed,
            Err(mpsc::TryRecvError::Disconnected) => ("Virtual camera status unavailable".into(), false),
        };
        probe.pending = None;
        probe.checked = Some(Instant::now());
        let changed = probe.current.as_ref() != Some(&result);
        probe.current = Some(result);
        return sender_changed || (visible && changed);
    }
    if visible && probe.checked.is_none_or(|last| last.elapsed() >= Duration::from_secs(5)) {
        let (tx, rx) = mpsc::channel();
        probe.pending = Some(rx);
        let wake = s.settings.wake.clone();
        std::thread::spawn(move || {
            let _ = tx.send(crate::virtual_camera::install_status());
            if let Some(wake) = wake { wake(); }
        });
    }
    sender_changed
}

fn output(s: &Studio, compact: bool) -> El {
    let detail = |label: &str, value: &str| detail(label, value, compact);
    let mut body = col().key("output-settings").gap(if compact { 6. } else { 10. });
    if let Some(live) = &s.live {
        body = body.child(title("Monitor source", 13., 600., TEXT))
            .child(row().gap(4.)
            .child(button("view-program", "Live program", !s.nle.private(), |s| {
                s.nle.monitor(false);
                s.send(RoomCommand::Monitor { preview: false });
            }))
            .child(button("view-timeline", "Timeline preview", s.nle.private(), |s| {
                s.nle.monitor(true);
                s.send(RoomCommand::Workspace { command: WorkspaceCommand::Activate { panel: PanelId::Timeline } });
            })));
        let current = live.snapshot.project.canvas.view;
        let choices = controls::monitor_orientations("monitor", "Studio monitors", current);
        body = body.child(title("Studio monitors", if compact { 12. } else { 14. }, 600., TEXT)).child(choices.self_start());
    }
    body = body.child(detail("Video", "H.264 · 30 fps"))
        .child(detail("Program audio", "AAC · 48 kHz stereo"))
        .child(detail(
            "Orientation",
            "Landscape or portrait per destination",
        ));
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        let (status, can_install) = s.settings.virtual_camera.current.as_ref()
            .map_or(("Checking virtual camera…", false), |(status, install)| (status.as_str(), *install));
        let sender = s.camera.status();
        let message = if sender.is_empty() { status } else { &sender };
        body = body
            .child(title("Virtual camera", 18., 650., TEXT))
            .child(text(message.to_owned()).font(TextStyle::new(13., 450.)).color(color(TEXT)).w_full());
        if can_install {
            body = body.child(button(
                "install-camera",
                "Set up virtual camera",
                false,
                |_| crate::virtual_camera::install(),
            ));
        }
        if s.live.is_some() {
            if s.camera.active() {
                body = body.child(button("stop-camera", "Stop virtual camera", true, |s| {
                    s.camera.stop()
                }));
            } else {
                for (portrait, name) in [(false, "Start landscape"), (true, "Start portrait")] {
                    body = body.child(button(name, name, false, move |s| {
                        if let Some(l) = &s.live {
                            s.camera.start(l.handle.clone(), portrait)
                        }
                    }));
                }
            }

        }
    }
    body
}

#[derive(Clone, Copy, PartialEq)]
enum Section {
    Profile,
    App,
    Integrations,
    Output,
}

impl Section {
    fn labels(self) -> (&'static str, &'static str) {
        match self {
            Self::Profile => ("Profile", "Public username and workspace"),
            Self::App => ("App", "Version and shortcuts"),
            Self::Integrations => ("Integrations", "Live destinations"),
            Self::Output => ("Output", "Encoder and program formats"),
        }
    }
}

fn rail_button(
    key: &'static str,
    label: &'static str,
    artwork: El,
    selected: bool,
    f: impl Fn(&mut Studio) + 'static,
) -> El {
    let base = el()
        .key(key)
        .size(38., 38.)
        .radius(11.)
        .center()
        .role("button")
        .label(label)
        .focusable(true);
    let base = if selected {
        base.fill(color(theme::TOOL_SELECTED)).border(1., color(theme::SLIDER_VALUE).alpha(0.48))
    } else {
        base
    };
    base.hover_fill(color(theme::ROW)).help(label).child(artwork).on_press(f)
}

fn icon(name: &str, selected: bool) -> El {
    rune::icon(glyphs::glyph(name), 18.).color(color(if selected { TEXT } else { MUTED }))
}

fn detail(label: &str, value: &str, compact: bool) -> El {
    col()
        .w_full()
        .child(
            row()
                .h(if compact { 29. } else { 50. })
                .items_center()
                .child(title(label, if compact { 12. } else { 14. }, 500., TEXT))
                .child(el().grow(1.))
                .child(title(value, if compact { 12. } else { 14. }, 450., MUTED).help_when_truncated(value)),
        )
        .child(el().w_full().h(1.).fill(color(theme::SEAM)))
}

fn theme_card(preset: crate::workspace::DeskTheme, selected:bool) -> El {
    use crate::workspace::DeskTheme;
    let (key,label) = match preset {
        DeskTheme::Classic => ("classic","Workbench"),
        DeskTheme::OrbitalGreen => ("orbital","Orbital Green"),
        DeskTheme::Pink => ("pink","Pink"),
        DeskTheme::White => ("white","White"),
        DeskTheme::Walnut => ("walnut","Walnut"),
    };
    let preview = theme::with(preset, || {
        let line = |width| el().w(width).h(3.).radius(1.5).fill(color(MUTED));
        let sidebar = || col().w(34.).h_full().padding(4.).gap(4.).radius(3.)
            .fill(color(PANEL)).child(line(19.)).child(line(13.)).child(line(17.));
        col().w_full().h(72.).clip_rounded(5.).fill(color(BG))
            .border(1.,color(theme::SEAM))
            .child(theme::bar_surface(row()).w_full().h(15.).px(6.).items_center().gap(3.)
                .child(el().size(4.,4.).radius(2.).fill(color(MINT)))
                .child(line(23.)).child(el().grow(1.))
                .child(el().size(15.,5.).radius(2.).fill(color(TEXT))))
            .child(row().w_full().grow(1.).padding(4.).gap(4.)
                .child(sidebar())
                .child(col().grow(1.).h_full().gap(3.)
                    .child(el().w_full().grow(1.).radius(2.).fill(color(SURFACE)).center()
                        .child(el().size(8.,8.).radius(4.).border(2.,color(MINT))))
                    .child(row().w_full().h(6.).gap(2.)
                        .child(el().grow(2.).radius(2.).fill(color(MINT)))
                        .child(el().grow(1.).radius(2.).fill(color(theme::GRIP)))))
                .child(sidebar()))
    });
    let mut footer = row().w_full().h(18.).items_center().gap(5.)
        .child(title(label,12.,600.,TEXT));
    if preset == DeskTheme::Walnut {
        footer=footer.child(title("Experimental",10.,500.,MUTED));
    }
    footer=footer.child(el().grow(1.));
    if selected {footer=footer.child(title("✓",13.,650.,MINT));}
    col().key(format!("desk-theme-{key}"))
        .role("button").label(label).focusable(true).focus_selected(selected)
        .focus_ring(2.,1.,color(MINT))
        .w(0.).min_w(0.).grow(1.).padding(7.).gap(5.).radius(7.)
        .fill(color(if selected {theme::TOOL_SELECTED} else {theme::ROW}))
        .hover_fill(color(theme::GRIP_HOVER))
        .border(1., color(if selected {MINT} else {theme::SEAM}))
        .child(preview).child(footer)
        .on_press(move|s:&mut Studio|s.send(RoomCommand::Workspace{
            command:WorkspaceCommand::SetTheme{theme:preset},
        }))
}

fn layout_preferences(s:&Studio, width:f32)->El {
    use crate::workspace::DeskTheme;
    let mut body=col().w_full().px(14.).py(10.).gap(8.);
    let Some(live)=&s.live else { return body };
    let current=live.snapshot.project.workspace.theme;
    let cols=if width<388. {1} else {2};
    for presets in DeskTheme::ALL.chunks(cols) {
        let mut line=row().w_full().gap(8.);
        for &preset in presets {
            line=line.child(theme_card(preset,current==preset));
        }
        body=body.child(line);
    }
    body.child(title("Saved for this studio · Program output stays unchanged",11.,450.,MUTED).wrap())
}

fn profile(s: &Studio) -> El {
    let prefs = &s.settings;
    let mut body = col().key("producer-profile").min_w(0.).w_full().max_w(510.).gap(8.)
        .child(title("Producer profile", 19., 650., TEXT));
    let Some(account) = &prefs.account else { return body.child(account_form(s)) };
    let name = prefs.profile_name.text.trim();
    let username = prefs.username.text.trim().to_ascii_lowercase();
    let changed_handle = username != account.login.brand;
    let current_name = account.brands.iter().find(|(slug, _)| slug == &account.login.brand)
        .map_or(account.login.brand.as_str(), |(_, name)| name.as_str());
    let changed = changed_handle || name != current_name;
    let valid = boomin_account::valid_username(&username);
    let pending = prefs.pending.is_some();
    body = body.child(title("Workspace display name", 12., 550., TEXT))
        .child(field("profile-name", &prefs.profile_name, |s| &mut s.settings.profile_name).disabled(pending))
        .child(title("Public username", 12., 550., TEXT))
        .child(row().items_center().gap(6.).child(title("producer.dev/", 13., 500., MUTED))
            .child(field("profile-username", &prefs.username, |s| &mut s.settings.username)
                .grow(1.).w(0.).disabled(pending)));
    if changed_handle {
        body = body.child(title(if valid {
            "Changing your username changes the public links to your profile and Sets."
        } else {
            "Use up to 80 lowercase letters, numbers and single hyphens."
        }, 12., 450., MUTED).wrap());
    }
    let login = account.login.clone();
    body = body.child(button("save-producer-profile", if prefs.saving_profile { "Saving…" } else { "Save profile" },
        changed && valid && !pending && !name.is_empty(), move |s| {
            let prefs = &mut s.settings;
            prefs.dispatch(s.base.clone(), Action::SaveProfile(login.clone(),
                prefs.profile_name.text.trim().to_owned(), prefs.username.text.trim().to_ascii_lowercase()));
        }).disabled(!changed || !valid || name.is_empty() || pending).self_start());
    if prefs.profile_saved && !changed { body = body.child(title("Profile saved", 12., 500., TEXT)); }
    body.child(account_form(s))
}

fn preferences(s: &Studio, name: &str, narrow: bool) -> El {
    let detail = |label: &str, value: &str| detail(label, value, narrow);
    let body = col().w_full().padding(if narrow { 6. } else { 40. }).gap(if narrow { 5. } else { 8. });
    match s.settings.section {
        Section::Profile => body.child(profile(s)),
        Section::App => {
            let mut body = body.child(detail("Workspace", name))
                .child(detail("Build", env!("CARGO_PKG_VERSION")))
                .child(button("release-show-replay", "What’s new in Producer", false,
                    |s| s.release_show.enter()).self_start())
                .child(button("protocol-guide", "Explore the Producer Protocol", false, |s| {
                    let installed = std::env::current_exe().ok().and_then(|exe|
                        exe.parent()?.parent().map(|contents| contents.join("Resources/protocol/v1/index.html")));
                    let path = installed.filter(|p| p.is_file()).or_else(|| {
                        let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../protocol/v1/index.html");
                        (cfg!(debug_assertions) && source.is_file()).then_some(source)
                    });
                    if !path.is_some_and(|p| std::process::Command::new("/usr/bin/open").arg(p).spawn().is_ok()) {
                        s.switch_notice = Some("The protocol guide could not be opened.".into());
                    }
                }).self_start())
                .child(button("shortcuts", if s.settings.shortcuts { "▾  Keyboard shortcuts" } else { "▸  Keyboard shortcuts" },
                    false, |s| s.settings.shortcuts = !s.settings.shortcuts).self_start());
            if s.settings.shortcuts {
                body = body.child(detail("Edit studio layout", "⌘ E")).child(detail("Dismiss a menu", "Esc"));
            }
            body
        }
        Section::Output => body.child(output(s, narrow)),
        Section::Integrations => body.child(channels::preferences(s)),
    }
}

pub(super) fn quick_settings(s: &Studio, width: f32, height: f32) -> El {
    let name = s.settings.account.as_ref().map_or("Local workspace", |a| a.name.as_str());
    let mut tabs = controls::segmented_group("Studio settings").w_full();
    for section in [Section::App, Section::Integrations, Section::Output] {
        let label = section.labels().0;
        tabs = tabs.child(controls::segment(format!("prefs-{label}"), label,
            s.settings.section == section, move |s| {
                s.settings.section = section;
                if section == Section::Integrations { channels::Channels::preferences(s); }
            }));
    }
    col().key("quick-settings-details").w(width).h(height).min_h(0.).gap(8.).padding(12.)
        .child(row().items_center().gap(8.)
            .child(panels::glyph("settings", 15., MUTED))
            .child(title("Studio settings", 14., 600., TEXT).grow(1.))
            .child(button("quick-settings-close", "Close", false, |s| s.studio_settings = None)
                .focus_return("studio-settings")))
        .child(tabs)
        .child(col().h(0.).grow(1.).min_h(0.).w_full().child(preferences(s, name, true))
            .scroll(Default::default()))
}

pub(super) fn theme_overlay(s: &Studio, width: f32, height: f32) -> El {
    let w = (width - 24.).clamp(1., 488.);
    let h = (height - 40.).clamp(1., if w<388. {690.} else {452.});
    el().key("studio-theme-backdrop").absolute(0., 0.).w_full().h_full().fill(Color::BLACK.alpha(0.56))
        .child(col().key("studio-theme-sheet").absolute((width-w)/2., (height-h)/2.).size(w,h)
            .radius(12.).clip_rounded(12.).border(1., color(theme::TRANSPORT_BORDER))
            .role("dialog").label("Desk theme").focus_return("layout-theme").fill(color(PANEL))
            .child(row().h(44.).px(12.).items_center().child(title("Desk theme", 16., 650., TEXT).grow(1.))
                .child(button("close-studio-settings", "Done", false, |s| s.studio_settings = None)))
            .child(col().h(0.).grow(1.).min_h(0.).child(layout_preferences(s,w)).scroll(Default::default())))
}

pub(super) fn shell(s: &Studio, width: f32, height: f32) -> El {
    let settings = s.page == Page::Settings;
    let name = s
        .settings
        .account
        .as_ref()
        .map_or("Local workspace", |a| a.name.as_str());
    let mut rail = col()
        .w(72.)
        .h_full()
        .items_center()
        .gap(10.)
        .child(el().h(44.).w_full().window_drag());
    if settings {
        rail = rail.child(rail_button(
            "back",
            "Back to Studios",
            icon("back", false),
            false,
            |s| s.page = Page::Studios,
        ));
    } else {
        let portrait = if let Some(pixels) = &s.settings.avatar {
            el().size(38., 38.).pixels_fit(pixels, SurfaceFit::Fill)
        } else {
            el().size(38., 38.).center().fill(color(theme::TOOL_SELECTED))
                .child(icon("profile", false))
        };
        let mut avatar = el().key("profile").size(38., 38.).radius(19.)
            .role("button").label("Workspace account").help("Workspace account")
            .has_popup(rune::HasPopup::Dialog).expanded(s.settings.account_open).controls("profile-sheet")
            .focusable(true).focus_ring(2., 2., color(theme::SLIDER_VALUE))
            .child(el().size(38., 38.).clip_rounded(19.).child(portrait));
        if s.settings.account.is_some() {
            avatar = avatar.child(el().absolute(30., 30.).size(7., 7.)
                .radius(3.5).fill(color(MINT)));
        }
        rail = rail.child(avatar.on_press(|s: &mut Studio| {
            s.settings.account_open = !s.settings.account_open;
        }));
    }
    if !settings {
        rail = rail.child(rail_button(
            "studios", "Studios", icon("live", true), true, |s| s.page = Page::Studios,
        ));
    }
    let has_notice = !s.error.is_empty() || s.switch_notice.is_some();
    let activity_label = if has_notice { "Activity · new notice" } else { "Activity" };
    rail = rail.child(rail_button(
        "catalog-activity", activity_label, icon("activity", has_notice), s.settings.activity_open,
        |s| {
            s.settings.activity_open = !s.settings.activity_open;
            s.settings.notice_details_open = false;
        },
    ).has_popup(rune::HasPopup::Dialog).expanded(s.settings.activity_open).controls("catalog-activity-sheet"))
        .child(el().grow(1.));
    if super::updates::available(s) {
        rail = rail.child(rail_button(
            "producer-update", "Update available", icon("producer-update", true), s.updates.open, super::updates::toggle,
        ));
    }
    rail = rail
        .child(rail_button(
            "settings",
            "Settings",
            icon("settings", settings),
            settings,
            |s| {
                s.settings.section = Section::App;
                s.page = if s.page == Page::Settings { Page::Studios } else { Page::Settings };
            },
        ))
        .child(el().h(12.));
    let narrow = width < 800.;
    let nav_width = if narrow { 0. } else { 300. };
    let sidebar_width = 72. + if settings { nav_width } else { 0. };
    const CONTENT_RADIUS: f32 = 16.;
    // Paint one continuous tint over the native material, including the cutouts in the content surface.
    let backdrop = theme::sidebar_glass(sidebar_width + CONTENT_RADIUS);
    let mut navigation = row().w(sidebar_width).h_full().child(rail);
    let mut sections = if narrow { row().gap(4.) } else { col().gap(4.) };
    if settings {
        for section in [Section::Profile, Section::App, Section::Integrations, Section::Output] {
            let (label, help) = section.labels();
            let mut item = col()
                .key(format!("prefs-{label}"))
                .radius(10.)
                .padding(if narrow { 8. } else { 12. })
                .gap(5.)
                .role("button")
                .focusable(true)
                .label(label)
                .child(title(label, 14., 650., TEXT));
            if section == s.settings.section {
                item = item.fill(Color::WHITE.alpha(0.13));
            }
            if !narrow {
                item = item.child(title(help, 12., 450., TEXT));
            }
            sections = sections.child(item.on_press(move |s: &mut Studio| {
                s.settings.section = section;
                if section == Section::Integrations {
                    channels::Channels::preferences(s);
                }
            }));
        }
    }
    let mut content = col()
        .grow(1.)
        .min_w(0.)
        .h_full()
        .corners([CONTENT_RADIUS, 0., 0., CONTENT_RADIUS])
        .clip_corners([CONTENT_RADIUS, 0., 0., CONTENT_RADIUS])
        .fill(color(PANEL))
        .child(el().h(28.).w_full().window_drag());
    if settings {
        if narrow {
            content = content.child(title("Settings", 20., 650., TEXT).px(12.)).child(sections);
        } else {
            navigation = navigation.child(
                col()
                    .w(nav_width)
                    .padding(16.)
                    .gap(16.)
                    .child(el().h(24.).w_full().window_drag())
                    .child(title("Settings", 22., 650., TEXT))
                    .child(
                        sections
                            .border(1., Color::WHITE.alpha(0.16))
                            .radius(12.)
                            .padding(6.),
                    ),
            );
        }
        content = content.child(preferences(s, name, narrow).scroll(Default::default()));
    } else if s.page == Page::Starters {
        content = content.child(super::onboarding::picker(s, width - 72.));
    } else {
        content = content.child(catalog::studios(s, width - 72.));
    }
    let root = row()
        .key("app")
        .w_full()
        .h_full()
        .child(backdrop)
        .child(navigation)
        .child(content);
    if s.settings.activity_open {
        let close = |s: &mut Studio| s.settings.activity_open = false;
        let mut messages = col().w_full().gap(8.);
        if let Some(reason) = s.switch_notice {
            messages = messages.child(text(reason).color(color(TEXT)).wrap());
        }
        if !s.error.is_empty() {
            let (summary, details) = s.error.split_once('\n').unwrap_or((&s.error, ""));
            messages = messages.child(text(summary.to_owned()).color(color(TEXT)).wrap().key("catalog-notice-detail"));
            if !details.is_empty() {
                let expanded = s.settings.notice_details_open;
                messages = messages.child(button("catalog-technical-details",
                    if expanded { "Hide details" } else { "Show details" }, false,
                    |s| s.settings.notice_details_open = !s.settings.notice_details_open)
                    .expanded(expanded).controls("catalog-technical-text"));
                if expanded {
                    messages = messages.child(text(details.to_owned()).key("catalog-technical-text").color(color(MUTED)).wrap());
                }
            }
        }
        if !has_notice {
            messages = messages.child(title("No current notices", 12., 450., MUTED));
        }
        let mut sheet = theme::overlay_surface(col()).key("catalog-activity-sheet")
            .anchored_fit("catalog-activity", rune::Side::Right, rune::Align::Start, 8.)
            .w((width - 90.).clamp(100., 360.)).max_h((height - 48.).max(100.))
            .padding(12.).gap(10.).radius(12.).role("dialog").label("Activity")
            .focus_return("catalog-activity").modal(true, close)
            .child(row().items_center().child(title("Activity", 15., 650., TEXT).grow(1.))
                .child(button("close-catalog-activity", "Close", false, close)))
            .child(messages.min_h(0.).max_h((height - 180.).max(52.)).scroll(Default::default()));
        if has_notice {
            sheet = sheet.child(button("clear-catalog-notices", "Clear notices", false, |s| {
                s.error.clear();
                s.switch_notice = None;
                s.settings.notice_details_open = false;
            }));
        }
        return root.child(sheet);
    }
    if !s.settings.account_open || settings {
        return root;
    }
    let dismiss = |s: &mut Studio| s.settings.account_open = false;
    let sheet = theme::frosted(col()).key("profile-sheet")
        .absolute(78., 48.).w((width - 90.).clamp(1., 312.))
        .max_h((height - 60.).max(1.)).radius(12.).clip_rounded(12.)
        .role("dialog").label("Workspace account").modal(true, dismiss).focus_return("profile")
        .child(row().px(12.).py(8.).items_center().gap(8.)
            .child(title(name, 14., 650., TEXT).grow(1.).min_w(0.))
            .child(button("close-profile", "Close", false, dismiss)))
        .child(account_form(s).min_h(0.).scroll(Default::default()));
    root.child(sheet)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn studio_card_opens_from_its_padding_and_menu_click_stays_in_catalog() {
        let scratch = tempfile::tempdir().unwrap();
        catalog::create_room(scratch.path(), "Saved studio", crate::studio_presets::Setup::default()).unwrap();
        let studio = Studio::new(scratch.path().into());
        let mut rt = rune::Runtime::new(studio, |s, _| shell(s, 980., 640.),
            (980., 640.), rune::Env::default());
        rt.frame(0.);
        let (x, y) = rt.find("manage-studio-0").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.04);
        assert!(rt.state.card_menu.is_some() && rt.state.room_transition.is_none());
        let (x, y) = rt.find("dismiss-studio-actions").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.04);
        let ([left, top, _, height], _) = rt.presented("room-0").unwrap();
        rt.pointer_down(left + 8., top + height - 8.);
        rt.pointer_up(left + 8., top + height - 8.);
        rt.frame(0.1);
        assert!(rt.state.room_transition.is_some());
    }

    #[test]
    fn catalog_notices_stay_collapsed_and_settings_has_one_return_control() {
        let scratch = tempfile::tempdir().unwrap();
        let mut studio = Studio::new(scratch.path().into());
        studio.error = "Diagnostic detail".into();
        let mut rt = rune::Runtime::new(studio, |s, _| shell(s, 980., 640.),
            (980., 640.), rune::Env::default());
        rt.frame(0.);
        for (index, key) in ["settings", "catalog-activity", "close-catalog-activity",
                             "catalog-activity", "clear-catalog-notices"].into_iter().enumerate() {
            let (x, y) = rt.find(key).unwrap();
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame((index + 1) as f64 * 0.1);
            assert!(rt.find("back").is_some() && rt.find("studios").is_none());
            assert_eq!(rt.find("catalog-notice-detail").is_some(), index == 1 || index == 3);
        }
        assert!(rt.state.error.is_empty());
    }

    #[test]
    fn avatar_opens_account_in_place_and_gear_opens_settings() {
        let scratch = tempfile::tempdir().unwrap();
        let studio = Studio::new(scratch.path().into());
        let mut rt = rune::Runtime::new(studio, |s, _| shell(s, 980., 640.),
            (980., 640.), rune::Env::default());
        rt.frame(0.);
        let (x, y) = rt.find("profile").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.05);
        assert!(rt.state.page == Page::Studios);
        assert!(rt.find("profile-sheet").is_some() && rt.find("send-code").is_some());
        rt.pointer_down(750., 400.);
        rt.pointer_up(750., 400.);
        rt.frame(0.07);
        assert!(!rt.state.settings.account_open && rt.state.page == Page::Studios);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.09);
        rt.update(|s, _| {
            let login = serde_json::from_value(json!({"brand":"studio-one","key":"fixture","production":false})).unwrap();
            s.settings.account = Some(Account {
                login, name: "Operator".into(), email: "operator@example.test".into(),
                method: "Email".into(), two_factor: None, avatar: None, rooms: vec![],
                brands: vec![("studio-one".into(), "Studio One".into())],
            });
            s.settings.profile_name = TextEdit::new("Studio One");
            s.settings.username = TextEdit::new("studio-one");
        });
        rt.frame(0.1);
        assert!(rt.find("workspace-picker").is_some() && rt.find("sign-out").is_some());
        let (x, y) = rt.find("close-profile").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.2);
        assert!(!rt.state.settings.account_open && rt.state.page == Page::Studios);
        for (key, time) in [("settings", 0.3), ("prefs-Profile", 0.4)] {
            let (x, y) = rt.find(key).unwrap();
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(time);
        }
        assert!(rt.state.page == Page::Settings);
        assert!(rt.find("profile-name").is_some() && rt.find("profile-username").is_some());
        assert!(rt.find("save-producer-profile").is_some());
        assert!(rt.find("send-code").is_none());
    }
}
