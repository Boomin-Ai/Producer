//! Row controls operate on the same revision the operator saw. The
//! linked waveform is only a disclosure, never a second deletable lane.
use super::*;
use producer_production_contract::editorial::Lane;

#[derive(Clone, Copy, PartialEq)]
pub(in crate::rune_studio::timeline) enum Row {
    Media(i32),
    Overlays(usize),
}

impl Row {
    fn key(self) -> String {
        match self {
            Self::Media(l) => format!("lane-options-{l}"),
            Self::Overlays(i) => format!("overlay-options-{i}"),
        }
    }
}

#[derive(Clone, Copy)]
pub(in crate::rune_studio) struct Menu {
    row: Row,
    revision: u64,
    confirm: bool,
}

impl Menu {
    pub(in crate::rune_studio::timeline) fn current(self, s: &Studio) -> bool {
        self.revision == s.nle.edit.revision && s.nle.reviewed().is_none()
    }
}
pub(super) fn available(s: &Studio) -> Option<i32> {
    let n = &s.nle;
    let doc = &n.edit;
    let free = |l: &i32| {
        *l > n.ui.video_tracks
            && !doc.lanes.contains_key(l)
            && !doc.clips.iter().any(|c| c.lane == *l)
    };
    let top = doc
        .lanes
        .keys()
        .copied()
        .chain(doc.clips.iter().map(|c| c.lane))
        .max()
        .unwrap_or(0)
        .max(n.ui.video_tracks);
    (top + 1..=8).chain(1..=top).find(free)
}

pub(super) fn add(s: &mut Studio) {
    if s.nle.reviewed().is_some() {
        return;
    }
    s.nle.end_source();
    let Some(lane) = available(s) else { return };
    s.nle.apply(vec![Op::Lane {
        lane,
        value: Lane {
            reserved: true,
            ..Lane::default()
        },
    }]);
    s.nle.ui.track_y = 0.;
}

pub(super) fn button(s: &Studio, row: Row) -> El {
    let on = s
        .nle
        .ui
        .lane_menu
        .is_some_and(|m| m.row == row && m.revision == s.nle.edit.revision);
    chip(&row.key(), "⋯", on, move |s| {
        s.nle.end_source();
        s.nle.ui.lane_menu = Some(Menu {
            row,
            revision: s.nle.edit.revision,
            confirm: false,
        });
    })
    .px(1.)
    .size(24., 23.)
    .help("Lane options")
    .label("Lane options")
}

fn dismiss(s: &mut Studio) {
    s.nle.ui.lane_menu = None;
}

fn delete(s: &mut Studio, menu: Menu) {
    dismiss(s);
    let n = &mut s.nle;
    if n.edit.revision != menu.revision || n.reviewed().is_some() {
        return;
    }
    match menu.row {
        Row::Media(lane) => {
            if n.edit.lane(lane).locked {
                return;
            }
            // Migrate old view-only blanks before clearing a middle row.
            let mut ops = Vec::new();
            for l in (1..=n.ui.video_tracks).chain((1..=n.ui.audio_tracks).map(|i| -i)) {
                if l != lane
                    && !n.edit.lanes.contains_key(&l)
                    && !n.edit.clips.iter().any(|c| c.lane == l)
                {
                    ops.push(Op::Lane {
                        lane: l,
                        value: Lane {
                            reserved: true,
                            ..Lane::default()
                        },
                    });
                }
            }
            if n.edit.lanes.contains_key(&lane) || n.edit.clips.iter().any(|c| c.lane == lane) {
                ops.push(Op::DeleteLane { lane });
            }
            if !ops.is_empty() {
                n.apply(ops);
                if n.edit.revision == menu.revision {
                    return;
                }
            }
            n.ui.video_tracks = 0;
            n.ui.audio_tracks = 0;
            if lane > 0 {
                n.ui.expanded_lanes &= !(1 << lane);
            }
        }
        Row::Overlays(i) => {
            let rows = text_rows(&n.edit);
            let Some(items) = rows.get(i) else {
                return;
            };
            let ops = items
                .iter()
                .map(|t| Op::DeleteTitle { id: t.id.clone() })
                .collect::<Vec<_>>();
            n.apply_overlay_deletions(&ops);
            if n.ui.title.is_some() && titles::selected(s).is_none() {
                s.nle.ui.title = None;
            }
        }
    }
}

