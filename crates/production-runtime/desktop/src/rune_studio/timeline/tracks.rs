//! Only the visible slice of a clip gets thumbnails or waveform pixels.
//! Long media never creates an element proportional to the source duration.
use super::*;
mod cuts;
mod editing;
mod lanes;
mod navigation;
pub(super) use editing::{drop_controls, DropMode};
pub(in crate::rune_studio) use lanes::Menu as LaneMenu;
use navigation::Vertical;
use std::cell::RefCell;
use std::collections::VecDeque;

const HEADER: f32 = 130.;
const RULER: f32 = 23.;

#[derive(Clone, Copy)]
struct View {
    first: f64,
    span: f64,
    width: f32,
    end: u64,
    vertical: Vertical,
}

impl View {
    fn x(self, frame: u64) -> f32 {
        ((frame as f64 - self.first) * self.width as f64 / self.span) as f32
    }
    fn delta(self, points: f32) -> f64 {
        self.span * f64::from(points / self.width)
    }
    fn frame(self, x: f32) -> u64 {
        (self.first + self.delta(x))
            .round()
            .clamp(0., self.end as f64) as u64
    }
}

// Zero was the original default for an unsaved view. It still means Fit.
fn scale(zoom: f64) -> f64 {
    if zoom > 0. {
        zoom.max(1. / 16.)
    } else {
        1.
    }
}
// Give the last cut space to move under the pointer, even at Fit.
fn pan_limit(end: u64, span: f64) -> f64 {
    (end as f64 - span * 0.60).max(0.)
}

fn span(edit: &Edit, zoom: f64) -> f64 {
    (edit.duration().max(edit.fps as u64) as f64 * 1.035 / scale(zoom)).max(2.)
}

pub(super) fn zoom(s: &mut Studio, factor: f64) {
    s.nle.end_source();
    let n = &mut s.nle;
    let center = n.position as f64;
    let old = span(&n.edit, n.ui.zoom);
    let anchor = ((center - n.ui.first) / old).clamp(0., 1.);
    n.ui.zoom =
        (scale(n.ui.zoom) * factor).clamp(1. / 16., (n.edit.duration() as f64 / 2.).max(1.));
    let next = span(&n.edit, n.ui.zoom);
    n.ui.first = (center - next * anchor).clamp(0., (n.edit.duration() as f64 - next).max(0.));
}

fn seek(s: &mut Studio, tx: &mut Tx, view: View, x: f32, finished: bool) {
    s.nle.end_source();
    tx.focus("sequence", false);
    let frame = view.frame(x);
    if finished {
        s.nle.seek(frame);
    } else {
        s.nle.scrub(frame);
    }
}

fn ruler(s: &Studio, view: View) -> El {
    let n = &s.nle;
    let mut rail = el()
        .key("timeline-ruler")
        .role("slider")
        .label("Seek timeline")
        .size(view.width, RULER)
        .clip_rounded(0.)
        .cursor(Cursor::ResizeEw)
        .range_value(n.position as f64, 0., view.end as f64)
        .range_step(1.)
        .on_set_value(|s: &mut Studio, value, _| {
            s.nle.end_source();
            s.nle.seek(value as u64)
        })
        .on_step(|s: &mut Studio, step, _| {
            s.nle.end_source();
            s.nle
                .seek(s.nle.position.saturating_add_signed(i64::from(step)))
        })
        .on_drag(move |s: &mut Studio, d, tx| {
            if !d.cancelled() {
                seek(s, tx, view, d.x, d.phase == Phase::Up);
            }
        });
    let fps = n.edit.fps as u64;
    let mut major = [
        1,
        2,
        5,
        10,
        15,
        fps,
        fps * 2,
        fps * 5,
        fps * 10,
        fps * 15,
        fps * 30,
        fps * 60,
    ]
    .into_iter()
    .find(|&i| i as f64 >= view.delta(89.))
    .unwrap_or(fps * 60);
    while (major as f64) < view.delta(89.) {
        major *= 2;
    }
    let minor = (major / 5).max(1);
    let mut f = (view.first as u64 / major) * major;
    while view.x(f) < view.width {
        let x = view.x(f);
        rail = rail
            .child(el().absolute(x, 13.).size(1., 10.).fill(color(0x626469)))
            .child(title(timecode(f, n.edit.fps), 10., 500., GRAY).absolute(x + 4., 2.));
        for sub in (minor..major).step_by(minor as usize) {
            rail = rail.child(
                el().absolute(view.x(f + sub), 19.)
                    .size(1., 4.)
                    .fill(color(0x3b3c3e)),
            );
        }
        f += major;
    }
    let px = view.x(n.position);
    rail = rail
        .child(
            el().absolute(px - 5., 2.)
                .size(11., 11.)
                .radius(4.)
                .fill(color(HEAD)),
        )
        .child(
            el().absolute(px, 10.)
                .size(1., RULER - 10.)
                .fill(color(HEAD)),
        );
    row()
        .w_full()
        .h(RULER)
        .child(
            row().items_center().w(HEADER).gap(2.).child(
                chip("edit-add-lane", "+ Lane", false, lanes::add)
                    .disabled(n.reviewed().is_some() || lanes::available(s).is_none())
                    .help("Add a lane for video, images or audio"),
            ),
        )
        .child(rail)
}

fn expanded_audio(s: &Studio, lane: i32) -> bool {
    let ui = &s.nle.ui;
    lane > 0 && (ui.expand_audio ^ (ui.expanded_lanes & (1 << lane) != 0))
}

pub(super) fn any_expanded(s: &Studio) -> bool {
    let ui = &s.nle.ui;
    if ui.expanded_lanes == 0 {
        return ui.expand_audio;
    }
    let doc = display(s);
    doc.clips.iter().any(|c| expanded_audio(s, c.lane) && !doc.audio_lane(c.lane)
        && doc.assets[&c.asset].audio)
}

// Row order is different above and below the video/audio boundary. Linked
// audio rows may even be sparse (e.g. V1 and V3 have audio but V2 does not).
fn lane_rows(s: &Studio) -> Vec<(i32, bool)> {
    let n = &s.nle;
    let doc = display(s);
    let mut visible = std::collections::BTreeSet::new();
    // Preserve empty tracks from older saved views. New explicit lanes
    // live in the document, so deleting a middle lane leaves no phantom row.
    visible.extend(1..=n.ui.video_tracks);
    visible.extend((1..=n.ui.audio_tracks).map(|i| -i));
    visible.extend(doc.lanes.keys().copied());
    visible.extend(doc.clips.iter().map(|c| c.lane));
    if visible.is_empty() && doc.titles.is_empty() {
        visible.insert(1);
    }
    let mut rows: Vec<_> = visible
        .iter()
        .rev()
        .filter(|&&l| l > 0)
        .map(|&l| (l, doc.audio_lane(l)))
        .collect();
    for &lane in visible.iter().filter(|&&l| l > 0) {
        if !doc.audio_lane(lane)
            && expanded_audio(s, lane)
            && doc
                .clips
                .iter()
                .any(|c| c.lane == lane && doc.assets[&c.asset].audio)
        {
            rows.push((lane, true));
        }
    }
    rows.extend(visible.iter().rev().filter(|&&l| l < 0).map(|&l| (l, true)));
    rows
}

fn drop_lane(rows: &[(i32, bool)], from: (i32, bool), y: f32, height: f32) -> i32 {
    let Some(index) = rows.iter().position(|&row| row == from) else {
        return from.0;
    };
    // Use the actual pointer relative to the unchanged source row, even
    // if the user grabbed the clip just inside its top or bottom border.
    let at = index as i32 + (y / height).floor() as i32;
    if at < 0 {
        rows[0].0.max(0) + 1
    } else if let Some(row) = rows.get(at as usize) {
        row.0
    } else {
        (rows[rows.len() - 1].0 - 1).min(-1)
    }
}

fn lane_name(lane: i32) -> String {
    if lane > 0 {
        format!("V{lane}")
    } else {
        format!("A{}", -lane)
    }
}

// Keep pointer feedback cheap even when the edit contains long transcripts.
// The contract still validates the complete transaction on release.
fn blocked(doc: &Edit, source: &Clip, dest: &Clip) -> Option<&'static str> {
    if doc.assets.get(&source.asset).is_some_and(|m| m.video)
        && source.lane.signum() != dest.lane.signum()
    {
        return Some(if source.lane > 0 {
            "Use a video track"
        } else {
            "Use an audio track"
        });
    }
    if dest.lane.abs() > 8 {
        return Some("Track limit");
    }
    if doc.lane(dest.lane).locked {
        return Some("Locked");
    }
    if doc.clips.iter().any(|c| {
        c.id != dest.id && c.lane == dest.lane && dest.start < c.end() && dest.end() > c.start
    }) {
        return Some("Overlap");
    }
    if let Some(transition) = &dest.transition {
        let Some(handles) = doc.cut_handles(dest) else {
            return Some("Needs adjacent cut");
        };
        if transition.frames > handles.limit(transition.alignment) {
            return Some("Short transition handle");
        }
    }
    if (source.lane, source.start) != (dest.lane, dest.start)
        && doc
            .clips
            .iter()
            .any(|c| c.lane == source.lane && c.start == source.end() && c.transition.is_some())
    {
        return Some("Linked transition");
    }
    None
}

