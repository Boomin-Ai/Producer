use super::*;
use super::panel_frame as frame;

mod floor;

const COMPACT_TRIGGER: &str = "compact-people-manage";

#[derive(Default, Clone, Copy, PartialEq)]
pub(super) enum Route {
    #[default]
    Invitation,
    Direct,
    Lan,
    Hosted,
}
#[derive(Default)]
pub(super) struct People {
    pub(super) monkey_status: (crate::monkey::Phase, u32, bool),
    pub(super) discord_roster: crate::discord::Roster,
    route: Route,
    hosting: Option<(String, bool)>,
    checking: Option<mpsc::Receiver<(String, bool)>>,
    task: Option<GuestTask>,
    invitation_result: Option<Result<String, String>>,
    session_error: Option<String>,
    waiting_for_link: Option<Instant>,
    portrait: bool,
    details: bool,
    remove_session: Option<String>,
    compact_open: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum GuestTaskKind {
    Invitation,
    Session,
}

struct GuestTask {
    kind: GuestTaskKind,
    result: mpsc::Receiver<anyhow::Result<Option<String>>>,
}

impl People {
    pub fn refresh(s: &mut Studio) {
        if s.people.checking.is_some() {
            return;
        }
        let Some(account) = &s.settings.account else {
            s.people.hosting = Some(("Workspace unavailable · check sign-in".into(), false));
            return;
        };
        let base = s.base.clone();
        let brand = account.login.brand.clone();
        let (tx, rx) = mpsc::channel();
        s.people.checking = Some(rx);
        std::thread::spawn(move || {
            let query = || -> anyhow::Result<(String, bool)> {
                let token = crate::boomin_account::room_token(&base, &brand)?;
                let mut url = url::Url::parse("https://api.boomin.ai/v1/app/media-server")?;
                url.query_pairs_mut().append_pair("brandSlug", &brand);
                let result = crate::rtc_signaling::request("GET", url.as_str(), &token, None)?;
                Ok(match result["status"].as_str() {
                    Some("active" | "trialing") => (format!("{brand} · Hosting available"), true),
                    Some("inactive") => (format!("{brand} · Hosting inactive"), false),
                    _ => ("Workspace unavailable · check sign-in".into(), false),
                })
            };
            let _ =
                tx.send(query().unwrap_or_else(|_| ("Hosting unavailable · retry".into(), false)));
        });
    }
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        if let Some(task) = &self.task {
            let result = match task.result.try_recv() {
                Ok(result) => Some(result.map_err(|error| error.to_string())),
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some(Err("The guest action could not finish. Try again.".into()))
                }
                Err(mpsc::TryRecvError::Empty) => None,
            };
            if let Some(result) = result {
                match task.kind {
                    GuestTaskKind::Invitation => match result {
                        Ok(Some(message)) => self.invitation_result = Some(Ok(message)),
                        Err(error) => {
                            self.waiting_for_link = None;
                            self.invitation_result = Some(Err(error));
                        }
                        Ok(None) => {}
                    },
                    GuestTaskKind::Session => self.session_error = result.err(),
                }
                self.task = None;
                changed = true;
            }
        }
        if let Some(result) = self.checking.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.hosting = Some(result);
            self.checking = None;
            return true;
        }
        changed
    }
    pub fn copying_invitation(&self) -> bool {
        self.waiting_for_link.is_some()
            || self
                .task
                .as_ref()
                .is_some_and(|task| task.kind == GuestTaskKind::Invitation)
    }

    pub fn busy(&self) -> bool {
        self.waiting_for_link.is_some() || self.task.is_some()
    }

    pub fn copy_invitation(
        &mut self,
        copy: impl FnOnce() -> anyhow::Result<String> + Send + 'static,
    ) {
        self.run(GuestTaskKind::Invitation, move || copy().map(Some));
    }

    fn run(
        &mut self,
        kind: GuestTaskKind,
        task: impl FnOnce() -> anyhow::Result<Option<String>> + Send + 'static,
    ) {
        self.invitation_result = None;
        self.session_error = None;
        let (tx, rx) = mpsc::channel();
        self.task = Some(GuestTask { kind, result: rx });
        std::thread::spawn(move || {
            let _ = tx.send(task());
        });
    }

    fn request(&mut self, kind: GuestTaskKind, handle: Arc<Handle>, command: RoomCommand) {
        self.run(kind, move || {
            let reply = handle.request(command)?;
            anyhow::ensure!(
                reply["ok"] == true,
                "{}",
                reply["error"]
                    .as_str()
                    .unwrap_or("The guest action could not finish. Try again.")
            );
            Ok(None)
        });
    }

    pub fn invitation_feedback(&self, rtc: &serde_json::Value) -> Option<El> {
        if matches!(phase(rtc), "connected" | "failed" | "ended") || rtc["admitReady"] == true {
            return None;
        }
        let (message, tint) = match self.invitation_result.as_ref()? {
            Ok(message) => (message, MINT),
            Err(message) => (message, 0xe9b666),
        };
        Some(
            text(message.clone())
                .key("guest-invitation-feedback")
                .font(TextStyle::new(11., 500.))
                .color(color(tint))
                .wrap(),
        )
    }
}

fn phase(rtc: &serde_json::Value) -> &str {
    rtc["phase"].as_str().unwrap_or("idle")
}

// WebRTC can begin connecting while the browser is still waiting for the host.
// The pending signaling answer determines when the host can admit the guest.
fn guest_waiting_for_admission(rtc: &serde_json::Value) -> bool {
    rtc["admitReady"] == true
        && !matches!(phase(rtc), "idle" | "connected" | "failed" | "ended" | "closed")
}

fn guest_status<'a>(people: &'a People, rtc: &'a serde_json::Value) -> Option<(&'a str, u32)> {
    let phase = phase(rtc);
    let terminal_message = match phase {
        "failed" => Some(
            rtc["reason"]
                .as_str()
                .unwrap_or("Guest connection failed. End the session to try again."),
        ),
        "ended" => Some(rtc["reason"].as_str().unwrap_or("Guest session ended.")),
        _ => None,
    };
    if let Some(error) = terminal_message.or(people.session_error.as_deref()) {
        return Some((error, 0xe9b666));
    }
    if phase == "connected" {
        return None;
    }
    if guest_waiting_for_admission(rtc) {
        return Some(("Guest ready to join", MINT));
    }
    if let Some(Err(error)) = &people.invitation_result {
        return Some((error, 0xe9b666));
    }
    let copied = people
        .invitation_result
        .as_ref()
        .and_then(|result| result.as_ref().ok());
    match phase {
        "idle" if people.copying_invitation() => Some(("Preparing invitation…", MUTED)),
        "idle" => copied.map(|message| (message.as_str(), MINT)),
        "gathering" => Some(("Preparing invitation…", MUTED)),
        "waiting" if copied.is_some() => Some(("Invitation copied. Waiting for your guest.", MINT)),
        "waiting" => Some(("Waiting for your guest", MUTED)),
        _ => Some(("Connecting guest…", MUTED)),
    }
}