pub(super) fn popup(s: &Studio) -> Option<El> {
    let n = &s.nle;
    let menu = n.ui.lane_menu.filter(|m| m.current(s))?;
    let (count, locked) = match menu.row {
        Row::Media(l) => (
            n.edit.clips.iter().filter(|c| c.lane == l).count(),
            n.edit.lane(l).locked,
        ),
        Row::Overlays(i) => (text_rows(&n.edit).get(i)?.len(), false),
    };
    let label = if locked {
        "Unlock lane to delete".into()
    } else if menu.confirm {
        format!(
            "Delete lane and {count} item{}?",
            if count == 1 { "" } else { "s" }
        )
    } else if count == 0 {
        "Delete lane".into()
    } else {
        "Delete lane…".into()
    };
    let popup = col()
        .instant_changes()
        .fill(color(0x1b1d20))
        .border(1., color(0x41464b))
        .key("lane-menu")
        .role("dialog")
        .label("Lane options")
        .anchored_fit(menu.row.key(), rune::Side::Bottom, rune::Align::Start, 3.)
        .w(202.)
        .padding(6.)
        .gap(6.)
        .radius(7.)
        .modal(true, dismiss);
    if menu.confirm {
        return Some(
            popup.child(title(label, 11., 550., WHITE).h(20.)).child(
                row()
                    .w_full()
                    .gap(5.)
                    .items_center()
                    .child(chip("lane-cancel", "Cancel", false, dismiss).w(89.))
                    .child(
                        chip("lane-confirm", "Delete", false, move |s| delete(s, menu))
                            .w(94.)
                            .fill(color(0x752c31)),
                    ),
            ),
        );
    }
    let mut popup = popup;
    if let Row::Media(lane) = menu.row {
        let audio = n.edit.audio_lane(lane);
        let linked = lane > 0
            && !audio
            && n.edit
                .clips
                .iter()
                .any(|c| c.lane == lane && n.edit.assets[&c.asset].audio);
        if linked {
            let label = if expanded_audio(s, lane) {
                "Combine audio and video"
            } else {
                "Show audio separately"
            };
            popup = popup.child(
                chip(&format!("audio-expand-{lane}"), label, false, move |s| {
                    dismiss(s);
                    if menu.current(s) {
                        s.nle.ui.expanded_lanes ^= 1 << lane;
                    }
                })
                .w_full()
                .help("Only changes the lane display. Audio stays linked."),
            );
        }
        if audio || linked {
            let solo = n.edit.lane(lane).solo;
            popup = popup.child(
                chip(
                    "lane-solo",
                    if solo { "Turn off solo" } else { "Solo audio" },
                    solo,
                    move |s| {
                        dismiss(s);
                        if menu.current(s) {
                            let mut value = s.nle.edit.lane(lane);
                            value.solo ^= true;
                            s.nle.apply(vec![Op::Lane { lane, value }]);
                        }
                    },
                )
                .w_full(),
            );
        }
        popup = popup.child(
            chip(
                "lane-lock",
                if locked { "Unlock lane" } else { "Lock lane" },
                locked,
                move |s| {
                    dismiss(s);
                    if menu.current(s) {
                        let mut value = s.nle.edit.lane(lane);
                        value.locked ^= true;
                        s.nle.apply(vec![Op::Lane { lane, value }]);
                    }
                },
            )
            .w_full(),
        );
    }
    Some(
        popup.child(
            chip("lane-delete", &label, false, move |s| {
                if locked {
                    return;
                }
                if count > 0 {
                    s.nle.ui.lane_menu = Some(Menu {
                        confirm: true,
                        ..menu
                    });
                } else {
                    delete(s, menu);
                }
            })
            .w_full()
            .disabled(locked)
            .fill(color(0x50282c)),
        ),
    )
}