fn moving(s: &Studio) -> Option<(Option<&Clip>, &Clip)> {
    let n = &s.nle;
    let (rev, dest) = n.ui.gesture.as_ref()?;
    if n.reviewed().is_some() || *rev != n.edit.revision || n.ui.drop_hint.is_none() {
        return None;
    }
    Some((n.edit.clips.iter().find(|c| c.id == dest.id), dest))
}

fn playhead(s: &Studio, view: View, height: f32, key: String) -> El {
    // Capture the playhead through every row, including occupied tracks.
    // Store the press position once; the line itself moves each repaint.
    let x = view.x(s.nle.position);
    // Leave the ends of trim handles available at a cut under the head.
    let pad = (height * 0.22).min(12.);
    el().absolute(x - 4., 0.)
        .size(9., height)
        .child(el().absolute(4., 0.).size(1., height).fill(color(HEAD)))
        .child(
            el().key(key)
                .absolute(0., pad)
                .size(9., height - 2. * pad)
                .cursor(Cursor::ResizeEw)
                .help("Scrub timeline")
                .hover_fill(color(HEAD).alpha(0.2))
                .on_drag(move |s: &mut Studio, d, tx| {
                    if d.phase == Phase::Down {
                        d.data = x;
                    }
                    if d.cancelled() {
                        s.nle.seek(view.frame(d.data));
                    } else {
                        seek(s, tx, view, d.data + d.dx, d.phase == Phase::Up);
                    }
                }),
        )
}

pub(super) fn scroll_lanes(s: &mut Studio, height: f32, dy: f32) {
    if dy == 0. { return; }
    let doc = display(s);
    let scrollable = height >= 86. && pan_limit(doc.duration(), span(doc, s.nle.ui.zoom)) > 0.;
    let (v, _) = Vertical::new(s.nle.ui.track_y, height, text_rows(doc).len(), lane_rows(s).len(), scrollable, s.panel_view(PanelId::Timeline));
    s.nle.ui.track_y = (v.offset - dy).clamp(0., v.limit);
}

pub(super) fn canvas(s: &Studio, width: f32, height: f32) -> El {
    let n = &s.nle;
    let doc = display(s);
    let end = doc.duration();
    let span = span(doc, n.ui.zoom);
    let max_first = pan_limit(end, span);
    let mut first = n.ui.first.min(max_first);
    if n.playing && !(first..first + span).contains(&(n.position as f64)) {
        first = (n.position as f64 / span)
            .floor()
            .mul_add(span, first % 1.)
            .min(max_first);
    }
    let lanes = lane_rows(s);
    let overlays = text_rows(doc);
    let scrollable = height >= 86. && max_first > 0.;
    let (vertical, h) = Vertical::new(
        n.ui.track_y,
        height,
        overlays.len(),
        lanes.len(),
        scrollable,
        s.panel_view(PanelId::Timeline),
    );
    let view = View {
        vertical,
        first,
        span,
        width: (width - HEADER - 4.).max(1.),
        end,
    };
    let mut body = navigation::attach(col(), view)
        .key("edit-canvas")
        .w_full()
        .h(height)
        .min_h(0.)
        .fill(color(CANVAS))
        .clip_rounded(0.)
        .child(ruler(s, view));
    if doc.duration() == 0 && n.reviewed().is_some() {
        return body.child(title("This draft contains no clips.", 12., 450., GRAY));
    }
    if doc.duration() == 0 && doc.lanes.is_empty() {
        return body.data((0i32, view)).on_drop_files(import_files).child(
            col()
                .w_full()
                .grow(1.)
                .center()
                .gap(6.)
                .child(title("Add media from Assets", 14., 550., WHITE))
                .child(button("timeline-import", "Import media", false, |s| {
                    s.nle.import()
                })),
        );
    }
    let mut tracks = col().key("track-content").instant_changes();
    for (index, items) in overlays.iter().enumerate() {
        tracks = tracks.child(text_row(s, items, view, index));
    }
    for &(lane, audio) in &lanes {
        tracks = tracks.child(track(s, lane, audio, view, h, &lanes));
    }
    body = body.child(vertical.wrap(tracks, width));
    if let Some(menu) = lanes::popup(s) {
        body = body.child(menu);
    }
    if !scrollable {
        return body;
    }
    let thumb = ((span / (span + max_first)) as f32 * view.width)
        .max(12.)
        .min(view.width);
    let at = if max_first > 0. {
        (first / max_first) as f32 * (view.width - thumb)
    } else {
        0.
    };
    body.child(
        row()
            .w_full()
            .h(12.)
            .items_center()
            .child(title(format!("   {} fps", doc.fps), 10., 450., GRAY).w(HEADER))
            .child(
                el().key("edit-scroll")
                    .size(view.width, 10.)
                    .radius(5.)
                    .fill(color(0x171819))
                    .cursor(Cursor::Grab)
                    .child(
                        el().absolute(at, 2.)
                            .size(thumb, 6.)
                            .radius(3.)
                            .fill(color(0x65666a)),
                    )
                    .on_drag(move |s: &mut Studio, d, _| {
                        if d.phase == Phase::Down {
                            d.data = if (at..=at + thumb).contains(&d.x) {
                                d.x - at
                            } else {
                                thumb * 0.5
                            };
                        }
                        if !d.cancelled() {
                            s.nle.ui.first = ((d.x - d.data) / (d.w - thumb).max(1.)).clamp(0., 1.)
                                as f64
                                * max_first;
                        }
                    }),
            ),
    )
}

