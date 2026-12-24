//! One selection for media and timed layers. Only explicit groups live in
//! the document. The marquee, clipboard and pointer state belong to this desk.
use super::*;
use std::collections::{BTreeMap, BTreeSet};
mod menu;
pub(super) use menu::{context, decorate, gap, menu as show_menu, Row};

type Ids = BTreeSet<String>;
type Plan = std::result::Result<Vec<Op>, &'static str>;

#[derive(Default)]
pub(crate) struct State {
    project: String,
    timeline: String,
    extras: Ids,
    anchor: String,
    pub(super) duplicate: bool,
    pub(super) magnetic: bool,
    marquee: Option<menu::Marquee>,
    popup: Option<menu::Menu>,
    copied: Option<Bundle>,
}

impl State {
    pub(super) fn moves_with(&self, anchor: &str, other: &str) -> bool {
        self.anchor == anchor && !self.duplicate && self.extras.contains(other)
    }
}

impl Ui {
    /// The clipboard travels with the project. Selection and temporary
    /// gestures belong to the individual timeline.
    pub(crate) fn reset_for_tab(&mut self) {
        let copied = self.groups.copied.take();
        let magnetic = self.groups.magnetic;
        *self = Self::default();
        self.groups.copied = copied;
        self.groups.magnetic = magnetic;
    }
}

fn primary(s: &Studio) -> Option<&str> {
    if s.nle.ui.transition.is_some() || s.nle.reviewed().is_some() {
        return None;
    }
    s.nle
        .selected
        .as_deref()
        .or_else(|| titles::selected(s).map(|t| t.id.as_str()))
}

fn belongs(s: &Studio, anchor: &str) -> bool {
    let g = &s.nle.ui.groups;
    g.anchor == anchor && g.timeline == s.nle.timeline_id() && g.project == s.nle.project_id()
}

pub(super) fn contains(s: &Studio, id: &str) -> bool {
    let Some(at) = primary(s) else {
        return false;
    };
    at == id
        || (belongs(s, at) && s.nle.ui.groups.extras.contains(id))
        || s.nle
            .edit
            .groups
            .iter()
            .any(|group| group.iter().any(|p| p == at) && group.iter().any(|p| p == id))
}

fn expand(doc: &Edit, items: &mut Ids) {
    for group in &doc.groups {
        if group.iter().any(|p| items.contains(p)) {
            items.extend(group.iter().cloned());
        }
    }
}

fn ids(s: &Studio) -> Ids {
    let Some(at) = primary(s) else {
        return Ids::new();
    };
    let mut items = Ids::from([at.to_owned()]);
    if belongs(s, at) {
        items.extend(s.nle.ui.groups.extras.iter().cloned());
    }
    let doc = &s.nle.edit;
    expand(doc, &mut items);
    doc.clips
        .iter()
        .map(|c| &c.id)
        .chain(doc.titles.iter().map(|t| &t.id))
        .filter(|id| items.contains(*id))
        .cloned()
        .collect()
}

pub(crate) fn multiple(s: &Studio) -> bool {
    let Some(at) = primary(s) else {
        return false;
    };
    (belongs(s, at) && !s.nle.ui.groups.extras.is_empty())
        || s.nle
            .edit
            .groups
            .iter()
            .any(|g| g.iter().any(|id| id == at))
}

pub(crate) fn clear(s: &mut Studio) {
    let ui = &mut s.nle.ui;
    ui.groups.extras.clear();
    ui.groups.anchor.clear();
    ui.groups.marquee = None;
    ui.groups.popup = None;
    ui.groups.duplicate = false;
    ui.gesture = None;
    ui.text_gesture = None;
    ui.drop_hint = None;
}

fn select(s: &mut Studio, mut items: Ids, preferred: &str) {
    let doc = &s.nle.edit;
    expand(doc, &mut items);
    let first = items
        .take(preferred)
        .or_else(|| items.pop_first())
        .unwrap_or_default();
    if first.is_empty() {
        s.nle.selected = None;
        s.nle.ui.title = None;
    } else if doc.titles.iter().any(|t| t.id == first) {
        titles::select_here(s, &first);
    } else {
        if s.nle.selected.as_ref() != Some(&first) {
            s.nle.ui.transcript_page = 0;
        }
        s.nle.selected = Some(first.clone());
        s.nle.ui.title = None;
    }
    s.nle.ui.transition = None;
    s.nle.ui.groups.project = s.nle.project_id().to_string();
    s.nle.ui.groups.timeline = s.nle.timeline_id().to_string();
    s.nle.ui.groups.anchor = first;
    s.nle.ui.groups.extras = items;
}

