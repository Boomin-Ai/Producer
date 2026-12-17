//! Local publishing desk. No network work, disk writes or sends while planning.
use super::*;
use crate::clips::{File, Saved};
use crate::workspace::PanelView;

#[derive(Default)]
pub(super) struct Desk {
    pub(super) posters: BTreeMap<PathBuf, Thumbnail>,
    selected: Option<PathBuf>,
    handoff: Option<PathBuf>,
    drafts: BTreeMap<PathBuf, Draft>,
    framing: usize,
    week: i32,
}

#[derive(Default)]
struct Draft {
    caption: TextEdit,
    schedule: TextEdit,
}

impl Desk {
    pub(super) fn take_handoff(&mut self) -> Option<(PathBuf, TextEdit, TextEdit)> {
        let path = self.handoff.take()?;
        let draft = self.drafts.remove(&path).unwrap_or_default();
        Some((path, draft.caption, draft.schedule))
    }

    fn selected<'a>(&self, clips: &'a [Saved]) -> Option<(&'a Saved, &'a File)> {
        let mut files = clips
            .iter()
            .flat_map(|clip| clip.files.iter().map(move |file| (clip, file)));
        let first = files.next()?;
        Some(
            files
                .find(|(_, file)| self.selected.as_ref() == Some(&file.path))
                .unwrap_or(first),
        )
    }
}

fn linked_clip(s: &Studio) -> Option<(&Saved, &File)> {
    let ws = &s.live.as_ref()?.snapshot.project.workspace;
    if !ws.panel_mounted(PanelId::Clips) || ws.docks[&ws.panels[&PanelId::Clips].edge].collapsed && !ws.centered(PanelId::Clips) {
        return None;
    }
    panels::clips::current(s)
}

pub(super) fn calendar(s: &Studio) -> bool {
    s.panel_view(PanelId::Publish) == PanelView::Calendar
}

pub(super) fn recent(s: &Studio) -> &[Saved] {
    s.live
        .as_ref()
        .and_then(|live| live.clip_view.as_ref())
        .map(|(status, _)| status.recent.as_slice())
        .unwrap_or_default()
}

/// Decode at most one still at a time. Background work follows the selected
/// file, never the whole library or a hidden Publish dock.
pub(super) fn load_poster(s: &mut Studio) {
    let Some(live) = s.live.as_ref() else { return };
    let p = &s.publish;
    let desk = &p.distribution;
    if !live
        .snapshot
        .project
        .workspace
        .panel_mounted(PanelId::Publish)
        || desk
            .posters
            .values()
            .any(|thumb| matches!(thumb, Thumbnail::Loading(_)))
    {
        return;
    }
    let path = if p.composing {
        p.files
            .first()
            .filter(|path| mime(path).is_ok_and(|kind| kind.starts_with("video/")))
    } else if p.scope.is_none() && !s.compact_view(PanelId::Publish) {
        let Some((status, queued)) = live.clip_view.as_ref() else {
            return;
        };
        let clips = if queued.is_empty() {
            status.recent.as_slice()
        } else {
            queued.as_slice()
        };
        let linked = if queued.is_empty() { linked_clip(s) } else { None };
        linked.or_else(|| desk.selected(clips)).map(|(_, file)| &file.path)
    } else {
        None
    };
    let Some(path) = path
        .filter(|path| !desk.posters.contains_key(*path))
        .cloned()
    else {
        return;
    };
    let posters = &mut s.publish.distribution.posters;
    if posters.len() >= 6 {
        posters.pop_first();
    }
    let (tx, rx) = mpsc::channel();
    posters.insert(path.clone(), Thumbnail::Loading(rx));
    std::thread::spawn(move || {
        // Use the large still for the selected clip. A list thumbnail looks
        // soft in the center dock, particularly through the portrait guide.
        let _ = tx.send(panels::clips::decode(&(path, Some(0))).context("Preview unavailable"));
    });
}

