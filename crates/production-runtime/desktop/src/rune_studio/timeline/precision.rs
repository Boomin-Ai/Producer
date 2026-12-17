//! Private skimming, trim comparison and frame-accurate lane edits.
//! Only a committed edit changes the sequence. The pointer never owns Program.
use super::*;
use crate::nle::{Inspection, ScrubAudio};

#[derive(Default)]
pub(in crate::rune_studio) struct State {
    skim: bool,
    audio: bool,
    hover: Option<Inspection>,
    trim: Option<Box<Comparison>>,
    audition: Option<ScrubAudio>,
}

impl Ui {
    // Drop the isolated workers on transport, document or monitor changes.
    // Keep the operator's preferences independent of the current gesture.
    pub(crate) fn stop_precision(&mut self) {
        self.precision.hover = None;
        self.precision.trim = None;
        self.precision.audition = None;
    }

    pub(crate) fn poll_precision(&mut self) -> bool {
        let state = &mut self.precision;
        let mut changed = state.hover.as_mut().is_some_and(Inspection::first_picture);
        if self.gesture.is_none() {
            changed |= state.trim.take().is_some();
        } else if let Some(pair) = &mut state.trim {
            for preview in &mut pair.pictures {
                changed |= preview.first_picture();
            }
        }
        changed
    }
}

pub(super) fn skim(s: &Studio) -> bool {
    s.nle.ui.precision.skim
}

pub(super) fn audio(s: &Studio) -> bool {
    s.nle.ui.precision.audio
}

pub(super) fn toggle_skim(s: &mut Studio) {
    leave(s);
    s.nle.ui.precision.skim ^= true;
}

pub(super) fn toggle_audio(s: &mut Studio) {
    let state = &mut s.nle.ui.precision;
    state.audio ^= true;
    state.audition = None;
}

pub(super) fn leave(s: &mut Studio) {
    let state = &mut s.nle.ui.precision;
    if state.hover.take().is_some() {
        state.audition = None;
    }
}

pub(super) fn audition(s: &mut Studio, frame: u64) {
    let n = &mut s.nle;
    if !n.ui.precision.audio || !n.can_inspect() || frame >= n.edit.duration() {
        return;
    }
    if n.ui.precision.audition.is_none() {
        n.ui.precision.audition = n.scrub_audio();
    }
    if let Some(audio) = &mut n.ui.precision.audition {
        audio.request(frame);
    }
}

pub(super) fn hover(s: &mut Studio, frame: u64) {
    let n = &s.nle;
    if !n.ui.precision.skim
        || !n.can_inspect()
        || n.ui.gesture.is_some()
        || n.ui.text_gesture.is_some()
        || keyboard::menu_open(s)
        || n.ui.lane_menu.is_some_and(|menu| menu.current(s))
        || n.ui.revision.is_some()
        || n.ui.changing.is_some()
        || n.dialog.is_some()
        || frame >= n.edit.duration()
        || s.editing_docks
    {
        leave(s);
        return;
    }
    let n = &mut s.nle;
    if n.ui.precision.hover.is_none() {
        n.ui.precision.hover = Some(n.inspection(n.edit.clone()));
    }
    if let Some(preview) = &mut n.ui.precision.hover {
        if preview.show(frame) {
            audition(s, frame);
        }
    }
}

pub(super) fn hover_frame(s: &Studio) -> Option<u64> {
    s.nle.ui.precision.hover.as_ref()?.at()
}