fn track(s: &Studio, lane: i32, audio: bool, view: View, height: f32, lanes: &[(i32, bool)]) -> El {
    let n = &s.nle;
    let doc = display(s);
    let flags = doc.lane(lane);
    let sound = doc.audio_lane(lane);
    let empty = !doc.clips.iter().any(|c| c.lane == lane);
    let label = if empty {
        format!("{}", lane.abs())
    } else if sound {
        format!("A{}", lane.abs())
    } else if audio {
        format!("↳ V{lane}")
    } else {
        format!("V{lane}")
    };
    let prefix = format!("lane-{lane}-{audio}");
    let linked = !sound
        && lane > 0
        && doc
            .clips
            .iter()
            .any(|c| c.lane == lane && doc.assets[&c.asset].audio);
    let expanded = expanded_audio(s, lane);
    let combined = !audio && linked && !expanded;
    let mut left = row()
        .size(HEADER, height)
        .items_center()
        .px(3.)
        .gap(1.)
        .fill(color(0x121315));
    left = left.child(title(label, 11., 600., WHITE).w(if audio && linked { 33. } else { 23. }));
    let mut buttons = Vec::with_capacity(4);
    if !audio && !empty {
        buttons.push(("Hide", "Hide video", flags.hidden));
    }
    if audio || combined {
        buttons.push(("M", if flags.muted { "Unmute" } else { "Mute" }, flags.muted));
        if flags.solo {
            buttons.push(("S", "Turn off solo", true));
        }
    }
    if flags.locked {
        buttons.push(("L", "Unlock", true));
    }
    for (name, hint, on) in buttons {
        let id = format!("{prefix}-{name}");
        let toggle = move |s: &mut Studio| {
            s.nle.end_source();
            let mut value = s.nle.edit.lane(lane);
            match name {
                "M" => value.muted ^= true,
                "S" => value.solo ^= true,
                "L" => value.locked ^= true,
                _ => value.hidden ^= true,
            }
            s.nle.apply(vec![Op::Lane { lane, value }]);
        };
        let control = match name {
            "L" => tool(
                &id,
                if on { "track-locked" } else { "track-unlocked" },
                if on { "Unlock track" } else { "Lock track" },
                on,
                toggle,
            ),
            "Hide" => tool(
                &id,
                if on { "track-hidden" } else { "track-visible" },
                if on { "Show video" } else { "Hide video" },
                on,
                toggle,
            ),
            _ => chip(&id, name, on, toggle).px(2.).help(hint).label(hint),
        };
        left = left.child(
            control
                .size(if flags.solo && flags.locked { 18. } else { 22. }, 23.)
                .radius(4.),
        );
    }
    left = left.child(el().grow(1.));
    if !audio || sound {
        left = left.child(lanes::button(s, lanes::Row::Media(lane)));
    } else {
        left = left.child(chip(&format!("combine-{lane}"), "Join", false, move |s| {
            s.nle.ui.expanded_lanes ^= 1 << lane;
        }).px(3.).help("Combine audio and video on this lane"));
    }
    let mut strip = el()
        .key(prefix)
        .on_drop_files(import_files)
        .data((lane, view))
        .size(view.width, height)
        .clip_rounded(0.)
        .on_drag(move |s: &mut Studio, d, tx| {
            if !d.cancelled() {
                seek(s, tx, view, d.x, d.phase == Phase::Up);
            }
        });
    // Index only linked cuts once per visible lane. Avoid rescanning the
    // entire edit for every waveform on long, zoomed-out sequences.
    let crossfades: std::collections::BTreeMap<_, _> = n
        .inspector_preview()
        .unwrap_or(doc)
        .clips
        .iter()
        .filter(|c| c.lane == lane)
        .filter_map(|c| {
            c.transition
                .as_ref()
                .filter(|t| t.audio_crossfade)
                .map(|t| (c.start, t))
        })
        .collect();
    for c in doc.clips.iter().filter(|c| c.lane == lane) {
        let asset = &doc.assets[&c.asset];
        if audio && !asset.audio {
            continue;
        }
        if view.x(c.end()) < 0. || view.x(c.start) > view.width {
            continue;
        }
        strip = strip.child(tile(
            s,
            c,
            asset,
            audio,
            view,
            height,
            crossfades.get(&c.end()).copied(),
        ));
    }
    if let Some((original, dest)) = moving(s) {
        let source = original.unwrap_or(dest);
        let new_row = (dest.lane > lanes[0].0 && (lane, audio) == lanes[0])
            || (dest.lane < lanes[lanes.len() - 1].0 && (lane, audio) == lanes[lanes.len() - 1]);
        if new_row || (dest.lane == lane && (!audio || lane < 0 || doc.assets[&source.asset].audio))
        {
            let reason = editing::plan(doc, original, dest, n.ui.drop_mode).err();
            let ink = if reason.is_some() { 0xff896f } else { MINT };
            left = left.fill(color(ink).alpha(0.17));
            strip = strip.fill(color(ink).alpha(0.08));
            let x = view.x(dest.start).clamp(0., (view.width - 2.).max(0.));
            let w = (view.x(dest.end()).min(view.width) - x - 1.).max(2.);
            let (y, h) = if new_row {
                (if dest.lane > 0 { 0. } else { height - 22. }, 22.)
            } else {
                (2., height - 4.)
            };
            let mut ghost = el()
                .key(format!("drop-{}-{audio}", dest.lane))
                .absolute(x, y)
                .size(w, h)
                .radius(5.)
                .clip_rounded(5.)
                .fill(color(ink).alpha(0.22));
            if (original.is_none() || source.lane != dest.lane)
                && !new_row
                && !audio
                && show_strip(s)
                && reason.is_none()
            {
                let step = (h * 1.5).clamp(48., 114.);
                for i in 0..(w / step).ceil() as usize {
                    let dx = i as f32 * step;
                    let at = dest.source_in
                        + view
                            .frame(x + dx)
                            .saturating_sub(dest.start)
                            .min(dest.duration - 1);
                    if let Some(p) = thumbnail(s, &dest.asset, at) {
                        ghost = ghost.child(
                            el().absolute(dx, 0.)
                                .size(step, h)
                                .pixels_fit(&p, SurfaceFit::Fill)
                                .opacity(0.68),
                        );
                    }
                }
            }
            ghost = ghost.child(
                el().absolute(0., 0.)
                    .size(w, h)
                    .border(1.5, color(ink))
                    .radius(5.),
            );
            strip = strip.child(ghost);
            for (time, at) in [(dest.start, x), (dest.end(), view.x(dest.end()))] {
                if !n.ui.free
                    && (time == 0
                        || time == n.position
                        || doc.clips.iter().any(|other| {
                            other.id != dest.id
                                && other.lane == dest.lane
                                && (other.start == time || other.end() == time)
                        }))
                {
                    strip = strip.child(
                        el().key(format!("snap-{lane}-{audio}-{time}"))
                            .absolute(at, 0.)
                            .size(2., height)
                            .fill(color(ink)),
                    );
                }
            }
            let lane_label = lane_name(dest.lane);
            let label = if let Some(reason) = reason {
                format!("{lane_label} · {reason}")
            } else {
                let lead = if new_row { "+ " } else { "" };
                format!(
                    "{lead}{lane_label} · {} · {}",
                    n.ui.drop_mode.label(),
                    timecode(dest.start, doc.fps)
                )
            };
            let tag = (label.len() as f32 * 6.5 + 10.).min(view.width);
            strip = strip.child(
                row()
                    .key(format!("drop-label-{}-{audio}", dest.lane))
                    .absolute(x.min(view.width - tag), y)
                    .size(tag, 18.)
                    .items_center()
                    .px(5.)
                    .radius(4.)
                    .fill(color(ink))
                    .child(title(label, 10., 650., CANVAS)),
            );
        }
    } else if let Some((target, start, end)) = n.ui.drop_hint.filter(|_| n.ui.gesture.is_none()) {
        if lane == target {
            strip = strip.child(
                el().absolute(view.x(start), 1.)
                    .size((view.x(end) - view.x(start)).max(2.), height - 2.)
                    .fill(color(MINT).alpha(0.16))
                    .border(1., color(MINT))
                    .radius(5.),
            );
        }
    }
    strip = strip.child(playhead(s, view, height, format!("head-{lane}-{audio}")));
    if lane > 0 && !audio {
        strip = cuts::paint(s, lane, view, height, strip);
    }
    row()
        .w_full()
        .h(height)
        .min_h(height)
        .child(left.disabled(n.reviewed().is_some()))
        .child(strip)
        .child(
            el().absolute(0., height - 1.)
                .w_full()
                .h(1.)
                .fill(color(LINE)),
        )
}

fn tile(
    s: &Studio,
    clip: &Clip,
    asset: &Asset,
    audio: bool,
    view: View,
    height: f32,
    outgoing: Option<&producer_production_contract::editorial::Transition>,
) -> El {
    let n = &s.nle;
    let doc = display(s);
    let selected = n.selected.as_ref() == Some(&clip.id);
    let rolled = editing::neighbor(s, doc, clip);
    let c =
        n.ui.gesture
            .as_ref()
            .filter(|(rev, c)| *rev == doc.revision && c.id == clip.id && c.lane == clip.lane)
            .map(|(_, c)| c)
            .or(rolled.as_ref())
            .or_else(|| {
                n.inspector_preview()?
                    .clips
                    .iter()
                    .find(|x| x.id == clip.id)
            })
            .unwrap_or(clip);
    let x = view.x(c.start).max(0.);
    let width = (view.x(c.end()).min(view.width) - x - 1.).max(2.);
    let h = height - 4.;
    let id = clip.id.clone();
    let mut tile = el()
        .key(format!("tile-{id}-{audio}"))
        .hover_group()
        .absolute(x, 2.)
        .size(width, h)
        .radius(5.)
        .clip_rounded(5.)
        .cursor(Cursor::Grab)
        .fill(color(if audio { 0x171819 } else { 0x22292d }))
        .help(format!(
            "{}  ·  Drag to move or trim either edge",
            asset.name
        ))
        .on_drag(move |s: &mut Studio, d, tx| {
            edit_drag(s, tx, &id, d, view, height, Drag::Move(audio))
        });
    if n.ui
        .gesture
        .as_ref()
        .is_some_and(|(rev, to)| *rev == doc.revision && to.id == clip.id && clip.lane != to.lane)
    {
        tile = tile.opacity(0.36);
    }
    // Linked sound is part of the same edit object. Expansion only changes
    // the projection, so trim, move, lock, mute, undo and export stay in sync.
    let embedded = !audio && asset.audio && !expanded_audio(s, clip.lane);
    let wave_h = if embedded {
        if waveform_view(s) {
            (h * 0.52).round().clamp(15., 60.)
        } else {
            (h * 0.34).round().clamp(12., 32.)
        }
    } else if audio {
        h
    } else {
        0.
    };
    let picture_h = h - wave_h;
    if !audio && show_strip(s) {
        let w = (picture_h * 1.5).clamp(44., 114.);
        for i in 0..(width / w).ceil() as usize {
            let at = i as f32 * w;
            let frame = c.source_in
                + view
                    .frame(x + at)
                    .saturating_sub(c.start)
                    .min(c.duration.saturating_sub(1));
            if let Some(p) = thumbnail(s, &c.asset, frame) {
                tile = tile.child(
                    el().absolute(at, 0.)
                        .size(w, picture_h)
                        .pixels_fit(&p, SurfaceFit::Fill),
                );
            }
        }
    }
    let outgoing = outgoing.filter(|_| c.end() == clip.end());
    if audio || embedded {
        let mut band = el()
            .absolute(0., picture_h)
            .size(width, wave_h)
            .fill(color(if doc.audible(c) { 0x16232e } else { 0x242428 }));
        if embedded {
            band = band.key(format!("tile-{}-true", clip.id));
        }
        if let Some(peaks) = n.peaks(&c.asset) {
            let source = c.source_in + view.frame(x).saturating_sub(c.start);
            let count = (view.delta(width).ceil() as u64).max(1).min(c.duration);
            let wave = waveform(
                &peaks,
                source,
                count,
                width,
                wave_h,
                &c.linked_audio(outgoing),
                asset,
                doc.audible(c),
            );
            band = band.child(
                el().absolute(0., 0.)
                    .size(width, wave_h)
                    .pixels_fit(&wave, SurfaceFit::Fit),
            );
        }
        tile = tile.child(band);
    }
    let gain_db = c.gain_at(n.position);
    let text = if (audio || embedded) && c.muted {
        format!("Muted · {}", asset.name)
    } else if (audio || embedded) && !doc.audible(c) {
        format!("Track off · {}", asset.name)
    } else if audio || (embedded && gain_db.abs() > 0.05) {
        format!("{}   {:+.1} dB", asset.name, gain_db)
    } else {
        asset.name.clone()
    };
    if width > 32. {
        tile = tile.child(
            row()
                .absolute(0., 0.)
                .size(width, 16.)
                .items_center()
                .px(7.)
                .fill(Color::BLACK.alpha(0.56))
                .child(title(text, 10., 550., WHITE)),
        );
    }
    if n.reviewed().is_some() || doc.lane(clip.lane).locked {
        let id = clip.id.clone();
        return tile.cursor(Cursor::ResizeEw).help("Scrub preview").on_drag(
            move |s: &mut Studio, d, tx| {
                if d.phase == Phase::Down && s.nle.reviewed().is_none() {
                    s.nle.end_source();
                    let n = &mut s.nle;
                    if n.selected.as_ref() != Some(&id) {
                        n.ui.transcript_page = 0;
                    }
                    n.ui.title = None;
                    n.ui.transition = None;
                    n.ui.inspect_audio = audio;
                    n.selected = Some(id.clone());
                }
                if !d.cancelled() {
                    seek(s, tx, view, x + d.x, d.phase == Phase::Up);
                }
            },
        );
    }
    for (start, drag, pos) in [(true, Drag::Left, 0.), (false, Drag::Right, width - 5.)] {
        if width < 14.
            || (start && view.x(c.start) < 0.)
            || (!start && view.x(c.end()) > view.width)
        {
            continue;
        }
        let id = clip.id.clone();
        tile = tile.child(
            el().absolute(pos, 0.)
                .size(5., h)
                .key(format!("trim-{id}-{audio}-{start}"))
                .hover_fill(color(WHITE))
                .cursor(Cursor::ResizeEw)
                .help(if n.ui.roll {
                    "Roll shared cut"
                } else if start {
                    "Trim start"
                } else {
                    "Trim end"
                })
                .on_drag(move |s: &mut Studio, d, tx| edit_drag(s, tx, &id, d, view, height, drag)),
        );
    }
    if (audio || embedded) && width > 32. {
        let line = picture_h + level_y(wave_h, gain_db);
        let id = clip.id.clone();
        let incoming = c.transition.as_ref().filter(|t| t.audio_crossfade);
        let left = (view.x(c.start + incoming.map_or(c.fade_in, |t| t.after())) - x)
            .clamp(12., width - 12.);
        let right = (view
            .x(c.end()
                .saturating_sub(outgoing.map_or(c.fade_out, |t| t.before())))
            - x)
            .clamp(12., width - 12.);
        if right - left > 5. {
            tile = tile.child(
                el().key(format!("gain-{id}"))
                    .absolute(left, line - 3.)
                    .size(right - left, 6.)
                    .cursor(Cursor::ResizeRow)
                    .hover_fill(color(WHITE).alpha(0.22))
                    .help("Drag up or down to change gain")
                    .child(
                        el().absolute(0., 3.)
                            .size(right - left, 1.)
                            .fill(color(WHITE).alpha(0.24)),
                    )
                    .on_drag(move |s: &mut Studio, d, tx| {
                        edit_drag(s, tx, &id, d, view, wave_h + 4., Drag::Gain)
                    }),
            );
        }
        for (mode, pt, linked) in [
            (Drag::FadeIn, c.start + c.fade_in, incoming.is_some()),
            (
                Drag::FadeOut,
                c.end().saturating_sub(c.fade_out),
                outgoing.is_some(),
            ),
        ] {
            if linked {
                continue;
            }
            let pos = view.x(pt) - x;
            if pos < -1. || pos > width + 2. {
                continue;
            }
            let id = clip.id.clone();
            tile = tile.child(
                el().key(format!("fade-{id}-{mode:?}"))
                    .group_opacity(if width < 70. && !selected { 0. } else { 1. }, 1.)
                    .absolute(pos.clamp(8., width - 8.) - 4., line - 4.)
                    .size(8., 8.)
                    .radius(4.)
                    .fill(color(WHITE))
                    .cursor(Cursor::ResizeEw)
                    .help("Drag audio fade")
                    .on_drag(move |s: &mut Studio, d, tx| {
                        edit_drag(s, tx, &id, d, view, height, mode)
                    }),
            );
        }
    }
    tile.child(el().absolute(0., 0.).size(width, h).radius(5.).border(
        if selected { 1.5 } else { 1. },
        color(if selected { WHITE } else { 0x414346 }),
    ))
}

