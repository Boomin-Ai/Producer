//! Build a single typed edit for each pointer release. No media or transcript
//! clones while dragging. A rejected batch never mutates a partially cut lane.
use super::*;

#[derive(Default, Copy, Clone, Debug, PartialEq, Eq)]
pub(in crate::rune_studio::timeline) enum DropMode {
    #[default]
    Safe,
    Insert,
    Overwrite,
    Ripple,
}

impl DropMode {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Safe => "Safe",
            Self::Insert => "Insert",
            Self::Overwrite => "Overwrite",
            Self::Ripple => "Ripple",
        }
    }
    fn next(self) -> Self {
        match self {
            Self::Safe => Self::Insert,
            Self::Insert => Self::Overwrite,
            Self::Overwrite => Self::Ripple,
            Self::Ripple => Self::Safe,
        }
    }
    fn hint(self) -> &'static str {
        match self {
            Self::Safe => "Only drop into open space. Click to enable insert.",
            Self::Insert => "Open a gap and shift later clips on this track. Click for overwrite.",
            Self::Overwrite => "Replace the covered range. Click for ripple.",
            Self::Ripple => "Insert and close the gap when moving a clip. Click for safe drops.",
        }
    }
}
pub(in crate::rune_studio::timeline) fn drop_controls(s: &Studio) -> El {
    let ui = &s.nle.ui;
    row()
        .items_center()
        .gap(1.)
        .child(
            chip(
                "drop-mode",
                ui.drop_mode.label(),
                ui.drop_mode != DropMode::Safe,
                |s| {
                    s.nle.ui.drop_mode = s.nle.ui.drop_mode.next();
                },
            )
            .help(ui.drop_mode.hint()),
        )
        .child(
            chip("timeline-magnet", "Magnetic", ui.groups.magnetic, |s| {
                s.nle.ui.groups.magnetic ^= true;
            })
            .help("Reorder V1 without gaps · Keep titles and upper layers with their shot"),
        )
        .child(
            chip("roll-mode", "Roll", ui.roll, |s| s.nle.ui.roll ^= true)
                .help("Trim both sides of a cut together"),
        )
}

type Plan = std::result::Result<Vec<Op>, &'static str>;

fn tail_id(doc: &Edit, reserved: &str) -> String {
    let mut index = 0;
    loop {
        let id = format!("tail-{}-{index}", doc.revision);
        if id != reserved
            && !doc.clips.iter().any(|c| c.id == id)
            && !doc.titles.iter().any(|t| t.id == id)
        {
            return id;
        }
        index += 1;
    }
}

fn moved(c: &Clip, start: u64) -> Op {
    Op::Move {
        id: c.id.clone(),
        lane: c.lane,
        start,
    }
}

fn min_duration(c: &Clip) -> u64 {
    1u64.max(c.fade_in + c.fade_out)
        .max(c.video_in + c.video_out)
        .max(c.transition.as_ref().map_or(0, |t| t.after()))
}

fn trim(c: &Clip, from: u64, to: u64) -> std::result::Result<Op, &'static str> {
    if to - from < min_duration(c) {
        return Err("Shorten the fades or transition");
    }
    Ok(Op::Trim {
        id: c.id.clone(),
        start: from,
        source_in: c.source_in + (from - c.start),
        duration: to - from,
    })
}

// We only split at most one original per drop. If the middle of a clip is
// replaced, keep its incoming and outgoing fades on the appropriate ends.
fn cover(
    doc: &Edit,
    c: &Clip,
    d: &Clip,
    ops: &mut Vec<Op>,
) -> std::result::Result<(), &'static str> {
    match (c.start < d.start, c.end() > d.end()) {
        (false, false) => ops.push(Op::Delete {
            id: c.id.clone(),
            ripple: false,
        }),
        (true, false) => ops.push(trim(c, c.start, d.start)?),
        (false, true) => ops.push(trim(c, d.end(), c.end())?),
        (true, true) => {
            if c.fade_in.max(c.video_in) > d.start - c.start
                || c.fade_out.max(c.video_out) > c.end() - d.end()
            {
                return Err("Inside fade");
            }
            let right = tail_id(doc, &d.id);
            ops.push(Op::Split {
                id: c.id.clone(),
                at: d.start,
                right: right.clone(),
            });
            ops.push(Op::Trim {
                id: right,
                start: d.end(),
                source_in: c.source_in + (d.end() - c.start),
                duration: c.end() - d.end(),
            });
        }
    }
    Ok(())
}