pub(crate) fn select_all(s: &mut Studio) {
    if instruments::active(s) {
        let lane = instruments::lane(s);
        let ids = s.nle.edit.clips.iter().filter(|c| Some(c.lane)==lane).map(|c|c.id.clone()).collect();
        return select(s, ids, "");
    }
    let doc = &s.nle.edit;
    let hidden = music_row::hidden(s);
    let all = doc
        .clips
        .iter()
        .filter(|c| !hidden.contains(&c.lane))
        .map(|c| c.id.clone())
        .chain(doc.titles.iter().map(|t| t.id.clone()))
        .collect();
    select(s, all, "");
}

// Command toggles an entire linked unit, Shift adds the range on its lane.
// Plain pressing a selected item retains the others for a group drag.
pub(super) fn begin(s: &mut Studio, id: &str, mods: rune::Mods) -> bool {
    let mut items = ids(s);
    let doc = &s.nle.edit;
    if mods.cmd && items.contains(id) {
        let mut drop = Ids::from([id.to_owned()]);
        expand(doc, &mut drop);
        items.retain(|p| !drop.contains(p));
        select(s, items, "");
        return false;
    }
    if mods.shift {
        let find = |id: &str| doc.clips.iter().find(|c| c.id == id);
        if let (Some(a), Some(b)) = (primary(s).and_then(find), find(id)) {
            items.extend(
                doc.clips
                    .iter()
                    .filter(|c| {
                        c.lane == a.lane
                            && a.lane == b.lane
                            && (a.start.min(b.start)..=a.start.max(b.start)).contains(&c.start)
                    })
                    .map(|c| c.id.clone()),
            );
        }
    } else if !mods.cmd && !items.contains(id) {
        items.clear();
    }
    items.insert(id.to_owned());
    select(s, items, id);
    s.nle.ui.groups.duplicate = mods.alt;
    true
}

fn locked(doc: &Edit, items: &Ids) -> bool {
    doc.clips
        .iter()
        .any(|c| items.contains(&c.id) && doc.lane(c.lane).locked)
}

fn linked(s: &Studio, items: &Ids) -> bool {
    s.nle
        .edit
        .groups
        .iter()
        .any(|g| g.len() == items.len() && g.iter().all(|id| items.contains(id)))
}

fn bind(s: &mut Studio, link: bool) {
    let items = ids(s);
    if items.len() < 2 || locked(&s.nle.edit, &items) {
        s.nle.status = "Select two or more unlocked items".into();
        return;
    }
    let mut groups = s.nle.edit.groups.clone();
    groups.retain(|g| !g.iter().any(|id| items.contains(id)));
    if link {
        groups.push(items.into_iter().collect());
    }
    s.nle.arrange(&[], Some(groups));
    if !link {
        clear(s);
    }
}

pub(crate) fn group(s: &mut Studio) {
    bind(s, true);
}
pub(crate) fn ungroup(s: &mut Studio) {
    bind(s, false);
}

pub(crate) fn toolbar(s: &Studio) -> El {
    if !multiple(s) {
        return el().size(0., 0.);
    }
    let items = ids(s);
    let attached = linked(s, &items);
    let label = if attached { "Ungroup" } else { "Group" };
    chip(
        "timeline-group",
        &format!("{label} {}", items.len()),
        attached,
        move |s| bind(s, !attached),
    )
    .help("Edit selected items together · ⌘G / ⇧⌘G")
    .disabled(locked(&s.nle.edit, &items))
}

