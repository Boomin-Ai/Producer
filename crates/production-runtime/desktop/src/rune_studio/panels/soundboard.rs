//! Control surfaces only. The room audio desk owns playback and persistence.
use super::*;
use crate::studio_audio::{DeckStatus, Desk, Item, Mode, Pad, Status};
use crate::workspace::PanelView;

#[derive(Default)]
pub(in crate::rune_studio) struct AudioUi {
    pad: Option<String>,
    bank: String,
    tracks: TextEdit,
    playlist: TextEdit,
    lists: bool,
    mix_open: bool,
    sound_folded: bool,
    confirm_delete: Option<String>,
    sound_page: usize,
    track_page: usize,
}

fn send(command: Audio) -> RoomCommand {
    RoomCommand::StudioAudio { command }
}
fn action(key: &str, icon: &str, hint: &str, on: bool, c: Audio) -> El {
    send_tool(key, icon, hint, on, send(c)).size(25., 25.)
}
fn line() -> El {
    row().w_full().min_w(0.).gap(4.).items_center()
}
fn label(text: impl Into<String>) -> El {
    title(text.into(), 11., 560., MUTED)
        .min_w(0.)
        .w(0.)
        .grow(1.)
}
fn control(
    name: &str,
    key: &str,
    value: f32,
    display: String,
    set: impl Fn(f32) -> Audio + 'static,
) -> El {
    line()
        .h(23.)
        .child(title(name.to_owned(), 11., 550., MUTED))
        .child(col().w(0.).grow(1.).min_w(0.).child(compact_slider(
            key,
            name,
            value,
            move |s, v| s.send(send(set(v))),
        )))
        .child(title(display, 10., 580., TEXT))
}
fn percent(v: f32) -> String {
    format!("{:.0}%", v * 100.)
}
fn time(sec: f64) -> String {
    let t = sec.max(0.) as u64;
    format!("{}:{:02}", t / 60, t % 60)
}
fn import(kind: Kind) -> El {
    let music = kind == Kind::Music;
    el().key(if music {
        "import-track"
    } else {
        "import-sound"
    })
    .role("button")
    .focusable(true)
    .label("Import audio")
    .help("Import an audio file")
    .radius(frame::CONTROL)
    .hover_fill(color(theme::GRIP_HOVER))
    .size(25., 25.)
    .center()
    .child(glyph("plus", 15., TEXT))
    .on_press_tx(move |_: &mut Studio, tx| {
        tx.open_file(
            rune::FileDialogOptions::default().filter(
                "Audio",
                &["mp3", "wav", "m4a", "aac", "aiff", "aif", "flac"],
            ),
            move |s: &mut Studio, r, _| match r {
                Ok(Some(path)) => s.send(send(Audio::Import { kind, path })),
                Ok(None) => {}
                Err(e) => s.error = e.to_string(),
            },
        )
    })
}
fn preview(id: &str, status: &Status) -> El {
    let active = status.preview.as_deref() == Some(id);
    action(
        &format!("audition-{id}"),
        if active { "stop" } else { "headphones" },
        if active {
            "Stop preview"
        } else {
            "Listen privately"
        },
        active,
        if active {
            Audio::StopPreview
        } else {
            Audio::Preview { id: id.into() }
        },
    )
}
fn pager(music: bool, page: usize, total: usize) -> El {
    let key = if music { "tracks" } else { "sounds" };
    let mut bar = line().child(label(format!("{} / {}", page + 1, total.div_ceil(64))));
    for (name, to) in [("Back", page.saturating_sub(1)), ("More", page + 1)] {
        if to != page && to * 64 < total {
            bar = bar.child(button(format!("{key}-{name}"), name, false, move |s| {
                if music {
                    s.audio_ui.track_page = to
                } else {
                    s.audio_ui.sound_page = to
                }
            }));
        }
    }
    bar
}
fn pad_editor(id: &str, pad: Pad, tag: (bool, String), name: String, width: f32) -> El {
    let (favorite, bank) = tag;
    let configure = |mode| {
        send(Audio::ConfigurePad {
            id: id.to_owned(),
            mode,
            gain: pad.gain,
            fade_ms: pad.fade_ms,
        })
    };
    let mut b = col()
        .gap(4.)
        .w_full()
        .padding(frame::GAP)
        .radius(frame::RADIUS)
        .fill(color(theme::TRANSPORT))
        .child(
            line()
                .child(label(name))
                .child(action(
                    "pad-stop",
                    "stop",
                    "Stop this sound",
                    false,
                    Audio::StopSound { id: id.into() },
                ))
                .child(button("pad-done", "Done", true, |s| s.audio_ui.pad = None).h(24.)),
        );
    let mut modes = row().gap(3.).w_full();
    for (i, mode) in [Mode::Restart, Mode::Toggle, Mode::Overlap, Mode::Loop]
        .into_iter()
        .enumerate()
    {
        if i == 2 && width < 314. {
            b = b.child(modes);
            modes = row().gap(3.).w_full();
        }
        modes = modes.child(
            command(
                format!("pad-mode-{i}"),
                format!("{mode:?}"),
                mode == pad.mode,
                configure(mode),
            )
            .px(3.)
            .h(24.)
            .w(0.)
            .grow(1.),
        );
    }
    let gain_id = id.to_string();
    let fade_id = id.to_string();
    b = b
        .child(modes)
        .child(control(
            "Level",
            "pad-gain",
            pad.gain,
            percent(pad.gain),
            move |v| Audio::ConfigurePad {
                id: gain_id.clone(),
                gain: v,
                mode: pad.mode,
                fade_ms: pad.fade_ms,
            },
        ))
        .child(control(
            "Fade",
            "pad-fade",
            pad.fade_ms as f32 / 2000.,
            format!("{} ms", pad.fade_ms),
            move |v| Audio::ConfigurePad {
                id: fade_id.clone(),
                gain: pad.gain,
                mode: pad.mode,
                fade_ms: (v * 2000.).round() as u16,
            },
        ))
        .child(
            command(
                "pad-star",
                if favorite {
                    "★ Favorite"
                } else {
                    "☆ Favorite"
                },
                favorite,
                send(Audio::TagPad {
                    id: id.into(),
                    favorite: !favorite,
                    bank: bank.clone(),
                }),
            )
            .h(24.),
        );
    let mut tags = row().gap(3.).w_full();
    for (i, tag) in ["", "FX", "Hits", "Beds"].into_iter().enumerate() {
        if i == 2 && width < 230. {
            b = b.child(tags);
            tags = row().gap(3.).w_full();
        }
        tags = tags.child(
            command(
                format!("pad-bank-{i}"),
                if i == 0 { "None" } else { tag },
                tag == bank,
                send(Audio::TagPad {
                    id: id.into(),
                    favorite,
                    bank: tag.into(),
                }),
            )
            .px(3.)
            .h(23.)
            .w(0.)
            .grow(1.),
        );
    }
    b.child(tags)
}