/// A ripple move first closes the source hole. Plan target placement against
/// those new start times without changing the original until release. The
/// pointer always describes the final timeline time, even on the same lane.
pub(super) fn plan(doc: &Edit, source: Option<&Clip>, dest: &Clip, mode: DropMode) -> Plan {
    let media = doc.assets.get(&dest.asset).ok_or("Unknown media")?;
    if dest.lane == 0 || dest.lane.abs() > 8 {
        return Err("Track limit");
    }
    if doc.lane(dest.lane).locked || source.is_some_and(|s| doc.lane(s.lane).locked) {
        return Err("Locked");
    }
    if dest.lane > 0
        && doc.clips.iter().any(|c| c.lane == dest.lane)
        && doc.audio_lane(dest.lane) == media.video
    {
        return Err(if media.video {
            "Use a picture or empty lane"
        } else {
            "Use an audio or empty lane"
        });
    }
    if dest.lane < 0 && !media.audio {
        return Err("Use a video track");
    }
    if media.video && source.is_some_and(|s| s.lane.signum() != dest.lane.signum()) {
        return Err("Keep linked media together");
    }
    let mut ops = Vec::new();
    if mode == DropMode::Safe {
        if let Some(reason) = blocked(doc, source.unwrap_or(dest), dest) {
            return Err(reason);
        }
    } else {
        if dest.transition.is_some()
            || source.is_some_and(|s| {
                doc.clips
                    .iter()
                    .any(|c| c.lane == s.lane && c.start == s.end() && c.transition.is_some())
            })
        {
            return Err("Linked transition");
        }
        for c in &doc.clips {
            if c.id == dest.id {
                continue;
            }
            let start = if let Some(s) = source
                .filter(|s| mode == DropMode::Ripple && c.lane == s.lane && c.start >= s.end())
            {
                c.start - s.duration
            } else {
                c.start
            };
            if c.lane != dest.lane || start + c.duration <= dest.start {
                if start != c.start {
                    ops.push(moved(c, start));
                }
            } else if mode == DropMode::Overwrite {
                if c.transition.is_some() && (dest.start..=dest.end()).contains(&start) {
                    return Err("Linked transition");
                }
                if start < dest.end() {
                    cover(doc, c, dest, &mut ops)?;
                }
            } else if start < dest.start {
                let offset = dest.start - start;
                if offset
                    < c.fade_in
                        .max(c.video_in)
                        .max(c.transition.as_ref().map_or(0, |t| t.after()))
                    || c.duration - offset < c.fade_out.max(c.video_out)
                {
                    return Err("Inside fade or transition");
                }
                let right = tail_id(doc, &dest.id);
                ops.push(Op::Split {
                    id: c.id.clone(),
                    at: c.start + offset,
                    right: right.clone(),
                });
                if start != c.start {
                    ops.push(moved(c, start));
                }
                ops.push(Op::Move {
                    id: right,
                    start: dest.end(),
                    lane: dest.lane,
                });
            } else {
                if start == dest.start && c.transition.is_some() {
                    return Err("Linked transition");
                }
                if start + dest.duration != c.start {
                    ops.push(moved(c, start + dest.duration));
                }
            }
            if ops.len() >= producer_production_contract::OPERATIONS {
                return Err("Too many affected clips");
            }
        }
    }
    ops.push(if source.is_some() {
        moved(dest, dest.start)
    } else {
        Op::Insert {
            id: dest.id.clone(),
            asset: dest.asset.clone(),
            lane: dest.lane,
            start: dest.start,
            source_in: dest.source_in,
            duration: dest.duration,
        }
    });
    Ok(ops)
}

fn pair<'a>(doc: &'a Edit, c: &'a Clip, start: bool) -> Option<(&'a Clip, &'a Clip)> {
    let other = doc.clips.iter().find(|p| {
        p.lane == c.lane
            && p.id != c.id
            && if start {
                p.end() == c.start
            } else {
                p.start == c.end()
            }
    })?;
    if start {
        Some((other, c))
    } else {
        Some((c, other))
    }
}