pub(crate) fn remove(s: &mut Studio, ripple: bool) -> bool {
    if !multiple(s) && ((!s.nle.ui.groups.magnetic && !ripple) || primary(s).is_none()) {
        return false;
    }
    let items = ids(s);
    let doc = &s.nle.edit;
    let mut ops = Vec::new();
    if s.nle.ui.groups.magnetic || ripple {
        // Plan all offsets first. This lets us reject ripples that would
        // otherwise desynchronise another linked selection.
        for c in doc
            .clips
            .iter()
            .filter(|c| (c.lane == 1 || ripple) && !items.contains(&c.id))
        {
            let delta: u64 = doc
                .clips
                .iter()
                .filter(|p| p.lane == c.lane && p.end() <= c.start && items.contains(&p.id))
                .map(|p| p.duration)
                .sum();
            if delta > 0 {
                ops.push(Op::Move {
                    id: c.id.clone(),
                    lane: c.lane,
                    start: c.start - delta,
                });
            }
        }
        if s.nle.ui.groups.magnetic {
            let mut exclude = items.clone();
            exclude.extend(ops.iter().filter_map(|op| {
                if let Op::Move { id, .. } = op {
                    Some(id.clone())
                } else {
                    None
                }
            }));
            follow(doc, &mut ops, &exclude);
        }
        if let Err(message) = check_neighbors(doc, &ops) {
            s.nle.status = message.into();
            return true;
        }
    }
    let mut clips: Vec<_> = doc.clips.iter().filter(|c| items.contains(&c.id)).collect();
    clips.sort_unstable_by_key(|c| std::cmp::Reverse(c.start));
    let mut deletes: Vec<_> = clips
        .into_iter()
        .map(|c| Op::Delete {
            id: c.id.clone(),
            ripple: false,
        })
        .collect();
    deletes.extend(
        doc.titles
            .iter()
            .filter(|t| items.contains(&t.id))
            .map(|t| Op::DeleteTitle { id: t.id.clone() }),
    );
    deletes.extend(ops);
    let revision = doc.revision;
    s.nle.arrange(&deletes, None);
    if revision != s.nle.edit.revision {
        clear(s);
        s.nle.ui.title = None;
    }
    true
}

pub(crate) fn split(s: &mut Studio) -> bool {
    if !multiple(s) {
        return false;
    }
    let items = ids(s);
    let doc = &s.nle.edit;
    let at = s.nle.position;
    if locked(doc, &items) {
        s.nle.status = "Selection contains a locked lane".into();
        return true;
    }
    let mut ops = vec![];
    let mut groups = doc.groups.clone();
    for c in doc
        .clips
        .iter()
        .filter(|c| items.contains(&c.id) && c.start < at && c.end() > at)
    {
        ops.push(Op::Split {
            id: c.id.clone(),
            at,
            right: fresh_id(),
        });
    }
    for t in doc
        .titles
        .iter()
        .filter(|t| items.contains(&t.id) && t.start < at && t.end() > at)
    {
        let (mut left, mut right) = (t.clone(), t.clone());
        right.id = fresh_id();
        left.style.animation.exit = None;
        right.style.animation.enter = None;
        left.trim_to(t.start, at - t.start);
        right.trim_to(at, t.end() - at);
        if let Some(g) = groups.iter_mut().find(|g| g.contains(&t.id)) {
            g.push(right.id.clone());
        }
        ops.push(Op::Title { value: left });
        ops.push(Op::Title { value: right });
    }
    if ops.is_empty() {
        s.nle.status = "Place the playhead inside a selected item".into();
    } else {
        s.nle.arrange(&ops, Some(groups));
    }
    true
}

fn fresh_id() -> String {
    format!("item-{}", uuid::Uuid::new_v4().simple())
}

struct Bundle {
    clips: Vec<Clip>,
    titles: Vec<Title>,
    groups: Vec<Vec<String>>,
    start: u64,
    end: u64,
    selected: String,
    project: String,
}

impl Bundle {
    fn capture(s: &Studio) -> Option<Self> {
        let doc = &s.nle.edit;
        let items = ids(s);
        let mut clips: Vec<_> = doc
            .clips
            .iter()
            .filter(|c| items.contains(&c.id))
            .cloned()
            .collect();
        for c in &mut clips {
            if c.transition.is_some()
                && !doc
                    .clips
                    .iter()
                    .any(|p| p.lane == c.lane && p.end() == c.start && items.contains(&p.id))
            {
                c.transition = None;
            }
        }
        let titles: Vec<_> = doc
            .titles
            .iter()
            .filter(|t| items.contains(&t.id))
            .cloned()
            .collect();
        let groups = doc
            .groups
            .iter()
            .filter(|g| g.iter().all(|p| items.contains(p)))
            .cloned()
            .collect();
        let start = clips
            .iter()
            .map(|c| c.start)
            .chain(titles.iter().map(|t| t.start))
            .min()?;
        let end = clips
            .iter()
            .map(|c| c.end())
            .chain(titles.iter().map(|t| t.end()))
            .max()?;
        Some(Self {
            clips,
            titles,
            groups,
            start,
            end,
            selected: primary(s)?.to_owned(),
            project: s.nle.project_id().into(),
        })
    }