fn send_guest_command(s: &mut Studio, command: RoomCommand) {
    if let Some(live) = &s.live {
        if !s.people.busy() {
            s.people
                .request(GuestTaskKind::Session, live.handle.clone(), command);
        }
    }
}

fn guest_command(s: &Studio, key: &str, label: &str, selected: bool, command: RoomCommand) -> El {
    button(key, label, selected, move |s| {
        send_guest_command(s, command.clone())
    })
    .disabled(s.people.busy())
}

#[derive(Clone)]
enum GuestControl {
    Rtc { session: String },
    Monkey { id: u32 },
    Discord { scope: String, id: u32 },
}

pub(super) struct StageGuest {
    pub(super) name: String,
    control: GuestControl,
    muted: bool,
}

pub(super) fn rtc_guest_name(rtc: &serde_json::Value) -> &str {
    rtc["verifiedBoominBrand"].as_str().filter(|name| !name.is_empty())
        .or_else(|| rtc["displayName"].as_str().filter(|name| !name.is_empty()))
        .unwrap_or("Guest")
}

fn stage_guests_from(
    rtc: &serde_json::Value,
    monkey: Option<(u32, bool)>,
    discord: &crate::discord::Roster,
) -> [Option<StageGuest>; 2] {
    if phase(rtc) == "connected" && rtc["role"] == "host" && rtc["onStage"] == true {
        return [Some(StageGuest {
            name: rtc_guest_name(rtc).into(),
            control: GuestControl::Rtc { session: rtc["sessionId"].as_str().unwrap_or("").into() },
            muted: rtc["guestMuted"] == true,
        }), None];
    }
    if let Some((id, muted)) = monkey {
        return [Some(StageGuest {
            name: "Monkey contestant".into(),
            control: GuestControl::Monkey { id },
            muted,
        }), None];
    }
    std::array::from_fn(|slot| {
        let id = discord.staged[slot]?;
        let camera = discord.cameras.iter().find(|camera| camera.id == id)?;
        Some(StageGuest {
            name: camera.name.clone(),
            control: GuestControl::Discord { scope: discord.scope.clone(), id },
            muted: discord.program_muted[slot],
        })
    })
}

pub(super) fn stage_guests(s: &Studio) -> [Option<StageGuest>; 2] {
    use crate::monkey::Phase;
    let live = s.live.as_ref().unwrap();
    let (phase, id, _) = s.people.monkey_status;
    let monkey = matches!(phase, Phase::Taking | Phase::OnAir)
        .then(|| (id, live.handle.monkey.program_muted(id)));
    stage_guests_from(&live.snapshot.producer_rtc, monkey, &s.people.discord_roster)
}

fn mute_tool(guest: &StageGuest, key: &str, busy: bool) -> El {
    let control = guest.control.clone();
    let muted = guest.muted;
    let action = if muted { "Unmute" } else { "Mute" };
    let label = format!("{action} {} on Program", guest.name);
    panels::tool(
        key,
        if muted { "mic-off" } else { "mic" },
        &label,
        muted,
        move |s| match &control {
            GuestControl::Rtc { session } => send_guest_command(s, RoomCommand::RtcGuestMute {
                session_id: session.clone(),
                muted: !muted,
            }),
            GuestControl::Monkey { id } => {
                if let Some(live) = &s.live {
                    live.handle.monkey.set_program_muted(*id, !muted);
                }
            }
            GuestControl::Discord { scope, id } => {
                crate::discord::set_program_muted(scope, *id, !muted);
            }
        },
    )
    .checked(muted)
    .disabled(matches!(&guest.control, GuestControl::Rtc { session } if busy || session.is_empty()))
    .size(24., 24.)
}

fn rtc_session_matches(s: &Studio, session: &str) -> bool {
    !session.is_empty() && s.live.as_ref().is_some_and(|live|
        live.handle.snapshot().producer_rtc["sessionId"].as_str() == Some(session)
    )
}

fn toggle_rtc_removal(s: &mut Studio, session: &str) {
    s.people.remove_session = (s.people.remove_session.as_deref() != Some(session))
        .then(|| session.to_owned());
    s.people.details = false;
}

fn confirm_rtc_removal(s: &mut Studio, session: &str) {
    if s.people.remove_session.take().as_deref() == Some(session) && rtc_session_matches(s, session) {
        send_guest_command(s, RoomCommand::RtcEnd);
    }
}

fn compact_stage_guest(s: &Studio, slot: usize, guest: &StageGuest) -> El {
    use crate::monkey::Action;
    let key = format!("compact-guest-{slot}");
    let take = guest.control.clone();
    let mut chip = row().key(&key).role("group").label(format!("{} on stage", guest.name))
        .items_center().gap(3.).px(5.).h(30.).radius(6.).fill(color(theme::ROW))
        .child(col().gap(1.).max_w(112.).min_w(0.)
            .child(title(&guest.name, 11., 600., TEXT).help_when_truncated(&guest.name))
            .child(title("On stage", 9., 550., MINT)))
        .child(mute_tool(guest, &format!("{key}-mute"), s.people.busy()))
        .child(panels::tool(
            &format!("{key}-take-off"),
            "chevron-down",
            &format!("Take {} off stage", guest.name),
            false,
            move |s| match &take {
                GuestControl::Rtc { session } => {
                    if rtc_session_matches(s, session) {
                        s.people.remove_session = None;
                        send_guest_command(s, RoomCommand::RtcStage { enabled: false });
                    }
                }
                GuestControl::Monkey { id } => {
                    if let Some(live) = &s.live {
                        live.handle.monkey.control(Action::Off, *id);
                    }
                }
                GuestControl::Discord { scope, id } => {
                    crate::discord::stage(scope, *id, false, [false; 2]);
                }
            },
        ).size(24., 24.).disabled(matches!(&guest.control,
            GuestControl::Rtc { session } if s.people.busy() || session.is_empty())));
    if let GuestControl::Rtc { session } = &guest.control {
        let removing = s.people.remove_session.as_deref() == Some(session.as_str());
        let session = session.clone();
        let toggle_session = session.clone();
        chip = chip.child(panels::tool(
            "compact-guest-remove",
            "remove-guest",
            &format!("Remove {} from the studio", guest.name),
            removing,
            move |s| toggle_rtc_removal(s, &toggle_session),
        ).size(24., 24.).disabled(s.people.busy() || session.is_empty()));
        if removing {
            chip = chip.child(button("compact-guest-confirm-remove", "Remove guest", false, move |s| {
                confirm_rtc_removal(s, &session);
            }).h(24.).disabled(s.people.busy()));
        }
    }
    chip
}

