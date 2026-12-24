//! Marquee coordinates are measured in unscrolled track points, the same
//! coordinate system used for lane hit testing when rows have custom heights.
use super::*;

#[derive(Clone, Copy)]
pub(in crate::rune_studio::timeline::tracks) enum Row {
    Media(i32, bool),
    Overlays(usize),
}

impl Row {
    fn top(self, s: &Studio, view: View) -> f32 {
        match self {
            Self::Media(l, a) => row_geometry(s, view)
                .iter()
                .find(|r| r.0 == (l, a))
                .map_or(0., |r| r.1),
            Self::Overlays(i) => i as f32 * TEXT_ROW,
        }
    }
    fn lane(self) -> lanes::Row {
        match self {
            Self::Media(l, _) => lanes::Row::Media(l),
            Self::Overlays(i) => lanes::Row::Overlays(i),
        }
    }
    fn items(self, s: &Studio) -> Ids {
        let doc = &s.nle.edit;
        match self {
            Self::Media(l, _) => doc
                .clips
                .iter()
                .filter(|c| c.lane == l)
                .map(|c| c.id.clone())
                .collect(),
            Self::Overlays(i) => text_rows(doc)
                .get(i)
                .into_iter()
                .flatten()
                .map(|t| t.id.clone())
                .collect(),
        }
    }
}

pub(super) struct Marquee {
    base: Ids,
    bounds: [f32; 4],
}
#[derive(Clone, Copy)]
pub(super) struct Menu {
    row: Row,
    gap: bool,
    at: u64,
    x: f32,
    y: f32,
    pub(super) revision: u64,
}

pub(in crate::rune_studio::timeline::tracks) fn context(
    el: El,
    row: Row,
    target: Option<String>,
    view: View,
    dx: f32,
) -> El {
    el.on_secondary_press_local(move |s: &mut Studio, p, tx| {
        if s.nle.reviewed().is_some() {
            return;
        }
        tx.focus("sequence", false);
        s.nle.end_source();
        s.nle.ui.lane_menu = None;
        if let Some(id) = target.as_deref() {
            let mut selected = if contains(s, id) { ids(s) } else { Ids::new() };
            selected.insert(id.to_owned());
            select(s, selected, id);
        }
        let x = dx + p.x;
        let y = row.top(s, view) + p.y + if target.is_some() { 2. } else { 0. };
        let at = (view.first + view.delta(x)).round().max(0.) as u64;
        s.nle.ui.groups.popup = Some(Menu {
            row,
            gap: target.is_none(),
            at,
            x: HEADER + x,
            y: RULER + y - view.vertical.offset,
            revision: s.nle.edit.revision,
        });
    })
}

pub(in crate::rune_studio::timeline::tracks) fn gap(el: El, row: Row, view: View) -> El {
    context(el, row, None, view, 0.)
        .help("Click to seek · Drag to select · Right-click for lane options")
        .on_drag(move |s: &mut Studio, d, tx| {
            if d.cancelled() {
                if let Some(m) = s.nle.ui.groups.marquee.take() {
                    select(s, m.base, "");
                }
                return;
            }
            if s.nle.reviewed().is_some() {
                seek(s, tx, view, d.x, d.phase == Phase::Up);
                return;
            }
            let y0 = row.top(s, view) + d.start_y;
            let x0 = d.start_x;
            if d.phase == Phase::Down {
                tx.focus("sequence", false);
                s.nle.end_source();
                let base = ids(s);
                s.nle.ui.groups.marquee = Some(Marquee {
                    base,
                    bounds: [x0, y0, 0., 0.],
                });
                return;
            }
            let y1 = (y0 + d.dy).clamp(
                view.vertical.offset,
                view.vertical.offset + view.vertical.viewport,
            );
            let x1 = (x0 + d.dx).clamp(0., view.width);
            let Some(m) = s.nle.ui.groups.marquee.as_mut() else {
                return;
            };
            if d.dx.abs() < 3. && d.dy.abs() < 3. {
                if d.phase == Phase::Up {
                    s.nle.ui.groups.marquee = None;
                    select(s, Ids::new(), "");
                    seek(s, tx, view, d.x, true);
                }
                return;
            }
            let (x, y) = (x0.min(x1), y0.min(y1));
            let (right, bottom) = (x0.max(x1), y0.max(y1));
            m.bounds = [x, y, (right - x).max(1.), (bottom - y).max(1.)];
            let mut selected = if tx.mods().cmd || tx.mods().shift {
                m.base.clone()
            } else {
                Ids::new()
            };
            let doc = &s.nle.edit;
            let overlaps = |a, b| view.x(a) <= right && view.x(b) >= x;
            for (i, titles) in text_rows(doc).into_iter().enumerate() {
                if instruments::active(s) { break; }
                let top = i as f32 * TEXT_ROW;
                if top > bottom || top + TEXT_ROW < y {
                    continue;
                }
                selected.extend(
                    titles
                        .iter()
                        .filter(|t| overlaps(t.start, t.end()))
                        .map(|t| t.id.clone()),
                );
            }
            for ((l, audio), top, h) in row_geometry(s, view) {
                if top > bottom || top + h < y {
                    continue;
                }
                selected.extend(
                    doc.clips
                        .iter()
                        .filter(|c| {
                            c.lane == l
                                && (!audio || doc.assets[&c.asset].audio)
                                && overlaps(c.start, c.end())
                        })
                        .map(|c| c.id.clone()),
                );
            }
            select(s, selected, "");
            if d.phase == Phase::Up {
                s.nle.ui.groups.marquee = None;
            }
        })
}