// Native decoding happens on Rune's loader threads. Keep a small working set
// of weak-cache handles alive across repaints; never decode JPEGs on a drag.
type Thumbs = (rune::ImageCache, VecDeque<(Arc<[u8]>, rune::Image)>);
thread_local! {
    static THUMBS: RefCell<Option<Thumbs>> = const { RefCell::new(None) };
    static WAVES: RefCell<VecDeque<(WaveKey, rune::Pixels)>> = const { RefCell::new(VecDeque::new()) };
}

pub(super) fn setup(wake: Waker) {
    THUMBS.with(|cache| {
        *cache.borrow_mut() = Some((rune::ImageCache::new(wake), VecDeque::new()));
    });
}

pub(super) fn thumbnail(s: &Studio, id: &str, frame: u64) -> Option<rune::Pixels> {
    decoded_thumb(s.nle.thumbnail(id, frame)?)
}

pub(super) fn decoded_thumb(bytes: Arc<[u8]>) -> Option<rune::Pixels> {
    THUMBS.with(|cache| {
        let mut cache = cache.borrow_mut();
        let (loader, entries) = cache.as_mut()?;
        let entry = entries
            .iter()
            .position(|(b, _)| Arc::ptr_eq(b, &bytes))
            .and_then(|idx| entries.remove(idx))
            .unwrap_or_else(|| (bytes.clone(), loader.load_scaled(bytes, 114., 1.5)));
        let pixels = entry.1.pixels().clone();
        entries.push_front(entry);
        entries.truncate(256);
        Some(pixels)
    })
}

// Give the useful -24..+12 dB range most of the rail, keeping the full
// attenuation range accessible at the bottom.
fn level_y(height: f32, gain_db: f64) -> f32 {
    let y = if gain_db < -24. {
        0.75 + (-24. - gain_db) / 72. * 0.20
    } else {
        0.75 - (gain_db + 24.) / 48. * 0.55
    };
    (y as f32 * height).clamp(4., height - 4.)
}

fn level_db(height: f32, y: f32) -> f64 {
    let pos = (y / height) as f64;
    let db = if pos > 0.75 {
        -24. - (pos - 0.75) * 72. / 0.20
    } else {
        -24. + (0.75 - pos) * 48. / 0.55
    };
    ((db * 10.).round() / 10.).clamp(-96., 24.)
}

#[derive(PartialEq)]
struct WaveKey {
    hash: String,
    at: u64,
    len: u64,
    w: usize,
    h: usize,
    fade_in: u64,
    fade_out: u64,
    start: u64,
    duration: u64,
    gain: u64,
    gain_keys: Vec<producer_production_contract::editorial::Keyframe>,
    audible: bool,
}

// A logarithmic display keeps quiet dialogue visible without changing gain.
// Leave true silence empty, with 0 dBFS at the top of the waveform band.
fn peak_height(level: f32, height: usize) -> usize {
    let ratio = (1. + level.log10() / 3.).clamp(0., 1.);
    (height as f32 * 0.48 * ratio).round() as usize
}