pub(super) fn compact(s: &Studio) -> El {
    if super::rehearsal::active(s) { return floor::strip(s); }
    let live = s.live.as_ref().unwrap();
    let rtc = &live.snapshot.producer_rtc;
    let guests = stage_guests(s);
    let mut rail = row().items_center().gap(4.).min_w(0.);
    for (slot, guest) in guests.iter().enumerate() {
        if let Some(guest) = guest {
            rail = rail.child(compact_stage_guest(s, slot, guest));
        }
    }
    let mut summary = None;
    if guests.iter().all(Option::is_none) {
        let backstage = match (phase(rtc), s.people.discord_roster.cameras.as_slice()) {
            ("connected", _) if rtc["role"] == "host" => Some(rtc_guest_name(rtc).into()),
            (_, [one]) => Some(one.name.clone()),
            (_, many) if !many.is_empty() => Some(format!("{} guests backstage", many.len())),
            _ => None,
        };
        let waiting = live.handle.waiting_guests.try_lock().map_or(0, |guests| guests.len());
        summary = backstage.or_else(|| (waiting > 0).then(|| format!("{waiting} waiting")));
        if phase(rtc) == "idle" && waiting == 0 {
            let label = if s.people.copying_invitation() { "Preparing link…" } else { "Invite guest" };
            rail = rail.child(button("compact-guest-link", label, false, |s| {
                guest_link(s, COMPACT_TRIGGER);
            }).disabled(s.people.busy()));
        }
    }
    let toggle = |s: &mut Studio| s.people.compact_open = !s.people.compact_open;
    let manage = if let Some(summary) = summary {
        button(COMPACT_TRIGGER, &summary, s.people.compact_open, toggle)
            .label(format!("Open People, {summary}"))
            .max_w(120.)
            .h(26.)
    } else {
        panels::tool(COMPACT_TRIGGER, "profile", "Open People", s.people.compact_open, toggle)
            .size(26., 26.)
    };
    row().key("compact-people").role("group").label("People").h(34.).items_center().gap(3.).min_w(0.)
        .child(manage.help("Open People"))
        .child(audience_controls(s, rail, "compact-audience-link", COMPACT_TRIGGER).grow(1.).scroll_x())
        .child(trigger(s))
}

pub(super) fn dismiss_compact_popout(s: &mut Studio) {
    s.people.compact_open = false;
}

pub(super) fn compact_popout(s: &Studio, workspace: &crate::workspace::Workspace, w: f32, h: f32) -> Option<El> {
    let people = &workspace.panels[&PanelId::People];
    let dock = &workspace.docks[&people.edge];
    if super::rehearsal::active(s) || !s.people.compact_open || s.editing_docks || !people.visible || people.edge.side()
        || !dock.collapsed || dock.hidden
    {
        return None;
    }
    Some(
        theme::overlay_surface(col())
            .key("people-popout")
            .role("dialog")
            .label("People")
            .anchored_fit(COMPACT_TRIGGER, panels::dock_popover_side(people.edge), rune::Align::Start, 5.)
            .focus_return(COMPACT_TRIGGER)
            .modal(true, dismiss_compact_popout)
            .w((w - 16.).clamp(1., 320.))
            .max_h((h - 80.).clamp(48., 480.))
            .padding(9.)
            .gap(6.)
            .radius(8.)
            .child(row().items_center().gap(6.)
                .child(title("People", 14., 650., TEXT).grow(1.))
                .child(button("close-people-popout", "×", false, dismiss_compact_popout)
                    .label("Close People")
                    .size(24., 24.)))
            .child(roster(s, col().min_w(0.), true, (w - 34.).clamp(1., 302.), 390.).min_h(0.).scroll(Default::default())),
    )
}

pub(super) fn trigger(s: &Studio) -> El {
    panels::tool(
        "people-session",
        "settings",
        "People settings",
        s.people_settings,
        |s| {
            s.people_settings = !s.people_settings;
            if s.people_settings {
                People::refresh(s);
            }
        },
    )
    .size(26., 26.)
}
fn guest_link(s: &mut Studio, anchor: &str) {
    panels::copy_link(s, crate::room_share::LinkKind::Guest, Some(PanelId::People), anchor);
}

pub(super) fn audience_live(s: &Studio) -> bool {
    s.live.as_ref().is_some_and(|live| live.broadcast_view.1)
}

fn audience_controls(s: &Studio, mut controls: El, key: &'static str, anchor: &'static str) -> El {
    if audience_live(s)
        || s.live
            .as_ref()
            .is_some_and(|live| live.handle.root.join("boomin/audience-open").is_file())
    {
        controls = controls.child(
            button(key, "Copy audience link", false, move |s| {
                panels::copy_link(s, crate::room_share::LinkKind::Audience, Some(PanelId::People), anchor);
            })
            .disabled(!audience_live(s)),
        );
    }
    controls
}

fn open_monkey(s: &mut Studio) {
    if let Some(live) = &s.live {
        live.handle.monkey.open();
    }
}