    fn paste_at(&self, s: &mut Studio, at: u64) {
        let doc = &s.nle.edit;
        // The first fully compatible offset wins. Never distribute individual
        // items of a selection onto unrelated lanes when the playhead is busy.
        let shift = std::iter::once(0)
            .chain((1..8).flat_map(|x| [x, -x]))
            .find(|shift| {
                self.clips.iter().all(|c| {
                    let lane = c.lane + shift;
                    let start = c.start - self.start + at;
                    lane.abs() <= 8
                        && lane.signum() == c.lane.signum()
                        && !doc.lane(lane).locked
                        && !doc.clips.iter().any(|other| {
                            other.lane == lane
                                && ((other.start < start + c.duration && start < other.end())
                                    || lane > 0
                                        && doc.assets.get(&other.asset).map(|a| a.video)
                                            != doc.assets.get(&c.asset).map(|a| a.video))
                        })
                })
            });
        if let Some(offset) = shift {
            self.paste(s, at, offset);
        } else {
            s.nle.status = "No compatible unlocked lanes have room here.".into();
        }
    }

    fn paste(&self, s: &mut Studio, at: u64, shift: i32) {
        if s.nle.project_id() != self.project {
            s.nle.status = "Copy from this project first".into();
            return;
        }
        let mut names = BTreeMap::new();
        let mut ops = Vec::new();
        for c in &self.clips {
            let id = fresh_id();
            let lane = c.lane + shift;
            if lane.signum() != c.lane.signum() || lane.abs() > 8 {
                s.nle.status = "Keep all media on compatible lanes".into();
                return;
            }
            names.insert(c.id.clone(), id.clone());
            ops.push(Op::Insert {
                id: id.clone(),
                asset: c.asset.clone(),
                start: c.start - self.start + at,
                source_in: c.source_in,
                duration: c.duration,
                lane,
            });
            if c.grade != Grade::default() {
                ops.push(Op::Grade {
                    id: id.clone(),
                    value: c.grade.clone(),
                });
            }
            if c.transform != Default::default() {
                ops.push(Op::Transform {
                    id: id.clone(),
                    value: c.transform.clone(),
                });
            }
            if c.crop != Crop::default() {
                ops.push(Op::Crop {
                    id: id.clone(),
                    value: c.crop,
                    portrait: false,
                });
            }
            if let Some(v) = c.portrait {
                ops.push(Op::Crop {
                    id: id.clone(),
                    value: v,
                    portrait: true,
                });
            }
            if c.muted || c.gain_db != 0. {
                ops.push(Op::Audio {
                    id: id.clone(),
                    gain_db: c.gain_db,
                    muted: c.muted,
                });
            }
            if c.fade_in + c.fade_out + c.video_in + c.video_out > 0 {
                ops.push(Op::Fades {
                    id: id.clone(),
                    fade_in: c.fade_in,
                    fade_out: c.fade_out,
                    video_in: c.video_in,
                    video_out: c.video_out,
                });
            }
            if c.transition.is_some() {
                ops.push(Op::Transition {
                    id,
                    value: c.transition.clone(),
                });
            }
        }
        for t in &self.titles {
            let id = fresh_id();
            names.insert(t.id.clone(), id.clone());
            ops.push(Op::Title {
                value: Title {
                    id,
                    start: t.start - self.start + at,
                    ..t.clone()
                },
            });
        }
        let mut groups = s.nle.edit.groups.clone();
        groups.extend(
            self.groups
                .iter()
                .map(|g| g.iter().map(|id| names[id].clone()).collect()),
        );
        let rev = s.nle.edit.revision;
        s.nle.arrange(&ops, Some(groups));
        if rev != s.nle.edit.revision {
            let selected = names.get(&self.selected).cloned().unwrap_or_default();
            select(s, names.into_values().collect(), &selected);
            s.nle.seek(at);
        }
    }
}

pub(crate) fn copy(s: &mut Studio, cut: bool) -> bool {
    let Some(bundle) = Bundle::capture(s) else {
        return false;
    };
    if cut {
        let rev = s.nle.edit.revision;
        super::super::remove(s, false);
        if rev == s.nle.edit.revision {
            return true;
        }
    }
    s.nle.status = format!(
        "{} {} items",
        if cut { "Cut" } else { "Copied" },
        bundle.clips.len() + bundle.titles.len()
    );
    s.nle.ui.groups.copied = Some(bundle);
    true
}

