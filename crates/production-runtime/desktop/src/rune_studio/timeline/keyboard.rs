//! Only the focused sequence or a private editing surface owns these keys.
//! Every mutation uses the same revisioned operations as pointer edits.
use super::*;
use rune::{Key, KeyEvent};

// Do not let a stray Space repeat the last button (e.g. pressing Delete).
// For everything else Rune first routes to sliders, fields and focused controls.
pub(in crate::rune_studio) fn preview_key(s: &mut Studio, event: &KeyEvent, tx: &mut Tx) -> bool {
    if flight::press(s, event, tx) { return true; }
    if event.key == Key::Escape && s.source_tools.dragging() {
        super::super::source_tools::cancel(s);
        tx.cancel_pointer();
        return true;
    }
    if event.key == Key::Escape && cancel_asset_drag(s) {
        tx.cancel_pointer();
        return true;
    }
    if event.key == Key::Escape
        && (s.nle.ui.revision.is_some()
            || s.nle.ui.drop_hint.is_some()
            || s.nle.ui.gesture.is_some()
            || s.nle.ui.text_gesture.is_some())
    {
        s.nle.ui.stop_precision();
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
        || s.desk_ui.menu
        || s.desk_ui.monitor_menu.is_some()
        || s.nle.ui.lane_menu.is_some_and(|m| m.current(s))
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

pub(in crate::rune_studio) fn menu_open(s: &Studio) -> bool {
    let n = &s.nle;
    n.reviewed().is_none()
        && (n.ui.view_menu
            || n.ui
                .cut_menu
                .as_ref()
                .is_some_and(|(_, rev)| *rev == n.edit.revision)
            || tracks::groups::menu_open(s))
}

pub(in crate::rune_studio) fn key(s: &mut Studio, event: &KeyEvent, tx: &mut Tx) -> bool {
    // The context menu owns the action until it closes. In particular, a
    // Delete or Space here must not leak to the clip underneath.
    if menu_open(s) {
        if event.key == Key::Escape {
            tracks::groups::dismiss_menu(s);
            s.nle.ui.view_menu = false;
            s.nle.ui.cut_menu = None;
            return true;
        }
        let menu_focus = tx.focus_within("timeline-context")
            || tx.focus_within("timeline-display-options")
            || tx.focus_within("cut-menu");
        return event.mods.cmd
            || event.mods.ctrl
            || matches!(event.key, Key::Delete | Key::Backspace)
            || (!menu_focus && matches!(&event.key, Key::Text(value) if value == " "));
    }
    let m = event.mods;
    if (m.ctrl && cfg!(target_os = "macos"))
        || (m.logo && !cfg!(target_os = "macos"))
        || !owns_focus(s, tx)
    {
        return false;
    }
    let text = match &event.key {
        Key::Text(t) if !m.cmd => t.as_str(),
        _ => "",
    };
    if tracks::roll::key(s,event,text) { return true; }
    // On US Mac layouts Option-comma and Option-period produce ≤ and ≥.
    if m.alt {
        if m.shift
            || m.cmd
            || s.nle.source_preview()
            || s.nle.reviewed().is_some()
            || s.nle.ui.shortcuts
            || !matches!(text, "," | "." | "≤" | "≥")
        {
            return false;
        }
        precision::slide(s, if matches!(text, "," | "≤") { -1 } else { 1 });
        return true;
    }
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
        (_, "," | "." | "<" | ">") if m.shift => {
            precision::slip(s, if matches!(text, "," | "<") { -1 } else { 1 })
        }
        // Destructive, modal and toggle actions must wait for a new key press.
        _ if tx.key_repeat() => return false,
        (Key::Command('b' | 'k'), _) if !m.shift => split(s),
        (_, "s") if !m.shift => split(s),
        (Key::Command('z'), _) if m.shift => s.nle.redo(),
        (Key::Command('z'), _) => s.nle.undo(),
        (Key::Command('y'), _) if !m.shift => s.nle.redo(),
        (Key::Backspace | Key::Delete, _) if !m.cmd => remove(s, m.shift),
        (Key::Command('c' | 'x'), _) if !m.shift => {
            tracks::groups::copy(s, event.key == Key::Command('x'));
        }
        (Key::Command('v'), _) if !m.shift => {
            tracks::groups::paste(s);
        }
        (Key::Command('i'), _) if !m.shift => s.nle.import(),
        (Key::Command('s'), _) if m.shift => s.nle.save_as(),
        (Key::Command('a'), _) if !m.shift => tracks::groups::select_all(s),
        (Key::Command('g'), _) if m.shift => tracks::groups::ungroup(s),
        (Key::Command('g'), _) => tracks::groups::group(s),
        (Key::Command('d'), _) if !m.shift => tracks::groups::duplicate(s),
        (_, "q" | "w") if !m.shift => precision::ripple(s, text == "q"),
        (_, "h" | "H") if m.shift => precision::toggle_audio(s),
        (_, "h") => precision::toggle_skim(s),
        (_, "n") if !m.shift => s.nle.ui.free ^= true,
        (_, "d") if !m.shift => select_at_playhead(s),
        (Key::Escape, _) if !m.cmd => {
            precision::leave(s);
            tracks::groups::clear(s);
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
    let focus = instruments::active(s).then(|| instruments::lane(s));
    tracks::groups::clear(s);
    let n = &mut s.nle;
    n.ui.title = None;
    n.ui.transition = None;
    n.selected = n
        .edit
        .clips
        .iter()
        .filter(|c| {
            focus.is_none_or(|lane| Some(c.lane)==lane) && (c.start..c.end()).contains(&n.position)
                && !n.edit.lane(c.lane).locked
                && !n.edit.lane(c.lane).hidden
        })
        .max_by_key(|c| c.lane)
        .map(|c| c.id.clone());
}

fn nudge(s: &mut Studio, delta: i64) {
    if tracks::groups::nudge(s, delta) {
        return;
    }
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

pub(super) fn toggle_help(s: &mut Studio) {
    s.nle.ui.shortcuts ^= true;
}

pub(super) fn keys_label(label: &str) -> String {
    if cfg!(target_os = "macos") {
        label.to_owned()
    } else {
        label
            .replace('⌘', "Ctrl+")
            .replace('⇧', "Shift+")
            .replace('⌥', "Alt+")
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
            "Copy, cut or paste the selection at the playhead",
        ),
        (", / .", "Nudge selection one frame left or right"),
        (
            "⇧, / ⇧.",
            "Slip the source one frame without moving the clip",
        ),
        ("⌥, / ⌥.", "Slide between two neighbors by one frame"),
        ("Q / W", "Ripple trim from the start or end to the playhead"),
        ("H / ⇧H", "Toggle hover skimming or private scrub audio"),
        ("⌘A / ⌘D", "Select all or duplicate the selection"),
        ("⌘G / ⇧⌘G", "Group or ungroup the selection"),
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