fn pad_button(
    item: &Item,
    status: &Status,
    favorite: bool,
    mode: Mode,
    opened: bool,
    rich: bool,
    height: f32,
) -> El {
    let id = &item.id;
    let active = status.active_sounds.contains(id);
    let pending = status.pending_sounds.contains(id);
    let settings_id = id.clone();
    let mut face = col()
        .key(format!("sound-{id}"))
        .role("button")
        .label(item.name.clone())
        .focusable(true)
        .min_w(0.)
        .w(0.)
        .grow(1.)
        .h(height)
        .justify_center()
        .gap(if rich {
            (height * 0.16).clamp(4., 14.)
        } else {
            0.
        })
        .px(if rich { 10. } else { 7. })
        .child(
            title(
                format!("{}{}", if favorite { "★ " } else { "" }, item.name),
                if height >= 80. { 14. } else { 12. },
                620.,
                if active { MINT } else { TEXT },
            )
            .min_w(0.)
            .help(item.name.clone()),
        )
        .on_press({
            let id = id.clone();
            move |s: &mut Studio| {
                s.send(send(Audio::Trigger {
                    id: id.clone(),
                    mode: None,
                }))
            }
        });
    if rich {
        let state = if pending {
            "Loading".into()
        } else if active {
            "Playing".into()
        } else {
            format!("{mode:?}")
        };
        face = face.child(line().child(label(state)).child(title(
            match item.duration_ms {
                0 => String::new(),
                ms @ 1..=9999 => format!("{:.1}s", ms as f64 / 1000.),
                ms => time(ms as f64 / 1000.),
            },
            10.,
            510.,
            MUTED,
        )));
    }
    let mut buttons = col().child(
        tool(
            &format!("pad-edit-{id}"),
            "settings",
            "Pad settings",
            opened,
            move |s| s.audio_ui.pad = (!opened).then(|| settings_id.clone()),
        )
        .size(24., 24.),
    );
    if rich && (active || pending) {
        buttons = buttons.child(action(
            &format!("pad-stop-{id}"),
            "stop",
            "Stop sound",
            false,
            Audio::StopSound { id: id.clone() },
        ));
    }
    col()
        .w(0.)
        .grow(1.)
        .min_w(0.)
        .clip_rounded(frame::RADIUS)
        .radius(frame::RADIUS)
        .fill(color(if active {
            theme::TOOL_SELECTED
        } else {
            SURFACE
        }))
        .hover_fill(color(theme::GRIP_HOVER))
        .child(line().child(face).child(buttons))
        .child(
            row()
                .w_full()
                .h(3.)
                .fill(color(theme::SLIDER_RAIL_COMPACT))
                .child(
                    el().h_full()
                        .w_frac(status.progress.get(id).copied().unwrap_or_default())
                        .fill(color(MINT)),
                ),
        )
}