pub(super) fn guide(s: &Studio, path: &Path, width: f32) -> El {
    let desk = &s.publish.distribution;
    let h = width * 9. / 16.;
    let mut tabs = row().w_full().gap(3.);
    for (index, label) in ["16:9", "9:16", "1:1"].into_iter().enumerate() {
        tabs = tabs.child(
            button(
                format!("publish-framing-{index}"),
                label,
                desk.framing == index,
                move |s| {
                    s.publish.distribution.framing = index;
                },
            )
            .w(0.)
            .min_w(0.)
            .grow(1.)
            .px(2.)
            .h(24.)
            .label(format!("Preview {label} framing"))
            .help("Center crop preview only. Upload uses the original file."),
        );
    }
    let w = match desk.framing {
        1 => h * 9. / 16.,
        2 => h,
        _ => width,
    };
    let mat = el()
        .size(w, h)
        .center()
        .clip_rounded(5.)
        .radius(5.)
        .fill(color(BG));
    let artwork = match desk.posters.get(path) {
        Some(Thumbnail::Ready(image)) => mat
            .role("img")
            .label("Clip framing preview")
            .pixels_fit(image, SurfaceFit::Fill),
        Some(Thumbnail::Failed(_)) => mat.child(title("No preview", 11., 500., MUTED)),
        _ => mat.child(publish_icon("clip", 17., MUTED)),
    };
    col()
        .w_full()
        .min_w(0.)
        .gap(5.)
        .child(
            el().w_full()
                .h(h)
                .radius(6.)
                .center()
                .fill(color(BG))
                .child(artwork),
        )
        .child(tabs)
        .child(title("Framing preview only", 10., 500., MUTED))
}

#[cfg(windows)]
fn days(week: i32) -> Vec<(String, String)> {
    // Advance civil dates, never fixed 24-hour intervals across DST.
    let today = chrono::Local::now().date_naive();
    (0..7).filter_map(|offset| {
        let day = today.checked_add_signed(chrono::Duration::days(i64::from(week) * 7 + offset))?;
        Some((day.format("%Y-%m-%d").to_string(), day.format("%a %-d").to_string()))
    }).collect()
}

#[cfg(not(windows))]
// Calendar arithmetic uses local noon to avoid skipping a day across DST.
fn days(week: i32) -> Vec<(String, String)> {
    let mut date: libc::tm = unsafe { std::mem::zeroed() };
    let now = unsafe { libc::time(std::ptr::null_mut()) };
    if unsafe { libc::localtime_r(&now, &mut date) }.is_null() {
        return vec![];
    }
    date.tm_hour = 12;
    date.tm_mday += week * 7;
    let mut dates = vec![];
    for _ in 0..7 {
        date.tm_isdst = -1;
        if unsafe { libc::mktime(&mut date) } == -1 {
            break;
        }
        let day = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][date.tm_wday as usize];
        dates.push((
            format!(
                "{:04}-{:02}-{:02}",
                date.tm_year + 1900,
                date.tm_mon + 1,
                date.tm_mday
            ),
            format!("{day} {}", date.tm_mday),
        ));
        date.tm_mday += 1;
    }
    dates
}

fn planner(s: &Studio, path: &Path, draft: &Draft) -> El {
    let desk = &s.publish.distribution;
    let mut week = row().gap(3.).flex_wrap();
    for (date, label) in days(desk.week) {
        let target = path.to_owned();
        let selected = draft.schedule.text.starts_with(&date);
        let help = date.clone();
        week = week.child(
            button(format!("publish-date-{date}"), label, selected, move |s| {
                let schedule = &mut s
                    .publish
                    .distribution
                    .drafts
                    .entry(target.clone())
                    .or_default()
                    .schedule;
                let time = schedule
                    .text
                    .split_once(' ')
                    .map_or("12:00", |(_, time)| time);
                *schedule = TextEdit::new(format!("{date} {time}"));
            })
            .help(help)
            .px(5.)
            .h(24.),
        );
    }
    let target = path.to_owned();
    col()
        .gap(5.)
        .w_full()
        .child(
            row()
                .items_center()
                .gap(3.)
                .child(title("Plan a date", 11., 600., TEXT).grow(1.))
                .child(
                    button("publish-prev-week", "‹", false, |s| {
                        s.publish.distribution.week -= 1
                    })
                    .label("Previous week")
                    .disabled(desk.week == 0)
                    .h(23.),
                )
                .child(
                    button("publish-next-week", "›", false, |s| {
                        s.publish.distribution.week += 1
                    })
                    .label("Next week")
                    .disabled(desk.week >= 52)
                    .h(23.),
                ),
        )
        .child(week)
        .child(
            field("Planned local time", &draft.schedule, move |s| {
                &mut s
                    .publish
                    .distribution
                    .drafts
                    .entry(target.clone())
                    .or_default()
                    .schedule
            })
            .placeholder("YYYY-MM-DD HH:MM", color(MUTED))
            .h(28.),
        )
        .child(title("Local time · Unscheduled", 10., 500., MUTED))
}