fn monkey_card(
    live: &Live,
    (phase, id, audio): (crate::monkey::Phase, u32, bool),
    staged: Option<&StageGuest>,
) -> El {
    use crate::monkey::{Action, Phase};
    let snap = &live.snapshot;
    let project = &snap.project;
    let contestant_slot = matches!(snap.program_kind.as_str(), "set" | "show")
        && project.mounted_set.as_ref().and_then(|id| project.production.sets.get(id))
            .zip(snap.program_layout.as_ref().or(project.mounted_layout.as_ref()))
            .is_some_and(|(set, pair)| crate::set_slots::for_pair(project, set, pair)
                .iter().any(|slot| slot.source == "rtc-guest"));
    let available = contestant_slot && matches!(live.snapshot.producer_rtc["phase"].as_str(), None | Some("idle" | "failed" | "ended" | "closed"))
        && live.snapshot.project.rtc_video_slot().is_some() && !crate::discord::on_stage();
    let info = match phase {
        Phase::LobbyLoading => "Open Monkey to continue",
        Phase::Ready => "Ready to match",
        Phase::Starting => "Starting matchmaking…",
        Phase::Leaving => "Leaving matchmaking…",
        Phase::Waiting => "Waiting for a match",
        Phase::Preview if !contestant_slot => "Choose a shot with a guest slot",
        Phase::Preview if !available => "Guest slot unavailable",
        Phase::Preview => "Backstage",
        Phase::Taking => "Connecting picture…",
        Phase::OnAir if audio => "On air",
        Phase::OnAir => "On air · waiting for audio",
        Phase::Skipping => "Finding next guest…",
        Phase::SkipFailed => "Still connected · retry Next in Monkey",
        Phase::CameraOff => "Backstage · waiting for camera",
        Phase::NoPicture => "No picture received · retry Take",
        Phase::Unavailable => "Connection interrupted · reopen Monkey",
        Phase::Closed => unreachable!(),
    };
    let action = move |s: &mut Studio, op| {
        if let Some(l) = &s.live {
            if op == Action::Take && (l.handle.rtc_feed.lock().unwrap().is_some() || crate::discord::on_stage()) { return; }
            l.handle.monkey.control(op, id);
        }
    };
    let mut card = floor::card().key("monkey-card")
        .child(row().items_center().gap(4.).child(title("Monkey", 12., 650., TEXT).grow(1.))
            .child(panels::tool("monkey-window", "browser", "Open Monkey tab", false, open_monkey).size(26., 26.))
            .child(panels::tool("monkey-disconnect", "door", "Disconnect Monkey", false, |s| {
                if let Some(l) = &s.live { l.handle.monkey.close(); }
            }).size(26., 26.)))
        .child(title(info, 11., 500., if phase == Phase::OnAir { MINT } else { MUTED }));
    let mut controls = row().gap(4.).flex_wrap();
    if id != 0 {
        let on = matches!(phase, Phase::OnAir | Phase::Taking);
        if let Some(guest) = staged.filter(|guest| matches!(&guest.control, GuestControl::Monkey { id: guest_id } if *guest_id == id)) {
            controls = controls.child(mute_tool(guest, "monkey-program-mute", false));
        }
        controls = controls
            .child(button("monkey-stage", if on { "Take off air" } else { "Take contestant" }, !on,
                move |s| action(s, if on { Action::Off } else { Action::Take })).disabled(matches!(phase, Phase::Skipping | Phase::CameraOff) || (!on && !available)))
            .child(button("monkey-next", "Next guest", false, move |s| action(s, Action::Next)).disabled(phase == Phase::Skipping));
    }
    if matches!(phase, Phase::Ready | Phase::Starting) {
        card = card.child(controls.child(button("monkey-start", "Start", true, move |s| action(s, Action::Start))
            .disabled(phase == Phase::Starting)));
    } else if !matches!(phase, Phase::LobbyLoading | Phase::Unavailable) {
        card = card.child(controls.child(button("monkey-quit", "Quit", false, move |s| action(s, Action::Quit))
            .disabled(phase == Phase::Leaving)));
    }
    card
}

pub(crate) fn discord_slots(snap: &Snapshot) -> [bool; 2] {
    let project = &snap.project;
    if !matches!(snap.program_kind.as_str(), "set" | "show") {
        return [false; 2];
    }
    let Some((set, pair)) = project.mounted_set.as_ref().and_then(|id| project.production.sets.get(id))
        .zip(snap.program_layout.as_ref().or(project.mounted_layout.as_ref()))
    else { return [false; 2] };
    let slots = crate::set_slots::for_pair(project, set, pair);
    let free = project.guest_video_slots();
    std::array::from_fn(|index| free[index].is_some()
        && slots.iter().any(|slot| slot.source == crate::model::GUEST_SOURCES[index]))
}

fn discord_stage_available(live: &Live) -> bool {
    let (monkey, _, _) = live.handle.monkey.status();
    !matches!(monkey, crate::monkey::Phase::OnAir | crate::monkey::Phase::Taking)
        && live.handle.rtc_feed.lock().unwrap().is_none()
}

fn discord_card(s: &Studio, live: &Live, staged: &[Option<StageGuest>; 2]) -> El {
    let roster = &s.people.discord_roster;
    let slots = discord_slots(&live.snapshot);
    let mut header = row().gap(6.).items_center().child(title("Discord", 12., 650., TEXT).grow(1.));
    #[cfg(windows)]
    let mut header = header.child(button("discord-open", "Open", false, |s| {
        if let Some(live)=&s.live {
            if let Err(error)=live.handle.monkey.open_discord(){s.error=error.to_string();}
        }
    }).h(24.));

    let project = &live.snapshot.project;
    let discussion = crate::studio_presets::discussion_pair();
    if roster.cameras.len() > 1 && !slots[1] && project.mounted_set.as_deref() == Some("classic")
        && project.production.sets.get("classic").is_some_and(|set| discussion.exists_in(set))
    {
        header = header.child(button("discord-discussion", "Discussion", false, move |s| {
            let Some(live) = &s.live else { return };
            let command = if live.snapshot.program_kind == "show" {
                let Some((show, segment)) = live.snapshot.project.playing_segment.clone() else { return };
                RoomCommand::ShowLayout { show, segment, layout: Some(discussion.clone()) }
            } else {
                RoomCommand::MountedLayout { id: "classic".into(), layout: discussion.clone() }
            };
            s.send(command);
        }).h(24.).help("Use the Discussion shot for two guests"));
    }
    let mut card = floor::card().key("discord-cameras")
        .child(header);
    if roster.cameras.is_empty() {
        return card.child(title("Join a voice channel with an active camera", 11., 500., MUTED).wrap());
    }
    let free = discord_stage_available(live)
        && slots.into_iter().zip(roster.staged).any(|(slot, id)| slot && id.is_none());
    for camera in &roster.cameras {
        let id = camera.id;
        let seat = roster.staged.iter().position(|staged| *staged == Some(id));
        let on = seat.is_some();
        let scope = roster.scope.clone();
        let (status, tint) = match seat {
            Some(index) if !slots[index] => ("Needs guest slot", 0xe9b666),
            Some(_) => ("On stage", MINT),
            None => ("Backstage", MUTED),
        };
        let audio = if let Some(guest) = seat.and_then(|slot| staged[slot].as_ref())
            .filter(|guest| matches!(&guest.control, GuestControl::Discord { id: guest_id, .. } if *guest_id == id))
        {
            mute_tool(guest, &format!("discord-mute-{id}"), false)
        } else {
            let label = if camera.audio { "Discord audio available" } else { "No Discord audio available" };
            panels::glyph(if camera.audio { "volume" } else { "volume-off" }, 13., MUTED)
                .label(label).help(label)
        };
        let action = if on { "Take off" } else { "Bring on" };
        let label = format!("{} {} {} stage", if on { "Take" } else { "Bring" }, camera.name,
            if on { "off" } else { "on" });
        card = card.child(row().key(format!("discord-camera-{id}")).gap(6.).items_center()
            .padding(4.).radius(5.).fill(if on { color(theme::ROW) } else { Color::TRANSPARENT })
            .child(col().min_w(0.).grow(1.).gap(2.)
                .child(title(&camera.name, 12., 600., TEXT).help_when_truncated(&camera.name))
                .child(title(status, 10., 550., tint)))
            .child(audio)
            .child(button(format!("discord-stage-{id}"), action, false,
                move |s| {
                    let Some(live) = s.live.as_ref() else { return };
                    if on || discord_stage_available(live) {
                        crate::discord::stage(&scope, id, !on, discord_slots(&live.snapshot));
                    }
                }).label(&label).help(label).w(66.).h(26.).disabled(!on && !free)));
    }
    card
}