pub(super) fn sound_monitor(status: &Status, wide: bool) -> El {
    let on = status.sound_monitor;
    let hint = if on && status.monitor_error {
        "Local audio output unavailable"
    } else if on {
        "Stop hearing Sound pads locally · Program stays on"
    } else {
        "Hear Sound pads locally · Use headphones to avoid feedback"
    };
    let failed = on && status.monitor_error;
    let tint = if failed {
        0xffadb3
    } else if on {
        MINT
    } else {
        MUTED
    };
    let mut toggle = row()
        .key("sound-monitor")
        .role("switch")
        .focusable(true)
        .label("Monitor Sound pads locally")
        .help(hint)
        .checked(on)
        .focus_ring(2., 2., color(theme::SLIDER_VALUE))
        .h(25.)
        .gap(5.)
        .center()
        .radius(frame::CONTROL)
        .fill(color(if on { theme::TOOL_SELECTED } else { theme::ROW }))
        .hover_fill(color(theme::SELECTED_HOVER))
        .child(glyph("headphones", 16., tint))
        .on_press(move |s: &mut Studio| s.send(send(Audio::MonitorSound { enabled: !on })));
    if wide {
        let label = if failed {
            "Output unavailable"
        } else if on {
            "Monitor on"
        } else {
            "Monitor off"
        };
        toggle = toggle.px(7.).child(title(label, 11., 600., tint));
    } else {
        toggle = toggle.w(25.);
    }
    toggle
}

