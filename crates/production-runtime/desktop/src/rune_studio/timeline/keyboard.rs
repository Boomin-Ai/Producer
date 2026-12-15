//! Only the focused sequence or a private editing surface owns these keys.
//! Every mutation uses the same revisioned operations as pointer edits.
use super::*;
use rune::{Key, KeyEvent};

pub(super) enum Item {
    Clip(Clip),
    Text(Title),
}

// Do not let a stray Space repeat the last button (e.g. pressing Delete).
// For everything else Rune first routes to sliders, fields and focused controls.
pub(in crate::rune_studio) fn preview_key(s: &mut Studio, event: &KeyEvent, tx: &mut Tx) -> bool {
    if event.key == Key::Escape && s.source_tools.dragging() {
        super::super::source_tools::cancel(s);
        tx.cancel_pointer();
        return true;
    }
    if event.key == Key::Escape && cancel_asset_drag(s) { tx.cancel_pointer(); return true; }
    if event.key == Key::Escape
        && (s.nle.ui.revision.is_some()
            || s.nle.ui.drop_hint.is_some()
            || s.nle.ui.gesture.is_some()
            || s.nle.ui.text_gesture.is_some())
    {
        tx.cancel_pointer();
        return true;
    }
    matches!(&event.key, Key::Text(value) if value == " ") && panels::layout_key(s, event, tx)
}

fn owns_focus(s: &Studio, tx: &Tx) -> bool {
    if s.room_transition.is_some()
        || s.updates.open
        || s.slot_picker.is_some()
        || s.activity
        || s.desk_ui.menu || s.desk_ui.monitor_menu.is_some()
        || s.nle.ui.lane_menu.is_some_and(|m|m.current(s))
        || s.people_settings
        || s.clip_settings
        || s.compact_control.is_some()
        || s.nle.dialog.is_some()
        || s.nle.ui.gesture.is_some()
        || s.nle.ui.text_gesture.is_some()
        || s.nle.ui.changing.is_some()
        || s.nle.ui.revision.is_some()
    {
        return false;
    }
    // Rune leaves some command chords unhandled in text inputs. In particular
    // Cmd+B / Cmd+K must never turn a formatting gesture into a cut.
    if matches!(
        tx.focused(),
        Some("Overlay text" | "Find media" | "timeline-name")
    ) {
        return false;
    }
    if tx.focus_within("sequence") {
        return true;
    }
    let Some(live) = s.live.as_ref() else {
        return false;
    };
    let workspace = &live.snapshot.project.workspace;
    // A second viewer can own the timeline transport with Program on the
    // main screen. The feed picker itself must never inherit edit commands.
    if workspace.aux_monitors().any(|(id, route)| {
        route.target == crate::workspace::MonitorTarget::Timeline
            && tx.focus_within(&format!("{}-transport", id.key()))
    }) {
        return true;
    }
    if !s.nle.private() {
        return false;
    }
    if !workspace.timeline_visible() && s.nle.reviewed().is_none() {
        return false;
    }
    if tx.focus_within("timeline-inspector")
        || tx.focus_within("timeline-assets")
        || tx.focus_within("monitor-panel")
        || tx.focus_within("monitor-0")
        || tx.focus_within("monitor-1")
        || tx.focus_within("monitor-timeline")
    {
        return true;
    }
    // An empty viewer click clears Rune focus. Other live panels, the
    // assistant composer and all global studio controls retain their keys.
    workspace.editing() && matches!(tx.focused(), None | Some("edit-desk"))
}