pub(super) fn panel(s: &Studio, w: f32, h: f32) -> El {
    floor::panel(s, w, h)
}

fn roster(s: &Studio, mut body: El, in_popout: bool, w: f32, h: f32) -> El {
    let live = s.live.as_ref().unwrap();
    let rtc = &live.snapshot.producer_rtc;
    let phase = phase(rtc);
    let awaiting = live.handle.waiting_guests.lock().unwrap().clone();
    let monkey = live.handle.monkey.status();
    let staged = stage_guests(s);
    let invite_anchor = if in_popout { COMPACT_TRIGGER } else { "guest-link" };
    let mut actions = row().key("people-actions").items_center().flex_wrap().gap(5.);
    if phase == "idle" && awaiting.is_empty() {
        let label = if s.people.copying_invitation() { "Preparing link…" } else { "Invite guest" };
        actions = actions.child(button("guest-link", label, true, move |s| {
            guest_link(s, invite_anchor);
        }).disabled(s.people.busy()));
    } else if !matches!(phase, "idle" | "connected" | "failed" | "ended" | "closed")
        && rtc["admitReady"] != true && rtc["linkReady"] == true
    {
        actions = actions.child(button("guest-link", "Copy guest link", false, move |s| {
            guest_link(s, invite_anchor);
        }).disabled(s.people.busy()));
    }
    if monkey.0 == crate::monkey::Phase::Closed {
        let label = if live.handle.monkey.remembered() { "Open Monkey" } else { "Connect Monkey" };
        actions = actions.child(button("monkey-open", "Monkey", false, open_monkey).label(label).help(label));
    }
    let monkey_on_air = matches!(monkey.0,
        crate::monkey::Phase::Taking | crate::monkey::Phase::OnAir);
    let discord = &s.people.discord_roster;
    if monkey_on_air || discord.staged.iter().any(Option::is_some) {
        let enabled = unsafe { crate::monkey::nr_chromium_guest_monitor_enabled() };
        actions = actions.child(panels::tool("guest-monitor",
            if enabled { "volume" } else { "volume-off" },
            if enabled { "Mute guest monitor" } else { "Unmute guest monitor" }, enabled, move |_| {
                unsafe { crate::monkey::nr_chromium_set_guest_monitor(!enabled); }
            }).size(28., 28.));
    }
    let audience_anchor = if in_popout { COMPACT_TRIGGER } else { "audience-link" };
    let stage_first = !in_popout && s.panel_view(PanelId::People) == crate::workspace::PanelView::Stage;
    let mut invites = Some(audience_controls(s, actions, "audience-link", audience_anchor));
    body = body.gap(frame::GAP);
    if !stage_first { body = body.child(invites.take().unwrap()); }
    if discord.open {
        body = body.child(discord_card(s, live, &staged));
    }
    if monkey.0 != crate::monkey::Phase::Closed {
        body = body.child(monkey_card(live, monkey, staged[0].as_ref()));
    } else if !discord.open && phase == "idle" && awaiting.is_empty()
        && live.broadcast_view.0.audience_hands.is_empty()
    {
        body = body.child(floor::empty(w, h));
    }
    if let Some(error) = &live.broadcast_view.0.guest_error {
        body = body.child(title(error, 12., 500., 0xe9b666));
    }
    for hand in &live.broadcast_view.0.audience_hands {
        let request = |accept| RoomCommand::ShowGuestRequest { id: hand.id.clone(), accept };
        let guest_active = !matches!(phase, "idle" | "ended" | "failed");
        body = body.child(col().gap(4.)
            .child(title(&hand.name, 12., 550., TEXT))
            .child(row().items_center().gap(5.)
                .child(guest_command(s, &format!("invite-viewer-{}", hand.id), "Invite to stage", true, request(true)).disabled(guest_active || s.people.busy()))
                .child(guest_command(s, &format!("decline-viewer-{}", hand.id), "Decline", false, request(false)))));
    }
    if !awaiting.is_empty() {
        body = body.child(title(format!("{} waiting", awaiting.len()), 10., 550., MINT));
    }

    if let Some((message, tint)) = guest_status(&s.people, rtc) {
        body = body.child(
            col()
                .key("people-guest-status")
                .role(if tint == 0xe9b666 { "alert" } else { "status" })
                .label(message)
                .padding(8.)
                .radius(6.)
                .fill(color(SURFACE))
                .child(
                    text(message)
                        .font(TextStyle::new(11., 500.))
                        .color(color(tint))
                        .wrap(),
                ),
        );
    }
    if guest_waiting_for_admission(rtc) {
        if let Some(name) = rtc["displayName"].as_str() {
            body = body.child(title(name, 12., 600., TEXT));
        }
        body = body.child(guest_command(
            s,
            "rtc-admit",
            "Admit guest",
            true,
            RoomCommand::RtcAdmit,
        ));
    }
    if phase == "connected" && rtc["role"] == "host" {
        body = guest_card(s, body, w, h);
    } else if phase != "idle" {
        body = body.child(guest_command(
            s,
            "rtc-end",
            "End session",
            false,
            RoomCommand::RtcEnd,
        ));
    }

    if live.handle.pending_rtc_link.lock().unwrap().is_some() {
        body = body.child(
            button("accept-invitation", "Accept guest invitation", false, |s| {
                if let Some(live) = &s.live {
                    let link = live.handle.pending_rtc_link.lock().unwrap().take();
                    if link.is_some() {
                        send_guest_command(
                            s,
                            RoomCommand::RtcStart {
                                display_name: None,
                                link,
                                lan: false,
                                rehearsal: false,
                                output: None,
                            },
                        );
                    }
                }
            })
            .disabled(phase != "idle" || s.people.busy()),
        );
    }
    for guest in awaiting {
        let id = guest.id;
        body = body.child(
            col()
                .padding(8.)
                .gap(4.)
                .radius(6.)
                .fill(color(SURFACE))
                .child(title(guest.name, 12., 600., TEXT))
                .child(title("Waiting to join", 10., 500., MUTED))
                .child(
                    button(format!("admit-{id}"), "Admit guest", false, move |s| {
                        if let Some(live) = &s.live {
                            let root = live.handle.root.clone();
                            s.people.run(GuestTaskKind::Session, move || {
                                crate::room_share::admit(&root, id)?;
                                Ok(None)
                            });
                        }
                    })
                    .disabled(s.people.busy()),
                ),
        );
    }
    if let Some(invites) = invites { body = body.child(invites); }
    body
}

