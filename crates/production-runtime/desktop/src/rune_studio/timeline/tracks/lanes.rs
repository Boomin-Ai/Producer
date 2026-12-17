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
    chip(&row.key(), "⋯", on, move |s| open(s, row))
        .px(1.)
        .size(24., 23.)
        .help("Lane options")
        .label("Lane options")
}

pub(super) fn open(s: &mut Studio, row: Row) {
    if s.nle.reviewed().is_some() {
        return;
    }
    s.nle.end_source();
    s.nle.ui.lane_menu = Some(Menu {
        row,
        revision: s.nle.edit.revision,
        confirm: false,
    });
}

pub(super) fn grip(lane: i32, audio: bool, height: f32) -> El {
    el().key(format!("lane-height-{lane}-{audio}"))
        .absolute(4., height - 5.)
        .size(HEADER - 8., 5.)
        .cursor(Cursor::ResizeNs)
        .hover_fill(color(MINT))
        .help("Drag to resize this lane · Right-click the lane for automatic height")
        .role("slider")
        .label("Lane height")
        .range_value(height.into(), 35., 220.)
        .on_set_value(move |s: &mut Studio, v, _| {
            s.nle
                .ui
                .lane_heights
                .insert(lane, (v as f32).clamp(35., 220.));
        })
        .on_drag(move |s: &mut Studio, d, _| {
            if d.phase == Phase::Down {
                d.data = if s.nle.ui.lane_heights.contains_key(&lane) {
                    height
                } else {
                    -height
                };
            } else if d.cancelled() && d.data < 0. {
                s.nle.ui.lane_heights.remove(&lane);
            } else {
                let delta = if d.cancelled() { 0. } else { d.dy };
                s.nle
                    .ui
                    .lane_heights
                    .insert(lane, (d.data.abs() + delta).round().clamp(35., 220.));
            }
        })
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
            n.ui.lane_heights.remove(&lane);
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
        .fill(color(SURFACE))
        .border(1., color(theme::TRANSPORT_BORDER))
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
                            .fill(color(if theme::light() { 0xffdcdd } else { 0x752c31 })),
                    ),
            ),
        );
    }
    let mut popup = popup;
    if let Row::Media(lane) = menu.row {
        let mut sizes = row().gap(3.).w_full();
        for (name, height) in [("Auto", None), ("Small", Some(36.)), ("Tall", Some(124.))] {
            sizes = sizes.child(
                chip(
                    &format!("lane-size-{name}"),
                    name,
                    n.ui.lane_heights.get(&lane).copied() == height,
                    move |s| {
                        dismiss(s);
                        if let Some(h) = height {
                            s.nle.ui.lane_heights.insert(lane, h);
                        } else {
                            s.nle.ui.lane_heights.remove(&lane);
                        }
                    },
                )
                .grow(1.),
            );
        }
        popup = popup
            .child(title("Lane height", 11., 550., GRAY))
            .child(sizes);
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
            .fill(color(if theme::light() { 0xffdcdd } else { 0x50282c })),
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variable_lane_heights_hit_and_scroll_share_geometry() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Studio::new(dir.path().into());
        s.nle.ui.video_tracks = 3;
        s.nle.ui.lane_heights.insert(3, 48.);
        s.nle.ui.lane_heights.insert(2, 120.);
        s.nle.ui.lane_heights.insert(1, 82.);
        let rows = lane_rows(&s);
        assert_eq!(rows, [(3, false), (2, false), (1, false)]);
        let (vertical, _) = vertical_layout(&s, RULER + 162., 1, &rows, false);
        assert_eq!(vertical.limit, TEXT_ROW + 250. - 162.);
        let v = View {
            first: 0.,
            span: 300.,
            width: 900.,
            end: 300,
            vertical,
        };
        assert_eq!(row_geometry(&s, v)[2], ((1, false), TEXT_ROW + 168., 82.));
        for (offset, expected) in [
            (-49., 4),
            (-5., 3),
            (0., 2),
            (119., 2),
            (120., 1),
            (202., -1),
        ] {
            assert_eq!(
                target_lane(&s, v, &rows, (2, false), offset, 120.),
                expected
            );
        }
    }

    #[test]
    fn right_click_header_resize_reset_are_view_only() {
        let dir = tempfile::tempdir().unwrap();
        let mut studio = Studio::new(dir.path().into());
        studio.nle.apply(vec![Op::Lane {
            lane: 1,
            value: Lane {
                reserved: true,
                ..Default::default()
            },
        }]);
        let original = studio.nle.edit.clone();
        let mut ui = rune::Runtime::new(
            studio,
            |s, _| menus(s, panel(s, 900., 390.)),
            (900., 390.),
            rune::Env::default(),
        );
        rune::render::cpu_boot::attach_text(&mut ui.text.atlas);
        ui.frame(0.);
        ui.settle_all();
        let (x, y) = ui.find("lane-height-1-false").unwrap();
        ui.pointer_move(x, y);
        ui.pointer_down(x, y);
        ui.pointer_move(x, y + 30.);
        ui.frame(0.02);
        ui.pointer_up(x, y + 30.);
        ui.frame(0.02);
        ui.settle_all();
        assert_eq!(ui.state.nle.ui.lane_heights[&1], 124.);
        ui.secondary_down(x, y - 18.);
        ui.secondary_up(x, y - 18.);
        ui.frame(0.02);
        ui.settle_all();
        let (x, y) = ui.find("lane-size-Auto").unwrap();
        ui.pointer_down(x, y);
        ui.pointer_up(x, y);
        ui.frame(0.02);
        assert!(ui.state.nle.ui.lane_heights.is_empty());
        assert_eq!(ui.state.nle.edit, original);
    }

    #[test]
    fn isolated_edit_desk_loads_with_timeline_and_inspector() {
        let mut project = crate::model::RoomProject::demo();
        project.room = "timeline-lab".into();
        project.production.id = project.room.clone();
        project.production.title = "Timeline Lab · Road trip".into();
        project.workspace.apply_studio(WorkspaceCommand::EditDesk { enabled: true }).unwrap();
        assert!(project.workspace.panel_mounted(PanelId::Inspector));
        assert!(project.workspace.panel_mounted(PanelId::Timeline));
        let bytes = serde_json::to_vec(&project).unwrap();
        let reopened: crate::model::RoomProject = serde_json::from_slice(&bytes).unwrap();
        reopened.compile().unwrap();
        if let Some(path) = std::env::var_os("PRODUCER_TEST_EDIT_DESK") {
            let mut file = std::fs::File::create_new(path).unwrap();
            std::io::Write::write_all(&mut file, &bytes).unwrap();
        }
    }

    #[test]
    fn road_trip_timeline_panel_and_group_menu() {
        let Some(out) = std::env::var_os("PRODUCER_ROAD_TIMELINE_PNG") else {
            return;
        };
        let root = std::env::var_os("PRODUCER_TEST_ROAD_TRIP").unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut s = Studio::new(dir.path().into());
        s.nle
            .load_monitor_fixture(std::path::Path::new(&root))
            .unwrap();
        setup(Arc::new(|| {}));
        let id = s.nle.edit.clips[1].id.clone();
        s.nle.position = s.nle.edit.clips[1].start + 5;
        let mut ui = rune::Runtime::new(
            s,
            |s, _| menus(s, panel(s, 1200., 362.)),
            (1200., 362.),
            rune::Env::default(),
        );
        rune::render::cpu_boot::attach_text(&mut ui.text.atlas);
        for _ in 0..30 {
            ui.frame(0.02);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        ui.settle_all();
        let base = std::path::Path::new(&out);
        let key = format!("tile-{id}-false");
        let (x, y) = ui.find(&key).expect("visible road-trip clip");
        crate::rune_studio::test_capture::capture(&mut ui, 1200, 362, &base.join("timeline.png"));
        ui.update(|s, _| {
            groups::select_all(s);
        });
        ui.frame(0.02);
        ui.settle_all();
        ui.pointer_move(x, y);
        ui.secondary_down(x, y);
        ui.secondary_up(x, y);
        ui.frame(0.02);
        ui.settle_all();
        for _ in 0..12 {
            ui.frame(0.04);
        }
        assert!(ui.find("timeline-context").is_some());
        crate::rune_studio::test_capture::capture(&mut ui, 1200, 362, &base.join("group-menu.png"));
    }
}