// Fold only the controls, keeping the sound grid and playback state intact.
fn sound_controls(s: &Studio, status: &Status, w: f32, search: bool) -> (El, f32) {
    let closed = s.audio_ui.sound_folded;
    let filtered =
        !s.sound_query.text.is_empty() || (!s.sound_library && !s.audio_ui.bank.is_empty());
    let hint = if closed {
        "Expand sound controls"
    } else {
        "Collapse sound controls"
    };
    let mut fold = row()
        .key("sound-controls")
        .role("button")
        .label(hint)
        .help(hint)
        .focusable(true)
        .checked(!closed)
        .focus_ring(2., 1., color(theme::SLIDER_VALUE))
        .radius(frame::CONTROL)
        .hover_fill(color(theme::GRIP_HOVER))
        .items_center()
        .min_w(0.)
        .h(26.)
        .px(4.)
        .gap(4.)
        .child(glyph(
            if closed {
                "chevron-right"
            } else {
                "chevron-down"
            },
            14.,
            MUTED,
        ))
        .child(title(
            if s.sound_library { "Library" } else { "Sound" },
            12.,
            600.,
            TEXT,
        ))
        .on_press(|s: &mut Studio| s.audio_ui.sound_folded = !s.audio_ui.sound_folded);
    let stop = action(
        "stop-sounds",
        "stop",
        "Stop all sounds",
        false,
        Audio::StopSounds,
    );
    if closed {
        fold = fold.w(0.).grow(1.);
        if filtered {
            fold = fold.child(title("Filtered", 10., 560., MINT));
        }
        fold = fold.child(el().grow(1.));
        if !filtered || w >= 200. {
            fold = fold.child(title(percent(status.sound_gain), 11., 550., MUTED));
        }
        if status.sound_monitor {
            fold = fold.child(glyph(
                "headphones",
                14.,
                if status.monitor_error { 0xffadb3 } else { MINT },
            ));
        }
        let mut bar = line().child(fold);
        if !status.active_sounds.is_empty() || !status.pending_sounds.is_empty() {
            bar = bar.child(stop);
        }
        return (bar, 26.);
    }
    let library = button(
        "sound-library",
        if s.sound_library {
            "My pads"
        } else {
            "Add sounds"
        },
        s.sound_library,
        |s| {
            s.sound_library = !s.sound_library;
            s.audio_ui.sound_page = 0;
            s.sound_query = TextEdit::new("");
            s.audio_ui.pad = None;
        },
    )
    .px(5.)
    .h(25.);
    let level = compact_slider(
        "gain-Sound",
        "Sound volume",
        status.sound_gain,
        |s, value| {
            s.send(send(Audio::Gain {
                bus: Bus::Sound,
                value,
            }))
        },
    )
    .h(25.);
    let level = line()
        .child(col().w(0.).grow(1.).min_w(0.).child(level))
        .child(
            title(percent(status.sound_gain), 11., 560., TEXT)
                .w(32.)
                .center(),
        );
    let field = || {
        field("sound-search", &s.sound_query, |s| {
            s.audio_ui.sound_page = 0;
            &mut s.sound_query
        })
        .label("Search sounds")
        .placeholder("Search sounds", color(MUTED))
        .h(26.)
    };
    // Budget the content width after frame padding, including the longer error label.
    let narrow = w < 252.;
    let inline = w >= 516.;
    let full = w >= 684.;
    let monitor = sound_monitor(status, w >= if status.monitor_error { 404. } else { 320. });
    let mut block = col().w_full().min_w(0.).gap(4.);
    let mut top = line().child(fold);
    let mut height = 26.;
    if narrow {
        block = block.child(top.child(el().grow(1.)).child(stop).child(monitor));
        top = line()
            .child(library.w(0.).grow(1.))
            .child(import(Kind::Effect));
        height += 29.;
    } else {
        top = top.child(stop).child(library).child(import(Kind::Effect));
        if inline {
            top = top.child(level.w(0.).grow(1.).max_w(360.));
            if search && full {
                top = top.child(field().w(0.).grow(1.).max_w(380.));
            } else {
                top = top.child(el().grow(1.));
            }
            block = block.child(top.child(monitor));
            if search && !full {
                block = block.child(field());
                height += 30.;
            }
            return (block, height);
        }
        top = top.child(el().grow(1.)).child(monitor);
    }
    block = block.child(top);
    height += 30.;
    if search && w >= 312. {
        block = block.child(
            line()
                .child(level.w(0.).grow(1.))
                .child(field().w(0.).grow(1.)),
        );
    } else {
        block = block.child(level);
        if search {
            block = block.child(field());
            height += 30.;
        }
    }
    (block, height)
}