struct Comparison {
    ids: [String; 2],
    pictures: [Inspection; 2],
    labels: [&'static str; 2],
}

// Compare the two source frames without dissolves or fades obscuring the cut.
// A free edge has no other camera to compare with, so show its original frame.
fn trim_frames<'a>(
    doc: &'a Edit,
    changed: &'a Clip,
    roll: bool,
    left: bool,
) -> Option<([(&'a Clip, u64); 2], [&'static str; 2])> {
    let old = doc.clips.iter().find(|c| c.id == changed.id)?;
    if !doc.visible(old) || changed.duration == 0 {
        return None;
    }
    if (left && old.end() != changed.end()) || (!left && old.start != changed.start) {
        return None;
    }
    let edge = |c: &Clip| {
        if left {
            c.source_in
        } else {
            c.source_in + c.duration - 1
        }
    };
    let next = doc.clips.iter().find(|c| {
        c.lane == old.lane
            && doc.visible(c)
            && if left {
                c.end() == old.start
            } else {
                c.start == old.end()
            }
    });
    let Some(next) = next else {
        return Some((
            [(old, edge(old)), (old, edge(changed))],
            ["Before", "After"],
        ));
    };
    let other = if left {
        let end = if roll { changed.start } else { next.end() };
        next.source_in + end.checked_sub(next.start + 1)?
    } else {
        let start = if roll { changed.end() } else { next.start };
        (next.source_in + start).checked_sub(next.start)?
    };
    let mut pair = [(old, edge(changed)), (next, other)];
    if left {
        pair.swap(0, 1);
    }
    Some((pair, ["Outgoing", "Incoming"]))
}

fn trim_source(doc: &Edit, clip: &Clip) -> Arc<Edit> {
    // A stable, source-relative document allows repeated moves to reuse the
    // same reader even when the boundary in the tentative edit changes.
    let asset = &doc.assets[&clip.asset];
    let mut c = clip.clone();
    c.start = 0;
    c.source_in = 0;
    c.duration = asset.frames;
    c.transition = None;
    c.video_in = 0;
    c.video_out = 0;
    c.transform.animation = Default::default();
    Arc::new(Edit {
        fps: doc.fps,
        assets: [(
            clip.asset.clone(),
            Asset {
                id: asset.id.clone(),
                name: asset.name.clone(),
                hash: asset.hash.clone(),
                frames: asset.frames,
                width: asset.width,
                height: asset.height,
                video: asset.video,
                audio: asset.audio,
                words: vec![],
            },
        )]
        .into(),
        clips: vec![c],
        ..Default::default()
    })
}

pub(super) fn preview_trim(s: &mut Studio, left: bool) {
    leave(s);
    let n = &mut s.nle;
    if !n.can_inspect() {
        return;
    }
    let Some((rev, changed)) = &n.ui.gesture else {
        return;
    };
    if *rev != n.edit.revision {
        return;
    }
    let Some((frames, labels)) = trim_frames(&n.edit, changed, n.ui.roll, left) else {
        n.ui.precision.trim = None;
        return;
    };
    if !n
        .ui
        .precision
        .trim
        .as_ref()
        .is_some_and(|p| p.ids[0] == frames[0].0.id && p.ids[1] == frames[1].0.id)
    {
        n.ui.precision.trim = Some(Box::new(Comparison {
            ids: frames.map(|(clip, _)| clip.id.clone()),
            pictures: frames.map(|(clip, _)| n.inspection(trim_source(&n.edit, clip))),
            labels,
        }));
    }
    if let Some(compare) = &mut n.ui.precision.trim {
        for (pic, (_, at)) in compare.pictures.iter_mut().zip(frames) {
            pic.show(at);
        }
    }
}

fn badge(label: &str, at: u64, fps: u32, width: f32, height: f32) -> El {
    let stamp = timecode(at, fps);
    let text = if width >= 141. {
        format!("{label}  {stamp}")
    } else {
        label.into()
    };
    el().absolute(4., (height - 23.).max(1.))
        .radius(4.)
        .px(5.)
        .h(19.)
        .items_center()
        .fill(color(BG).alpha(0.9))
        .child(title(text, 10., 600., MINT))
}

// Called exclusively by Timeline viewers. Pinned Program and independent
// source monitors retain their own surfaces even in a four-monitor layout.
pub(in crate::rune_studio) fn picture(s: &Studio, i: usize, w: f32, h: f32) -> Option<El> {
    let n = &s.nle;
    if !n.can_inspect() {
        return None;
    }
    let state = &n.ui.precision;
    if state.hover.is_none() && state.trim.is_none() {
        return None;
    }
    let pane = el()
        .absolute(0., 0.)
        .size(w, h)
        .fill(Color::BLACK)
        .clip_rounded(0.);
    if let Some(pair) = state.trim.as_ref().filter(|_| n.ui.gesture.is_some()) {
        let stack = w < h;
        let width = if stack { w } else { (w * 0.5 - 1.).max(1.) };
        let height = if stack { (h * 0.5 - 1.).max(1.) } else { h };
        let mut body = pane;
        for (side, preview) in pair.pictures.iter().enumerate() {
            let x = if stack {
                0.
            } else {
                (width + 2.) * side as f32
            };
            let y = if stack {
                (height + 2.) * side as f32
            } else {
                0.
            };
            let mut cell = el().absolute(x, y).size(width, height).clip_rounded(0.);
            if let Some(surface) = preview.surface(i) {
                cell = cell.native_surface(surface, SurfaceFit::Fit);
            } else if let Some(c) = n.edit.clips.iter().find(|c| c.id == pair.ids[side]) {
                if let Some(still) = tracks::thumbnail(s, &c.asset, preview.at()?) {
                    cell = cell.pixels_fit(&still, SurfaceFit::Fit);
                } else {
                    let info = if n.online(&c.asset) {
                        "Loading…"
                    } else {
                        "Offline"
                    };
                    cell = cell.center().child(title(info, 11., 500., GRAY));
                }
            }
            body = body.child(cell.child(badge(
                pair.labels[side],
                preview.at()?,
                n.edit.fps,
                width,
                height,
            )));
        }
        return Some(body);
    }
    let p = state.hover.as_ref()?;
    Some(
        pane.native_surface(p.surface(i)?, SurfaceFit::Fit)
            .child(badge("Skim", p.at()?, n.edit.fps, w, h)),
    )
}

// These commands are intentionally single-clip. Multi-selection and named
// groups use their own lane-aware tools, including ordinary comma/period.
fn single(s: &mut Studio) -> bool {
    if s.nle.reviewed().is_some() || s.nle.source_preview() {
        return false;
    }
    if tracks::groups::multiple(s) || titles::selected(s).is_some() || s.nle.ui.transition.is_some()
    {
        s.nle.status = "Select a single clip first.".into();
        return false;
    }
    true
}

fn linked(doc: &Edit, c: &Clip) -> bool {
    doc.groups.iter().any(|g| g.contains(&c.id))
}

pub(super) fn slip(s: &mut Studio, delta: i64) {
    if !single(s) || delta == 0 {
        return;
    }
    let Some(c) = selected(s) else {
        s.nle.status = "Select the clip to slip.".into();
        return;
    };
    if linked(&s.nle.edit, c) {
        s.nle.status = "Ungroup the clip before slipping it.".into();
        return;
    }
    let Some(source_in) = c
        .source_in
        .checked_add_signed(delta)
        .filter(|&at| at + c.duration <= s.nle.edit.assets[&c.asset].frames)
    else {
        s.nle.status = "Slip reached the end of the source.".into();
        return;
    };
    s.nle.apply(vec![Op::Trim {
        id: c.id.clone(),
        start: c.start,
        source_in,
        duration: c.duration,
    }]);
}

fn slide_ops(doc: &Edit, c: &Clip, delta: i64) -> Result<[Op; 3], &'static str> {
    let unavailable = "Slide needs an adjacent clip on each side.";
    let limit = "Slide reached a media or cut boundary.";
    let a = doc
        .clips
        .iter()
        .find(|a| a.lane == c.lane && a.end() == c.start)
        .ok_or(unavailable)?;
    let b = doc
        .clips
        .iter()
        .find(|b| b.lane == c.lane && b.start == c.end())
        .ok_or(unavailable)?;
    if [a, c, b].iter().any(|v| linked(doc, v)) {
        return Err("Ungroup the affected clips before sliding.");
    }
    let start = c.start.checked_add_signed(delta).ok_or(limit)?;
    let end = c.end().checked_add_signed(delta).ok_or(limit)?;
    let incoming = b.source_in.checked_add_signed(delta).ok_or(limit)?;
    if start <= a.start || end >= b.end() {
        return Err(limit);
    }
    Ok([
        Op::Trim {
            id: a.id.clone(),
            start: a.start,
            source_in: a.source_in,
            duration: start - a.start,
        },
        Op::Move {
            id: c.id.clone(),
            start,
            lane: c.lane,
        },
        Op::Trim {
            id: b.id.clone(),
            start: end,
            source_in: incoming,
            duration: b.end() - end,
        },
    ])
}