fn dismiss(s: &mut Studio) {
    s.nle.ui.groups.popup = None;
}

fn action(key: &str, label: &str, enabled: bool, run: impl Fn(&mut Studio) + 'static) -> El {
    let (label, keycap) = label.split_once("     ").unwrap_or((label, ""));
    let destructive = matches!(key, "delete" | "ripple");
    let mut item = row()
        .key(format!("timeline-context-{key}"))
        .role("button")
        .label(label)
        .items_center()
        .focusable(true)
        .px(7.)
        .h(23.)
        .radius(4.)
        .hover_fill(color(crate::rune_studio::theme::GRIP_HOVER))
        .press_fill(color(crate::rune_studio::theme::TRACK))
        .child(title(label, 12., 500., if destructive { 0xff747b } else { WHITE }).grow(1.));
    if !keycap.is_empty() {
        item = item.child(title(keycap, 11., 500., GRAY));
    }
    item.on_press(move |s: &mut Studio| {
        let valid = s
            .nle
            .ui
            .groups
            .popup
            .is_some_and(|m| m.revision == s.nle.edit.revision)
            && s.nle.reviewed().is_none();
        dismiss(s);
        if valid {
            run(s);
        }
    })
    .w_full()
    .disabled(!enabled)
}

fn gap_shift(doc: &Edit, lane: i32, at: u64) -> Option<u64> {
    if doc.lane(lane).locked {
        return None;
    }
    let clips = doc.clips.iter().filter(|c| c.lane == lane);
    if clips.clone().any(|c| (c.start..c.end()).contains(&at)) {
        return None;
    }
    let right = clips
        .clone()
        .filter(|c| c.start > at)
        .map(|c| c.start)
        .min()?;
    let left = clips
        .filter(|c| c.end() <= at)
        .map(|c| c.end())
        .max()
        .unwrap_or(0);
    (right > left).then_some(right - left)
}

fn close(s: &mut Studio, lane: i32, at: u64) {
    let doc = &s.nle.edit;
    let Some(delta) = gap_shift(doc, lane, at) else {
        return;
    };
    let mut ops: Vec<_> = doc
        .clips
        .iter()
        .filter(|c| c.lane == lane && c.start > at)
        .map(|c| moved(c, c.start - delta, lane))
        .collect();
    if s.nle.ui.groups.magnetic && lane == 1 {
        follow(doc, &mut ops, &Ids::new());
    }
    if let Err(message) = check_neighbors(doc, &ops) {
        s.nle.status = message.into();
        return;
    }
    s.nle.arrange(&ops, None);
}

fn gap_options(s: &Studio, m: Menu, panel: El) -> El {
    let doc = &s.nle.edit;
    let at = m.at;
    let mut panel = panel
        .child(action(
            "paste",
            "Paste here",
            s.nle.ui.groups.copied.is_some(),
            move |s| {
                if let Some(bundle) = s.nle.ui.groups.copied.take() {
                    bundle.paste_at(s, at);
                    s.nle.ui.groups.copied = Some(bundle);
                }
            },
        ))
        .child(action("title", "Add title here", true, move |s| {
            s.nle.seek(at);
            titles::add(s, false);
        }))
        .child(action(
            "lane",
            "Select lane",
            !m.row.items(s).is_empty(),
            move |s| select(s, m.row.items(s), ""),
        ))
        .child(action("all", "Select all     ⌘A", true, select_all));
    if let Row::Media(l, _) = m.row {
        if gap_shift(doc, l, at).is_some() {
            panel = panel.child(action("close", "Close gap", true, move |s| close(s, l, at)));
        }
    }
    panel.child(action("lane-settings", "Lane options…", true, move |s| {
        lanes::open(s, m.row.lane())
    }))
}