pub(crate) fn paste(s: &mut Studio) -> bool {
    let Some(bundle) = s.nle.ui.groups.copied.take() else {
        return false;
    };
    bundle.paste_at(s, s.nle.position);
    s.nle.ui.groups.copied = Some(bundle);
    true
}

pub(crate) fn duplicate(s: &mut Studio) {
    let Some(bundle) = Bundle::capture(s) else {
        return;
    };
    bundle.paste_at(s, bundle.end);
}

fn moved(c: &Clip, start: u64, lane: i32) -> Op {
    Op::Move {
        id: c.id.clone(),
        start,
        lane,
    }
}

// A secondary layer is connected at its first frame. Long-running music beds
// are left alone unless the editor explicitly groups them with a shot.
fn follow(doc: &Edit, ops: &mut Vec<Op>, excluded: &Ids) {
    let mut extra = Vec::new();
    for op in ops.iter() {
        let Op::Move { id, start, lane: 1 } = op else {
            continue;
        };
        let Some(src) = doc.clips.iter().find(|c| c.id == *id && c.lane == 1) else {
            continue;
        };
        let range = src.start..src.end();
        let anchor = |p: u64| start + (p - src.start);
        for t in doc
            .titles
            .iter()
            .filter(|t| range.contains(&t.start) && !excluded.contains(&t.id))
        {
            extra.push(Op::Title {
                value: Title {
                    start: anchor(t.start),
                    ..t.clone()
                },
            });
        }
        for c in doc
            .clips
            .iter()
            .filter(|c| c.lane > 1 && range.contains(&c.start) && !excluded.contains(&c.id))
        {
            extra.push(moved(c, anchor(c.start), c.lane));
        }
    }
    ops.extend(extra);
}

pub(super) fn magnet_start(doc: &Edit, dest: &Clip) -> u64 {
    doc.clips
        .iter()
        .filter(|c| c.lane == 1 && c.id != dest.id && c.start + c.duration / 2 <= dest.start)
        .map(|c| c.duration)
        .sum()
}

fn magnet_plan(doc: &Edit, source: Option<&Clip>, dest: &Clip) -> Plan {
    if doc.lane(1).locked || source.is_some_and(|c| doc.lane(c.lane).locked) {
        return Err("Locked");
    }
    if !doc.assets.get(&dest.asset).is_some_and(|m| m.video) {
        return Err("Use a picture source");
    }
    if source.is_some_and(|c| c.lane <= 0) {
        return Err("Use a picture lane");
    }
    let mut main: Vec<_> = doc
        .clips
        .iter()
        .filter(|c| c.lane == 1 && c.id != dest.id)
        .collect();
    main.sort_by_key(|c| c.start);
    let mut cursor = 0;
    let mut ops = vec![];
    for c in main {
        if cursor == dest.start {
            cursor += dest.duration;
        }
        if c.start != cursor {
            if c.transition.is_some() {
                return Err("Linked transition");
            }
            ops.push(moved(c, cursor, 1));
        }
        cursor += c.duration;
    }
    if source.is_some() {
        if dest.transition.is_some() {
            return Err("Linked transition");
        }
        ops.push(moved(dest, dest.start, 1));
    } else {
        ops.push(Op::Insert {
            id: dest.id.clone(),
            asset: dest.asset.clone(),
            lane: 1,
            start: dest.start,
            source_in: dest.source_in,
            duration: dest.duration,
        });
    }
    follow(doc, &mut ops, &Ids::from([dest.id.clone()]));
    if ops
        .iter()
        .any(|op| matches!(op,Op::Move{lane,..} if doc.lane(*lane).locked))
    {
        return Err("Locked connected lane");
    }
    Ok(ops)
}

