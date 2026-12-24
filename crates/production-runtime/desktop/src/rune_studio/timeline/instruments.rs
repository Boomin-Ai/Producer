//! A focus view on the existing edit. Only the lane projection changes.
//! Playback, seeks, the mixer and Motion always see the full document.
use super::*;

pub(super) fn active(s: &Studio) -> bool {
    let n = &s.nle;
    !n.capture.running
        && n.capture.edge == 0
        && n.capture.problem.is_none()
        && n.ui.instruments
        && n.reviewed().is_none()
        && !n.source_preview()
        && !n.voice.active()
}
pub(super) fn part(s: &Studio) -> Option<&Clip> {
    let n = &s.nle;
    let scored = |c: &&Clip| n.edit.audio_lane(c.lane) && n.music.part(&c.asset).is_some();
    selected(s).filter(scored).or_else(|| {
        n.edit.clips.iter().filter(scored).min_by_key(|c| {
            (
                !(c.start..c.end()).contains(&n.position),
                Some(c.lane) != n.ui.music_lane,
                c.start.abs_diff(n.position),
            )
        })
    })
}
pub(super) fn lane(s: &Studio) -> Option<i32> {
    part(s).map(|c| c.lane)
}
pub(super) fn select(s: &mut Studio, id: Option<String>) {
    tracks::groups::clear(s);
    tracks::roll::reset(&mut s.nle.ui);
    s.nle.ui.clear_titles();
    s.nle.ui.run_menu = None;
    s.nle.ui.view_menu = false;
    s.nle.selected = id;
    s.nle.ui.music_lane = selected(s).map(|c| c.lane);
    tracks::roll::selected_part(s);
    if s.nle.selected.is_some() {
        titles::show_inspector(s);
    }
}
pub(super) fn enter(s: &mut Studio) {
    let id = part(s).map(|c| c.id.clone());
    tracks::roll::enter(s);
    s.nle.ui.instruments = true;
    select(s, id);
    tracks::roll::zoom_part(s);
}
fn leave(s: &mut Studio) {
    tracks::groups::clear(s);
    tracks::roll::leave(&mut s.nle.ui);
    s.nle.ui.instruments = false;
    tracks::music_row::clear_hidden_selection(s);
}
pub(super) fn menu_button(
    key: &'static str,
    label: &str,
    choices: Vec<(String, String)>,
    current: String,
    apply: impl Fn(&mut Studio, String) + Clone + 'static,
) -> El {
    popup_button(
        key,
        label,
        move || rune::PopupMenu::picker(
            choices.iter().map(|(id, n)| (id.as_str(), n.clone())),
            &current,
        ),
        apply,
    )
}

pub(super) fn popup_button(
    key: &'static str,
    label: &str,
    menu: impl Fn() -> rune::PopupMenu + 'static,
    apply: impl Fn(&mut Studio, String) + Clone + 'static,
) -> El {
    row()
        .key(key)
        .role("button")
        .focusable(true)
        .label(label.to_owned())
        .h(24.)
        .px(7.)
        .gap(5.)
        .items_center()
        .radius(panel_frame::CONTROL)
        .fill(color(SURFACE))
        .hover_fill(color(theme::GRIP_HOVER))
        .child(title(label.to_owned(), 12., 550., TEXT))
        .child(glyph("chevron-down", 12., GRAY))
        .on_press_tx(move |_: &mut Studio, tx| {
            let menu = menu();
            let apply = apply.clone();
            tx.popup_menu(menu, key, move |s: &mut Studio, p, _| {
                if let Some(id) = p {
                    apply(s, id.to_owned())
                }
            });
        })
}
// Both views use the same playhead. File audio stays on the timeline and
// continues playing even when the note editor is empty.
pub(super) fn switcher(focused: bool) -> El {
    row()
        .gap(2.)
        .padding(2.)
        .radius(6.)
        .items_center()
        .fill(color(CANVAS))
        .child(
            chip("music-back", "Timeline", !focused, |s| {
                if active(s) {
                    leave(s)
                }
            })
            .help("Show video, audio, titles and Motion"),
        )
        .child(
            chip("edit-instruments", "Instruments", focused, |s| {
                if !active(s) && !s.nle.voice.active() {
                    enter(s)
                }
            })
            .help("Edit notes and drum hits on this timeline"),
        )
}

pub(super) fn sound_bank(selected: &str) -> rune::PopupMenu {
    let mut menu = rune::PopupMenu::new();
    for family in crate::music::presets::families() {
        let choices = family.iter().map(|sound| {
            rune::PopupItem::new(sound.id, sound.name).checked(selected == sound.id)
        });
        menu = menu.submenu(family[0].family, rune::PopupMenu::new().items(choices));
    }
    menu
}

