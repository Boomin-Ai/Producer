use super::*;
use crate::{
    model::{RoomProject, SetLayoutPair, GUEST_SOURCES},
    set_slots::Slot,
};
use producer_production_contract::{Role, Source};

#[derive(Clone)]
pub(super) enum Binding {
    Picture(Slot),
    Microphone(usize),
}

#[derive(Clone)]
pub(super) struct Picker {
    set: String,
    pair: SetLayoutPair,
    binding: Binding,
    anchor: String,
}

fn name(snap: &Snapshot, guests: &[Option<people::StageGuest>; 2], source: &str) -> String {
    if let Some(slot) = GUEST_SOURCES.iter().position(|&id| id == source) {
        if let Some(guest) = &guests[slot] {
            return guest.name.clone();
        }
        if slot == 0 && snap.producer_rtc["phase"] == "connected" && snap.producer_rtc["role"] == "host" {
            return people::rtc_guest_name(&snap.producer_rtc).into();
        }
        return "Waiting for guest".into();
    }
    let display = super::editor::source_name(&snap.project, source);
    if display == source {
        super::editor::control_label(source)
    } else {
        display
    }
}

impl Picker {
    fn source<'a>(&'a self, p: &'a RoomProject) -> &'a str {
        match &self.binding {
            Binding::Picture(slot) => &slot.source,
            Binding::Microphone(i) => &p.mfm_direction.microphones[*i],
        }
    }
    fn title(&self) -> String {
        match &self.binding {
            Binding::Picture(slot) => super::editor::control_label(&slot.name),
            Binding::Microphone(i) => format!("{} microphone", ["Shaan", "Sam"][*i]),
        }
    }
    fn assign(&self, s: &mut Studio, source: &str) {
        let Some(live) = &s.live else { return };
        let p = &live.snapshot.project;
        let cmd = match &self.binding {
            Binding::Picture(slot) => RoomCommand::SetBindSource {
                id: self.set.clone(),
                layout: self.pair.clone(),
                key: slot.key.clone(),
                source: source.to_owned(),
            },
            Binding::Microphone(i) => {
                let Some((show, segment)) = p
                    .playing_segment
                    .as_ref()
                    .filter(|(id, _)| {
                        p.production
                            .shows
                            .get(id)
                            .is_some_and(|sh| sh.set == self.set)
                    })
                    .cloned()
                    .or_else(|| {
                        p.production
                            .shows
                            .iter()
                            .find(|(_, sh)| sh.set == self.set)
                            .and_then(|(id, sh)| {
                                Some((id.clone(), sh.segments.first()?.id.clone()))
                            })
                    })
                else {
                    return;
                };
                let enabled = p
                    .speaker_segments
                    .get(&show)
                    .is_some_and(|ids| ids.contains(&segment));
                let mut settings = p.mfm_direction.clone();
                if settings.microphones[1 - *i] == source {
                    settings.microphones.swap(0, 1);
                } else {
                    source.clone_into(&mut settings.microphones[*i]);
                }
                RoomCommand::MfmDirection {
                    show,
                    segment,
                    enabled,
                    settings,
                }
            }
        };
        s.send(cmd);
    }
    fn invite(&self, s: &mut Studio) {
        panels::copy_link(
            s,
            crate::room_share::LinkKind::Guest,
            Some(PanelId::Controls),
            &self.anchor,
        );
    }
}