fn translate(doc: &Edit, items: &Ids, delta: i64, shift: i32, copying: bool) -> Plan {
    let mut ops = Vec::new();
    for c in doc.clips.iter().filter(|c| items.contains(&c.id)) {
        let start = c.start.checked_add_signed(delta).ok_or("Before start")?;
        let lane = c.lane + shift;
        if lane.abs() > 8 || lane.signum() != c.lane.signum() {
            return Err("Incompatible lane");
        }
        if doc.lane(lane).locked || doc.lane(c.lane).locked {
            return Err("Locked selection");
        }
        if doc.clips.iter().any(|p| {
            p.lane == lane
                && (copying || !items.contains(&p.id))
                && start < p.end()
                && start + c.duration > p.start
        }) {
            return Err("Overlap");
        }
        ops.push(moved(c, start, lane));
    }
    for t in doc.titles.iter().filter(|t| items.contains(&t.id)) {
        let start = t.start.checked_add_signed(delta).ok_or("Before start")?;
        ops.push(Op::Title {
            value: Title { start, ..t.clone() },
        });
    }
    Ok(ops)
}

pub(super) fn magnetic(s: &Studio) -> bool {
    s.nle.ui.groups.magnetic && !multiple(s) && !s.nle.ui.groups.duplicate
}

// Insert, overwrite and closing a gap may displace unselected neighbours.
// Never silently separate one member of a linked cut from the others.
fn check_neighbors(doc: &Edit, ops: &[Op]) -> std::result::Result<(), &'static str> {
    if doc.groups.is_empty() {
        return Ok(());
    }
    let mut shifts = BTreeMap::new();
    let blocked = "Ungroup the affected cut first";
    for op in ops {
        match op {
            Op::Move { id, start, .. } => {
                if let Some(c) = doc.clips.iter().find(|c| &c.id == id) {
                    shifts.insert(id, *start as i64 - c.start as i64);
                }
            }
            Op::Title { value } => {
                if let Some(t) = doc.titles.iter().find(|t| t.id == value.id) {
                    shifts.insert(&value.id, value.start as i64 - t.start as i64);
                }
            }
            Op::Split { id, .. } | Op::Trim { id, .. } | Op::Delete { id, .. }
                if doc.groups.iter().any(|g| g.contains(id)) =>
            {
                return Err(blocked)
            }
            _ => {}
        }
    }
    for group in &doc.groups {
        let mut offsets = group
            .iter()
            .map(|id| shifts.get(id).copied().unwrap_or_default());
        if let Some(delta) = offsets.next() {
            if offsets.any(|d| d != delta) {
                return Err(blocked);
            }
        }
    }
    Ok(())
}

pub(super) fn plan(s: &Studio, source: Option<&Clip>, dest: &Clip) -> Plan {
    let doc = &s.nle.edit;
    if let Some(src) = source {
        let copying = s.nle.ui.groups.duplicate;
        if copying || multiple(s) {
            return translate(
                doc,
                &ids(s),
                dest.start as i64 - src.start as i64,
                dest.lane - src.lane,
                copying,
            );
        }
    }
    let ops = if s.nle.ui.groups.magnetic && dest.lane == 1 {
        magnet_plan(doc, source, dest)?
    } else {
        editing::plan(doc, source, dest, s.nle.ui.drop_mode)?
    };
    check_neighbors(doc, &ops)?;
    Ok(ops)
}

pub(super) fn label(s: &Studio, original: Option<&Clip>, dest: &Clip) -> &'static str {
    if original.is_some() && s.nle.ui.groups.duplicate {
        "Duplicate"
    } else if original.is_some() && multiple(s) {
        "Move selection"
    } else if dest.lane == 1 && s.nle.ui.groups.magnetic {
        "Magnetic"
    } else {
        s.nle.ui.drop_mode.label()
    }
}

fn place(s: &mut Studio, plan: Plan, delta: i64, shift: i32) {
    let copying = std::mem::take(&mut s.nle.ui.groups.duplicate);
    match plan {
        Err(reason) => s.nle.status = reason.into(),
        Ok(_) if copying => {
            if let Some(bundle) = Bundle::capture(s) {
                bundle.paste(s, bundle.start.saturating_add_signed(delta), shift);
            }
        }
        Ok(ops) => s.nle.arrange(&ops, None),
    }
}

pub(super) fn finish(s: &mut Studio, dest: Clip) {
    let Some(src) = s.nle.edit.clips.iter().find(|p| p.id == dest.id) else {
        return;
    };
    if src == &dest {
        return;
    }
    let result = plan(s, Some(src), &dest);
    let delta = dest.start as i64 - src.start as i64;
    let shift = dest.lane - src.lane;
    place(s, result, delta, shift);
}

