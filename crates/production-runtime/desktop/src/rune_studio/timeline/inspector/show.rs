//! When the playhead is over a show and no clip is selected, inspect that
//! occurrence. Moving a repeated segment never mutates its source rundown.
use super::*;
use producer_production_contract::editorial::{GraphChange, GraphId};

pub(super) fn panel(s: &Studio, width: f32) -> Option<El> {
    let n = &s.nle;
    let run = n.edit.show_run.as_ref()?;
    let at = n.position.min(n.edit.duration().saturating_sub(1));
    let (index, local, target) = if let Some(graph) = n.show_picture.cached_graph(&n.edit) {
        let shot = graph.shot(at)?;
        (shot.index, shot.local, shot.target.clone())
    } else {
        let (index, local) = run.at(at)?;
        (
            index,
            local,
            GraphId::Occurrence(run.occurrence_ids().swap_remove(index)),
        )
    };
    let block = run.segments.get(index)?;
    let source = s.live.as_ref().and_then(|live| {
        let p = &live.snapshot.project;
        let show = p.production.shows.get(&run.show)?;
        let part = show.segments.iter().find(|seg| seg.id == block.segment)?;
        Some((part.title.clone(), p.segment_duration(&run.show, part)))
    });
    let fps = n.edit.fps;
    let rate = f64::from(fps);
    let start = at - local;
    let disabled = n.reviewing_run() || n.playing || !n.private();
    let revision = n.edit.revision;
    let (name, length) = source.unwrap_or_else(|| (block.segment.replace('-', " "), None));
    let source_frames = length
        .map(|v| (v * rate).round().max(1.) as u64)
        .unwrap_or(30 * fps as u64);
    let mut duration = block.duration;
    let mut order = index;
    if let Some(Op::Property {
        target: ref pending,
        change,
    }) = &n.ui.changing
    {
        if pending == &target {
            match change {
                GraphChange::Duration(v) => duration = *v,
                GraphChange::Order(v) => order = *v,
                _ => {}
            }
        }
    }
    let commit = move |s: &mut Studio, drag: Option<&rune::Drag>, change: GraphChange| {
        let n = &mut s.nle;
        if drag.is_some_and(|d| d.phase == Phase::Down) {
            n.ui.revision = Some(revision)
        }
        if drag.is_some_and(|d| d.cancelled() || n.ui.revision != Some(n.edit.revision))
            || n.edit.revision != revision
            || !n.private()
            || n.playing
            || n.reviewing_run()
        {
            n.ui.changing = None;
            n.ui.revision = None;
            return;
        }
        let op = Op::Property {
            target: target.clone(),
            change: change.clone(),
        };
        if drag.is_some_and(|d| d.phase != Phase::Up) {
            n.ui.changing = Some(op);
            return;
        }
        n.ui.revision = None;
        n.ui.changing = None;
        n.apply(vec![op]);
        if n.edit.revision != revision {
            let index = if let GraphChange::Order(to) = change {
                to
            } else {
                index
            };
            let graph = n.show_picture.graph(&n.edit);
            if let Some(start) = graph.start(index) {
                let duration = n.edit.show_run.as_ref().unwrap().segments[index].duration;
                n.seek(start + local.min(duration - 1));
            }
        }
    };
    let resize = commit.clone();
    let mut body = col()
        .key("inspect-show")
        .w_full()
        .h(0.)
        .grow(1.)
        .min_h(0.)
        .scroll(Default::default())
        .gap(6.)
        .child(
            row()
                .items_center()
                .gap(6.)
                .child(
                    title(name.clone(), 14., 650., TEXT)
                        .min_w(0.)
                        .grow(1.)
                        .shrink()
                        .help_when_truncated(name),
                )
                .child(title(
                    format!("{} / {}", index + 1, run.segments.len()),
                    11.,
                    600.,
                    MINT,
                )),
        )
        .child(title(
            format!(
                "{}  –  {}",
                timecode(start, fps),
                timecode(start + duration, fps)
            ),
            11.,
            500.,
            GRAY,
        ))
        .child(el().w_full().h(1.).fill(color(LINE)))
        .child(
            control(
                width,
                "Duration",
                duration as f64,
                1.,
                source_frames.max(block.duration) as f64,
                1.,
                source_frames as f64,
                format!("{:.2}s", duration as f64 / rate),
                move |s, drag, v| resize(s, drag, GraphChange::Duration(v.round() as u64)),
            )
            .disabled(disabled),
        )
        .child(
            control(
                width,
                "Order",
                (order + 1) as f64,
                1.,
                run.segments.len() as f64,
                1.,
                (index + 1) as f64,
                (order + 1).to_string(),
                move |s, drag, v| commit(s, drag, GraphChange::Order(v.round() as usize - 1)),
            )
            .disabled(disabled),
        );
    if !block.cues.is_empty() {
        body = body
            .child(el().w_full().h(1.).fill(color(LINE)))
            .child(title("Set cues", 11., 650., GRAY));
        let active = block.cues.range(..=local).next_back().map(|(&k, _)| k);
        // Keep long cue lists bounded. Lane markers expose all remaining cues.
        let first = block
            .cues
            .range(..=local)
            .rev()
            .take(5)
            .last()
            .map_or(0, |(&k, _)| k);
        for (&cue, _) in block.cues.range(first..).take(10) {
            let frame = start + cue;
            let label = if cue == 0 {
                "Opening".into()
            } else {
                format!("+{:.2}s", cue as f64 / rate)
            };
            body = body.child(
                row()
                    .key(format!("inspect-cue-{frame}"))
                    .role("button")
                    .label(format!("Seek to {}", timecode(frame, fps)))
                    .items_center()
                    .h(23.)
                    .gap(3.)
                    .radius(4.)
                    .hover_fill(color(SURFACE))
                    .child(
                        title(
                            label,
                            11.,
                            550.,
                            if active == Some(cue) { MINT } else { TEXT },
                        )
                        .grow(1.),
                    )
                    .child(title(timecode(frame, fps), 10., 500., GRAY))
                    .on_press(move |s: &mut Studio| s.nle.seek(frame))
                    .disabled(disabled),
            );
        }
    }
    Some(body)
}