pub(in crate::rune_studio) fn key(s: &mut Studio, event: &KeyEvent, tx: &mut Tx) -> bool {
    let m = event.mods;
    if m.alt
        || (m.ctrl && cfg!(target_os = "macos"))
        || (m.logo && !cfg!(target_os = "macos"))
        || !owns_focus(s, tx)
    {
        return false;
    }
    let text = match &event.key {
        Key::Text(t) if !m.cmd => t.as_str(),
        _ => "",
    };
    if s.nle.reviewed().is_none() && (text == "?" || (m.shift && text == "/")) {
        if !tx.key_repeat() {
            toggle_help(s);
        }
        return true;
    }
    if event.key == Key::Escape && s.nle.ui.shortcuts {
        s.nle.ui.shortcuts = false;
        return true;
    }
    if s.nle.source_preview() {
        if event.key == Key::Escape {
            s.nle.end_source();
            return true;
        }
        if matches!(text, "i" | "o") {
            s.nle.mark(text == "i");
            return true;
        }
    }
    let step = if m.shift { 10 } else { 1 };
    let action = match (&event.key, text) {
        (_, " ") if !m.shift => {
            if !tx.key_repeat() {
                s.nle.toggle_play();
            }
            return true;
        }
        (_, "j" | "k" | "l") if !m.shift => {
            if !tx.key_repeat() {
                s.nle.shuttle(match text {
                    "j" => -1,
                    "l" => 1,
                    _ => 0,
                });
            }
            return true;
        }
        (Key::Left | Key::Right, _) if m.cmd => {
            s.nle.seek(if event.key == Key::Left {
                0
            } else {
                display(s).duration()
            });
            true
        }
        (Key::Left, _) => {
            s.nle.seek(s.nle.position.saturating_sub(step));
            true
        }
        (Key::Right, _) => {
            s.nle.seek(s.nle.position.saturating_add(step));
            true
        }
        (Key::Up, _) if !m.cmd => {
            jump(s, false);
            true
        }
        (Key::Down, _) if !m.cmd => {
            jump(s, true);
            true
        }
        (Key::Home, _) => {
            s.nle.seek(0);
            true
        }
        (Key::End, _) => {
            s.nle.seek(display(s).duration());
            true
        }
        _ => false,
    };
    if action {
        // Keep keyboard navigation in view even after a tight zoom.
        if s.nle.ui.zoom > 1. && s.nle.reviewed().is_none() {
            tracks::zoom(s, 1.);
        }
        return true;
    }
    if s.nle.source_preview() || s.nle.reviewed().is_some() || s.nle.ui.shortcuts {
        return false;
    }
    let revision = s.nle.edit.revision;
    match (&event.key, text) {
        (_, "+" | "=") | (Key::Command('+' | '='), _) => tracks::zoom(s, 1.5),
        (_, "-") | (Key::Command('-'), _) => tracks::zoom(s, 1. / 1.5),
        (_, "\\") => fit(s),
        (_, "Z" | "z") if m.shift => fit(s),
        (_, "," | ".") if !m.shift => nudge(s, if text == "," { -1 } else { 1 }),
        // Destructive, modal and toggle actions must wait for a new key press.
        _ if tx.key_repeat() => return false,
        (Key::Command('b' | 'k'), _) if !m.shift => split(s),
        (_, "s") if !m.shift => split(s),
        (Key::Command('z'), _) if m.shift => s.nle.redo(),
        (Key::Command('z'), _) => s.nle.undo(),
        (Key::Command('y'), _) if !m.shift => s.nle.redo(),
        (Key::Backspace | Key::Delete, _) if !m.cmd => remove(s, m.shift),
        (Key::Command('c' | 'x'), _) if !m.shift => copy(s, event.key == Key::Command('x')),
        (Key::Command('v'), _) if !m.shift => paste(s),
        (Key::Command('i'), _) if !m.shift => s.nle.import(),
        (Key::Command('s'), _) if m.shift => s.nle.save_as(),
        (_, "n") if !m.shift => s.nle.ui.free ^= true,
        (_, "d") if !m.shift => select_at_playhead(s),
        (Key::Escape, _) if !m.cmd => {
            s.nle.selected = None;
            s.nle.ui.title = None;
            s.nle.ui.transition = None;
        }
        _ => return false,
    }
    // Undo and delete can remove the selected item's inspector. Keep
    // subsequent shortcuts (including redo) targeted at the timeline.
    if s.nle.edit.revision != revision {
        tx.focus("sequence", false);
    }
    true
}

fn fit(s: &mut Studio) {
    s.nle.ui.zoom = 1.;
    s.nle.ui.first = 0.;
}

fn select_at_playhead(s: &mut Studio) {
    let n = &mut s.nle;
    n.ui.title = None;
    n.ui.transition = None;
    n.selected = n
        .edit
        .clips
        .iter()
        .filter(|c| {
            (c.start..c.end()).contains(&n.position)
                && !n.edit.lane(c.lane).locked
                && !n.edit.lane(c.lane).hidden
        })
        .max_by_key(|c| c.lane)
        .map(|c| c.id.clone());
}

fn nudge(s: &mut Studio, delta: i64) {
    let op = if let Some(t) = titles::selected(s) {
        let Some(start) = t.start.checked_add_signed(delta) else {
            return;
        };
        Op::Title {
            value: Title { start, ..t.clone() },
        }
    } else if let Some(c) = selected(s) {
        let Some(start) = c.start.checked_add_signed(delta) else {
            return;
        };
        Op::Move {
            id: c.id.clone(),
            lane: c.lane,
            start,
        }
    } else {
        return;
    };
    s.nle.apply(vec![op]);
}

fn copy(s: &mut Studio, cut: bool) {
    let item = if let Some(t) = titles::selected(s) {
        Item::Text(t.clone())
    } else if let Some(c) = selected(s) {
        Item::Clip(c.clone())
    } else {
        return;
    };
    if cut {
        let revision = s.nle.edit.revision;
        remove(s, false);
        if s.nle.edit.revision == revision {
            return;
        }
    }
    s.nle.ui.clipboard = Some(item);
    s.nle.status = if cut {
        "Cut to timeline clipboard"
    } else {
        "Copied to timeline clipboard"
    }
    .into();
}