pub(super) fn slide(s: &mut Studio, delta: i64) {
    if !single(s) || delta == 0 {
        return;
    }
    let Some(c) = selected(s) else {
        s.nle.status = "Select the clip to slide.".into();
        return;
    };
    match slide_ops(&s.nle.edit, c, delta) {
        Ok(ops) => s.nle.apply(ops.into()),
        Err(reason) => s.nle.status = reason.into(),
    }
}

fn ripple_ops(doc: &Edit, c: &Clip, at: u64, left: bool) -> Result<Vec<Op>, &'static str> {
    if !(c.start < at && at < c.end()) {
        return Err("Place the playhead inside the clip.");
    }
    let moving = |other: &Clip| other.lane == c.lane && other.start >= c.end();
    if !doc.groups.is_empty() {
        let follow = doc
            .clips
            .iter()
            .filter(|v| moving(v))
            .map(|v| &v.id)
            .collect::<std::collections::BTreeSet<_>>();
        for group in &doc.groups {
            let count = group.iter().filter(|id| follow.contains(*id)).count();
            if group.contains(&c.id) || (count > 0 && count != group.len()) {
                return Err("Ripple would split a group. Ungroup those items first.");
            }
        }
    }
    let cut = if left { at - c.start } else { c.end() - at };
    let mut ops = vec![Op::Trim {
        id: c.id.clone(),
        start: c.start,
        source_in: c.source_in + if left { cut } else { 0 },
        duration: c.duration - cut,
    }];
    ops.extend(doc.clips.iter().filter(|v| moving(v)).map(|v| Op::Move {
        id: v.id.clone(),
        lane: v.lane,
        start: v.start - cut,
    }));
    Ok(ops)
}