pub(super) fn start_direct_invitation(s: &mut Studio) -> bool {
    let Some(live) = &s.live else { return false };
    if s.people.route == Route::Hosted
        || !crate::producer_rtc::Peer::can_host_direct(&live.handle.root)
    {
        return false;
    }
    if phase(&live.snapshot.producer_rtc) != "idle" {
        s.people.invitation_result = Some(Err(
            "End the current guest session before inviting someone else.".into(),
        ));
        return true;
    }
    s.people.waiting_for_link = Some(Instant::now() + Duration::from_secs(20));
    let command = RoomCommand::RtcStart {
        display_name: None,
        link: None,
        lan: s.people.route == Route::Lan,
        rehearsal: false,
        output: Some(if s.people.portrait {
            CanvasView::Vertical
        } else {
            CanvasView::Landscape
        }),
    };
    s.people
        .request(GuestTaskKind::Invitation, live.handle.clone(), command);
    true
}

pub(super) fn poll_direct_invitation(s: &mut Studio) -> bool {
    let Some(deadline) = s.people.waiting_for_link else {
        return false;
    };
    if s.people.task.is_some() {
        return false;
    }
    let Some(live) = &s.live else { return false };
    let rtc = &live.snapshot.producer_rtc;
    if rtc["linkReady"] == true {
        s.people.waiting_for_link = None;
        guest_link(s, "guest-link");
        return true;
    }
    let error = if matches!(rtc["phase"].as_str(), Some("failed" | "ended")) {
        Some(
            rtc["reason"]
                .as_str()
                .unwrap_or("Guest session ended before the invitation was ready.")
                .to_owned(),
        )
    } else if Instant::now() >= deadline {
        Some("The guest link took too long. Try inviting again.".into())
    } else {
        None
    };
    if let Some(error) = error {
        s.people.waiting_for_link = None;
        s.people.invitation_result = Some(Err(error));
        if !matches!(rtc["phase"].as_str(), Some("idle")) {
            let _ = live.handle.send(RoomCommand::RtcEnd);
        }
        return true;
    }
    false
}
fn guest_orientation(
    view: CanvasView,
    prefers_portrait: bool,
    rtc: &serde_json::Value,
) -> (bool, bool) {
    let locked = rtc["role"] == "host" && !matches!(phase(rtc), "idle" | "ended" | "failed");
    let portrait = if locked {
        rtc["outputOrientation"] == "portrait"
    } else {
        view == CanvasView::Vertical || (view == CanvasView::Both && prefers_portrait)
    };
    (portrait, locked)
}

fn guest_output(s: &Studio) -> El {
    let live = s.live.as_ref().unwrap();
    let view = live.snapshot.project.canvas.view;
    let (portrait, locked) =
        guest_orientation(view, s.people.portrait, &live.snapshot.producer_rtc);
    let group = col()
        .key("guest-output-settings")
        .role("group")
        .label("Guest output")
        .gap(5.)
        .padding(7.)
        .radius(5.)
        .fill(color(0x101a24))
        .child(title("Guest output", 11., 550., MUTED));
    if locked || view != CanvasView::Both {
        return group.child(
            row()
                .gap(5.)
                .flex_wrap()
                .items_center()
                .child(title(
                    if portrait { "Portrait" } else { "Landscape" },
                    11.,
                    600.,
                    TEXT,
                ))
                .child(title(
                    if locked {
                        "Locked for this session"
                    } else {
                        "Follows studio output"
                    },
                    10.,
                    450.,
                    MUTED,
                )),
        );
    }
    let mut choices = controls::segmented_group("Guest orientation");
    for (label, vertical) in [("Landscape", false), ("Portrait", true)] {
        choices = choices.child(
            controls::segment(
                format!("guest-output-{label}"),
                label,
                portrait == vertical,
                move |s| s.people.portrait = vertical,
            )
            .disabled(s.people.copying_invitation()),
        );
    }
    group.child(choices)
}