fn item_options(s: &Studio, m: Menu, panel: El) -> El {
    let items = ids(s);
    let doc = &s.nle.edit;
    let editable = !locked(doc, &items);
    let clips = doc.clips.iter().filter(|c| items.contains(&c.id));
    let at = m.at;
    let can_split = clips.clone().any(|c| c.start < at && at < c.end())
        || doc
            .titles
            .iter()
            .any(|t| items.contains(&t.id) && t.start < at && at < t.end());
    let mut panel = panel
        .child(action(
            "split",
            "Split here",
            editable && can_split,
            move |s| {
                s.nle.seek(at);
                super::super::super::split(s);
            },
        ))
        .child(action("copy", "Copy     ⌘C", true, |s| {
            copy(s, false);
        }))
        .child(action("cut", "Cut     ⌘X", editable, |s| {
            copy(s, true);
        }))
        .child(action("duplicate", "Duplicate     ⌘D", editable, duplicate));
    if items.len() > 1 {
        let attached = linked(s, &items);
        panel = panel.child(action(
            "group",
            if attached {
                "Ungroup     ⇧⌘G"
            } else {
                "Group     ⌘G"
            },
            editable,
            move |s| bind(s, !attached),
        ));
    }
    if let Some(c) = clips.clone().next().filter(|_| items.len() == 1) {
        let id = c.id.clone();
        let media = &doc.assets[&c.asset];
        if media.audio && media.video && c.lane > 0 && !c.muted {
            panel = panel.child(action("detach", "Detach audio", editable, move |s| {
                inspector::detach_audio(s, &id)
            }));
        }
        panel = panel
            .child(
                row()
                    .w_full()
                    .gap(3.)
                    .child(
                        action(
                            "ripple-left",
                            "Trim in  Q",
                            editable && can_split,
                            move |s| {
                                s.nle.seek(at);
                                precision::ripple(s, true)
                            },
                        )
                        .grow(1.)
                        .w(0.),
                    )
                    .child(
                        action(
                            "ripple-right",
                            "Trim out  W",
                            editable && can_split,
                            move |s| {
                                s.nle.seek(at);
                                precision::ripple(s, false)
                            },
                        )
                        .grow(1.)
                        .w(0.),
                    ),
            )
            .child(
                row()
                    .w_full()
                    .gap(3.)
                    .child(
                        action("slip-left", "Slip −1", editable, |s| {
                            precision::slip(s, -1)
                        })
                        .grow(1.)
                        .w(0.),
                    )
                    .child(
                        action("slip-right", "Slip +1", editable, |s| precision::slip(s, 1))
                            .grow(1.)
                            .w(0.),
                    ),
            )
            .child(
                row()
                    .w_full()
                    .gap(3.)
                    .child(
                        action("slide-left", "Slide −1", editable, |s| {
                            precision::slide(s, -1)
                        })
                        .grow(1.)
                        .w(0.),
                    )
                    .child(
                        action("slide-right", "Slide +1", editable, |s| {
                            precision::slide(s, 1)
                        })
                        .grow(1.)
                        .w(0.),
                    ),
            );
    }
    let audio = clips.clone().filter(|c| doc.assets[&c.asset].audio);
    if audio.clone().next().is_some() {
        let label = if audio.clone().any(|c| !c.muted) {
            "Mute audio"
        } else {
            "Unmute audio"
        };
        panel = panel.child(action("mute", label, editable, mute));
    }
    panel = panel.child(action("delete", "Delete", editable, |s| {
        super::super::super::remove(s, false)
    }));
    if clips.clone().next().is_some() {
        panel = panel.child(action("ripple", "Ripple delete", editable, |s| {
            super::super::super::remove(s, true)
        }));
    }
    panel
}

pub(in crate::rune_studio::timeline::tracks) fn decorate(
    s: &Studio,
    mut body: El,
    view: View,
) -> El {
    let state = &s.nle.ui.groups;
    if let Some(m) = &state.marquee {
        let [x, y, w, h] = m.bounds;
        if w > 0. && h > 0. {
            body = body.child(
                el().key("timeline-marquee")
                    .absolute(HEADER + x, RULER + y - view.vertical.offset)
                    .size(w, h)
                    .fill(color(MINT).alpha(0.14))
                    .border(1., color(MINT))
                    .radius(2.),
            );
        }
    }
    let Some(m) = state
        .popup
        .filter(|m| m.revision == s.nle.edit.revision && s.nle.reviewed().is_none())
    else {
        return body;
    };
    body.child(
        el().key("timeline-menu-anchor")
            .absolute(m.x, m.y)
            .size(1., 1.),
    )
}

pub(in crate::rune_studio::timeline::tracks) fn menu(s: &Studio, body: El) -> El {
    let Some(m) = s.nle.ui.groups.popup.filter(|m| m.revision == s.nle.edit.revision) else {
        return body;
    };
    let count = ids(s).len();
    let caption = if m.gap || count == 1 {
        timecode(m.at, s.nle.edit.fps)
    } else {
        format!("{count} selected")
    };
    let panel = col()
        .key("timeline-context")
        .role("dialog")
        .label("Timeline actions")
        .instant_changes()
        .w(198.)
        .radius(7.)
        .fill(color(SURFACE))
        .border(1., color(theme::TRANSPORT_BORDER))
        .anchored_fit(
            "timeline-menu-anchor",
            rune::Side::Bottom,
            rune::Align::Start,
            2.,
        )
        .modal(true, dismiss);
    let choices = col().w_full().padding(6.).gap(2.)
        .child(title(caption, 11., 550., GRAY).h(17.));
    let choices = if m.gap {
        gap_options(s, m, choices)
    } else {
        item_options(s, m, choices)
    };
    body.child(panel.child(col().w_full().min_h(0.).shrink().child(choices).scroll(Default::default())))
}