pub(super) fn move_title(s: &mut Studio, item: &Title) -> bool {
    if !multiple(s) && !s.nle.ui.groups.duplicate {
        return false;
    }
    let Some(t) = s.nle.edit.titles.iter().find(|t| t.id == item.id) else {
        return true;
    };
    let delta = item.start as i64 - t.start as i64;
    let result = translate(&s.nle.edit, &ids(s), delta, 0, s.nle.ui.groups.duplicate);
    place(s, result, delta, 0);
    true
}

pub(crate) fn nudge(s: &mut Studio, delta: i64) -> bool {
    if !multiple(s) {
        return false;
    }
    match translate(&s.nle.edit, &ids(s), delta, 0, false) {
        Ok(ops) => s.nle.arrange(&ops, None),
        Err(why) => s.nle.status = why.into(),
    }
    true
}

fn mute(s: &mut Studio) {
    let items = ids(s);
    let doc = &s.nle.edit;
    if locked(doc, &items) {
        s.nle.status = "Selection contains a locked lane".into();
        return;
    }
    let eligible = doc
        .clips
        .iter()
        .filter(|c| items.contains(&c.id) && doc.assets[&c.asset].audio);
    let muted = eligible.clone().any(|c| !c.muted);
    let ops: Vec<_> = eligible
        .map(|c| Op::Audio {
            id: c.id.clone(),
            gain_db: c.gain_db,
            muted,
        })
        .collect();
    s.nle.arrange(&ops, None);
}

// Plan once per frame, not once for every visible row and every linked
// waveform. These rectangles never clone or deserialize the project.
#[derive(Default)]
pub(super) struct Preview {
    pub reason: Option<&'static str>,
    clips: BTreeMap<i32, Vec<(u64, u64)>>,
    layers: BTreeMap<String, (u64, u64)>,
}
impl Preview {
    pub fn new(s: &Studio) -> Self {
        let n = &s.nle;
        let doc = &n.edit;
        let mut result = Self::default();
        let plan = if let Some((original, dest)) = moving(s) {
            plan(s, original, dest)
        } else if let Some((rev, t)) = &n.ui.text_gesture {
            if *rev != doc.revision || (!multiple(s) && !n.ui.groups.duplicate) {
                return result;
            }
            let Some(src) = doc
                .titles
                .iter()
                .find(|p| p.id == t.id && p.duration == t.duration)
            else {
                return result;
            };
            translate(
                doc,
                &ids(s),
                t.start as i64 - src.start as i64,
                0,
                n.ui.groups.duplicate,
            )
        } else {
            return result;
        };
        let ops = match plan {
            Err(reason) => {
                result.reason = Some(reason);
                return result;
            }
            Ok(ops) => ops,
        };
        let mut tails = BTreeMap::new();
        for op in ops {
            match op {
                Op::Move { id, start, lane } => {
                    if n.ui.gesture.as_ref().is_some_and(|(_, dest)| dest.id == id) {
                        continue;
                    }
                    if let Some(duration) = tails
                        .get(&id)
                        .copied()
                        .or_else(|| doc.clips.iter().find(|p| p.id == id).map(|c| c.duration))
                    {
                        result
                            .clips
                            .entry(lane)
                            .or_default()
                            .push((start, start + duration));
                    }
                }
                Op::Split { id, at, right } => {
                    if let Some(c) = doc.clips.iter().find(|p| p.id == id) {
                        tails.insert(right, c.end().saturating_sub(at));
                    }
                }
                Op::Title { value } => {
                    result
                        .layers
                        .insert(value.id.clone(), (value.start, value.end()));
                }
                _ => {}
            }
        }
        result
    }

    pub fn media(&self, lane: i32, view: View, strip: El, h: f32) -> El {
        Self::ghost(self.clips.get(&lane).into_iter().flatten(), view, strip, h)
    }

    pub fn overlays(&self, items: &[&Title], view: View, strip: El) -> El {
        if self.layers.is_empty() {
            return strip;
        }
        Self::ghost(
            items.iter().filter_map(|t| self.layers.get(&t.id)),
            view,
            strip,
            TEXT_ROW,
        )
    }

    fn ghost<'a>(
        ranges: impl Iterator<Item = &'a (u64, u64)>,
        view: View,
        mut strip: El,
        h: f32,
    ) -> El {
        for &(start, end) in ranges {
            let x = view.x(start).max(0.);
            let w = view.x(end).min(view.width) - x;
            if w > 1. {
                strip = strip.child(
                    el().absolute(x, 2.)
                        .size(w - 1., h - 4.)
                        .radius(5.)
                        .fill(color(MINT).alpha(0.19))
                        .border(1., color(MINT)),
                );
            }
        }
        strip
    }
}