pub(super) fn rows(s: &Studio, set: &str, pair: &SetLayoutPair, slots: &[Slot]) -> El {
    let snap = &s.live.as_ref().unwrap().snapshot;
    let guests = people::stage_guests(s);
    let mut pictures = slots.to_vec();
    if let Some(document) = snap.project.production.sets.get(set) {
        let mut shown = std::collections::BTreeSet::new();
        pictures.retain_mut(|slot| {
            if !slot.component {
                if let Some((id, role)) = slot.key.strip_prefix("node/").and_then(|path| document.camera_role_for_path(path)) {
                    slot.name.clone_from(&role.label);
                    return shown.insert(id);
                }
            }
            true
        });
    }
    let mut bindings: Vec<_> = pictures.into_iter().map(Binding::Picture).collect();
    if set == "my-first-million" {
        bindings.extend([Binding::Microphone(0), Binding::Microphone(1)]);
    }
    let mut list = col().gap(panel_frame::GAP).min_w(0.);
    if bindings.is_empty() {
        return list;
    }
    let compact = s.compact_view(PanelId::Controls);
    let fold = format!("bindings/{set}");
    let popup = s.compact_control.is_some();
    if popup {
        list = list.child(title("Sources", 12., 600., TEXT));
    } else {
        let open = !s.controller_folds.contains(&fold);
        list = list.child(panels::set_disclosure(
            "set-sources-toggle", "Sources", &bindings.len().to_string(), open, move |s| {
                if !s.controller_folds.remove(&fold) {
                    s.controller_folds.insert(fold.clone());
                    s.slot_picker = None;
                }
            },
        ));
        if !open { return list; }
    }
    for binding in bindings {
        let suffix = match &binding {
            Binding::Picture(slot) => slot.key.clone(),
            Binding::Microphone(i) => format!("mic-{i}"),
        };
        let anchor = format!("set-source-{suffix}");
        let pick = Picker {
            set: set.into(),
            pair: pair.clone(),
            binding,
            anchor: anchor.clone(),
        };
        let source = pick.source(&snap.project);
        let preview = monitor::surface(s.live.as_ref().unwrap(),
            &crate::workspace::MonitorTarget::Source(source.to_owned()),0);
        let ready = preview.is_some() || match &pick.binding {
            Binding::Microphone(_) if source == "rtc-guest" => snap.guest_audio_received,
            _ => panels::slot_ready(snap, source),
        };
        let expanded = s
            .slot_picker
            .as_ref()
            .is_some_and(|open| open.0 == set && open.1 == anchor);
        let label = pick.title();
        let row_key = (set.to_owned(), anchor.clone());
        let display = name(snap, &guests, source);
        let line = row()
            .help(format!("{label} · {display}"))
            .key(anchor)
            .role("button")
            .label(format!(
                "{} {label} source",
                if expanded { "Collapse" } else { "Expand" }
            ))
            .focusable(true)
            .items_center()
            .gap(6.)
            .h(if compact { 34. } else { 42. })
            .px(6.)
            .min_w(0.)
            .radius(panel_frame::RADIUS)
            .fill(color(if expanded {theme::TRACK_SELECTED} else {theme::TRACK}))
            .border(1., color(if expanded {MINT} else {theme::SEAM}))
            .child(if let Some(surface)=preview.as_ref().filter(|_| !compact) {
                el().size(40.,24.).clip_rounded(panel_frame::CONTROL).native_surface(surface,SurfaceFit::Fill)
            } else {
                panels::glyph(if matches!(pick.binding, Binding::Microphone(_)) {"mic"} else {"camera"},14.,MUTED)
            })
            .hover_fill(color(SURFACE))
            .focus_ring(2., 1., color(theme::SLIDER_VALUE))
            .child(col().w(0.).min_w(0.).grow(1.).gap(1.)
                .child(title(label, 11., 600., TEXT))
                .child(title(display, 10., 500., if ready { MINT } else { MUTED })))
            .child(panels::glyph(
                if expanded {
                    "chevron-up"
                } else {
                    "chevron-down"
                },
                13.,
                MUTED,
            ))
            .on_press(move |s: &mut Studio| {
                s.slot_picker = if expanded {
                    None
                } else {
                    Some(row_key.clone())
                }
            });
        if let Some((_, locked)) = panels::camera_reconnect(snap, source).filter(|_| !ready) {
            let source_id = source.to_owned();
            let verb = if source == "camera" && snap.primary_camera_stopped { "Turn on" } else { "Reconnect" };
            let retry = button(format!("reconnect-{}", pick.anchor), verb, false, move |s| {
                panels::reconnect_camera(s, &source_id);
            }).label(format!("{verb} {} camera", pick.title()))
                .help(format!("{verb} {}", name(snap, &guests, source))).h(22.)
                .disabled(locked);
            list = list.child(col().w_full().gap(4.).child(line).child(retry));
        } else {
            list = list.child(line);
        }
        if expanded {
            list = list.child(choices(s, &pick, &guests));
        }
    }
    list
}

