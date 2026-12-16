//! Mutually exclusive settings share one focusable, keyboard-operable control per choice.
use super::*;

pub(super) fn segmented_group(label: &str) -> El {
    row().role("group").label(label.to_owned()).items_center()
        .gap(2.).padding(3.).radius(panel_frame::RADIUS).fill(color(BG))
}

pub(super) fn segment(
    key: impl Into<String>,
    label: &str,
    selected: bool,
    select: impl Fn(&mut Studio) + 'static,
) -> El {
    el().key(key.into()).role("button").label(label.to_owned())
        .focusable(true).checked(selected).focus_selected(selected)
        .min_w(0.).grow(1.).px(6.).h(27.).center().radius(panel_frame::CONTROL)
        .fill(color(if selected { theme::TOOL_SELECTED } else { BG }))
        .border(1., color(if selected { theme::SLIDER_RAIL } else { BG }))
        .hover_fill(color(theme::GRIP_HOVER))
        .press_fill(color(theme::ROW)).focus_ring(2., 2., color(theme::SLIDER_VALUE))
        .child(title(label, 12., if selected { 650. } else { 500. }, if selected { TEXT } else { MUTED }).min_w(0.).shrink().help_when_truncated(label))
        .on_press(select)
}

/// Size each title for the macOS system font at this control's point size.
pub(super) fn monitor_orientations(prefix: &str, group: &str, current: CanvasView) -> El {
    let mut bar = segmented_group(group).w(222.);
    for (suffix, label, view, width) in [
        ("landscape", "Landscape", CanvasView::Landscape, 90.),
        ("portrait", "Portrait", CanvasView::Vertical, 70.),
        ("both", "Both", CanvasView::Both, 50.),
    ] {
        bar = bar.child(segment(format!("{prefix}-{suffix}"), label, current == view,
            move |s| s.send(RoomCommand::CanvasView { view })).min_w(width));
    }
    bar
}
