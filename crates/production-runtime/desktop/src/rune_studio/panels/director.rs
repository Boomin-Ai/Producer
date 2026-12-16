//! Set Controls and the compact show transport share one authoritative program clock.
use super::*;
use crate::workspace::PanelView;

fn countdown(duration: f64, elapsed: f64) -> String {
    // Never show zero while there is still a frame remaining.
    show_clock((duration - elapsed).max(0.).ceil())
}

pub(super) fn gallery_width(area: f32, rows: bool) -> f32 {
    let min = if rows { 158. } else { 118. };
    let columns = ((area + frame::GAP) / (min + frame::GAP))
        .floor()
        .clamp(1., 6.);
    ((area - (columns - 1.) * frame::GAP) / columns)
        .floor()
        .clamp(50., 294.)
}

pub(super) fn player(
    s: &Studio,
    snap: &Snapshot,
    show_id: &str,
    show: &producer_production_contract::Show,
    set: &producer_production_contract::Set,
    prefix: &str,
    width: f32,
) -> Option<El> {
    let segments = &show.segments;
    let program = snap
        .program_segment
        .as_ref()
        .or(snap.project.playing_segment.as_ref())
        .filter(|(show, _)| snap.program_kind == "show" && show == show_id);
    let active = program.is_some();
    let entry = match program {
        Some((_, id)) => Some(id.as_str()),
        None => snap
            .project
            .show_entry_segment(show_id)
            .map(|segment| segment.id.as_str()),
    };
    let index = entry
        .and_then(|id| segments.iter().position(|part| part.id == id))
        .unwrap_or(0);
    let current = segments.get(index)?;
    let duration = snap.project.segment_duration(show_id, current);
    let elapsed = if !active {
        0.
    } else if let Some(limit) = duration {
        snap.program_position.clamp(0., limit)
    } else {
        snap.segment_elapsed
    };
    let playing = active && snap.program_playing;
    let finished =
        active && !playing && index + 1 == segments.len() && duration.is_some_and(|d| elapsed >= d);
    let run = |i: usize, paused: bool, restart: bool| RoomCommand::RunSegment {
        show: show_id.to_owned(),
        segment: segments[i].id.clone(),
        paused,
        restart,
        layout: None,
    };
    let play = if !active || finished {
        run(if finished { 0 } else { index }, false, true)
    } else {
        RoomCommand::ShowPlayback {
            show: show_id.to_owned(),
            segment: current.id.clone(),
            playing: !playing,
        }
    };
    let toggle = if playing {
        ("pause", "Pause show")
    } else if active && !finished {
        ("play", "Resume show")
    } else {
        ("play", "Play show")
    };
    let control = |name: &str,
                   icon: &str,
                   label: &str,
                   accent: bool,
                   command: RoomCommand,
                   available: bool| {
        send_tool(
            &format!("{prefix}show-{show_id}-{name}"),
            icon,
            label,
            accent,
            command,
        )
        .size(if width < 190. { 26. } else { 30. }, 26.)
        .opacity(if available { 1. } else { 0.32 })
        .disabled(!available)
    };
    let previous = control(
        "previous",
        "previous",
        "Previous segment",
        false,
        run(index.saturating_sub(1), !playing, false),
        active && index > 0,
    );
    let next = control(
        "next",
        "next-track",
        "Next segment",
        false,
        run((index + 1).min(segments.len() - 1), !playing, false),
        active && index + 1 < segments.len(),
    );
    let restart = control(
        "restart",
        "restart",
        "Restart show from the first segment",
        false,
        run(0, false, true),
        active,
    );
    // The collapsed dock rail has no list, so its shortcuts stay inline.
    if width == 0. {
        return Some(
            row()
                .items_center()
                .gap(3.)
                .h(27.)
                .child(previous)
                .child(control("play-pause", toggle.0, toggle.1, true, play, true))
                .child(next)
                .child(restart)
                .child(title(current.title.clone(), 12., 600., TEXT))
                .child(title(show_clock(elapsed), 11., 500., MUTED)),
        );
    }
    let primary = prefix.is_empty();
    let view = if primary {
        s.panel_view(PanelId::Controls)
    } else {
        PanelView::Auto
    };
    let dense = view == PanelView::Compact || width < 190.;
    let rich = matches!(view, PanelView::Director | PanelView::Expanded);
    // Shortcuts and Set Controls have independent disclosure state.
    let fold_key = format!("rundown/{prefix}/{show_id}");
    let expanded = if primary {
        rich != s.controller_folds.contains(&fold_key)
    } else {
        s.expanded_rundown.as_deref() == Some(show_id)
    };
    let id = show_id.to_owned();
    let count = if width >= 215. {
        format!("{:02} / {:02}", index + 1, segments.len())
    } else {
        String::new()
    };
    let disclosure = set_disclosure(
        &format!("{prefix}rundown-{show_id}"),
        "Rundown",
        &count,
        expanded,
        move |s| {
            if !primary {
                s.expanded_rundown = (!expanded).then(|| id.clone());
            } else if !s.controller_folds.remove(&fold_key) {
                s.controller_folds.insert(fold_key.clone());
            }
        },
    );
    let size = if width < 200. { 22. } else { 26. };
    let header = row()
        .items_center()
        .gap(1.)
        .min_w(0.)
        .child(disclosure.min_w(0.).w(0.).grow(1.))
        .child(previous.size(size, 25.))
        .child(next.size(size, 25.))
        .child(restart.size(size, 25.));
    let mut panel = col().gap(3.).min_w(0.).child(header);

    let status = if !active {
        "Ready"
    } else if finished {
        "Finished"
    } else if playing {
        "Playing"
    } else {
        "Paused"
    };
    let clock = duration
        .map(|d| countdown(d, elapsed))
        .unwrap_or_else(|| show_clock(elapsed));
    let clock_label = if duration.is_some() {
        "left"
    } else {
        "elapsed"
    };
    let progress_text = match duration {
        Some(limit) => format!("{} / {}", show_clock(elapsed), show_clock(limit)),
        None => "Open-ended".to_owned(),
    };
    let accent = if playing { MINT } else { MUTED };
    let images = !dense && width >= 240. && view == PanelView::Director && segments.len() <= 20;
    let current_image = !dense && width >= 240.;
    let mut play_button = el()
        .key(format!("{prefix}show-{show_id}-play-pause"))
        .role("button")
        .focusable(true)
        .label(format!("{} · {}", toggle.1, current.title))
        .help(toggle.1)
        .radius(frame::CONTROL)
        .focus_ring(2., 1., color(theme::SLIDER_VALUE))
        .fill(color(theme::TOOL_SELECTED))
        .hover_fill(color(theme::SELECTED_HOVER))
        .press_fill(color(theme::ROW))
        .on_press(move |s: &mut Studio| s.send(play.clone()));
    if current_image {
        let layout = snap
            .program_layout
            .as_ref()
            .filter(|_| active)
            .map(|pair| pair.landscape.as_str())
            .unwrap_or(&current.landscape);
        play_button = play_button.size(56., 32.);
        if let Some(poster) =
            s.set_library
                .shot_image(s.live.as_ref()?, &show.set, set, None, layout, 56., 32.)
        {
            play_button = play_button.child(poster);
        }
        play_button = play_button.child(
            el().absolute(15., 3.)
                .size(26., 26.)
                .center()
                .radius(13.)
                .fill(color(BG).alpha(0.86))
                .child(glyph(toggle.0, 16., TEXT)),
        );
    } else {
        play_button = play_button
            .size(28., 28.)
            .center()
            .child(glyph(toggle.0, 17., TEXT));
    }

    let mut info = row()
        .items_center()
        .gap(4.)
        .min_w(0.)
        .child(el().size(5., 5.).radius(2.5).fill(color(accent)))
        .child(title(status, 10., 600., accent));
    if width >= 265. {
        info = info.child(title(&progress_text, 10., 500., MUTED).min_w(0.).shrink());
    }
    let mut now = row()
        .min_w(0.)
        .items_center()
        .gap(6.)
        .px(6.)
        .h(if dense { 40. } else { 46. });
    if !dense {
        now = now.child(title(format!("{:02}", index + 1), 10., 600., MINT));
    }
    let mut time = col()
        .items_center()
        .gap(1.)
        .px(3.)
        .radius(frame::CONTROL)
        .child(
            title(&clock, if dense { 12. } else { 14. }, 650., TEXT)
                .key(format!("{prefix}segment-time")),
        )
        .child(title(clock_label, 10., 500., MUTED));
    if current.sequence.is_some() {
        let timing = RoomCommand::SegmentTiming {
            show: show_id.into(),
            segment: current.id.clone(),
            timed: duration.is_none(),
        };
        let hint = if duration.is_some() {
            "Make this segment open-ended"
        } else {
            "Use the authored duration"
        };
        time = time
            .key(format!("{prefix}segment-timing-{show_id}"))
            .role("button")
            .focusable(true)
            .label(format!("{clock} {clock_label} · {hint}"))
            .help(format!("{progress_text} · {hint}"))
            .focus_ring(2., 1., color(theme::SLIDER_VALUE))
            .hover_fill(color(theme::GRIP_HOVER))
            .on_press(move |s: &mut Studio| s.send(timing.clone()));
    } else {
        time = time.help(progress_text.clone());
    }
    now = now
        .child(play_button)
        .child(
            col()
                .w(0.)
                .grow(1.)
                .min_w(0.)
                .gap(2.)
                .child(
                    title(&current.title, if dense { 12. } else { 13. }, 650., TEXT)
                        .help(current.title.clone()),
                )
                .child(info),
        )
        .child(time);
    let mut current_row = col()
        .key(format!("{prefix}run-{show_id}-{}", current.id))
        .label(format!(
            "{} · {status} · {clock} {clock_label}",
            current.title
        ))
        .min_w(0.)
        .radius(frame::CONTROL)
        .clip_rounded(frame::CONTROL)
        .fill(color(theme::TRACK_SELECTED))
        .child(now);
    if let Some(limit) = duration {
        let progress = (elapsed / limit.max(0.001)).clamp(0., 1.) as f32;
        current_row = current_row.child(
            el().w_full()
                .h(3.)
                .fill(color(theme::SLIDER_RAIL_COMPACT))
                .help(progress_text)
                .child(el().h_full().w_frac(progress).fill(color(MINT))),
        );
    }
    if primary && show.set == "my-first-million" {
        current_row = current_row.child(host_direction_settings(s, snap, show_id, &current.id));
    }
    // Keep one row per segment, including when folded to current + next.
    // The active row has no take handler: pressing Pause cannot also fire a cut.
    let mut active_row = Some(current_row);
    for (i, segment) in segments.iter().enumerate() {
        if i == index {
            panel = panel.child(active_row.take().unwrap());
            continue;
        }
        let up_next = i == index + 1;
        if !expanded && !(primary && up_next) {
            continue;
        }
        let label = format!("Take {} to Program and play", segment.title);
        let take = run(i, false, false);
        let mut item = row()
            .key(format!("{prefix}run-{show_id}-{}", segment.id))
            .role("button")
            .label(label.clone())
            .help(label)
            .focusable(true)
            .focus_ring(2., 1., color(theme::SLIDER_VALUE))
            .items_center()
            .min_w(0.)
            .gap(6.)
            .px(6.)
            .h(if images {
                42.
            } else if dense {
                28.
            } else {
                32.
            })
            .radius(frame::CONTROL)
            .fill(color(theme::TRACK))
            .hover_fill(color(theme::GRIP_HOVER))
            .on_press(move |s: &mut Studio| s.send(take.clone()))
            .child(title(format!("{:02}", i + 1), 10., 560., MUTED));
        if images {
            if let Some(image) = s.set_library.shot_image(
                s.live.as_ref()?,
                &show.set,
                set,
                None,
                &segment.landscape,
                56.,
                32.,
            ) {
                item = item.child(image);
            }
        }
        let length = snap
            .project
            .segment_duration(show_id, segment)
            .map(show_clock)
            .unwrap_or_else(|| "Open".into());
        let mut name = title(&segment.title, 11., 600., TEXT)
            .min_w(0.)
            .w(0.)
            .grow(1.);
        if up_next && width >= 260. {
            name = col()
                .min_w(0.)
                .w(0.)
                .grow(1.)
                .child(title("Up next", 10., 500., MUTED))
                .child(title(&segment.title, 12., 600., TEXT));
        }
        item = item.child(name);
        if !up_next || width >= 200. {
            item = item.child(title(length, 10., 550., MUTED));
        }
        item = item.child(if up_next {
            el().key(format!("{prefix}show-{show_id}-take-next"))
                .h(22.)
                .px(7.)
                .center()
                .radius(frame::CONTROL)
                .fill(color(theme::TOOL_SELECTED))
                .child(title("Take", 11., 600., MINT))
        } else {
            glyph("play", 10., MUTED)
        });
        panel = panel.child(item);
    }
    Some(panel)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn remaining_time_stays_positive_until_the_cut() {
        assert_eq!(countdown(60., 59.999), "0:01");
        assert_eq!(countdown(60., 60.), "0:00");
        assert_eq!(countdown(60., 61.), "0:00");
        assert_eq!(countdown(3601., 0.), "1:00:01");
    }
    #[test]
    fn gallery_fits_every_dock() {
        for width in 150..1600 {
            let area = width as f32;
            for rows in [false, true] {
                let w = gallery_width(area, rows);
                assert!(w <= area && w >= 118.);
            }
        }
    }
}