pub(super) fn ripple(s: &mut Studio, left: bool) {
    if !single(s) {
        return;
    }
    let n = &mut s.nle;
    let at = n.position;
    let inside = |c: &&Clip| c.start < at && at < c.end();
    let Some(c) = n
        .edit
        .clips
        .iter()
        .find(|c| Some(&c.id) == n.selected.as_ref())
        .or_else(|| {
            n.edit
                .clips
                .iter()
                .filter(inside)
                .filter(|c| !n.edit.lane(c.lane).locked && !n.edit.lane(c.lane).hidden)
                .max_by_key(|c| c.lane)
        })
    else {
        n.status = "Place the playhead inside an unlocked clip.".into();
        return;
    };
    match ripple_ops(&n.edit, c, at, left) {
        Ok(ops) => {
            let next = if left { c.start } else { at };
            let rev = n.edit.revision;
            n.arrange(&ops, None);
            if n.edit.revision != rev {
                n.seek(next);
            }
        }
        Err(reason) => n.status = reason.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sequence() -> Edit {
        let mut doc = Edit::default();
        doc.assets.insert(
            "m".into(),
            Asset {
                id: "m".into(),
                name: "Road".into(),
                hash: "a".repeat(64),
                frames: 1000,
                width: 1920,
                height: 1080,
                video: true,
                audio: true,
                ..Default::default()
            },
        );
        for (id, lane, start, source_in) in [
            ("a", 1, 0, 20),
            ("b", 1, 80, 200),
            ("c", 1, 160, 500),
            ("song", -1, 160, 700),
        ] {
            doc.clips.push(Clip {
                id: id.into(),
                asset: "m".into(),
                lane,
                start,
                source_in,
                duration: 80,
                ..Default::default()
            });
        }
        doc
    }

    #[test]
    fn slide_preserves_middle_source_and_outer_boundaries_in_both_directions() {
        let doc = sequence();
        let ops = slide_ops(&doc, &doc.clips[1], 6).unwrap();
        let next = doc.apply(0, &ops).unwrap();
        assert_eq!(next.revision, 1);
        assert_eq!(next.clips[0].end(), 86);
        assert_eq!(next.clips[1].source_in, 200);
        assert_eq!(next.clips[1].start, 86);
        assert_eq!(next.clips[1].duration, 80);
        assert_eq!(next.clips[2].start, 166);
        assert_eq!(next.clips[2].source_in, 506);
        assert_eq!(next.clips[2].end(), 240);
        assert_eq!(next.clips[3], doc.clips[3]);
        let reverse = slide_ops(&next, &next.clips[1], -6).unwrap();
        assert_eq!(next.apply(1, &reverse).unwrap().clips, doc.clips);
        assert!(slide_ops(&doc, &doc.clips[0], 1).is_err());
        assert!(slide_ops(&doc, &doc.clips[1], 80).is_err());
    }

    #[test]
    fn ripple_respects_other_lanes_and_cross_lane_groups_and_locks() {
        let mut doc = sequence();
        let ops = ripple_ops(&doc, &doc.clips[1], 100, true).unwrap();
        let next = doc.arrange(&ops, None).unwrap();
        assert_eq!(next.clips[1].source_in, 220);
        assert_eq!(next.clips[1].duration, 60);
        assert_eq!(next.clips[2].start, 140);
        assert_eq!(next.clips[3], doc.clips[3]);
        doc.lanes.entry(1).or_default().locked = true;
        assert!(doc.arrange(&ops, None).is_err());
        assert_eq!(doc.clips[1].source_in, 200);
        doc.lanes.clear();
        doc.groups.push(vec!["song".into(), "c".into()]);
        assert!(ripple_ops(&doc, &doc.clips[1], 100, false).is_err());
        assert!(slide_ops(&doc, &doc.clips[1], 1).is_err());
    }

    #[test]
    fn roll_reuses_both_readers_crossing_the_original_cut_and_cancels_cleanly() {
        let root = tempfile::tempdir().unwrap();
        let mut studio = Studio::new(root.path().into());
        let original = Arc::new(sequence());
        studio.nle.edit = original.clone();
        studio.nle.seek(130);
        studio.nle.ui.roll = true;
        let monitor = studio.nle.surfaces[0].key();
        let mut reader = None;
        for start in [85, 80, 75] {
            let mut changed = original.clips[1].clone();
            changed.start = start;
            changed.duration = 160 - start;
            changed.source_in = 120 + start;
            studio.nle.ui.gesture = Some((0, changed));
            preview_trim(&mut studio, true);
            let pair = studio.nle.ui.precision.trim.as_deref().unwrap();
            let identity = std::ptr::from_ref(pair);
            assert_eq!(*reader.get_or_insert(identity), identity);
            assert_eq!(pair.pictures[0].at(), Some(19 + start));
            assert_eq!(pair.pictures[1].at(), Some(120 + start));
            assert!(picture(&studio, 0, 960., 540.).is_some());
            assert!(picture(&studio, 1, 270., 480.).is_some());
            assert_eq!(studio.nle.position, 130);
            assert!(Arc::ptr_eq(&studio.nle.edit, &original));
        }
        studio.nle.ui.gesture = None;
        assert!(studio.nle.ui.poll_precision());
        assert!(studio.nle.ui.precision.trim.is_none());
        assert!(picture(&studio, 0, 960., 540.).is_none());
        assert_eq!(studio.nle.surfaces[0].key(), monitor);
    }

    #[test]
    fn trim_compares_exact_adjacent_source_frames_and_free_edges() {
        let doc = sequence();
        let mut b = doc.clips[1].clone();
        b.start += 5;
        b.source_in += 5;
        b.duration -= 5;
        let (frames, labels) = trim_frames(&doc, &b, true, true).unwrap();
        assert_eq!(labels, ["Outgoing", "Incoming"]);
        assert_eq!(
            frames.map(|(c, frame)| (c.id.as_str(), frame)),
            [("a", 104), ("b", 205)]
        );
        assert_eq!(trim_frames(&doc, &b, false, true).unwrap().0[0].1, 99);
        let mut last = doc.clips[2].clone();
        last.duration -= 2;
        let (frames, labels) = trim_frames(&doc, &last, false, false).unwrap();
        assert_eq!(labels, ["Before", "After"]);
        assert_eq!(frames.map(|(_, frame)| frame), [579, 577]);
        let mut first = doc.clips[0].clone();
        first.duration -= 3;
        let (frames, _) = trim_frames(&doc, &first, true, false).unwrap();
        assert_eq!(frames.map(|(_, frame)| frame), [96, 197]);
    }
}