pub(super) fn roll(doc: &Edit, c: &mut Clip, start: bool, frame: u64) -> Option<Op> {
    let (left, right) = pair(doc, c, start)?;
    let spare = doc.assets.get(&left.asset)?.frames - left.source_in;
    let tail = right.transition.as_ref().map_or(0, |t| t.after());
    let head = right.transition.as_ref().map_or(0, |t| t.before());
    let occupied = left.transition.as_ref().map_or(0, |t| t.after());
    let next = doc
        .clips
        .iter()
        .find(|c| c.lane == right.lane && c.start == right.end())
        .and_then(|c| c.transition.as_ref())
        .map_or(0, |t| t.before());
    let min = (left.start + min_duration(left).max(head + occupied))
        .max((right.start + head).saturating_sub(right.source_in));
    let max = (right.end() - min_duration(right).max(tail + next))
        .min(left.start + spare.saturating_sub(tail));
    if max < min {
        return None;
    }
    let at = frame.clamp(min, max);
    let op = Op::Roll {
        left: left.id.clone(),
        right: right.id.clone(),
        at,
    };
    align(c, start, at);
    Some(op)
}
fn align(c: &mut Clip, start: bool, at: u64) {
    if start {
        c.source_in = c.source_in + at - c.start;
        c.duration = c.end() - at;
        c.start = at;
    } else {
        c.duration = at - c.start;
    }
}
pub(super) fn neighbor(s: &Studio, doc: &Edit, clip: &Clip) -> Option<Clip> {
    let ui = &s.nle.ui;
    if !ui.roll || ui.drop_hint.is_some() {
        return None;
    }
    let (r, drag) = ui.gesture.as_ref()?;
    if *r != doc.revision || drag.id == clip.id || drag.lane != clip.lane {
        return None;
    }
    let original = doc.clips.iter().find(|c| c.id == drag.id)?;
    let mut next = clip.clone();
    if original.start == clip.end() && original.start != drag.start {
        align(&mut next, false, drag.start);
    } else if original.end() == clip.start && original.end() != drag.end() {
        align(&mut next, true, drag.end());
    } else {
        return None;
    }
    Some(next)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cut(id: &str, start: u64, duration: u64) -> Clip {
        Clip {
            id: id.into(),
            asset: "a".into(),
            lane: 1,
            source_in: 4,
            start,
            duration,
            ..Default::default()
        }
    }
    fn edit() -> Edit {
        let mut doc = Edit::default();
        doc.assets.insert(
            "a".into(),
            Asset {
                id: "a".into(),
                name: "test".into(),
                hash: "d".repeat(64),
                frames: 200,
                video: true,
                audio: true,
                width: 720,
                height: 480,
                ..Default::default()
            },
        );
        doc.clips = vec![cut("a1", 0, 40), cut("a2", 40, 40), cut("a3", 80, 40)];
        doc.validate().unwrap();
        doc
    }
    fn view(doc: &Edit) -> Vec<(u64, u64, u64)> {
        let mut value = doc
            .clips
            .iter()
            .map(|c| (c.start, c.duration, c.source_in))
            .collect::<Vec<_>>();
        value.sort();
        value
    }
    #[test]
    fn drop_inside_media_can_block_split_push_or_cover() {
        let doc = edit();
        let dest = cut("a4", 12, 8);
        assert_eq!(
            plan(&doc, None, &dest, DropMode::Safe).unwrap_err(),
            "Overlap"
        );
        let insert = plan(&doc, None, &dest, DropMode::Insert).unwrap();
        let next = doc.apply(doc.revision, &insert).unwrap();
        assert_eq!(
            view(&next),
            vec![
                (0, 12, 4),
                (12, 8, 4),
                (20, 28, 16),
                (48, 40, 4),
                (88, 40, 4)
            ]
        );
        let replace = plan(&doc, None, &dest, DropMode::Overwrite).unwrap();
        let next = doc.apply(doc.revision, &replace).unwrap();
        assert_eq!(
            view(&next),
            vec![
                (0, 12, 4),
                (12, 8, 4),
                (20, 20, 24),
                (40, 40, 4),
                (80, 40, 4)
            ]
        );
        let replace = plan(&doc, None, &cut("a4", 26, 66), DropMode::Overwrite).unwrap();
        let next = doc.apply(doc.revision, &replace).unwrap();
        assert_eq!(view(&next), vec![(0, 26, 4), (26, 66, 4), (92, 28, 16)]);
        assert_eq!(next.revision, doc.revision + 1);
        assert_eq!(doc.duration(), 120);
    }

    #[test]
    fn ripple_move_closes_old_gap_and_retains_source_offsets_and_locked_tracks() {
        let mut doc = edit();
        let source = &doc.clips[0];
        let dest = cut("a1", 50, 40);
        let plan_ops = plan(&doc, Some(source), &dest, DropMode::Ripple).unwrap();
        let next = doc.apply(doc.revision, &plan_ops).unwrap();
        assert_eq!(
            view(&next),
            vec![(0, 40, 4), (40, 10, 4), (50, 40, 4), (90, 30, 14)]
        );
        let other = Clip { lane: 2, ..dest };
        let cross = plan(&doc, Some(source), &other, DropMode::Ripple).unwrap();
        let next = doc.apply(doc.revision, &cross).unwrap();
        assert_eq!(view(&next), vec![(0, 40, 4), (40, 40, 4), (50, 40, 4)]);
        doc.lanes.entry(2).or_default().locked = true;
        for mode in [
            DropMode::Safe,
            DropMode::Insert,
            DropMode::Ripple,
            DropMode::Overwrite,
        ] {
            assert_eq!(
                plan(&doc, Some(&doc.clips[0]), &other, mode).unwrap_err(),
                "Locked"
            );
        }
    }
    #[test]
    fn roll_moves_both_edges_together_without_consuming_transition_handles() {
        let mut doc = edit();
        doc.clips[1].transition = Some(Transition {
            kind: "wipe".into(),
            frames: 4,
            ..Default::default()
        });
        doc.assets.get_mut("a").unwrap().frames = 52;
        doc.validate().unwrap();
        for (start, to, result) in [(true, 13, 36), (false, 42, 42), (true, 78, 44)] {
            let mut c = doc.clips[usize::from(start)].clone();
            let op = roll(&doc, &mut c, start, to).unwrap();
            let next = doc.apply(doc.revision, &[op]).unwrap();
            assert_eq!(next.clips[0].end(), result);
            assert_eq!(next.clips[1].start, result);
            assert_eq!(next.clips[1].source_in, result - 36);
            assert_eq!(next.clips[usize::from(start)], c);
            assert_eq!(next.duration(), 120);
        }
    }
}