pub(super) fn waveform(
    peaks: &[f32],
    source: u64,
    count: u64,
    width: f32,
    height: f32,
    c: &Clip,
    asset: &Asset,
    audible: bool,
) -> rune::Pixels {
    let w = width.ceil().clamp(1., 4096.) as usize;
    let h = height.ceil().clamp(1., 128.) as usize;
    let key = WaveKey {
        hash: asset.hash.clone(),
        at: source,
        len: count,
        w,
        h,
        fade_in: c.fade_in,
        fade_out: c.fade_out,
        start: c.source_in,
        duration: c.duration,
        gain: c.gain_db.to_bits(),
        gain_keys: c
            .transform
            .keys
            .iter()
            .filter(|k| k.property == "gainDb")
            .cloned()
            .collect(),
        audible,
    };
    WAVES.with(|waves| {
        let mut waves = waves.borrow_mut();
        if let Some((_, p)) = waves.iter().find(|(k, _)| k == &key) {
            return p.clone();
        }
        let mut rgba = vec![0u8; w * h * 4];
        let sample = |t: u64| (t as f64 / asset.frames.max(1) as f64 * peaks.len() as f64) as usize;
        let static_gain = 10_f32.powf((c.gain_db / 20.) as f32);
        let mut previous = None;
        for x in 0..w {
            let at = source + count * x as u64 / w as u64;
            let a = sample(at);
            let b = sample(source + count * (x + 1) as u64 / w as u64)
                .max(a + 1)
                .min(peaks.len());
            let level = peaks
                .get(a..b)
                .unwrap_or_default()
                .iter()
                .copied()
                .fold(0f32, f32::max);
            let t = at.saturating_sub(c.source_in);
            let fade = |t: u64, len: u64| {
                if len == 0 {
                    1.
                } else {
                    (t as f32 / len as f32).min(1.)
                }
            };
            let amount = fade(t, c.fade_in) * fade(c.duration.saturating_sub(t), c.fade_out);
            let (db, gain) = if key.gain_keys.is_empty() {
                (c.gain_db, static_gain)
            } else {
                let db = c.gain_at(c.start + t);
                (db, 10_f32.powf((db / 20.) as f32))
            };
            let size = peak_height(gain * level * amount, h);
            let y = (h as f32 - (h as f32 - level_y(h as f32, db)) * amount) as usize;
            let y = y.min(h - 1);
            let last = previous.unwrap_or(y);
            let mut paint = |row: usize, alpha: u8| {
                let i = (w * row + x) * 4;
                rgba[i..i + 4].copy_from_slice(&[222, 228, 230, alpha]);
            };
            for row in (h - size)..h {
                paint(row, if audible { 172 } else { 55 });
            }
            for row in last.min(y)..=last.max(y) {
                paint(row, if amount < 1. { 230 } else { 95 });
            }
            previous = Some(y);
        }
        let out = rune::Pixels::new();
        out.set(w as u32, h as u32, rgba);
        waves.push_front((key, out.clone()));
        // Cap both slot count and retained RGBA storage (16 MiB).
        let mut pixels = 0;
        let keep = waves
            .iter()
            .take(96)
            .take_while(|(k, _)| {
                pixels += k.w * k.h;
                pixels <= 4_194_304
            })
            .count();
        waves.truncate(keep);
        out
    })
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Drag {
    Move(bool),
    Left,
    Right,
    FadeIn,
    FadeOut,
    Gain,
}

fn nearest(edit: &Edit, c: &Clip, at: u64, hint: u64, tolerance: u64) -> u64 {
    edit.clips
        .iter()
        .filter(|other| other.id != c.id && other.lane == c.lane)
        .flat_map(|item| [item.start, item.end()])
        .chain([0, hint])
        .filter(|value| value.abs_diff(at) <= tolerance)
        .min_by_key(|value| value.abs_diff(at))
        .unwrap_or(at)
}

fn set_gain(c: &mut Clip, position: u64, gain_db: f64) -> Op {
    let id = c.id.clone();
    if c.transform.keys.iter().any(|key| key.property == "gainDb") {
        let t = c.source_in
            + position
                .saturating_sub(c.start)
                .min(c.duration.saturating_sub(1));
        c.transform.set("gainDb", t, gain_db);
        Op::Transform {
            id,
            value: c.transform.clone(),
        }
    } else {
        c.gain_db = gain_db;
        Op::Audio {
            id,
            gain_db,
            muted: c.muted,
        }
    }
}

fn edit_drag(
    s: &mut Studio,
    tx: &mut Tx,
    id: &str,
    d: &mut rune::Drag,
    view: View,
    height: f32,
    mode: Drag,
) {
    if d.phase == Phase::Down {
        s.nle.end_source();
        d.data = view.first as f32;
    }
    let destination = if let Drag::Move(audio) = mode {
        let Some(from) = s.nle.edit.clips.iter().find(|c| c.id == id) else {
            return;
        };
        let rows = lane_rows(s);
        let source = (from.lane, audio);
        let target = drop_lane(&rows, source, d.y + 2., height);
        // Keep the grab point attached to the same source frame as the viewport
        // pans. Purely vertical lifts never shift clip timing near the edges.
        if d.phase != Phase::Down && d.phase != Phase::Up && !d.cancelled() {
            let edge_delta = |p: f32, size: f32| {
                let band = (size * 0.2).min(22.);
                if p < band {
                    (p - band).max(-14.)
                } else {
                    (p - size + band).clamp(0., 14.)
                }
            };
            if d.dx.abs() >= 3. {
                let px = view.x(from.start).max(0.) + d.start_x + d.dx;
                s.nle.ui.first = (view.first + view.delta(edge_delta(px, view.width)))
                    .clamp(0., pan_limit(view.end, view.span));
            }
            if let Some(index) = rows.iter().position(|&r| r == source) {
                let v = view.vertical;
                let y = v.overlays + index as f32 * height + d.y + 2. - v.offset;
                if d.dy.abs() > 3. {
                    s.nle.ui.track_y = (v.offset + edge_delta(y, v.viewport)).clamp(0., v.limit);
                }
            }
        }
        Some(target)
    } else {
        None
    };
    let n = &mut s.nle;
    n.ui.drop_hint = None;
    if d.phase == Phase::Down {
        tx.focus("sequence", false);
        if n.selected.as_deref() != Some(id) {
            n.ui.transcript_page = 0;
        }
        n.ui.title = None;
        n.ui.transition = None;
        n.ui.inspect_audio = matches!(
            mode,
            Drag::Move(true) | Drag::Gain | Drag::FadeIn | Drag::FadeOut
        );
        n.selected = Some(id.to_owned());
        n.ui.gesture = None;
    }
    if d.cancelled() || n.reviewed().is_some() {
        n.ui.gesture = None;
        return;
    }
    if n.ui
        .gesture
        .as_ref()
        .is_some_and(|(rev, _)| *rev != n.edit.revision)
    {
        if d.phase == Phase::Up {
            n.ui.gesture = None;
        }
        return;
    }
    let Some(mut c) = n.edit.clips.iter().find(|c| c.id == id).cloned() else {
        return;
    };
    if d.dx.abs() < 2. && d.dy.abs() < 2. {
        n.ui.gesture = None;
        if d.phase == Phase::Up {
            if matches!(mode, Drag::Move(_)) {
                n.seek(view.frame(view.x(c.start).max(0.) + d.x));
            }
        }
        return;
    }
    if n.edit.lane(c.lane).locked {
        return;
    }
    if let Some(lane) = destination {
        c.lane = lane;
    }
    let pan = if destination.is_some() {
        view.first - f64::from(d.data)
    } else {
        0.
    };
    let delta = (view.delta(d.dx) + pan).round() as i64;
    let snap = |at| {
        if n.ui.free {
            at
        } else {
            nearest(&n.edit, &c, at, n.position, view.delta(5.).round() as u64)
        }
    };
    let media_end = c.start + n.edit.assets[&c.asset].frames - c.source_in;
    let id = c.id.clone();
    let op = match mode {
        Drag::Move(_) => {
            let raw = c.start.saturating_add_signed(delta);
            let start = snap(raw);
            let end = snap(raw + c.duration);
            // A vertical lift should not shift sync if the pointer jitters.
            if d.dx.abs() >= 3. {
                c.start = if start == raw && end != raw + c.duration {
                    end.saturating_sub(c.duration)
                } else {
                    start
                };
            }
            Op::Move {
                id,
                start: c.start,
                lane: c.lane,
            }
        }
        Drag::Left | Drag::Right if n.ui.roll => {
            let start = mode == Drag::Left;
            let from = if start { c.start } else { c.end() };
            let requested = snap(from.saturating_add_signed(delta));
            let Some(operation) = editing::roll(&n.edit, &mut c, start, requested) else {
                n.ui.gesture = None;
                n.status = "Roll needs two adjacent clips.".into();
                return;
            };
            let at = if start { c.start } else { c.end() };
            n.status = if at != requested {
                format!("Roll limit · {}", timecode(at, n.edit.fps))
            } else {
                format!("Roll · {}", timecode(at, n.edit.fps))
            };
            if d.phase == Phase::Up && at == from {
                n.ui.gesture = None;
                return;
            }
            operation
        }
        Drag::Left | Drag::Right => {
            if mode == Drag::Left {
                let start = snap(c.start.saturating_add_signed(delta))
                    .clamp(c.start.saturating_sub(c.source_in), c.end() - 1);
                c.source_in = c.source_in + start - c.start;
                c.duration = c.end() - start;
                c.start = start;
            } else {
                let end = snap(c.end().saturating_add_signed(delta)).clamp(c.start + 1, media_end);
                c.duration = end - c.start;
            }
            Op::Trim {
                id,
                start: c.start,
                source_in: c.source_in,
                duration: c.duration,
            }
        }
        Drag::Gain => {
            let h = height - 4.;
            let value = level_db(h, level_y(h, c.gain_at(n.position)) + d.dy);
            set_gain(&mut c, n.position, value)
        }
        Drag::FadeIn | Drag::FadeOut => {
            if mode == Drag::FadeIn {
                c.fade_in = c
                    .fade_in
                    .saturating_add_signed(delta)
                    .min(c.duration - c.fade_out);
            } else {
                c.fade_out = c
                    .fade_out
                    .saturating_add_signed(-delta)
                    .min(c.duration - c.fade_in);
            }
            fades(&c)
        }
    };
    if d.phase == Phase::Up {
        n.ui.gesture = None;
        if destination.is_some() {
            let Some(source) = n.edit.clips.iter().find(|clip| clip.id == c.id) else {
                return;
            };
            if source == &c {
                return;
            }
            match editing::plan(&n.edit, Some(source), &c, n.ui.drop_mode) {
                Ok(ops) => n.apply(ops),
                Err(reason) => n.status = format!("{} · {reason}", lane_name(c.lane)),
            }
            return;
        }
        n.apply(vec![op]);
    } else {
        if destination.is_some() {
            n.ui.drop_hint = Some((c.lane, c.start, c.end()));
        }
        n.ui.gesture = Some((n.edit.revision, c));
    }
}

pub(super) fn asset_drag(s: &mut Studio, id: &str, d: &rune::Drag, tx: &mut Tx) {
    if !library::start_drag(s, id, false, d) {
        return;
    }
    let [x, y] = d.window_point();
    let id = id.to_string();
    let released = d.phase == Phase::Up;
    tx.element_at_in_with(
        "edit-canvas",
        x,
        y,
        rune::Pick::new().drop_targets(true),
        move |s: &mut Studio, hit, tx| {
            if !library::is_drag_current(s, &id) {
                library::cancel_asset_drag(s);
                return;
            }
            if released {
                library::cancel_asset_drag(s);
            }
            let Some(hit) = hit else {
                return;
            };
            let Some(&(lane, view)) = hit.data::<(i32, View)>() else {
                return;
            };
            // The empty timeline also carries lane zero. A title strip in
            // an established sequence must not silently retarget a drop to V1.
            if (lane == 0 && view.end != 0)
                || (lane > 0
                    && !s.nle.edit.audio_lane(lane)
                    && hit.key().is_some_and(|k| k.ends_with("-true")))
            {
                let reason = "Use a media track".to_owned();
                if released {
                    s.nle.status = reason;
                } else {
                    library::drop_status(s, Err(reason));
                }
                return;
            }
            let n = &mut s.nle;
            let Some(asset) = n.edit.assets.get(&id) else {
                return;
            };
            let lane = if lane != 0 {
                lane
            } else if asset.video {
                1
            } else {
                -1
            };
            let raw = view.frame(hit.local()[0]);
            let at = if n.ui.free {
                raw
            } else {
                nearest(
                    &n.edit,
                    &Clip {
                        lane,
                        ..Default::default()
                    },
                    raw,
                    n.timeline_position(),
                    view.delta(7.).round() as u64,
                )
            };
            let (source_in, duration) = n.marked_range(&asset.id);
            let dest = Clip {
                id: new_id(&n.edit),
                asset: id,
                start: at,
                lane,
                source_in,
                duration,
                ..Default::default()
            };
            let planned = editing::plan(&n.edit, None, &dest, n.ui.drop_mode);
            if released {
                match planned {
                    Ok(ops) => {
                        n.end_source();
                        let revision = n.edit.revision;
                        n.apply(ops);
                        if n.edit.revision != revision {
                            n.selected = Some(dest.id);
                            n.ui.title = None;
                            n.ui.transition = None;
                            n.seek(at);
                        }
                    }
                    Err(reason) => n.status = format!("{} · {reason}", lane_name(lane)),
                }
                tx.focus("sequence", false);
            } else {
                let x = hit.local()[0];
                let edge = (x - 18.).min(0.).max(-14.) + (x - view.width + 18.).max(0.).min(14.);
                if edge != 0. {
                    n.ui.first = (view.first + view.delta(edge))
                        .clamp(0., pan_limit(view.end, view.span));
                    if n.ui.first != view.first {
                        tx.drag_repeat_after(Duration::from_millis(30));
                    }
                }
                let label = format!("{} · {}", lane_name(lane), timecode(at, n.edit.fps));
                n.ui.drop_hint = Some((lane, at, dest.end()));
                n.ui.gesture = Some((n.edit.revision, dest));
                library::drop_status(s, planned.map(|_| label).map_err(str::to_owned));
            }
        },
    );
}

/// Presets resolve by cut, clip or title at the pointer. Preview and commit
/// use the same target selection, even if the Inspector has a different clip.
pub(super) fn preset_drag(s: &Studio, name: &str, chip: El) -> El {
    let name = name.to_owned();
    chip.cursor(library::cursor(s, &name))
        .on_drag(move |s: &mut Studio, d, tx| {
            if !library::start_drag(s, &name, true, d) {
                return;
            }
            let [x, y] = d.window_point();
            let released = d.phase == Phase::Up;
            let name = name.clone();
            tx.element_at_in_with(
                "edit-canvas",
                x,
                y,
                rune::Pick::new().drop_targets(true),
                move |s: &mut Studio, hit, tx| {
                    if !library::is_drag_current(s, &name) {
                        library::cancel_asset_drag(s);
                        return;
                    }
                    if released {
                        library::cancel_asset_drag(s);
                    }
                    let Some(hit) = hit else {
                        return;
                    };
                    let Some(&(lane, view)) = hit.data::<(i32, View)>() else {
                        return;
                    };
                    let at = view.frame(hit.local()[0]);
                    let tolerance = view.delta(14.).ceil().max(1.) as u64;
                    // The same time may contain several stacked graphics.
                    // Resolve only the title row under the pointer.
                    let overlay = hit
                        .key()
                        .and_then(|k| k.strip_prefix("titles-"))
                        .and_then(|idx| idx.parse::<usize>().ok())
                        .and_then(|idx| {
                            text_rows(&s.nle.edit)
                                .get(idx)?
                                .iter()
                                .copied()
                                .find(|t| t.start <= at && at < t.end())
                        });
                    let result = if lane > 0 && hit.key().is_some_and(|k| k.ends_with("-true")) {
                        Err("Use a video lane")
                    } else {
                        library::preset_target(&s.nle.edit, &name, lane, at, tolerance, overlay)
                    };
                    match result {
                        Ok((target, _, _)) if released => {
                            library::target_preset(s, &name, at, target);
                            tx.focus("sequence", false);
                        }
                        Ok((_, start, end)) => {
                            let end = library::motion::resolve(s, &name)
                                .map_or(end, |t| start + t.duration);
                            s.nle.ui.drop_hint = Some((lane, start, end));
                            let text = timecode(start, s.nle.edit.fps);
                            library::drop_status(s, Ok(text));
                        }
                        Err(reason) if released => s.nle.status = reason.into(),
                        Err(reason) => library::drop_status(s, Err(reason.into())),
                    }
                },
            );
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desk(
        video_tracks: i32,
        locked: bool,
        overlap: bool,
    ) -> (tempfile::TempDir, rune::Runtime<Studio>) {
        let folder = tempfile::tempdir().unwrap();
        let mut studio = Studio::new(folder.path().into());
        let mut doc = Edit::default();
        let source = Asset {
            id: "media".into(),
            name: "Test video".into(),
            hash: "c".repeat(64),
            frames: 300,
            video: true,
            audio: true,
            width: 1280,
            height: 720,
            ..Default::default()
        };
        doc.assets.insert(source.id.clone(), source);
        doc.clips.push(Clip {
            id: "source".into(),
            asset: "media".into(),
            lane: 1,
            start: 12,
            duration: 120,
            ..Default::default()
        });
        if overlap {
            doc.clips.push(Clip {
                id: "obstacle".into(),
                asset: "media".into(),
                lane: 2,
                start: 30,
                duration: 25,
                ..Default::default()
            });
        }
        if locked {
            doc.lanes.entry(2).or_default().locked = true;
        }
        doc.validate().unwrap();
        studio.nle.edit = Arc::new(doc);
        studio.nle.ui.video_tracks = video_tracks;
        studio.nle.seek(44);
        let mut ui = rune::Runtime::new(
            studio,
            |s, _| canvas(s, 920., 342.),
            (920., 342.),
            rune::Env::default(),
        );
        ui.frame(0.);
        (folder, ui)
    }

    #[test]
    fn generic_lane_adapts_and_delete_is_confirmed_and_undoable() {
        let (_tmp, mut ui) = desk(0, false, false);
        rune::render::cpu_boot::attach_text(&mut ui.text.atlas);
        let click = |ui: &mut rune::Runtime<Studio>, key: &str| {
            let (x, y) = ui.find(key).unwrap_or_else(|| panic!("missing {key}"));
            ui.pointer_move(x, y);
            ui.pointer_down(x, y);
            ui.pointer_up(x, y);
            ui.frame(0.04);
            ui.settle_all();
        };
        click(&mut ui, "edit-add-lane");
        assert_eq!(lane_rows(&ui.state), vec![(2, false), (1, false)]);
        ui.update(|s, _| {
            let n = &mut s.nle;
            Arc::make_mut(&mut n.edit).assets.insert(
                "music".into(),
                Asset {
                    id: "music".into(),
                    name: "Score".into(),
                    audio: true,
                    frames: 600,
                    hash: "a".repeat(64),
                    ..Default::default()
                },
            );
            let audio = Clip {
                id: "score".into(),
                asset: "music".into(),
                lane: 2,
                duration: 110,
                ..Default::default()
            };
            let ops = editing::plan(&n.edit, None, &audio, DropMode::Safe).unwrap();
            n.apply(ops);
        });
        ui.frame(0.02);
        assert_eq!(lane_rows(&ui.state), vec![(2, true), (1, false)]);
        assert!(ui.find("tile-score-true").is_some());
        let doc = ui.state.nle.edit.clone();
        click(&mut ui, "lane-options-2");
        click(&mut ui, "lane-delete");
        assert_eq!(ui.state.nle.edit, doc);
        if let Some(dir) = std::env::var_os("PRODUCER_INSPECTOR_TEST_PNG_DIR") {
            crate::rune_studio::test_capture::capture(
                &mut ui,
                920,
                342,
                &std::path::PathBuf::from(dir).join("lane-confirm.png"),
            );
        }
        click(&mut ui, "lane-cancel");
        assert_eq!(ui.state.nle.edit, doc);
        click(&mut ui, "lane-options-2");
        click(&mut ui, "lane-delete");
        click(&mut ui, "lane-confirm");
        assert_eq!(lane_rows(&ui.state), vec![(1, false)]);
        assert_eq!(ui.state.nle.edit.clips.len(), 1);
        ui.update(|s, _| s.nle.undo());
        assert_eq!(ui.state.nle.edit.clips, doc.clips);
        assert_eq!(ui.state.nle.edit.lanes, doc.lanes);
        let mut locked = doc.as_ref().clone();
        locked.lanes.entry(2).or_default().locked = true;
        assert!(locked
            .apply(locked.revision, &[Op::DeleteLane { lane: 2 }])
            .is_err());
    }

    #[test]
    fn zoom_out_past_fit_and_restore_with_pinch_or_buttons() {
        let (_tmp, mut ui) = desk(0, false, false);
        let original = ui.presented("tile-source-false").unwrap().0[2];
        ui.update(|s, _| {
            for _ in 0..4 {
                zoom(s, 0.7);
            }
        });
        ui.frame(0.05);
        ui.settle_all();
        assert!(ui.presented("tile-source-false").unwrap().0[2] < original * 0.25);
        assert_eq!(ui.state.nle.ui.first, 0.);
        ui.update(|s, _| s.nle.ui.zoom = 1.);
        ui.frame(0.05);
        ui.settle_all();
        assert_eq!(ui.presented("tile-source-false").unwrap().0[2], original);
        assert_eq!(span(&ui.state.nle.edit, 0.), span(&ui.state.nle.edit, 1.));
    }

    #[test]
    fn cross_lane_drops_preview_cancel_and_commit_at_the_grab_point() {
        for (videos, locked, overlap) in [
            (2, false, false),
            (1, false, false),
            (2, true, false),
            (2, false, true),
        ] {
            let (_tmp, mut ui) = desk(videos, locked, overlap);
            let [x, y, w, _] = ui.presented("tile-source-false").unwrap().0;
            let x = x + w * 0.5;
            let doc = ui.state.nle.edit.clone();
            for cancel in [true, false] {
                ui.pointer_move(x, y + 3.);
                ui.pointer_down(x, y + 3.);
                ui.frame(0.02);
                // Cross the row boundary by a few pixels, far less than
                // half a lane height. Don't shift the cut horizontally.
                ui.pointer_move(x + 1., y - 6.);
                ui.frame(0.02);
                assert!(ui.find("drop-2-false").is_some());
                assert!(ui.find("drop-label-2-false").is_some());
                assert_eq!(ui.state.nle.edit, doc);
                assert_eq!(ui.state.nle.ui.drop_hint, Some((2, 12, 132)));
                if cancel {
                    ui.cancel_pointer();
                } else {
                    ui.pointer_up(x + 1., y - 6.);
                }
                ui.frame(0.02);
                assert!(ui.state.nle.ui.gesture.is_none() && ui.state.nle.ui.drop_hint.is_none());
                if cancel || locked || overlap {
                    assert_eq!(ui.state.nle.edit, doc);
                } else {
                    let c = &ui.state.nle.edit.clips[0];
                    assert_eq!((c.lane, c.start, c.duration), (2, 12, 120));
                    assert_eq!(ui.state.nle.edit.revision, doc.revision + 1);
                    assert!(ui.find("lane-2-true").is_none());
                    assert!(ui.find("tile-source-true").is_some());
                }
            }
        }
    }

    #[test]
    fn sparse_linked_rows_map_to_their_owning_video_lane() {
        let rows = [
            (3, false),
            (2, false),
            (1, false),
            (1, true),
            (3, true),
            (-1, true),
        ];
        assert_eq!(drop_lane(&rows, (1, true), 44., 40.), 3);
        assert_eq!(drop_lane(&rows, (3, true), -5., 40.), 1);
        assert_eq!(drop_lane(&rows, (3, true), -114., 40.), 2);
        assert_eq!(drop_lane(&rows, (1, false), -87., 40.), 4);
        assert_eq!(drop_lane(&rows, (-1, true), 41., 40.), -2);
    }

    #[test]
    fn playhead_scrubs_across_occupied_and_linked_tracks_without_moving_clips() {
        for key in [
            "head-2-false",
            "head-1-false",
            "head-1-true",
            "head--1-true",
        ] {
            let (_tmp, mut ui) = desk(2, false, false);
            ui.update(|s, _| {
                s.nle.ui.expand_audio = true;
                s.nle.ui.audio_tracks = 1;
            });
            ui.frame(0.01);
            let doc = ui.state.nle.edit.clone();
            let (x, y) = ui.find(key).unwrap();
            ui.pointer_move(x, y);
            ui.pointer_down(x, y);
            ui.frame(0.02);
            ui.pointer_move(x + 40., y + 5.);
            ui.frame(0.02);
            let first = ui.state.nle.position;
            assert!(first > 44, "no scrub in {key}");
            ui.pointer_move(x + 110., y - 40.);
            ui.frame(0.02);
            assert!(ui.state.nle.position > first);
            ui.pointer_up(x + 110., y - 40.);
            ui.frame(0.02);
            assert_eq!(ui.state.nle.edit, doc);
            assert!(ui.state.nle.ui.gesture.is_none());
        }
    }

    #[test]
    fn lane_disclosure_moves_the_waveform_without_editing_media() {
        let (_tmp, mut ui) = desk(1, false, false);
        let original = ui.state.nle.edit.clone();
        let rect = |ui: &rune::Runtime<Studio>, key| ui.presented(key).unwrap().0;
        let video = rect(&ui, "tile-source-false");
        let wave = rect(&ui, "tile-source-true");
        assert!(wave[1] > video[1] && wave[1] + wave[3] <= video[1] + video[3] + 1.);
        assert!(ui.find("lane--1-true").is_none());
        for expanded in [true, false] {
            let (x, y) = ui.find("lane-options-1").unwrap();
            ui.pointer_down(x, y);
            ui.pointer_up(x, y);
            ui.frame(0.02);
            ui.settle_all();
            let (x, y) = ui.find("audio-expand-1").unwrap();
            ui.pointer_down(x, y);
            ui.pointer_up(x, y);
            ui.frame(0.02);
            ui.settle_all();
            assert_eq!(expanded_audio(&ui.state, 1), expanded);
            assert_eq!(ui.find("lane-1-true").is_some(), expanded);
            assert!(ui.find("gain-source").is_some());
            assert_eq!(ui.state.nle.edit, original);
        }
    }

    #[test]
    fn lane_menu_retains_solo_lock_and_join_actions() {
        let (_tmp, mut ui) = desk(1, false, false);
        let click = |ui: &mut rune::Runtime<Studio>, id: &str| {
            let (x,y) = ui.find(id).unwrap_or_else(|| panic!("missing {id}"));
            ui.pointer_move(x,y);
            ui.pointer_down(x,y);
            ui.pointer_up(x,y);
            ui.frame(0.02);
            ui.settle_all();
            ui.frame(0.);
        };
        assert!(!any_expanded(&ui.state));
        click(&mut ui, "lane-options-1");
        click(&mut ui, "audio-expand-1");
        assert!(any_expanded(&ui.state));
        click(&mut ui, "combine-1");
        assert!(!any_expanded(&ui.state));
        for name in ["lane-solo", "lane-lock"] {
            click(&mut ui, "lane-options-1");
            click(&mut ui, name);
        }
        let state = ui.state.nle.edit.lane(1);
        assert!(state.solo && state.locked);
        click(&mut ui, "lane-1-false-L");
        click(&mut ui, "lane-1-false-S");
        let state = ui.state.nle.edit.lane(1);
        assert!(!state.solo && !state.locked);
    }

    #[test]
    fn diagonal_trackpad_moves_both_axes_and_pointer_zoom_preserves_the_frame() {
        let (_tmp, mut ui) = desk(8, false, false);
        ui.update(|s, _| {
            s.nle.ui.audio_tracks = 8;
            s.nle.ui.zoom = 2.;
        });
        ui.frame(0.01);
        ui.settle_all();
        let ruler = ui.presented("timeline-ruler").unwrap().0;
        let x = ruler[0] + ruler[2] * 0.35;
        ui.wheel_event(rune::WheelEvent::new(-60., -17.).at(x, 92.).precise(true));
        ui.frame(0.02);
        assert!(ui.state.nle.ui.first > 0.);
        assert_eq!(ui.state.nle.ui.track_y, 17.);
        assert_eq!(ruler, ui.presented("timeline-ruler").unwrap().0);
        let anchor = |s: &Studio| s.nle.ui.first + 0.35 * span(&s.nle.edit, s.nle.ui.zoom);
        let before = anchor(&ui.state);
        ui.magnify_event(rune::MagnifyEvent::new(0.25).at(x, 92.));
        ui.frame(0.03);
        assert!(ui.state.nle.ui.zoom > 2.);
        assert!((anchor(&ui.state) - before).abs() < 0.01);
        ui.wheel_event(rune::WheelEvent::new(2., 8.).at(x, 92.).precise(true));
        ui.frame(0.04);
        assert_eq!(ui.state.nle.ui.track_y, 9.);
        let before = ui.state.nle.ui.first;
        ui.wheel_event(rune::WheelEvent::new(-51.,-11.).at(46.,92.).precise(true));
        ui.frame(0.02);
        assert_eq!(ui.state.nle.ui.first,before);
        assert_eq!(ui.state.nle.ui.track_y,20.);
        ui.update(|s,_| { s.nle.ui.zoom=1.; s.nle.ui.first=0.; });
        ui.frame(0.02);
        ui.wheel_event(rune::WheelEvent::new(-32.,0.).at(x,92.).precise(true));
        ui.frame(0.02);
        assert!(ui.state.nle.ui.first>0., "two-finger panning at Fit");
    }

    #[test]
    fn compact_canvas_preserves_ruler_and_an_editable_row() {
        let (v, h) = Vertical::new(0., 61., 0, 1, false, Default::default());
        assert_eq!(v.viewport, 38.);
        assert_eq!(h, 38.);
        assert_eq!(v.limit, 0.);
        let (v, h) = Vertical::new(1000., 61., 1, 2, false, Default::default());
        assert_eq!(h, 35.);
        assert_eq!(v.offset, v.limit);
        assert_eq!(v.limit, TEXT_ROW + h * 2. - v.viewport);
    }

    #[test]
    fn viewport_maps_points_to_frames_clipped_to_edit() {
        let view = View {
            first: 600.,
            span: 150.,
            width: 300.,
            end: 735,
            vertical: Vertical::default(),
        };
        assert_eq!(view.frame(20.), 610);
        assert_eq!(view.x(610), 20.);
        assert_eq!(view.frame(300.), 735);
    }

    #[test]
    fn quiet_audio_is_visible_without_drawing_silence() {
        assert_eq!(peak_height(0., 40), 0);
        assert!(peak_height(0.005, 40) > 1);
        assert!(peak_height(0.1, 40) > peak_height(0.005, 40));
        assert_eq!(peak_height(2., 40), peak_height(1., 40));
    }

    #[test]
    fn gain_drag_roundtrips_across_both_scales() {
        for db in [-70., -36., -24., -12., 0., 12., 24.] {
            assert_eq!(level_db(64., level_y(64., db)), db);
        }
    }

    #[test]
    fn gain_drag_samples_source_time_after_trimming() {
        let mut c = Clip {
            id: "test".into(),
            muted: true,
            source_in: 16,
            start: 90,
            duration: 40,
            ..Default::default()
        };
        assert!(matches!(
            set_gain(&mut c, 90, -7.),
            Op::Audio { muted: true, .. }
        ));
        assert_eq!(c.gain_at(90), -7.);
        c.transform
            .keys
            .push(producer_production_contract::editorial::Keyframe {
                property: "gainDb".into(),
                at: 16,
                value: 0.,
                easing: "linear".into(),
            });
        assert!(matches!(set_gain(&mut c, 100, -4.), Op::Transform { .. }));
        assert_eq!(c.gain_db, -7.);
        assert_eq!(c.gain_at(95), -2.);
        assert_eq!(c.gain_at(100), -4.);
        set_gain(&mut c, 200, 3.);
        assert_eq!(c.transform.keys.last().unwrap().at, 55);
        assert_eq!(c.gain_at(129), 3.);
    }

    #[test]
    fn snap_ignores_other_tracks_and_self() {
        let moving = Clip {
            id: "first".into(),
            start: 8,
            duration: 4,
            lane: 1,
            ..Default::default()
        };
        let mut edit = Edit::default();
        edit.clips = vec![
            moving.clone(),
            Clip {
                id: "second".into(),
                start: 15,
                duration: 3,
                lane: 1,
                ..Default::default()
            },
            Clip {
                id: "music".into(),
                start: 12,
                duration: 4,
                lane: -1,
                ..Default::default()
            },
        ];
        assert_eq!(nearest(&edit, &moving, 12, 180, 3), 15);
        assert_eq!(nearest(&edit, &moving, 12, 180, 1), 12);
        assert_eq!(nearest(&edit, &moving, 12, 13, 1), 13);
    }
}

// Titles can overlap. Pack each type into as many rows as necessary so
// upper graphics never hide an earlier card or its editing affordances.
fn overlay_kind(t: &Title) -> &str {
    if t.style.motion.as_ref().is_some_and(|m| m.composition.is_some()) {
        "motion"
    } else {
        &t.kind
    }
}

fn text_rows(edit: &Edit) -> Vec<Vec<&Title>> {
    let mut rows: Vec<Vec<&Title>> = Vec::new();
    for kind in ["title", "caption", "motion", "adjustment"] {
        let mut items = edit
            .titles
            .iter()
            .filter(|t| overlay_kind(t) == kind)
            .collect::<Vec<_>>();
        items.sort_by_key(|t| t.start);
        let start = rows.len();
        for item in items {
            if let Some(track) = rows[start..]
                .iter_mut()
                .find(|t| t.last().is_some_and(|last| last.end() <= item.start))
            {
                track.push(item);
            } else {
                rows.push(vec![item]);
            }
        }
    }
    rows
}

const TEXT_ROW: f32 = 31.;
fn text_row(s: &Studio, items: &[&Title], view: View, index: usize) -> El {
    let (label, ink) = match overlay_kind(items[0]) {
        "motion" => ("Motion", 0x283e61),
        "caption" => ("Captions", 0x2d4a48),
        "adjustment" => ("Adjustments", 0x544023),
        _ => ("Titles", 0x413851),
    };
    let mut strip = el()
        .key(format!("titles-{index}"))
        .data((0i32, view))
        .on_drop_files(import_files)
        .size(view.width, TEXT_ROW)
        .clip_rounded(0.)
        .on_drag(move |s: &mut Studio, d, tx| {
            if !d.cancelled() {
                seek(s, tx, view, d.x, d.phase == Phase::Up)
            }
        });
    for item in items {
        let t = s
            .nle
            .ui
            .text_gesture
            .as_ref()
            .filter(|(r, drag)| s.nle.edit.revision == *r && drag.id == item.id)
            .map(|(_, drag)| drag)
            .unwrap_or(item);
        if view.x(t.end()) < 0. || view.x(t.start) > view.width {
            continue;
        }
        let x = view.x(t.start).max(0.);
        let w = (view.x(t.end()).min(view.width) - x - 1.).max(2.);
        let active = titles::selected(s).is_some_and(|current| current.id == item.id);
        let id = item.id.clone();
        let mut card = el()
            .key(format!("overlay-{id}"))
            .absolute(x, 2.)
            .size(w, TEXT_ROW - 4.)
            .radius(4.)
            .clip_rounded(4.)
            .fill(color(ink))
            .border(1., color(if active { WHITE } else { 0x696872 }))
            .help(item.text.clone());
        if w > 22. {
            card = card.child(
                title(item.text.replace('\n', " "), 11., 500., WHITE)
                    .absolute(6., 5.)
                    .w(w - 12.),
            );
        }
        if s.nle.reviewed().is_none() {
            card = card
                .cursor(Cursor::Grab)
                .on_drag(move |s: &mut Studio, d, tx| {
                    text_drag(s, tx, &id, d, view, Drag::Move(false))
                });
            for (mode, at) in [(Drag::Left, 0.), (Drag::Right, w - 5.)] {
                if w < 17.
                    || (mode == Drag::Left && view.x(t.start) < 0.)
                    || (mode == Drag::Right && view.x(t.end()) > view.width)
                {
                    continue;
                }
                let id = item.id.clone();
                card = card.child(
                    el().key(format!("overlay-{mode:?}-{id}"))
                        .absolute(at, 0.)
                        .size(5., TEXT_ROW - 4.)
                        .cursor(Cursor::ResizeEw)
                        .hover_fill(color(WHITE))
                        .on_drag(move |s: &mut Studio, d, tx| text_drag(s, tx, &id, d, view, mode)),
                );
            }
        }
        strip = strip.child(card);
    }
    row()
        .w_full()
        .h(TEXT_ROW)
        .min_h(TEXT_ROW)
        .child(
            row()
                .size(HEADER, TEXT_ROW)
                .px(7.)
                .items_center()
                .fill(color(0x121315))
                .child(title(label, 11., 600., WHITE).grow(1.))
                .child(
                    lanes::button(s, lanes::Row::Overlays(index))
                        .disabled(s.nle.reviewed().is_some()),
                ),
        )
        .child(strip.child(playhead(s, view, TEXT_ROW, format!("head-title-{index}"))))
}

fn text_drag(s: &mut Studio, tx: &mut Tx, id: &str, d: &rune::Drag, view: View, mode: Drag) {
    if d.phase == Phase::Down {
        s.nle.end_source();
        tx.focus("sequence", false);
        if s.nle.edit.titles.iter().any(|t| {
            t.id == id && overlay_kind(t) == "motion" && (t.start..t.end()).contains(&s.nle.position)
        }) {
            titles::select_here(s, id);
        } else {
            titles::select(s, id);
        }
        s.nle.ui.text_gesture = None;
    }
    let n = &mut s.nle;
    if d.cancelled() || n.reviewed().is_some() {
        n.ui.text_gesture = None;
        return;
    }
    if n.ui
        .text_gesture
        .as_ref()
        .is_some_and(|(revision, _)| *revision != n.edit.revision)
    {
        if d.phase == Phase::Up {
            n.ui.text_gesture = None;
        }
        return;
    }
    let Some(mut item) = n.edit.titles.iter().find(|t| t.id == id).cloned() else {
        return;
    };
    if d.dx.abs() < 2. {
        if d.phase == Phase::Up {
            n.ui.text_gesture = None;
            titles::show_inspector(s);
        }
        return;
    }
    let delta = view.delta(d.dx).round() as i64;
    let snap = |raw: u64| {
        if n.ui.free {
            return raw;
        }
        n.edit
            .clips
            .iter()
            .flat_map(|c| [c.start, c.end()])
            .chain(
                n.edit
                    .titles
                    .iter()
                    .filter(|t| t.id != id)
                    .flat_map(|t| [t.start, t.end()]),
            )
            .filter(|at| at.abs_diff(raw) <= view.delta(5.) as u64)
            .min_by_key(|at| at.abs_diff(raw))
            .unwrap_or(raw)
    };
    match mode {
        Drag::Left => {
            let start = snap(item.start.saturating_add_signed(delta)).min(item.end() - 1);
            item.trim_to(start, item.end() - start);
        }
        Drag::Right => {
            let duration = snap(item.end().saturating_add_signed(delta))
                .saturating_sub(item.start)
                .max(1);
            item.trim_to(item.start, duration);
        }
        _ => item.start = snap(item.start.saturating_add_signed(delta)),
    }
    if d.phase == Phase::Up {
        n.ui.text_gesture = None;
        n.apply(vec![Op::Title { value: item }]);
        titles::select(s, id);
    } else {
        n.ui.text_gesture = Some((n.edit.revision, item));
    }
}
