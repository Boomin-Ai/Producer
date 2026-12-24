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
    build_player(s, snap, show_id, show, set, prefix, width, None)
}

pub(super) fn build_player(
    s: &Studio,
    snap: &Snapshot,
    show_id: &str,
    show: &producer_production_contract::Show,
    set: &producer_production_contract::Set,
    prefix: &str,
    width: f32,
    pinned: Option<&mut Vec<El>>,
) -> Option<El> {
    let program = snap
        .program_segment
        .as_ref()
        .or(snap.project.playing_segment.as_ref())
        .filter(|(show, _)| snap.program_kind == "show" && show == show_id);
    let active = program.is_some();
    // Pin the on-air order even if the operator opens a different edit.
    let prepared = active
        && snap.program_run.is_none()
        && !snap.program_playing
        && snap.program_position == 0.;
    let candidate = if active && !prepared {
        snap.program_run.clone()
    } else {
        s.nle
            .program_candidate(snap, show_id)
            .filter(|l| program.is_none_or(|(_, part)| &l.run.segments[0].segment == part))
    };
    let link = candidate
        .as_ref()
        .filter(|l| l.run.show == show_id && l.run.set == show.set);
    let segments: Vec<_> = if let Some(l) = link {
        l.run
            .segments
            .iter()
            .map(|b| show.segments.iter().find(|p| p.id == b.segment))
            .collect::<Option<_>>()?
    } else {
        show.segments.iter().collect()
    };
    let entry = match program {
        Some((_, id)) => Some(id.as_str()),
        None => snap
            .project
            .show_entry_segment(show_id)
            .map(|segment| segment.id.as_str()),
    };
    let index = link
        .map(|l| l.index)
        .or_else(|| entry.and_then(|id| segments.iter().position(|part| part.id == id)))
        .unwrap_or(0);
    let current = segments.get(index)?;
    let duration = link
        .map(|l| l.seconds(index))
        .or_else(|| snap.project.segment_duration(show_id, current));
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
    let run = |i: usize, paused: bool, restart: bool| {
        if let Some(l) = link {
            l.command(i, paused, restart)
        } else {
            RoomCommand::RunSegment {
                show: show_id.to_owned(),
                segment: segments[i].id.clone(),
                paused,
                restart,
                layout: None,
            }
        }
    };
    let play = if !active || finished || (prepared && link.is_some()) {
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
    let dense = view == PanelView::Compact || width < 220.;
    let rich = matches!(view, PanelView::Director | PanelView::Expanded);
    // Shortcuts and Set Controls have independent disclosure state.
    let fold_key = format!("rundown/{prefix}/{show_id}");
    let expanded = if primary {
        rich != s.controller_folds.contains(&fold_key)
    } else {
        s.expanded_rundown.as_deref() == Some(show_id)
    };
    let id = show_id.to_owned();
    let is_pinned = pinned.is_some();
    let mut pinned = pinned;
    let compact = width < 220.;
    let disclosure = row()
        .key(format!("{prefix}rundown-{show_id}"))
        .role("button")
        .focusable(true)
        .label(if expanded {
            "Collapse rundown"
        } else {
            "Expand rundown"
        })
        .h(25.)
        .gap(3.)
        .items_center()
        .px(3.)
        .radius(frame::CONTROL)
        .hover_fill(color(theme::GRIP_HOVER))
        .focus_ring(2., 1., color(theme::SLIDER_VALUE))
        .child(title(
            if compact { "List" } else { "Rundown" },
            11.,
            600.,
            TEXT,
        ))
        .expanded(expanded)
        .child(expansion_mark(expanded))
        .on_press(move |s: &mut Studio| {
            if !primary {
                s.expanded_rundown = (!expanded).then(|| id.clone());
            } else if !s.controller_folds.remove(&fold_key) {
                s.controller_folds.insert(fold_key.clone());
            }
        });
    let mut panel = col().gap(1.).min_w(0.);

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
    // Give playback a dedicated target. Artwork belongs to Director view and
    // never doubles as a button, especially in a narrow side dock.
    let images = !dense && width >= 332. && view == PanelView::Director && segments.len() <= 20;
    let diameter = if dense { 24. } else { 30. };
    let play_button = el()
        .key(format!("{prefix}show-{show_id}-play-pause"))
        .role("button")
        .focusable(true)
        .label(format!("{} · {}", toggle.1, current.title))
        .help(toggle.1)
        .size(diameter, diameter)
        .center()
        .radius(diameter * 0.5)
        .focus_ring(2., 1., color(theme::SLIDER_VALUE))
        .fill(color(if playing { MINT } else { TEXT }))
        .hover_fill(color(if playing { TEXT } else { MINT }))
        .press_fill(color(MUTED))
        .on_press(move |s: &mut Studio| s.send(play.clone()))
        .child(glyph(toggle.0, if dense { 15. } else { 18. }, BG));

    let mut info = row()
        .items_center()
        .gap(5.)
        .min_w(0.)
        .child(title(
            format!("{:02} / {:02}", index + 1, segments.len()),
            10.,
            620.,
            accent,
        ))
        .child(title(status, 10., 550., MUTED));
    if let Some(link) = link.filter(|_| width >= 235.) {
        let name = s.nle.tabs().into_iter().find(|(id, _, _)| *id == link.tab.as_str())
            .map(|(_, name, _)| name.to_owned()).unwrap_or_else(|| "Timeline".to_owned());
        info = info.child(title(name, 10., 550., MINT).shrink());
    } else if width >= 315. && !images && duration.is_some() {
        info = info.child(title(&progress_text, 10., 500., MUTED).shrink());
    }
    let mut now = row()
        .min_w(0.)
        .items_center()
        .gap(6.)
        .h(if dense { 39. } else { 49. });
    if images {
        let layout = snap
            .program_layout
            .as_ref()
            .filter(|_| active)
            .map(|pair| pair.landscape.as_str())
            .unwrap_or(&current.landscape);
        if let Some(poster) =
            s.set_library
                .shot_image(s.live.as_ref()?, &show.set, set, None, layout, 56., 32.)
        {
            now = now.child(poster);
        }
    }
    let mut time = col()
        .items_center()
        .gap(1.)
        .radius(frame::CONTROL)
        .child(
            title(
                &clock,
                if dense {
                    16.
                } else if clock.len() > 5 {
                    18.
                } else {
                    23.
                },
                670.,
                if playing { MINT } else { TEXT },
            )
            .key(format!("{prefix}segment-time")),
        )
        .child(title(
            if duration.is_some() {
                if dense {
                    "left"
                } else {
                    "remaining"
                }
            } else {
                "elapsed"
            },
            10.,
            500.,
            MUTED,
        ));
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
        .child(
            col().w(0.).grow(1.).min_w(0.).gap(2.).child(info).child(
                title(&current.title, if dense { 13. } else { 17. }, 670., TEXT)
                    .help(current.title.clone()),
            ),
        )
        .child(time);

    // Each bar represents one segment. Only the current bar shows elapsed time.
    // This is an indicator, never a seek target on a live program.
    let mut strip = row().items_center().gap(3.).h(4.).w_full();
    let fraction = duration.map(|limit| (elapsed / limit.max(0.001)).clamp(0., 1.) as f32);
    let grouped = segments.len() > (width / 10.) as usize;
    for i in if grouped {
        index..index + 1
    } else {
        0..segments.len()
    } {
        let mut bar = el()
            .w(0.)
            .grow(1.)
            .h(4.)
            .clip_rounded(2.)
            .fill(if i < index {
                color(MINT).alpha(0.5)
            } else if i == index {
                color(MINT).alpha(0.3)
            } else {
                color(theme::SLIDER_RAIL_COMPACT)
            })
            .help(if i == index {
                format!("{} · {progress_text}", current.title)
            } else {
                segments[i].title.clone()
            });
        if i == index {
            bar = bar.child(
                el().h_full()
                    .w_frac(fraction.unwrap_or(1.))
                    .fill(color(MINT)),
            );
        }
        strip = strip.child(bar);
    }
    let size = if compact { 21. } else { 27. };
    let transport = row()
        .items_center()
        .min_w(0.)
        .gap(if compact { 1. } else { 4. })
        .h(diameter + 6.)
        .child(previous.size(size, 24.))
        .child(play_button)
        .child(next.size(size, 24.))
        .child(restart.size(size, 24.))
        .child(el().w(0.).grow(1.))
        .child(disclosure);
    let mut current_row = col()
        .key(format!("{prefix}run-{show_id}-{}", current.id))
        .label(format!(
            "{} · {status} · {clock} {clock_label}",
            current.title
        ))
        .min_w(0.)
        .px(if dense { 2. } else { 6. })
        .gap(3.)
        .child(strip)
        .child(now)
        .child(transport);
    if primary && show.set == "my-first-million" {
        current_row = current_row.child(host_direction_settings(s, snap, show_id, &current.id));
    }
    // Keep one row per segment, including when folded to current + next.
    // The active row has no take handler: pressing Pause cannot also fire a cut.
    // The transport stays at the top even when a later segment is selected.
    if let Some(top) = pinned.as_deref_mut() {
        top.push(current_row);
    } else {
        panel = panel.child(current_row);
    }
    for (i, segment) in segments.iter().enumerate() {
        if i == index {
            continue;
        }
        let up_next = i == index + 1;
        if !expanded && !(primary && up_next) {
            continue;
        }
        let label = format!("Take {} to Program and play", segment.title);
        let take = run(i, false, false);
        let mut item = row()
            .key(if link.is_some() {
                format!("{prefix}run-{show_id}-{i}-{}", segment.id)
            } else {
                format!("{prefix}run-{show_id}-{}", segment.id)
            })
            .role("button")
            .label(label.clone())
            .help(label)
            .focusable(true)
            .focus_ring(2., 1., color(theme::SLIDER_VALUE))
            .items_center()
            .min_w(0.)
            .gap(if dense { 4. } else { 7. })
            .px(if dense { 3. } else { 5. })
            .h(if images {
                42.
            } else if dense {
                28.
            } else {
                32.
            })
            .radius(frame::CONTROL)
            .hover_fill(color(theme::GRIP_HOVER))
            .on_press(move |s: &mut Studio| s.send(take.clone()))
            .child(el().w(if dense { 26. } else { 32. }).center().child(title(
                if up_next {
                    "Next".into()
                } else {
                    format!("{:02}", i + 1)
                },
                10.,
                560.,
                MUTED,
            )));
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
        let length = link
            .map(|l| l.seconds(i))
            .or_else(|| snap.project.segment_duration(show_id, segment))
            .map(show_clock)
            .unwrap_or_else(|| "Open".into());
        item = item.child(
            title(&segment.title, if up_next { 12. } else { 11. }, 600., TEXT)
                .min_w(0.)
                .w(0.)
                .grow(1.),
        );
        if !up_next || width >= 200. {
            item = item.child(title(length, 10., 550., MUTED));
        }
        item = item.child(if up_next {
            el().key(format!("{prefix}show-{show_id}-take-next"))
                .h(22.)
                .px(7.)
                .center()
                .radius(frame::CONTROL)
                .fill(color(SURFACE))
                .child(title("Take", 11., 600., MINT))
        } else {
            glyph("play", 10., MUTED)
        });
        if is_pinned && up_next && !expanded {
            if let Some(top) = pinned.as_deref_mut() {
                top.push(el().w_full().h(1.).fill(color(theme::SEAM)));
                top.push(item);
            }
        } else {
            panel = panel.child(item);
        }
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
