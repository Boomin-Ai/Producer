use super::*;
#[path="show_drag.rs"]
mod motion;
pub(in crate::rune_studio::timeline) use motion::RunDrag;
use motion::Kind;
use crate::engine::show_lane;
fn readable(id: &str) -> String {
    id.trim_end_matches("-landscape")
        .split(['-', '_'])
        .filter(|word| !word.is_empty())
        .map(|word| {
            let mut it = word.chars();
            let first = it.next().unwrap();
            format!("{}{}", first.to_uppercase(), it.as_str())
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn changes(cue: &show_lane::Cue, before: Option<&show_lane::Cue>) -> Vec<String> {
    let mut labels = Vec::new();
    let Some(old) = before else { return labels };
    if old.layout != cue.layout {
        labels.push(readable(if old.layout.landscape == cue.layout.landscape {
            &cue.layout.vertical
        } else {
            &cue.layout.landscape
        }));
    }
    for (name, &on) in &cue.visible {
        if old.visible.get(name) != Some(&on) {
            labels.push(format!(
                "{} {}",
                readable(name),
                if on { "on" } else { "off" }
            ));
        }
    }
    for (name, value) in &cue.fields {
        if old.fields.get(name) != Some(value) {
            labels.push(readable(name));
        }
    }
    if cue.framing_changed(old) {
        labels.push("Framing".into());
    }
    if cue.stage_changed(old) {
        labels.push("Stage".into());
    }
    labels
}

pub(super) fn rows(s: &Studio) -> usize {
    usize::from(!instruments::active(s) && display(s).show_run.is_some())
}

fn dismiss(s: &mut Studio) {
    s.nle.ui.run_menu = None
}

fn format_duration(frames: u64, fps: u64) -> String {
    let seconds = frames / fps;
    let mut t = format!("{}:{:02}", seconds / 60, seconds % 60);
    if frames % fps != 0 {
        t.push_str(&format!(":{:02}", frames % fps));
    }
    t
}

pub(super) fn lane(s: &Studio, v: View) -> El {
    let doc = display(s);
    let run = doc.show_run.as_ref().unwrap();
    let p = s.live.as_ref().map(|l| &l.snapshot.project);
    let show = p.and_then(|p| p.production.shows.get(&run.show));
    let fps = u64::from(doc.fps);
    let editable = s.nle.reviewed().is_none() && !s.nle.source_preview();
    let mut strip = el()
        .size(v.width, TEXT_ROW)
        .clip_rounded(0.)
        .fill(color(CANVAS));
    let mut start = 0;
    for (i, b) in run.segments.iter().enumerate() {
        let at = start;
        start += b.duration;
        let left = v.x(at);
        let right = v.x(start);
        if left >= v.width || right <= 0. {
            continue;
        }
        let a = left.max(0.);
        let w = (right.min(v.width) - a - 1.).max(1.);
        let name = show
            .and_then(|show| show.segments.iter().find(|seg| seg.id == b.segment))
            .map(|seg| seg.title.clone())
            .unwrap_or_else(|| readable(&b.segment));
        let length = format_duration(b.duration, fps);
        let selected = (at..start).contains(&s.nle.position);
        let mut card = el()
            .key(format!("run-block-{i}"))
            .role("button")
            .label(format!("{name} · {length}"))
            .absolute(a, 1.)
            .size(w, TEXT_ROW - 2.)
            .clip_rounded(4.)
            .radius(4.)
            .fill(color(if selected {
                theme::TRACK_SELECTED
            } else {
                theme::ROW
            }))
            .hover_fill(color(theme::TOOL_SELECTED))
            .help(format!(
                "{name} · {length} · Drag to reorder, trim the right edge or right-click to edit"
            ))
            .cursor(Cursor::Grab)
            .on_secondary_press(move |s: &mut Studio, _, _| {
                if editable {
                    s.nle.ui.run_menu = Some((i, None))
                }
            })
            .on_drag(move |s: &mut Studio,d,tx| {motion::handle(s,tx,d,v,i,Kind::Move,editable)});
        if w > 34. {
            card = card.child(
                title(name, 11., 640., if selected { MINT } else { TEXT })
                    .absolute(7., 3.)
                    .w((w - if w > 148. { 60. } else { 16. }).max(1.)),
            );
            if w > 148. {
                card = card.child(title(length, 10., 500., MUTED).absolute(w - 50., 4.).w(43.));
            }
        }
        let source = p.and_then(|p| show_lane::lane(p, &run.show, &b.segment));
        let mut previous = None;
        for (&frame, &ms) in &b.cues {
            let cue = source.and_then(|lane| lane.get(&ms));
            let x = v.x(at + frame) - a;
            let before = previous;
            previous = cue;
            if x < 0. || x >= w {
                continue;
            }
            let desc = cue
                .map(|c| changes(c, before).join(" · "))
                .unwrap_or_default();
            let label = if frame == 0 {
                "Opening".into()
            } else if desc.is_empty() {
                "Set cue".into()
            } else {
                desc
            };
            card = card.child(
                el().key(format!("run-cue-{i}-{frame}"))
                    .role("button")
                    .label(label.clone())
                    .absolute(x - 3., 18.)
                    .size(7., 11.)
                    .center()
                    .child(el().size(3., 7.).radius(1.).fill(color(MINT)))
                    .cursor(Cursor::ResizeEw)
                    .help(format!("{}   {label}", format_duration(at + frame, fps)))
                    .on_secondary_press(move |s: &mut Studio, _, _| {
                        if editable {
                            s.nle.ui.run_menu = Some((i, Some(frame)))
                        }
                    })
                    .on_drag(move |s: &mut Studio,d,tx| {motion::handle(s,tx,d,v,i,Kind::Cue(frame),editable)}),
            );
        }
        if editable && right <= v.width && w >= 12. {
            card = card.child(
                el().key(format!("run-trim-{i}"))
                    .absolute(w - 7., 0.)
                    .size(7., 18.)
                    .cursor(Cursor::ResizeEw)
                    .hover_fill(color(MINT))
                    .help("Drag to change duration")
                    .on_drag(move |s: &mut Studio,d,tx| {motion::handle(s,tx,d,v,i,Kind::Trim,editable)}),
            );
        }
        strip = strip.child(card);
    }
    let strip = motion::preview(s,v,strip,run);
    row()
        .h(TEXT_ROW)
        .min_h(TEXT_ROW)
        .w_full()
        .child(
            row()
                .size(HEADER, TEXT_ROW)
                .items_center()
                .px(7.)
                .fill(color(PANEL))
                .child(title("Show", 11., 650., MINT).grow(1.))
                .child(
                    chip("run-options", "⋯", false, |s| {
                        if let Some(r) = &s.nle.edit.show_run {
                            let i = r.at(s.nle.position).map_or(r.segments.len() - 1, |e| e.0);
                            s.nle.ui.run_menu = Some((i, None));
                        }
                    })
                    .label("Edit show segments")
                    .help("Add or change a segment")
                    .disabled(!editable),
                ),
        )
        .child(strip.child(playhead(s, v, TEXT_ROW, "head-show".into())))
}

pub(super) fn menu(s: &Studio) -> Option<El> {
    let (i, cue) = s.nle.ui.run_menu?;
    let run = s.nle.edit.show_run.as_ref()?;
    let p = &s.live.as_ref()?.snapshot.project;
    let source = p.production.shows.get(&run.show)?;
    let block = run.segments.get(i)?;
    let name = &source
        .segments
        .iter()
        .find(|seg| seg.id == block.segment)?
        .title;
    let fps = s.nle.edit.fps;
    let at: u64 = run.segments[..i].iter().map(|b| b.duration).sum();
    let anchor = if let Some(f) = cue {
        format!("run-cue-{i}-{f}")
    } else {
        format!("run-block-{i}")
    };
    let mut menu = col()
        .key("show-block-menu")
        .role("dialog")
        .label("Show segment")
        .anchored_fit(anchor, rune::Side::Bottom, rune::Align::Start, 3.)
        .w(202.)
        .padding(6.)
        .gap(4.)
        .radius(7.)
        .fill(color(SURFACE))
        .border(1., color(theme::GRIP))
        .modal(true, dismiss)
        .child(title(name, 12., 650., TEXT).px(6.).h(20.));
    if let Some(frame) = cue {
        return Some(
            menu.child(chip("cue-go", "Go to cue", false, move |s| {
                dismiss(s);
                s.nle.seek(at + frame)
            }))
            .child(
                chip("cue-remove", "Remove from run", false, move |s| {
                    dismiss(s);
                    s.nle.edit_run(|r| {
                        r.segments[i].cues.remove(&frame);
                    });
                })
                .disabled(frame == 0),
            ),
        );
    }
    menu = menu
        .child(
            row()
                .gap(3.)
                .child(title("Duration", 11., 550., MUTED).grow(1.))
                .child(title(
                    format_duration(block.duration, fps.into()),
                    11.,
                    600.,
                    TEXT,
                )),
        )
        .child(
            row()
                .gap(3.)
                .child(chip("short-run", "30 sec", false, move |s| {
                    dismiss(s);
                    s.nle.edit_run(|r| {
                        let b = &mut r.segments[i];
                        b.duration = 30 * u64::from(fps);
                        b.cues.retain(|f, _| *f < b.duration);
                    });
                }))
                .child(chip("restore-run", "Reset segment", false, move |s| {
                    dismiss(s);
                    if let Some(l) = &s.live {
                        s.nle.edit_run(|r| {
                            if let Some(mut b) = crate::nle::show_run::block(
                                &l.snapshot.project,
                                &r.show,
                                &r.segments[i].segment,
                                fps,
                                None,
                            ) {
                                b.occurrence.clone_from(&r.segments[i].occurrence);
                                r.segments[i] = b
                            }
                        })
                    }
                })),
        )
        .child(
            chip("remove-run-block", "Remove segment", false, move |s| {
                dismiss(s);
                s.nle.edit_run(|r| {
                    if r.segments.len() > 1 {
                        r.segments.remove(i);
                    }
                });
            })
            .disabled(run.segments.len() == 1),
        )
        .child(title("Insert after", 11., 600., MUTED).px(6.).h(20.));
    let mut choices = col().max_h(180.).scroll(Default::default()).gap(2.);
    for part in &source.segments {
        let id = part.id.clone();
        choices = choices.child(
            chip(&format!("insert-show-{id}"), &part.title, false, move |s| {
                dismiss(s);
                if let Some(l) = &s.live {
                    s.nle.edit_run(|r| {
                        if let Some(b) = crate::nle::show_run::block(
                            &l.snapshot.project,
                            &r.show,
                            &id,
                            fps,
                            Some(30),
                        ) {
                            r.segments.insert(i + 1, b);
                        }
                    })
                }
            })
            .w_full(),
        );
    }
    Some(menu.child(choices))
}