fn sounds(s: &Studio, desk: &Desk, status: &Status, w: f32, h: f32) -> El {
    let ui = &s.audio_ui;
    let compact = s.compact_view(PanelId::Sound);
    let list = s.panel_view(PanelId::Sound) == PanelView::List;
    let gap = if compact { 3. } else { frame::GAP };
    let mut b = col().w_full().min_w(0.).gap(gap);
    let query = &s.sound_query.text;
    let tags = desk.tags();
    let mut bank = line().scroll_x();
    let mut banks = vec![String::new(), "★".into()];
    for (_, name) in tags.values() {
        if !banks.contains(name) {
            banks.push(name.clone());
        }
    }
    for (i, name) in banks.into_iter().enumerate() {
        bank = bank.child(
            button(
                format!("bank-{i}"),
                if i == 0 { "All".into() } else { name.clone() },
                name == ui.bank,
                move |s| {
                    s.audio_ui.bank = name.clone();
                    s.audio_ui.sound_page = 0;
                },
            )
            .h(24.)
            .px(6.)
            .help(if i == 1 { "Favorites" } else { "Sound bank" }),
        );
    }
    let library = s.sound_library;
    let page = ui.sound_page;
    let fetch = |offset| {
        if library {
            desk.catalog(Some(Kind::Effect), query, offset, 64)
        } else {
            desk.room_sounds(query, offset, 64)
        }
    };
    let mut catalog = fetch(0);
    let (header, head_h) = sound_controls(
        s,
        status,
        w,
        library || catalog.total > 6 || !query.is_empty(),
    );
    let body_h = h - head_h - gap;
    let rich =
        !compact && !list && (s.expanded_view(PanelId::Sound) || (w >= 215. && body_h >= 106.));
    let show_banks =
        !library && !ui.sound_folded && (!tags.is_empty() || !ui.bank.is_empty() || rich);
    let wrap = |body: El| {
        let panel = col().w_full().min_w(0.).h(0.).grow(1.).min_h(0.).gap(gap);
        if body_h < 58. && !ui.sound_folded {
            panel
                .key("panel-scroll-sound")
                .child(header)
                .child(body)
                .scroll(Default::default())
        } else {
            panel
                .child(header)
                .child(frame::scroll_body(PanelId::Sound, body))
        }
    };
    if !library {
        if show_banks {
            b = b.child(bank);
        }
        if let Some(id) = ui.pad.as_deref().filter(|id| desk.sound_added(id)) {
            b = b.child(pad_editor(
                id,
                desk.pad(id),
                tags.get(id).cloned().unwrap_or_default(),
                desk.name(id),
                w,
            ));
        }
    }
    if !library && !ui.bank.is_empty() {
        while catalog.items.len() < catalog.total {
            let next = fetch(catalog.items.len());
            if next.items.is_empty() {
                break;
            }
            catalog.items.extend(next.items);
        }
        catalog.items.retain(|item| {
            tags.get(&item.id).is_some_and(|(star, bank)| {
                if ui.bank == "★" {
                    *star
                } else {
                    bank == &ui.bank
                }
            })
        });
        catalog.total = catalog.items.len();
    }
    let page = page.min(catalog.total.saturating_sub(1) / 64);
    if page > 0 && (library || ui.bank.is_empty()) {
        catalog = fetch(page * 64);
    } else if catalog.items.len() > 64 {
        catalog.items = catalog.items.into_iter().skip(page * 64).take(64).collect();
    }
    if catalog.total > 64 {
        b = b.child(pager(false, page, catalog.total));
    }
    if catalog.items.is_empty() {
        return wrap(
            b.child(
                title(
                    if library || !query.is_empty() {
                        "No matching sounds"
                    } else if ui.bank.is_empty() {
                        "Add a sound to make your first pad."
                    } else {
                        "Use pad settings to assign sounds here."
                    },
                    12.,
                    500.,
                    MUTED,
                )
                .wrap(),
            ),
        );
    }
    if library {
        for item in catalog.items {
            let added = desk.sound_added(&item.id);
            b = b.child(
                line()
                    .child(preview(&item.id, status))
                    .child(label(item.name))
                    .child(action(
                        &format!("library-{}", item.id),
                        if added { "done" } else { "plus" },
                        if added {
                            "Remove from pads"
                        } else {
                            "Add to pads"
                        },
                        added,
                        Audio::SetSoundAdded {
                            id: item.id,
                            added: !added,
                        },
                    )),
            );
        }
        return wrap(b);
    }
    // Balance rows instead of leaving an isolated last button. Keep tap targets
    // useful on short shelves and bound their height in large center panels.
    let count = catalog.items.len();
    let min_width = if rich { 152. } else { 118. };
    let capacity = ((w + 4.) / (min_width + 4.)).floor().clamp(1., 10.) as usize;
    let cols = if list {
        1
    } else {
        count.div_ceil(count.div_ceil(capacity))
    };
    let rows = count.div_ceil(cols);
    let overhead =
        if show_banks { 24. + gap } else { 0. } + if catalog.total > 64 { 28. + gap } else { 0. };
    let free = ((body_h - overhead + gap) / rows as f32 - gap - 3.).floor();
    let height = if rich {
        free.clamp(52., 104.)
    } else if list {
        30.
    } else {
        free.clamp(28., 48.)
    };
    for chunk in catalog.items.chunks(cols) {
        let mut lane = line();
        for item in chunk {
            lane = lane.child(pad_button(
                item,
                status,
                tags.get(&item.id).is_some_and(|t| t.0),
                desk.pad(&item.id).mode,
                ui.pad.as_ref() == Some(&item.id),
                rich,
                height,
            ));
        }
        for _ in chunk.len()..cols {
            lane = lane.child(el().w(0.).grow(1.));
        }
        b = b.child(lane);
    }
    wrap(b)
}