fn assistant(name: &str, duration_ms: i64, caption: &str, s: &Studio) -> El {
    let prompt=format!("Suggest three concise social captions for the {:.1}s clip titled {:?}. My notes: {:?}. Draft only. Ask for context if needed.", duration_ms as f64/1000.,name,caption);
    let occupied = !s.chat.input.text.trim().is_empty();
    button("publish-assistant", "Ask Assistant", false, move |s| {
        if !s.chat.input.text.trim().is_empty() {
            return;
        }
        s.chat.input = TextEdit::new(prompt.clone());
        if s.live.as_ref().is_some_and(|l| {
            !l.snapshot
                .project
                .workspace
                .panel_mounted(PanelId::Assistant)
        }) {
            s.send(RoomCommand::Workspace {
                command: WorkspaceCommand::Visibility {
                    panel: PanelId::Assistant,
                    visible: true,
                },
            });
        }
    })
    .disabled(occupied)
    .opacity(if occupied { 0.55 } else { 1. })
    .help(if occupied {
        "Finish the draft in Assistant first"
    } else {
        "Prepare a prompt to review. No message or media is sent."
    })
}

fn pane(key: &'static str, weight: f32, body: El) -> El {
    col()
        .key(key)
        .w(0.)
        .grow(weight)
        .min_w(0.)
        .h_full()
        .min_h(0.)
        .child(body.w_full())
        .scroll(Default::default())
}