fn choice(
    key: impl Into<String>,
    icon: &str,
    label: String,
    selected: bool,
    press: impl Fn(&mut Studio) + 'static,
) -> El {
    let tint = if selected { MINT } else { TEXT };
    row()
        .key(key.into())
        .role("button")
        .label(label.clone())
        .help(label.clone())
        .focusable(true)
        .focus_ring(2., 1., color(theme::SLIDER_VALUE))
        .hover_fill(color(theme::GRIP_HOVER))
        .h(24.)
        .max_w(190.)
        .min_w(0.)
        .items_center()
        .px(6.)
        .gap(4.)
        .radius(5.)
        .fill(color(if selected {
            theme::TOOL_SELECTED
        } else {
            PANEL
        }))
        .child(panels::glyph(icon, 12., tint))
        .child(title(label, 10., 550., tint).min_w(0.))
        .on_press(press)
}

fn program_microphone(snap: &Snapshot) -> El {
    const SOURCE: &str = "microphone";
    const PICKER: &str = "set-host-program-mic";
    let lane = snap.project.lanes.iter().find(|lane| lane.source == SOURCE);
    let device = lane.and_then(|_| {
        let id = panels::selected_device_id(snap, SOURCE, SOURCE)?;
        let device = snap.microphones.as_array()?.iter()
            .find(|device| device["id"].as_str() == Some(id))?;
        device["name"].as_str()
    });
    let (status, tint) = match lane {
        None => ("Off", MUTED),
        Some(lane) if lane.muted => ("Muted", MUTED),
        Some(lane) if lane.gain <= 0. => ("Gain at zero", MUTED),
        Some(_) if panels::slot_ready(snap, SOURCE) => ("On Program", MINT),
        Some(_) => ("Not capturing", MUTED),
    };
    let caption = device.unwrap_or("Choose microphone");
    col()
        .gap(4.)
        .child(
            row().items_center().gap(6.)
                .child(title("Program microphone", 10., 550., MUTED).grow(1.))
                .child(title(status, 10., 550., tint)),
        )
        .child(
            choice(PICKER, "mic", caption.into(), false, |s| {
                panels::open_source(s, SOURCE, PanelId::Controls, PICKER.into());
            })
            .label(format!("Program microphone, {caption}, {status}"))
            .help("Choose a microphone or adjust mute and gain")
            .self_start(),
        )
}

