//! All shortcut surfaces share the same activation path. Stored cues are a
//! bounded set of room actions, never arbitrary commands or executable text.
use super::*;
use crate::rune_studio::panel_frame as frame;
use crate::{
    studio_audio::{DeckId, Status},
    workspace::{Cue, ShortcutStyle},
};

const ICONS: [&str; 9] = [
    "",
    "camera",
    "mic",
    "panels",
    "play",
    "volume",
    "record",
    "clip",
    "headphones",
];
const COLORS: [u32; 7] = [
    MINT, 0x81c7ff, 0xe8aeff, 0xffbf78, 0xf58f92, 0xf2df88, 0xb1db8c,
];

fn style(ws: &Workspace, c: &QuickControl) -> ShortcutStyle {
    ws.shortcut_styles
        .iter()
        .find(|(pin, _)| pin == c)
        .map(|(_, style)| style.clone())
        .unwrap_or_default()
}
fn clip_ready(l: &Live) -> bool {
    l.clip_view
        .as_ref()
        .is_some_and(|(st, _)| st.enabled && st.ready && !st.saving)
}

pub(super) fn activate(s: &mut Studio, c: &QuickControl) {
    let Some(l) = s.live.as_ref() else { return };
    let settings = style(&l.snapshot.project.workspace, c);
    match c {
        QuickControl::SaveClip if !clip_ready(l) => return,
        QuickControl::Headline if on_air_headline(&l.snapshot).is_none() => return,
        QuickControl::Publish if !s.publish.can_open_composer() => return,
        QuickControl::Sound(id) if l.handle.studio_audio.sound_name(id).is_none() => return,
        QuickControl::SaveClip => s.send(RoomCommand::ClipsSave),
        QuickControl::Sound(id) => s.send(RoomCommand::StudioAudio {
            command: Audio::Trigger {
                id: id.clone(),
                mode: None,
            },
        }),
        QuickControl::Microphone => crate::rune_studio::voice::toggle(s),
        QuickControl::Publish => open_publish(s, None),
        _ => {
            toggle(s, c);
            if s.quick_controls.expanded.as_ref() != Some(c) {
                return;
            }
        }
    }
    let deck = DeckId::A;
    for cue in settings.cues {
        let command = match cue {
            Cue::SaveClip => {
                if *c != QuickControl::SaveClip && s.live.as_ref().is_some_and(clip_ready) {
                    s.send(RoomCommand::ClipsSave);
                }
                continue;
            }
            Cue::Sound(id) => Audio::Trigger { id, mode: None },
            Cue::PlayMusic => Audio::PlayDeck { deck },
            Cue::PauseMusic => Audio::PauseDeck { deck },
            Cue::StopMusic => Audio::StopDeck { deck },
            Cue::StopPads => Audio::StopSounds,
        };
        s.send(RoomCommand::StudioAudio { command });
    }
}

pub(in crate::rune_studio) fn shortcut_key(
    s: &mut Studio,
    event: &rune::KeyEvent,
    tx: &mut Tx,
) -> bool {
    if !event.mods.cmd
        || !event.mods.alt
        || event.mods.shift
        || s.quick_controls.editing
        || s.quick_controls.adding
        || s.slot_picker.is_some()
        || s.updates.open
    {
        return false;
    }
    let rune::Key::Command(ch @ '1'..='9') = event.key else {
        return false;
    };
    let Some(l) = &s.live else { return false };
    let ws = &l.snapshot.project.workspace;
    let Some((c, _)) = ws
        .shortcut_styles
        .iter()
        .find(|(_, st)| st.digit == ch as u8 - b'0')
    else {
        return false;
    };
    if !tx.key_repeat() {
        activate(s, &c.clone());
    }
    true
}