pub(super) fn local(
    s: &Studio,
    b: El,
    queued: &[Saved],
    split: bool,
    width: f32,
    height: f32,
) -> El {
    let desk = &s.publish.distribution;
    let clips = if queued.is_empty() { recent(s) } else { queued };
    let linked = if queued.is_empty() { linked_clip(s) } else { None };
    let active = linked.or_else(|| desk.selected(clips));
    let compact = s.compact_view(PanelId::Publish);
    let rehearsal = rehearsal::broadcast(s);
    let columns = split && (width >= 810. || linked.is_some()) && !compact;
    let mut list = col().gap(4.).w_full().min_w(0.).child(
        row()
            .w_full()
            .gap(5.)
            .items_center()
            .child(
                title(
                    if queued.is_empty() {
                        "Saved clips"
                    } else {
                        "Local queue"
                    },
                    13.,
                    650.,
                    TEXT,
                )
                .grow(1.),
            )
            .child(title(clips.len().to_string(), 11., 600., MUTED)),
    );
    if active.is_none() {
        list = list
            .child(title("No clips available", 12., 500., MUTED))
            .child(
                text("Save a clip from the Clips panel to start a post.")
                    .font(TextStyle::new(12., 450.))
                    .color(color(MUTED)),
            );
        if !rehearsal {
            list = list.child(settings::panel_account(s, PanelId::Publish));
        }
        return if split {
            pane("publish-empty", 1., list).w_full()
        } else {
            b.child(list)
        };
    }
    let (clip, file) = active.unwrap();
    let path = &file.path;
    let limit = 20 + s.publish.limit;
    for item in clips.iter().take(if linked.is_some() {0} else {limit}) {
        for f in &item.files {
            let target = f.path.clone();
            let selected = target == *path;
            let draft = desk
                .drafts
                .get(&target)
                .is_some_and(|d| !d.caption.text.is_empty() || !d.schedule.text.is_empty());
            let duration = format!(
                "{}:{:04.1}",
                f.duration_ms / 60_000,
                (f.duration_ms % 60_000) as f64 / 1000.
            );
            let name = if item.name.is_empty() {
                "Untitled clip"
            } else {
                &item.name
            };
            let mut info = col().min_w(0.).w(0.).grow(1.).gap(2.).child(title(
                name,
                12.,
                600.,
                if selected { MINT } else { TEXT },
            ));
            if !compact {
                info = info.child(title(
                    format!(
                        "{}{}",
                        f.output.label(),
                        if draft { " · Draft" } else { "" }
                    ),
                    10.,
                    500.,
                    MUTED,
                ));
            }
            list = list.child(
                row()
                    .w_full()
                    .min_w(0.)
                    .items_center()
                    .gap(5.)
                    .px(8.)
                    .py(if compact { 5. } else { 8. })
                    .key(format!("publish-pick-{}-{}", item.id, f.output.label()))
                    .role("button")
                    .focusable(true)
                    .label(format!("Select {name}, {}, {duration}", f.output.label()))
                    .help(name)
                    .radius(6.)
                    .border(
                        1.,
                        color(if selected {
                            MINT
                        } else {
                            theme::TRANSPORT_BORDER
                        }),
                    )
                    .fill(color(if selected {
                        theme::TOOL_SELECTED
                    } else {
                        theme::ROW
                    }))
                    .hover_fill(color(theme::GRIP_HOVER))
                    .focus_ring(2., 1., color(MINT))
                    .child(info)
                    .child(title(
                        duration,
                        11.,
                        550.,
                        if selected { MINT } else { MUTED },
                    ))
                    .on_press(move |s: &mut Studio| {
                        s.publish.distribution.selected = Some(target.clone());
                        s.publish.distribution.handoff = None;
                    }),
            );
        }
    }
    if clips.len() > limit {
        list = list.child(button(
            "publish-local-more",
            "Show more clips",
            false,
            |s| s.publish.limit += 20,
        ));
    }

    let mut preview = col().gap(7.).min_w(0.).child(
        row()
            .w_full()
            .items_center()
            .gap(5.)
            .child(title(&clip.name, 13., 650., TEXT).grow(1.).help(&clip.name))
            .child(title("Private", 10., 600., MINT)),
    );
    if !compact {
        let available = if split && linked.is_some() {
            width * 0.61 - 30.
        } else if columns {
            width * 0.4 - 24.
        } else if split {
            width * 0.58 - 24.
        } else {
            width - 32.
        };
        let max_width = (height * 0.72).clamp(144., 600.);
        preview = preview.child(guide(s, path, available.clamp(94., max_width)));
    }
    if !queued.is_empty() && !rehearsal {
        preview = preview.child(remove_button(clip.id).self_start());
    }

    let empty = Draft::default();
    let draft = desk.drafts.get(path).unwrap_or(&empty);
    let target = path.clone();
    let mut editor = col()
        .min_w(0.)
        .gap(7.)
        .child(title("Caption", 12., 600., TEXT))
        .child(
            field("Local clip caption", &draft.caption, move |s| {
                &mut s
                    .publish
                    .distribution
                    .drafts
                    .entry(target.clone())
                    .or_default()
                    .caption
            })
            .placeholder("Write a caption…", color(MUTED))
            .h(if compact { 30. } else { 56. }),
        )
        .child(
            row()
                .flex_wrap()
                .items_center()
                .gap(5.)
                .child(assistant(
                    &clip.name,
                    file.duration_ms,
                    &draft.caption.text,
                    s,
                ))
                .child(title(
                    format!("{} / 2200", draft.caption.text.chars().count()),
                    10.,
                    500.,
                    MUTED,
                )),
        );
    if calendar(s) || columns || s.expanded_view(PanelId::Publish) {
        editor = editor
            .child(el().h(1.).w_full().fill(color(theme::TRANSPORT_BORDER)))
            .child(planner(s, path, draft));
    }
    editor = editor.child(el().h(1.).w_full().fill(color(theme::TRANSPORT_BORDER)));
    if rehearsal {
        editor = editor.child(title("Rehearsal", 12., 600., MINT)).child(
            text("Session drafts only. Publishing is off.")
                .font(TextStyle::new(11., 450.))
                .color(color(MUTED)),
        );
    } else if desk.handoff.as_ref() == Some(path) {
        editor = editor
            .child(settings::panel_account(s, PanelId::Publish))
            .child(button("publish-abort-login", "Cancel", false, |s| {
                s.publish.distribution.handoff = None
            }));
    } else {
        let target = path.clone();
        editor = editor
            .child(button(
                "publish-local-signin",
                "Sign in to review",
                true,
                move |s| {
                    s.publish.distribution.handoff = Some(target.clone());
                    s.settings.login_panel = PanelId::Publish;
                },
            ))
            .child(title("Session draft only", 10., 500., MUTED));
    }
    if linked.is_some() {
        preview = preview.child(title("Selected in Clips",11.,500.,MUTED));
        if !split { return b.child(preview.w_full()).child(editor.w_full()); }
    }
    if !split {
        return b.child(preview.w_full()).child(editor.w_full()).child(list);
    }
    let mut layout = row()
        .key("publish-local-columns")
        .w_full()
        .gap(10.)
        .h(0.)
        .grow(1.)
        .min_h(0.);
    if linked.is_some() {
        layout = layout
            .child(pane("publish-preview", 61., preview))
            .child(pane("publish-plan", 39., editor));
    } else if columns {
        layout = layout
            .child(pane("publish-collection", 29., list))
            .child(pane("publish-preview", 41., preview))
            .child(pane("publish-plan", 30., editor));
    } else {
        layout = layout
            .child(pane("publish-collection", 40., list))
            .child(pane("publish-preview", 60., preview.child(editor.w_full())));
    }
    layout
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clips::Output;
    fn sample(id: u128) -> Saved {
        Saved {
            id,
            name: format!("Take {id}"),
            files: vec![File {
                path: format!("take-{id}.mp4").into(),
                output: Output::Landscape,
                duration_ms: 2540,
            }],
            error: None,
        }
    }
    #[test]
    fn local_selection_follows_the_file_and_sign_in_only_opens_a_review() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Studio::new(dir.path().into());
        let path = PathBuf::from("take-2.mp4");
        let desk = &mut s.publish.distribution;
        desk.selected = Some(path.clone());
        let list = [sample(1), sample(2)];
        assert_eq!(desk.selected(&list).unwrap().0.id, 2);
        assert_eq!(desk.selected(&list[..1]).unwrap().0.id, 1);
        desk.drafts.insert(
            path.clone(),
            Draft {
                caption: TextEdit::new("Review before publishing"),
                schedule: TextEdit::new("2035-12-01 10:15"),
            },
        );
        desk.handoff = Some(path.clone());
        update_scope(&mut s, Some(("test".into(), "one".into())));
        assert_eq!(s.publish.files, [path]);
        assert_eq!(s.publish.caption.text, "Review before publishing");
        assert!(s.publish.scheduled && s.publish.composing);
        assert!(s.publish.staging.is_none() && s.publish.outbox.is_empty());
        update_scope(&mut s, Some(("test".into(), "two".into())));
        assert!(
            s.publish.files.is_empty() && s.publish.caption.text.is_empty() && !s.publish.composing
        );
    }

    #[test]
    fn weekly_planner_rolls_forward_in_local_dates() {
        let a = days(0);
        let b = days(1);
        assert_eq!((a.len(), b.len()), (7, 7));
        assert!(a.windows(2).all(|w| w[0].0 < w[1].0));
        assert!(a[6].0 < b[0].0);
    }

    #[test]
    fn six_local_clips_support_selection_framing_and_unsent_assistant_drafts() {
        let dir = tempfile::tempdir().unwrap();
        let s = Studio::new(dir.path().into());
        let mut rt = rune::Runtime::new(
            s,
            |s, _| {
                let queued = (1..=6).map(sample).collect::<Vec<_>>();
                col()
                    .w_full()
                    .h_full()
                    .child(local(s, col(), &queued, true, 1024., 610.))
            },
            (1024., 610.),
            rune::Env::default(),
        );
        rt.frame(0.);
        for (i, key) in [
            "publish-pick-6-Landscape",
            "publish-framing-1",
            "publish-assistant",
        ]
        .into_iter()
        .enumerate()
        {
            let (x, y) = rt.find(key).unwrap_or_else(|| panic!("Missing {key}"));
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(0.03 * (i + 1) as f64);
        }
        assert_eq!(rt.state.publish.distribution.framing, 1);
        assert!(rt.state.chat.input.text.contains("Take 6"));
        assert!(rt.state.publish.outbox.is_empty() && rt.state.publish.scope.is_none());
        assert!(rt.find("publish-submit").is_none());
    }
}