pub(super) fn popover(s: &Studio, height: f32) -> El {
    let live = s.live.as_ref().unwrap();
    let direct = crate::producer_rtc::Peer::can_host_direct(&live.handle.root);
    let status = s.people.hosting.as_ref();
    let hosted = status.is_some_and(|s| s.1) && s.people.checking.is_none();
    let mut menu = theme::overlay_surface(col())
        .key("people-connections-popout")
        .role("dialog")
        .label("People settings")
        .anchored_fit("people-session", panels::dock_popover_side(live.snapshot.project.workspace.panels[&PanelId::People].edge), rune::Align::Start, 5.)
        .w(260.)
        .max_h((height - 54.).max(1.))
        .padding(9.)
        .gap(4.)
        .radius(8.)
        .focus_return("people-session")
        .modal(true, |s: &mut Studio| s.people_settings = false)
        .child(title("People settings", 13., 600., TEXT))
        .child(guest_output(s))
        .child(title("Guest connection", 11., 550., MUTED));
    for (route, key, name, hint, enabled) in [
        (
            Route::Invitation,
            "room-invitation",
            "Guest invitation",
            "Invite a guest to this studio",
            true,
        ),
        (
            Route::Direct,
            "rtc-choice-internet",
            "Direct",
            "Device hosted · no relay",
            direct,
        ),
        (
            Route::Lan,
            "rtc-choice-lan",
            "LAN only",
            "Same local network",
            direct,
        ),
        (
            Route::Hosted,
            "rtc-choice-hosted",
            "Boomin Media Server",
            if s.people.checking.is_some() {
                "Checking workspace…"
            } else {
                status.map_or("Check hosting", |v| v.0.as_str())
            },
            hosted,
        ),
    ] {
        let chosen = s.people.route == route;
        menu = menu.child(
            col()
                .key(key)
                .role("button")
                .label(name)
                .focusable(true)
                .padding(7.)
                .gap(3.)
                .radius(5.)
                .checked(chosen)
                .fill(color(if chosen { SURFACE } else { PANEL }))
                .border(1., color(if chosen { theme::SLIDER_RAIL } else { PANEL }))
                .hover_fill(color(theme::GRIP_HOVER))
                .disabled(!enabled)
                .child(row().items_center().gap(6.)
                    .child(title(name, 12., 550., if enabled { TEXT } else { MUTED }).grow(1.))
                    .child(title(if chosen { "✓" } else { "" }, 12., 650., TEXT)))
                .child(title(hint, 10., 450., MUTED))
                .on_press(move |s: &mut Studio| {
                    s.people.route = route;
                    s.people_settings = false;
                }),
        );
    }
    menu = menu.child(
        button("boomin-refresh", "Refresh hosting", false, People::refresh)
            .disabled(s.people.checking.is_some()),
    );
    let open = live.handle.root.join("boomin/audience-open").is_file();
    let base = s.base.clone();
    let room = live.snapshot.project.room.clone();
    let name = live.snapshot.project.production.title.clone();
    menu = menu.child(button(
        "audience-access",
        if open {
            "Close audience access"
        } else {
            "Open audience access"
        },
        false,
        move |s| {
            let (base, room, name) = (base.clone(), room.clone(), name.clone());
            s.room_task(move |root| {
                #[cfg(debug_assertions)]
                crate::boomin_account::link_dev_room(&base, root, &room, &name)?;
                crate::room_share::audience_access(root, !open)?;
                Ok(if open {
                    "Audience access closed"
                } else {
                    "Audience access opened"
                }
                .into())
            });
        },
    ));
    if let Some(limit) = live.snapshot.rtc_capacity["testedGuests"].as_u64() {
        menu = menu.child(title(
            format!("Tested on this device · {limit} guests"),
            10.,
            500.,
            MUTED,
        ));
    }
    menu.scroll(Default::default())
}