pub(crate) fn menu_open(s: &Studio) -> bool {
    s.nle
        .ui
        .groups
        .popup
        .is_some_and(|m| m.revision == s.nle.edit.revision)
        && s.nle.reviewed().is_none()
}

pub(crate) fn dismiss_menu(s: &mut Studio) {
    s.nle.ui.groups.popup = None;
}

// A trim through aligned cuts is one edit, including any overlay edges at the
// same frame. Never stretch unrelated members of a staggered selection.
fn trim(doc: &Edit, items: &Ids, left: bool, old: u64, edge: u64) -> Plan {
    let mut ops = vec![];
    let new_range = |start: u64, end: u64| {
        let (a, b) = if left { (edge, end) } else { (start, edge) };
        if a < b {
            Ok((a, b - a))
        } else {
            Err("The trim would remove a selected item")
        }
    };
    for c in doc
        .clips
        .iter()
        .filter(|c| items.contains(&c.id) && if left { c.start == old } else { c.end() == old })
    {
        let (start, duration) = new_range(c.start, c.end())?;
        let source_in = (c.source_in + start)
            .checked_sub(c.start)
            .ok_or("Insufficient source handles")?;
        ops.push(Op::Trim {
            id: c.id.clone(),
            start,
            duration,
            source_in,
        });
    }
    for t in doc
        .titles
        .iter()
        .filter(|t| items.contains(&t.id) && if left { t.start == old } else { t.end() == old })
    {
        let (start, duration) = new_range(t.start, t.end())?;
        let mut value = t.clone();
        value.trim_to(start, duration);
        ops.push(Op::Title { value });
    }
    Ok(ops)
}

pub(super) fn trim_title(s: &mut Studio, item: &Title, left: bool) -> bool {
    if !multiple(s) {
        return false;
    }
    let Some(original) = s.nle.edit.titles.iter().find(|t| t.id == item.id) else {
        return true;
    };
    let items = ids(s);
    if locked(&s.nle.edit, &items) {
        s.nle.status = "Selection contains a locked lane".into();
        return true;
    }
    let at = |t: &Title| if left { t.start } else { t.end() };
    match trim(&s.nle.edit, &items, left, at(original), at(item)) {
        Ok(ops) => s.nle.arrange(&ops, None),
        Err(msg) => s.nle.status = msg.into(),
    }
    true
}

pub(super) fn adjust(s: &mut Studio, mode: Drag, changed: Clip, op: Op) {
    if !multiple(s) {
        s.nle.apply(vec![op]);
        return;
    }
    let doc = &s.nle.edit;
    let items = ids(s);
    if locked(doc, &items) {
        s.nle.status = "Selection contains a locked lane".into();
        return;
    }
    let Some(src) = doc.clips.iter().find(|c| c.id == changed.id) else {
        return;
    };
    let at = s.nle.position;
    match mode {
        Drag::Left | Drag::Right => {
            if s.nle.ui.roll {
                s.nle.status = "Select one ungrouped cut to roll".into();
                return;
            }
            let left = mode == Drag::Left;
            let edge = |c: &Clip| if left { c.start } else { c.end() };
            match trim(doc, &items, left, edge(src), edge(&changed)) {
                Ok(ops) => s.nle.arrange(&ops, None),
                Err(msg) => s.nle.status = msg.into(),
            }
        }
        Drag::Gain | Drag::FadeIn | Drag::FadeOut => {
            let mut ops = vec![op];
            for c in doc
                .clips
                .iter()
                .filter(|c| c.id != src.id && items.contains(&c.id) && doc.assets[&c.asset].audio)
            {
                let mut other = c.clone();
                if mode == Drag::Gain {
                    let db =
                        (c.gain_at(at) + changed.gain_at(at) - src.gain_at(at)).clamp(-96., 24.);
                    ops.push(set_gain(&mut other, at, db));
                } else {
                    if mode == Drag::FadeIn {
                        other.fade_in = changed.fade_in;
                    } else {
                        other.fade_out = changed.fade_out;
                    }
                    ops.push(fades(&other));
                }
            }
            s.nle.arrange(&ops, None);
        }
        Drag::Move(_) => unreachable!("handled by finish"),
    }
}