pub(super) fn grip(s: &Studio, pins: &[QuickControl], index: usize, section: Option<Uuid>) -> El {
    let pins = pins.to_vec();
    let c = pins[index].clone();
    let active = s
        .quick_controls
        .dragging
        .as_ref()
        .is_some_and(|(_, target)| target == &c);
    el().key(format!("grip-{}", key(&c)))
        .size(16., 26.)
        .center()
        .radius(4.)
        .fill(if active {
            color(theme::TOOL_SELECTED)
        } else {
            Color::TRANSPARENT
        })
        .cursor(rune::Cursor::Grab)
        .help("Drag within this section")
        .child(panels::glyph(
            "menu",
            13.,
            if active { MINT } else { MUTED },
        ))
        .on_drag(move |s: &mut Studio, d, _| {
            if d.cancelled() {
                s.quick_controls.dragging = None;
                return;
            }
            let to = (index as isize + (d.dy / 32.).round() as isize)
                .clamp(0, pins.len() as isize - 1) as usize;
            if matches!(d.phase, rune::Phase::Up) {
                s.quick_controls.dragging = None;
                if to == index {
                    return;
                }
                let next = pins.get(to + usize::from(to > index));
                send_workspace(
                    s,
                    if let Some(before) = next {
                        WorkspaceCommand::MoveControl {
                            control: c.clone(),
                            before: before.clone(),
                        }
                    } else {
                        WorkspaceCommand::MoveControlToSection {
                            control: c.clone(),
                            section,
                        }
                    },
                );
            } else {
                s.quick_controls.dragging = Some((c.clone(), pins[to].clone()));
            }
        })
}
fn assign(c: &QuickControl, style: ShortcutStyle) -> RoomCommand {
    RoomCommand::Workspace {
        command: WorkspaceCommand::StyleShortcut {
            control: c.clone(),
            style,
        },
    }
}
fn describe(cue: &Cue, l: &Live) -> String {
    match cue {
        Cue::SaveClip => "Save clip",
        Cue::StopPads => "Stop pads",
        Cue::PlayMusic => "Play A",
        Cue::PauseMusic => "Pause A",
        Cue::StopMusic => "Stop A",
        Cue::Sound(id) => return l.handle.studio_audio.name(id),
    }
    .into()
}
pub(super) fn customize(l: &Live, c: &QuickControl) -> El {
    let ws = &l.snapshot.project.workspace;
    let cfg = style(ws, c);
    let mut b = col()
        .w_full()
        .min_w(0.)
        .gap(frame::GAP)
        .padding(frame::GAP)
        .radius(frame::RADIUS)
        .fill(color(theme::TRANSPORT));
    let mut icons = row().gap(2.).flex_wrap();
    for (i, symbol) in ICONS.iter().enumerate() {
        icons = icons.child(
            panels::send_tool(
                &format!("pad-icon-{i}"),
                if i == 0 { icon(c) } else { symbol },
                if i == 0 { "Default icon" } else { symbol },
                cfg.icon == i as u8,
                assign(
                    c,
                    ShortcutStyle {
                        icon: i as u8,
                        ..cfg.clone()
                    },
                ),
            )
            .size(23., 24.),
        );
    }
    let mut colors = row().gap(4.).flex_wrap();
    for (i, tint) in COLORS.into_iter().enumerate() {
        let cmd = assign(
            c,
            ShortcutStyle {
                color: i as u8,
                ..cfg.clone()
            },
        );
        colors = colors.child(
            el().key(format!("pad-tint-{i}"))
                .role("button")
                .focusable(true)
                .label(["Mint", "Blue", "Lilac", "Orange", "Coral", "Gold", "Green"][i])
                .size(17., 17.)
                .radius(8.5)
                .fill(color(tint))
                .border(if i == cfg.color as usize { 2. } else { 0. }, color(TEXT))
                .on_press(move |s: &mut Studio| s.send(cmd.clone())),
        );
    }
    let mut keys = row().gap(3.).flex_wrap();
    for digit in 0..=9 {
        let used = digit != 0
            && ws
                .shortcut_styles
                .iter()
                .any(|(pin, style)| c != pin && style.digit == digit);
        keys = keys.child(
            command(
                format!("pad-key-{digit}"),
                if digit == 0 {
                    "Off".into()
                } else {
                    digit.to_string()
                },
                cfg.digit == digit,
                assign(
                    c,
                    ShortcutStyle {
                        digit,
                        ..cfg.clone()
                    },
                ),
            )
            .disabled(used)
            .opacity(if used { 0.4 } else { 1. })
            .px(5.)
            .h(23.),
        );
    }
    b = b
        .child(hint("Pad icon and color"))
        .child(icons)
        .child(colors)
        .child(hint("⌘ Option + number"))
        .child(keys)
        .child(hint("Then run in order"));
    for (i, cue) in cfg.cues.iter().enumerate() {
        let mut update = cfg.clone();
        update.cues.remove(i);
        b = b.child(
            row()
                .items_center()
                .gap(4.)
                .child(
                    title(format!("{}  {}", i + 1, describe(cue, l)), 11., 540., TEXT)
                        .min_w(0.)
                        .w(0.)
                        .grow(1.),
                )
                .child(
                    command(format!("remove-cue-{i}"), "×", false, assign(c, update))
                        .label("Remove cue")
                        .px(5.)
                        .h(22.),
                ),
        );
    }
    if cfg.cues.len() < 6 {
        let mut choices = row().gap(3.).flex_wrap();
        let sounds = l.handle.studio_audio.room_sounds("", 0, 64);
        for (i, cue) in [
            Cue::PlayMusic,
            Cue::PauseMusic,
            Cue::StopMusic,
            Cue::StopPads,
            Cue::SaveClip,
        ]
        .into_iter()
        .chain(sounds.items.into_iter().map(|item| Cue::Sound(item.id)))
        .enumerate()
        {
            if cue == Cue::SaveClip && (cfg.cues.contains(&cue) || *c == QuickControl::SaveClip) {
                continue;
            }
            let name = describe(&cue, l);
            let mut update = cfg.clone();
            update.cues.push(cue);
            choices = choices.child(
                command(
                    format!("add-cue-{i}"),
                    format!("+ {name}"),
                    false,
                    assign(c, update),
                )
                .px(5.)
                .h(24.)
                .max_w(124.)
                .help(name),
            );
        }
        b = b.child(choices);
    }
    b.child(
        command(
            "reset-shortcut",
            "Reset shortcut",
            false,
            assign(c, Default::default()),
        )
        .h(24.),
    )
}