fn add(tempo: f32) -> El {
    popup_button(
        "music-add",
        "Add instrument",
        || {
            let voices = crate::music::INSTRUMENTS.iter().map(|&v| {
                let mut name = v.replace('_', " ");
                name[..1].make_ascii_uppercase();
                rune::PopupItem::new(v, name)
            });
            sound_bank("").separator().submenu("Basic voices", rune::PopupMenu::new().items(voices))
        },
        move |s, id| {
            if crate::music::INSTRUMENTS.contains(&id.as_str()) || crate::music::presets::get(&id).is_some() {
                s.nle.add_instrument(&id, tempo);
            }
        },
    )
    .help(format!("Add a sound with a two-bar phrase at {tempo} BPM"))
}

pub(super) fn empty(s: &Studio) -> El {
    let tempo = if s.nle.ui.tempo == 0 {
        120
    } else {
        s.nle.ui.tempo
    };
    let label = if s
        .nle
        .edit
        .clips
        .iter()
        .any(|c| s.nle.edit.audio_lane(c.lane))
    {
        "Recordings stay on the timeline and play alongside your notes."
    } else {
        "Your first pattern starts at the playhead."
    };
    col()
        .key("music-empty")
        .w_full()
        .grow(1.)
        .center()
        .gap(7.)
        .child(title("Add your first instrument", 14., 650., WHITE))
        .child(title(label, 12., 500., GRAY).wrap())
        .child(
            row()
                .gap(6.)
                .items_center()
                .flex_wrap()
                .child(title("Starting tempo", 11., 500., GRAY))
                .child(chip("music-down", "−", false, move |s| {
                    s.nle.ui.tempo = (tempo - 1).max(30)
                }))
                .child(title(format!("{tempo} BPM"), 12., 600., MINT))
                .child(chip("music-up", "+", false, move |s| {
                    s.nle.ui.tempo = (tempo + 1).min(300)
                }))
                .child(add(tempo as f32)),
        )
}

pub(super) fn bar(s: &Studio) -> El {
    let n = &s.nle;
    let mut tools = row()
        .key("instruments")
        .w_full()
        .h(35.)
        .items_center()
        .gap(4.)
        .px(6.)
        .scroll_x()
        .child(switcher(true));
    if let Some((c, p)) = tracks::roll::current(s) {
        let choices: Vec<_> = n
            .edit
            .clips
            .iter()
            .filter(|v| n.edit.audio_lane(v.lane))
            .filter_map(|v| {
                Some((
                    v.id.clone(),
                    format!(
                        "{}  ·  {}  ·  {}",
                        n.music.part(&v.asset)?.name,
                        n.music.part(&v.asset)?.instrument,
                        timecode(v.start, n.edit.fps)
                    ),
                ))
            })
            .collect();
        tools = tools.child(divider());
        let label = if p.name.chars().count() > 20 {
            format!("{}…", p.name.chars().take(19).collect::<String>())
        } else {
            p.name.clone()
        };
        if choices.len() > 1 {
            tools = tools.child(
                menu_button("music-choose", &label, choices, c.id.clone(), |s, id| {
                    if s.nle.edit.clips.iter().any(|c| {
                        c.id == id
                            && s.nle.edit.audio_lane(c.lane)
                            && s.nle.music.part(&c.asset).is_some()
                    }) {
                        select(s, Some(id));
                        tracks::roll::zoom_part(s);
                    }
                })
                .help("Choose an instrument part"),
            );
        } else {
            tools = tools.child(title(label, 12., 600., TEXT).px(4.));
        }
        tools = tools
            .child(
                title(format!("{} BPM", p.bpm), 11., 600., MINT)
                    .px(4.)
                    .help("Selected part tempo. New instruments inherit it."),
            )
            .child(add(p.bpm))
            .child(divider());
        tools = tracks::roll::tools(s, tools);
    }
    if selected(s).and_then(|c| n.music.part(&c.asset)).is_some() {
        tools = tools.child(
            chip("music-align", "Sync Motion", false, |s| {
                s.nle.sync_motion_hits()
            })
            .help("Pulse linked layers and align nearby Motion starts to this part"),
        );
    }
    tools
        .child(tool("edit-undo", "undo", "Undo", false, |s| s.nle.undo()).size(25., 23.))
        .child(tool("edit-redo", "redo", "Redo", false, |s| s.nle.redo()).size(25., 23.))
        .child(chip("edit-fit", "Fit", false, |s| {
            s.nle.ui.zoom = 1.;
            s.nle.ui.first = 0.;
        }))
}