fn paste(s: &mut Studio) {
    let n = &mut s.nle;
    let Some(item) = &n.ui.clipboard else {
        return;
    };
    let id = new_id(&n.edit);
    let start = n.position;
    let mut clip = match item {
        Item::Text(t) => {
            n.apply(vec![Op::Title {
                value: Title {
                    id: id.clone(),
                    start,
                    ..t.clone()
                },
            }]);
            titles::select(s, &id);
            return;
        }
        Item::Clip(c) => c.clone(),
    };
    // Preserve the original lane when possible. Otherwise choose an available
    // lane of the same type, like placing a new item from the Assets panel.
    let Some(lane) =
        std::iter::once(clip.lane)
            .chain((1..=8).map(|i| i * clip.lane.signum()))
            .find(|&lane| {
                !n.edit.lane(lane).locked && (lane<0 || !n.edit.clips.iter().any(|c|c.lane==lane)
                    || n.edit.assets.get(&clip.asset).is_some_and(|a| n.edit.audio_lane(lane)!=a.video))
                    && !n.edit.clips.iter().any(|c| {
                        c.lane == lane && c.start < start + clip.duration && start < c.end()
                    })
            })
    else {
        n.status = "No unlocked track has room at the playhead.".into();
        return;
    };
    clip.id = id.clone();
    // A transition belongs to the old cut and depends on another clip.
    // The copied source's grade, framing, gain and fades travel together.
    let mut ops = vec![
        Op::Insert {
            id: id.clone(),
            asset: clip.asset.clone(),
            start,
            source_in: clip.source_in,
            duration: clip.duration,
            lane,
        },
        Op::Crop {
            id: id.clone(),
            value: clip.crop,
            portrait: false,
        },
        Op::Grade {
            id: id.clone(),
            value: clip.grade.clone(),
        },
        Op::Audio {
            id: id.clone(),
            gain_db: clip.gain_db,
            muted: clip.muted,
        },
    ];
    ops.push(fades(&clip));
    if let Some(value) = clip.portrait {
        ops.push(Op::Crop {
            id: id.clone(),
            value,
            portrait: true,
        });
    }
    let revision = n.edit.revision;
    n.apply(ops);
    if n.edit.revision != revision {
        n.ui.title = None;
    n.ui.transition = None;
        n.selected = Some(id);
        n.seek(start);
    }
}

pub(super) fn toggle_help(s: &mut Studio) {
    s.nle.ui.shortcuts ^= true;
}

pub(super) fn keys_label(label: &str) -> String {
    if cfg!(target_os = "macos") {
        label.to_owned()
    } else {
        label.replace('⌘', "Ctrl+").replace('⇧', "Shift+")
    }
}

pub(super) fn guide() -> El {
    let mut list = col()
        .key("edit-shortcuts")
        .w_full()
        .min_h(0.)
        .h(0.)
        .grow(1.)
        .scroll(Default::default())
        .padding(8.)
        .gap(5.)
        .child(
            row()
                .items_center()
                .child(title("Timeline shortcuts", 13., 650., WHITE).grow(1.))
                .child(chip("close-edit-keys", "Done", false, toggle_help)),
        );
    for (keys, action) in [
        ("Space", "Play or pause"),
        (
            "J · K · L",
            "Reverse, stop, play forward. Repeat J or L for faster playback.",
        ),
        ("← / →", "Step one frame. Hold Shift for ten frames."),
        ("↑ / ↓", "Previous or next cut"),
        ("Home / End", "Start or end of timeline"),
        ("⌘B / ⌘K / S", "Split at the playhead"),
        ("D / Esc", "Select clip at playhead or clear selection"),
        ("Delete / ⇧Delete", "Delete or ripple delete on this track"),
        (
            "⌘C / ⌘X / ⌘V",
            "Copy, cut or paste a clip or title at the playhead",
        ),
        (", / .", "Nudge selection one frame left or right"),
        ("⌘Z / ⇧⌘Z", "Undo or redo"),
        ("N", "Toggle snapping"),
        ("− / +", "Zoom out or in around the playhead"),
        ("⇧Z / \\", "Fit the timeline"),
        ("⌘I / ⇧⌘S", "Import media or save a copy"),
        ("?", "Show or close this guide"),
    ] {
        list = list.child(
            row()
                .w_full()
                .gap(8.)
                .child(
                    title(keys_label(keys), 12., 600., MINT).w(if cfg!(target_os = "macos") {
                        122.
                    } else {
                        174.
                    }),
                )
                .child(title(action, 12., 450., TEXT).grow(1.).wrap()),
        );
    }
    list
}

#[cfg(test)]
mod tests;