fn choices(s: &Studio, pick: &Picker, guests: &[Option<people::StageGuest>; 2]) -> El {
    let snap = &s.live.as_ref().unwrap().snapshot;
    let p = &snap.project;
    let current = pick.source(p);
    let mic = matches!(pick.binding, Binding::Microphone(_));
    let mut content = col().gap(4.);
    let mut choices: Vec<String> = p
        .production
        .sources
        .keys()
        .filter(|id| {
            !GUEST_SOURCES.contains(&id.as_str())
                && (p.inputs.contains_key(*id)
                    || p.lanes.iter().any(|lane| lane.source == id.as_str()))
                && if mic {
                    matches!(
                        p.production.sources.get(*id),
                        Some(Source::Live {
                            role: Role::Microphone
                        })
                    )
                } else {
                    crate::set_slots::visual_source(p, id)
                }
        })
        .cloned()
        .collect();
    if mic {
        choices.extend(
            p.inputs
                .iter()
                .filter(|(_, i)| i.kind == "microphone")
                .map(|(id, _)| id.clone()),
        );
    }
    choices.sort();
    choices.dedup();
    if !matches!(&pick.binding,Binding::Picture(slot) if slot.component) {
        if !choices.is_empty() {
            let mut inputs = row().min_w(0.).flex_wrap().gap(4.);
            for id in choices {
                let edit = pick.clone();
                let icon = if mic {
                    "mic"
                } else {
                    match id.as_str() {
                        "screen" => "screen",
                        "movie" | "take" => "clip",
                        _ => "camera",
                    }
                };
                inputs = inputs.child(choice(
                    format!("bind-{id}"),
                    icon,
                    name(snap, guests, &id),
                    current == id,
                    move |s| edit.assign(s, &id),
                ));
            }
            content = content
                .child(title("Studio inputs", 10., 550., MUTED))
                .child(inputs);
        }
        if matches!(&pick.binding, Binding::Picture(slot) if matches!(slot.name.as_str(), "host" | "host-camera"))
        {
            content = content.child(program_microphone(snap));
        }
        let rtc_connected = snap.producer_rtc["phase"] == "connected" && snap.producer_rtc["role"] == "host";
        let mut people = row().min_w(0.).flex_wrap().gap(4.);
        for (slot, source) in GUEST_SOURCES.into_iter().enumerate() {
            if slot > 0 && (mic || (guests[slot].is_none() && current != source)) {
                continue;
            }
            let guest_label = if guests[slot].is_some() || (slot == 0 && rtc_connected) {
                name(snap, guests, source)
            } else if slot == 0 {
                "Stage guest".into()
            } else {
                format!("Stage guest {}", slot + 1)
            };
            let edit = pick.clone();
            people = people.child(choice(
                format!("bind-{source}"),
                "profile",
                guest_label,
                current == source,
                move |s| edit.assign(s, source),
            ));
        }
        if !rtc_connected && guests.iter().all(Option::is_none) {
            let edit = pick.clone();
            people = people.child(
                choice(
                    "invite-slot-guest",
                    "link",
                    "Copy invite".into(),
                    false,
                    move |s| edit.invite(s),
                )
                .disabled(s.people.busy()),
            );
        }
        content = content
            .child(title("People", 10., 550., MUTED))
            .child(people);
        if let Some(feedback) = s.people.invitation_feedback(&snap.producer_rtc) {
            content = content.child(feedback);
        }
    }
    let anchor = pick.anchor.clone();
    let mut actions = row().min_w(0.).flex_wrap().gap(4.).child(choice(
        "slot-add-input",
        "plus",
        "Add input".into(),
        false,
        move |s| panels::open_source(s, "add", PanelId::Controls, anchor.clone()),
    ));
    if !GUEST_SOURCES.contains(&current) {
        let anchor = pick.anchor.clone();
        let src = current.to_owned();
        actions = actions.child(choice(
            "slot-input-settings",
            "mixer",
            "Input settings".into(),
            false,
            move |s| panels::open_source(s, &src, PanelId::Controls, anchor.clone()),
        ));
    }
    let default = match &pick.binding {
        Binding::Microphone(i) => {
            Some(crate::model::HostDirection::default().microphones[*i].clone())
        }
        Binding::Picture(slot) => {
            let authored = (pick.set == "my-first-million")
                .then(|| match slot.name.as_str() {
                    "shaan" => Some("camera"),
                    "sam" => Some("camera-2"),
                    "guest" => Some("rtc-guest"),
                    "screen-share" => Some("screen"),
                    _ => None,
                })
                .flatten();
            authored.map(str::to_owned).or_else(|| {
                p.set_source_defaults
                    .get(&pick.set)
                    .and_then(|defaults| defaults.get(&slot.key))
                    .cloned()
            })
        }
    };
    if let Some(default) = default.filter(|id| id != current) {
        let edit = pick.clone();
        actions = actions.child(choice(
            "reset-slot-source",
            "restart",
            "Reset".into(),
            false,
            move |s| edit.assign(s, &default),
        ));
    }
    content
        .child(el().w_full().h(1.).fill(color(theme::SEAM)))
        .child(actions)
        .key("set-source-picker")
        .role("group")
        .label(format!("{} sources", pick.title()))
        .min_w(0.)
        .radius(6.)
        .fill(color(SURFACE))
        .padding(6.)
}