fn guest_card(s: &Studio, b: El, w: f32, h: f32) -> El {
    let live = s.live.as_ref().unwrap();
    let rtc = &live.snapshot.producer_rtc;
    let staged = rtc["onStage"] == true;
    let muted = rtc["guestMuted"] == true;
    let id = rtc["sessionId"].as_str().unwrap_or("").to_owned();
    let mute_session = id.clone();
    let remove_session = id.clone();
    let removing = s.people.remove_session.as_deref() == Some(id.as_str());
    let name = rtc_guest_name(rtc);
    let stage_session = id.clone();
    let stage_label = if staged { "Take off stage" } else { "Bring on stage" };
    let mut tile = floor::card().key("people-direct-guest");
    let mut card = col().gap(frame::GAP).min_w(0.).grow(1.);
    let mut head = row().items_center().gap(frame::GAP);
    let feed = live.snapshot.guest_video_received.then_some(&live.guest_thumbnail);
    let mut room = w - 2. * frame::GAP;
    let video = !s.compact_view(PanelId::People);
    let shelf = video && room >= 410. && (138. .. 285.).contains(&h);
    if shelf {
        let width = ((h - 54.) * 16. / 9.).min(room - 230.);
        room -= width + frame::GAP;
        tile = row().key("people-direct-guest").items_center().gap(frame::GAP)
            .padding(frame::GAP).radius(frame::RADIUS).fill(color(SURFACE))
            .child(floor::portrait("people-guest-card", feed, width, width * 9. / 16.));
    } else if video && h >= 210. && room >= 145. {
        let height = (room * 9. / 16.).min(h - 135.);
        tile = tile.child(floor::portrait("people-guest-card", feed, room, height));
    } else if video && room >= 208. {
        head = head.child(floor::portrait("people-guest-card", feed, 50., 30.));
    }
    head = head.child(floor::identity(name, staged))
        .child(button("rtc-stage", if staged { "Take off" } else { "Bring on" }, !staged, move |s| {
            if rtc_session_matches(s, &stage_session) {
                send_guest_command(s, RoomCommand::RtcStage { enabled: !staged });
            }
        }).label(stage_label).help(stage_label).w(66.).h(26.).disabled(s.people.busy() || id.is_empty()));
    let mut tools = row().items_center().gap(4.).flex_wrap()
        .child(panels::tool("card-mute", if muted { "mic-off" } else { "mic" },
            if muted { "Unmute guest" } else { "Mute guest" }, muted, move |s| {
                send_guest_command(s, RoomCommand::RtcGuestMute { session_id: mute_session.clone(), muted: !muted });
            }).size(26., 26.).checked(muted).disabled(s.people.busy() || id.is_empty()))
        .child(button("card-details", "Details", s.people.details, |s| {
            s.people.details = !s.people.details;
            s.people.remove_session = None;
        }).h(26.));
    if room >= 210. {
        if let Some(rtt) = rtc["stats"]["currentRoundTripTime"].as_f64() {
            tools = tools.child(title(format!("{:.0} ms", rtt * 1000.), 10., 550., MUTED)
                .help("Round-trip time"));
        }
        if room >= 324. {
            tools = tools.child(frame::status("Audio", live.snapshot.guest_audio_received))
                .child(frame::status("Video", live.snapshot.guest_video_received));
        }
    }
    card = card.child(head).child(tools.child(el().grow(1.))
        .child(panels::tool("card-remove", "remove-guest", "Remove guest", removing, move |s| {
            toggle_rtc_removal(s, &remove_session);
        }).size(26., 26.).disabled(s.people.busy() || id.is_empty())));
    if s.people.details {
        let sec = rtc["stageTimeMs"].as_u64().unwrap_or(0) / 1000;
        card = card.child(title(
            format!("Time on stage  {}:{:02}", sec / 60, sec % 60),
            11.,
            500.,
            TEXT,
        ));
        if let Some(route) = rtc["mediaRoute"].as_str() {
            card = card.child(title(format!("Media · {route}"), 11., 500., MUTED));
        }
        if let Some(rtt) = rtc["stats"]["currentRoundTripTime"].as_f64() {
            card = card.child(title(
                format!("Round trip  {:.0} ms", rtt * 1000.),
                11.,
                500.,
                MUTED,
            ));
        }
        card = card.child(title(
            format!(
                "Audio {} · Video {}",
                if live.snapshot.guest_audio_received {
                    "receiving"
                } else {
                    "waiting"
                },
                if live.snapshot.guest_video_received {
                    "receiving"
                } else {
                    "waiting"
                }
            ),
            11.,
            500.,
            MUTED,
        ));
    }
    if removing {
        card = card.child(button(
            "confirm-remove-guest",
            "Remove from studio",
            false,
            move |s| confirm_rtc_removal(s, &id),
        ).disabled(s.people.busy()));
    }
    b.child(tile.child(card))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn staged_discord_guests_follow_slots_and_have_independent_mute_states() {
        let roster = crate::discord::Roster {
            open: true,
            scope: "fixture".into(),
            cameras: vec![
                crate::discord::Camera { id: 11, name: "Laptop guest".into(), audio: true },
                crate::discord::Camera { id: 22, name: "Phone guest".into(), audio: true },
            ],
            staged: [Some(22), Some(11)],
            program_muted: [true, false],
        };
        let idle = json!({"phase": "idle"});
        let guests = stage_guests_from(&idle, None, &roster);
        assert_eq!(guests[0].as_ref().map(|guest| (guest.name.as_str(), guest.muted)), Some(("Phone guest", true)));
        assert_eq!(guests[1].as_ref().map(|guest| (guest.name.as_str(), guest.muted)), Some(("Laptop guest", false)));
        let monkey = stage_guests_from(&idle, Some((4, false)), &crate::discord::Roster::default());
        assert_eq!(monkey[0].as_ref().map(|guest| guest.name.as_str()), Some("Monkey contestant"));
        assert!(monkey[1].is_none());
        let rtc = json!({"phase":"connected", "role":"host", "onStage":true, "displayName":"Direct guest"});
        let direct = stage_guests_from(&rtc, None, &crate::discord::Roster::default());
        assert_eq!(direct[0].as_ref().map(|guest| guest.name.as_str()), Some("Direct guest"));
        assert!(direct[1].is_none());
    }

    #[test]
    fn discussion_shot_checks_each_discord_picture_without_an_rtc_session() {
        use crate::model::GUEST_SOURCES;
        use panels::{slot_ready, LayoutStatus};
        use producer_production_contract::{Role, Source};

        let room = tempfile::tempdir().unwrap();
        let (handle, _, _) = engine::initial_room(room.path()).unwrap();
        let mut snap = handle.snapshot();
        let set = crate::studio_presets::classic().unwrap().set;
        let pair = crate::studio_presets::discussion_pair();
        for source in GUEST_SOURCES {
            snap.project.production.sources.insert(source.into(), Source::Live { role: Role::Guest });
        }
        snap.source_frames[0] = 1;
        snap.frame_age_ms[0] = 0.;
        snap.producer_rtc = json!({"phase":"idle"});
        snap.discord_guest_video_ready = [false, true];
        assert!(!slot_ready(&snap, GUEST_SOURCES[0]));
        assert!(slot_ready(&snap, GUEST_SOURCES[1]));
        assert_eq!(LayoutStatus::for_pair(&snap, &set, &pair), LayoutStatus::NeedsSource);
        snap.discord_guest_video_ready[0] = true;
        assert_eq!(LayoutStatus::for_pair(&snap, &set, &pair), LayoutStatus::Ready);
        snap.discord_guest_video_ready = [false; 2];
        assert_eq!(LayoutStatus::for_pair(&snap, &set, &pair), LayoutStatus::NeedsSource);
    }

    #[test]
    fn expired_guest_link_replaces_old_clipboard_confirmation() {
        let people = People {
            invitation_result: Some(Ok("Guest invitation copied".into())),
            ..People::default()
        };
        assert_eq!(
            guest_status(&people, &json!({"phase":"waiting"})),
            Some(("Invitation copied. Waiting for your guest.", MINT))
        );
        assert_eq!(
            guest_status(&people, &json!({"phase":"waiting", "admitReady":true})),
            Some(("Guest ready to join", MINT))
        );
        assert_eq!(
            guest_status(
                &people,
                &json!({"phase":"failed", "reason":"Studio link expired"})
            ),
            Some(("Studio link expired", 0xe9b666))
        );
    }

    #[test]
    fn guest_orientation_follows_single_output_and_preserves_an_active_session() {
        let idle = json!({"phase":"idle"});
        assert_eq!(
            guest_orientation(CanvasView::Landscape, true, &idle),
            (false, false)
        );
        assert_eq!(
            guest_orientation(CanvasView::Vertical, false, &idle),
            (true, false)
        );
        assert_eq!(
            guest_orientation(CanvasView::Both, true, &idle),
            (true, false)
        );

        let connected = json!({"phase":"connected", "role":"host", "outputOrientation":"portrait"});
        assert_eq!(
            guest_orientation(CanvasView::Landscape, false, &connected),
            (true, true)
        );
    }

    #[test]
    fn browser_answer_can_be_admitted_while_webrtc_is_connecting() {
        let people = People::default();
        let pending = json!({"phase":"connecting", "admitReady":true});
        assert!(guest_waiting_for_admission(&pending));
        assert_eq!(guest_status(&people, &pending), Some(("Guest ready to join", MINT)));
        assert!(!guest_waiting_for_admission(&json!({"phase":"connecting", "admitReady":false})));
        assert!(!guest_waiting_for_admission(&json!({"phase":"failed", "admitReady":true})));
    }

    #[test]
    fn an_arriving_guest_supersedes_a_racing_copy_failure() {
        let people = People {
            invitation_result: Some(Err("Guest link expired".into())),
            ..People::default()
        };
        assert_eq!(
            guest_status(&people, &json!({"phase":"waiting", "admitReady":true})),
            Some(("Guest ready to join", MINT))
        );
        assert_eq!(guest_status(&people, &json!({"phase":"connected"})), None);
    }
}