pub(super) fn grid(s: &Studio, l: &Live, pins: &[QuickControl], width: f32, audio: &Status) -> El {
    let columns = ((width / 165.).floor() as usize)
        .clamp(1, 6)
        .min(pins.len().max(1));
    let mut grid = col().min_w(0.).w_full().gap(frame::GAP);
    for group in pins.chunks(columns) {
        let mut tiles = row().w_full().gap(frame::GAP);
        for c in group {
            let st = style(&l.snapshot.project.workspace, c);
            let tint = COLORS[st.color as usize];
            let symbol = if st.icon == 0 {
                icon(c)
            } else {
                ICONS[st.icon as usize]
            };
            let state = match c {
                QuickControl::Camera => source_name(&l.snapshot, "camera"),
                QuickControl::ScreenShare => if panels::slot_ready(&l.snapshot, "screen") {
                    "Sharing"
                } else {
                    "Off"
                }
                .into(),
                QuickControl::Microphone => if s.chat.voice.listening() {
                    "Listening"
                } else {
                    "Voice"
                }
                .into(),
                QuickControl::Headline => if on_air_headline(&l.snapshot).is_some() {
                    "On air"
                } else {
                    "No headline"
                }
                .into(),
                QuickControl::Layouts => "Switch layout".into(),
                QuickControl::Publish => "New draft".into(),
                QuickControl::SaveClip => if clip_ready(l) { "Ready" } else { "Capture" }.into(),
                QuickControl::Sound(id) => if audio.active_sounds.contains(id) {
                    "Playing"
                } else {
                    "Sound"
                }
                .into(),
            };
            let mut line = row()
                .items_center()
                .w_full()
                .gap(5.)
                .px(5.)
                .h(24.)
                .child(panels::glyph(symbol, 15., tint))
                .child(
                    title(state.clone(), 11., 540., MUTED)
                        .min_w(0.)
                        .w(0.)
                        .grow(1.)
                        .help(state),
                );
            if !st.cues.is_empty() {
                line = line.child(
                    title(format!("+{}", st.cues.len()), 10., 620., tint).help(
                        st.cues
                            .iter()
                            .map(|cue| describe(cue, l))
                            .collect::<Vec<_>>()
                            .join(" → "),
                    ),
                );
            }
            if st.digit != 0 {
                line = line.child(title(format!("⌥⌘{}", st.digit), 11., 570., TEXT));
            }
            let trigger = c.clone();
            let tile = col()
                .key(format!("pad-{}", key(c)))
                .w(0.)
                .grow(1.)
                .min_w(0.)
                .gap(5.)
                .padding(5.)
                .radius(frame::RADIUS)
                .border(1., color(tint).alpha(0.26))
                .fill(color(tint).alpha(0.065))
                .hover_fill(color(tint).alpha(0.14))
                .child(line.on_press(move |s: &mut Studio| activate(s, &trigger)))
                .child(action(s, l, c, true).w_full());
            tiles = tiles.child(tile);
        }
        for _ in group.len()..columns {
            tiles = tiles.child(el().w(0.).grow(1.));
        }
        grid = grid.child(tiles);
        if let Some(control) = s
            .quick_controls
            .expanded
            .as_ref()
            .filter(|c| group.contains(c))
        {
            grid = grid.child(expanded_editor(s, l, control, columns.min(2)));
        }
    }
    grid
}
