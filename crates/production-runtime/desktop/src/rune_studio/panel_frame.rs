//! Operator chrome. Features provide their controls; the frame owns their bounds.
use super::*;
use crate::workspace::{HeaderMode, Panel};

pub(super) fn surface(id: PanelId, panel: &Panel) -> El {
    let frame = col()
        .key(format!("dock-{}-{}", panel.edge.key(), id.key()))
        .label(id.label())
        .min_h(0.).min_w(0.).grow(panel.weight)
        .clip_rounded(0.).padding(6.).gap(3.);
    let frame = if theme::orbital() {
        frame.radius(10.).clip_rounded(10.).padding(8.).gap(5.)
            .gradient(color(0x122b2a), color(PANEL)).border(1., color(0x27423e))
    } else { frame };
    if panel.edge.side() { frame.h(0.) } else { frame.w(0.) }
}

pub(super) fn header(s: &Studio, id: PanelId, mode: HeaderMode, split: bool) -> Option<El> {
    if id == PanelId::Publish && mode == HeaderMode::Hidden { return None; }
    let action = match id {
        PanelId::Controls if mode != HeaderMode::Hidden && s.live.as_ref().is_some_and(|l| {
            let p = &l.snapshot.project;
            p.mounted_set.is_some() || p.production.sets.keys().any(|id| id != "room-scene")
        }) => Some(panels::edit_set_button()),
        PanelId::Sources => Some(panels::list_add(id)),
        PanelId::Publish => publish::header_actions(s, split),
        PanelId::QuickControls if mode != HeaderMode::Hidden => Some(quick_controls::column_picker(s)),
        PanelId::Timeline => Some(command("close-timeline", "×", false, RoomCommand::Workspace {
            command: WorkspaceCommand::Visibility { panel: id, visible: false }
        }).label("Close Timeline").help("Close Timeline").size(24., 24.).padding(0.)),
        _ => None,
    };
    let mode = if s.panel_labels() { mode } else { HeaderMode::Hidden };
    let detail = match id {
        PanelId::Mixer => Some("48 kHz"),
        PanelId::Sound if s.sound_library => Some("Add sounds"),
        _ => None,
    };
    if mode == HeaderMode::Hidden && action.is_none() { return None; }
    let mut bar = row().items_center().gap(4.).key(format!("frame-heading-{}", id.key()));
    if mode != HeaderMode::Hidden {
        let compact = mode == HeaderMode::Compact;
        if id == PanelId::Controls {
            bar = bar.h(22.).child(title(id.label(), 11., 550., MUTED));
        } else {
            bar = bar.h(if compact { 22. } else { 30. })
                .child(title(id.label(), if compact { 11. } else { 15. }, 650., TEXT));
        }
    }
    bar = bar.child(el().grow(1.));
    if mode == HeaderMode::Standard {
        if let Some(text) = detail { bar = bar.child(title(text, 11., 500., MUTED)); }
    }
    if let Some(action) = action { bar = bar.child(action); }
    Some(bar)
}

pub(super) fn scroll_body(id: PanelId, content: El) -> El {
    col().key(format!("panel-scroll-{}", id.key())).h(0.).grow(1.).min_h(0.).w_full()
        .child(content).scroll(Default::default())
}

// Shared internal geometry across side docks, shelves and center cells.
pub(super) const INSET: f32 = 8.;
pub(super) const GAP: f32 = 6.;
pub(super) const RADIUS: f32 = 7.;
pub(super) const CONTROL: f32 = 5.;
pub(super) const BAR: f32 = 38.;

pub(super) fn drop_index(from: usize, count: usize, columns: usize, w: f32, h: f32, dx: f32, dy: f32) -> usize {
    let shift = |i: usize, d: f32, span: f32, max: usize| {
        (i as f32 + (d / (span + GAP)).round()).clamp(0., max as f32) as usize
    };
    let x = shift(from % columns, dx, w, columns - 1);
    let y = shift(from / columns, dy, h, (count - 1) / columns);
    (y * columns + x).min(count - 1)
}

pub(super) fn segments() -> El {
    row().gap(2.).items_center().padding(2.).radius(RADIUS).fill(color(BG))
}

pub(super) fn status(label: &str, active: bool) -> El {
    row().gap(5.).items_center()
        .child(el().size(5., 5.).radius(2.5).fill(color(if active { MINT } else { theme::GRIP })))
        .child(title(label, 10., 550., if active { MINT } else { MUTED }))
}