fn tracks(s: &Studio, desk: &Desk, status: &Status, deck: DeckId, w: f32) -> El {
    let ui = &s.audio_ui;
    let d = &status.decks[deck.index()];
    let mut b = col().min_w(0.).w_full().gap(4.).child(
        line()
            .child(label(format!("Queue {deck:?} · {}", d.queue.len())))
            .child(
                button("playlists", "Playlists", ui.lists, |s| {
                    s.audio_ui.lists = !s.audio_ui.lists;
                    s.audio_ui.confirm_delete = None;
                })
                .px(6.)
                .h(24.),
            ),
    );
    if ui.lists {
        if !d.queue.is_empty() {
            b = b.child(
                line()
                    .child(
                        field("playlist-name", &ui.playlist, |s| &mut s.audio_ui.playlist)
                            .placeholder("Name", color(MUTED))
                            .min_w(0.)
                            .w(0.)
                            .grow(1.),
                    )
                    .child(
                        command(
                            "playlist-save",
                            "Save",
                            false,
                            send(Audio::SavePlaylist {
                                deck,
                                name: ui.playlist.text.clone(),
                            }),
                        )
                        .px(5.)
                        .h(25.),
                    ),
            );
        }
        let lists = desk.playlists();
        if lists.is_empty() {
            b = b.child(title("Queue music to save a playlist.", 11., 500., MUTED).wrap());
        }
        for (i, (name, count)) in lists.into_iter().enumerate() {
            let id = name.clone();
            let confirm = ui.confirm_delete.as_ref() == Some(&name);
            b = b.child(
                line()
                    .child(label(format!("{name} · {count}")))
                    .child(action(
                        &format!("append-{i}"),
                        "plus",
                        "Append playlist",
                        false,
                        Audio::AppendPlaylist { deck, name },
                    ))
                    .child(
                        button(
                            format!("delete-list-{i}"),
                            if confirm { "Delete?" } else { "×" },
                            confirm,
                            move |s| {
                                if confirm {
                                    s.send(send(Audio::DeletePlaylist { name: id.clone() }));
                                    s.audio_ui.confirm_delete = None;
                                } else {
                                    s.audio_ui.confirm_delete = Some(id.clone());
                                }
                            },
                        )
                        .help("Delete saved playlist")
                        .h(22.)
                        .px(5.),
                    ),
            );
        }
    }
    for (index, id) in d.queue.iter().enumerate() {
        let name = desk.name(id);
        b = b.child(
            line()
                .child(title(
                    format!("{:02}", index + 1),
                    10.,
                    600.,
                    if index == 0 { MINT } else { MUTED },
                ))
                .child(label(name.clone()).help(name))
                .child(
                    command(
                        format!("unqueue-{index}"),
                        "×",
                        false,
                        send(Audio::Dequeue {
                            deck,
                            index,
                            id: id.clone(),
                        }),
                    )
                    .help("Remove from queue")
                    .h(22.)
                    .px(6.),
                ),
        );
    }
    let mut head = line().child(label(format!("Music → {deck:?}")));
    if status.mixing {
        for target in [DeckId::A, DeckId::B] {
            head = head.child(
                button(
                    format!("target-{target:?}"),
                    format!("{target:?}"),
                    target == deck,
                    move |s| s.dj_deck = target.index(),
                )
                .h(23.)
                .px(6.)
                .help("Select destination deck"),
            );
        }
    }
    b = b.child(head.child(import(Kind::Music))).child(
        field("music-search", &ui.tracks, |s| {
            s.audio_ui.track_page = 0;
            &mut s.audio_ui.tracks
        })
        .placeholder("Search music", color(MUTED))
        .w_full(),
    );
    let page = ui.track_page;
    let catalog = desk.catalog(Some(Kind::Music), &ui.tracks.text, page * 64, 64);
    if catalog.total > 64 {
        b = b.child(pager(true, page, catalog.total));
    }
    if catalog.items.is_empty() {
        b = b.child(title("Import a track with +", 11., 500., MUTED).wrap());
    }
    for item in catalog.items {
        let selected = d.id.as_ref() == Some(&item.id);
        let mut r = line()
            .radius(frame::CONTROL)
            .fill(color(if selected {
                theme::TRACK_SELECTED
            } else {
                theme::TRACK
            }))
            .gap(2.)
            .child(preview(&item.id, status))
            .child(
                title(
                    item.name.clone(),
                    12.,
                    550.,
                    if selected { MINT } else { TEXT },
                )
                .key(format!("track-{}", item.id))
                .min_w(0.)
                .w(0.)
                .grow(1.)
                .h(26.)
                .center()
                .role("button")
                .label(item.name.clone())
                .focusable(true)
                .help(format!("Load {} on deck {deck:?}", item.name))
                .hover_fill(color(theme::GRIP_HOVER))
                .on_press({
                    let id = item.id.clone();
                    move |s: &mut Studio| {
                        s.send(send(Audio::LoadDeck {
                            deck,
                            id: id.clone(),
                            play: false,
                        }))
                    }
                }),
            );
        if w >= 260. && item.duration_ms > 0 {
            r = r.child(title(
                time(item.duration_ms as f64 / 1000.),
                10.,
                500.,
                MUTED,
            ));
        }
        b = b.child(r.child(action(
            &format!("enqueue-{}", item.id),
            "plus",
            &format!("Queue on deck {deck:?}"),
            false,
            Audio::Enqueue { deck, id: item.id },
        )));
    }
    b
}

mod player;
pub(super) use player::dj_panel;

pub(super) fn panel(s: &Studio, width: f32, height: f32) -> El {
    let desk = &s.live.as_ref().unwrap().handle.studio_audio;
    sounds(s, desk, &desk.status(), width, height)
}
