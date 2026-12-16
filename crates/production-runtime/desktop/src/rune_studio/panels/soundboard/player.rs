//! One transport surface per DJ panel. Opening Mix is local to the UI.
use super::*;

const AMBER: u32 = 0xffbb78;

fn waveform(deck: DeckId, d: &DeckStatus, w: f32, accent: u32, height: f32) -> El {
    let bars = (w / 3.).clamp(20., 192.) as usize;
    let ratio = (d.seconds / d.duration.max(0.001)).clamp(0., 1.) as f32;
    let mut wave = line()
        .key(format!("wave-{}", deck.index()))
        .gap(1.)
        .h(height);
    if d.peaks.is_empty() || d.loading.is_some() {
        return wave.center().child(title(
            if d.loading.is_some() {
                "Loading…"
            } else {
                "Choose a track"
            },
            11.,
            500.,
            MUTED,
        ));
    }
    let duration = d.duration;
    for i in 0..bars {
        let start = i * d.peaks.len() / bars;
        let end = ((i + 1) * d.peaks.len() / bars).max(start + 1);
        let peaks = &d.peaks[start..end];
        let peak = peaks.iter().sum::<f32>() / peaks.len() as f32;
        wave = wave.child(
            el().w(0.)
                .grow(1.)
                .h((height * 0.89 * peak).clamp(2., height))
                .fill(
                    color(if (i as f32) < ratio * bars as f32 {
                        accent
                    } else {
                        theme::TOOL_ICON
                    })
                    .alpha(if (i as f32) < ratio * bars as f32 {
                        1.
                    } else {
                        0.36
                    }),
                ),
        );
    }
    let track = d.id.clone();
    let seek = move |s: &mut Studio, seconds: f64| {
        let Some(live) = &s.live else { return };
        let current = &live.handle.studio_audio.status().decks[deck.index()];
        if current.id != track || current.loading.is_some() {
            return;
        }
        s.send(send(Audio::SeekDeck {
            deck,
            seconds: seconds.clamp(0., duration),
        }))
    };
    let drag = seek.clone();
    let step = seek.clone();
    let at = d.seconds;
    wave.role("slider")
        .focusable(true)
        .label(format!("Seek deck {deck:?}"))
        .range_value(at, 0., duration)
        .range_step(1.)
        .on_drag(move |s: &mut Studio, d, _| {
            if !d.cancelled() && d.w > 0. {
                drag(s, (d.x / d.w) as f64 * duration)
            }
        })
        .on_step(move |s, delta, _| step(s, at + delta as f64))
        .on_set_value(move |s, v, _| seek(s, v))
}

fn deck_color(deck: DeckId) -> u32 {
    if deck == DeckId::A {
        MINT
    } else {
        AMBER
    }
}

fn transport(deck: DeckId, d: &DeckStatus) -> El {
    let i = deck.index();
    let playing = d.playing;
    let ready = d.loading.is_none() && (d.id.is_some() || !d.queue.is_empty());
    let play = if playing {
        Audio::PauseDeck { deck }
    } else {
        Audio::PlayDeck { deck }
    };
    let label = if playing { "Pause" } else { "Play" };
    let repeat = if d.looping {
        "Turn off loop"
    } else {
        "Loop track"
    };
    row()
        .gap(2.)
        .items_center()
        .child(action(
            &format!("previous-{i}"),
            "previous",
            "Previous track",
            false,
            Audio::PreviousTrack { deck },
        ))
        .child(
            el().key(format!("play-{i}"))
                .size(26., 26.)
                .radius(13.)
                .center()
                .role("button")
                .focusable(true)
                .label(format!("{label} deck {deck:?}"))
                .help(label)
                .fill(color(if playing { deck_color(deck) } else { TEXT }))
                .hover_fill(color(deck_color(deck)))
                .press_fill(color(theme::TOOL_ICON))
                .focus_ring(2., 2., color(theme::SLIDER_VALUE))
                .child(glyph(if playing { "pause" } else { "play" }, 16., BG))
                .on_press(move |s: &mut Studio| s.send(send(play.clone())))
                .disabled(!ready)
                .opacity(if ready { 1. } else { 0.45 }),
        )
        .child(action(
            &format!("next-{i}"),
            "next-track",
            "Next track",
            false,
            Audio::NextTrack { deck },
        ))
        .child(action(
            &format!("stop-{i}"),
            "stop",
            "Stop",
            false,
            Audio::StopDeck { deck },
        ))
        .child(
            action(
                &format!("loop-{i}"),
                "repeat",
                repeat,
                d.looping,
                Audio::LoopDeck {
                    deck,
                    enabled: !d.looping,
                },
            )
            .checked(d.looping)
            .radius(frame::CONTROL),
        )
}

fn deck_body(
    desk: &Desk,
    deck: DeckId,
    d: &DeckStatus,
    selected: bool,
    width: f32,
    height: f32,
    inline: bool,
) -> El {
    let i = deck.index();
    let accent = deck_color(deck);
    let name = d
        .loading
        .as_ref()
        .or(d.id.as_ref())
        .map_or_else(|| "No track".into(), |id| desk.name(id));
    let elapsed = time(d.seconds);
    let duration = time(d.duration);
    let stamp = format!("{elapsed} / {duration}");
    let badge = el()
        .size(18., 18.)
        .radius(frame::CONTROL)
        .center()
        .fill(color(accent).alpha(if selected { 1. } else { 0.14 }))
        .child(title(
            format!("{deck:?}"),
            11.,
            700.,
            if selected { BG } else { accent },
        ));
    let mut header = line()
        .key(format!("deck-{i}"))
        .gap(frame::GAP)
        .h(22.)
        .role("button")
        .label(format!("Select deck {deck:?} · {name}"))
        .checked(selected)
        .focusable(true)
        .focus_ring(1., 1., color(accent))
        .radius(frame::CONTROL)
        .hover_fill(color(theme::GRIP_HOVER))
        .help(format!("Load music onto deck {deck:?}"))
        .on_press(move |s: &mut Studio| s.dj_deck = i)
        .child(badge)
        .child(
            title(name.clone(), 12., 610., TEXT)
                .min_w(0.)
                .w(0.)
                .grow(1.)
                .help(name),
        );
    if d.id.is_some() && d.loading.is_none() {
        header = header.child(
            title(
                if width < 196. { elapsed } else { stamp.clone() },
                11.,
                520.,
                MUTED,
            )
            .help(stamp),
        );
    }
    let mut deck_view = col().min_w(0.).w_full().gap(4.).child(header);
    if height > 0. {
        deck_view = deck_view.child(waveform(deck, d, width, accent, height));
    }
    if !inline {
        deck_view = deck_view.child(line().justify_center().child(transport(deck, d)));
    }
    deck_view
}

fn divider() -> El {
    el().w_full().h(1.).fill(color(theme::SEAM))
}

// The speaker controls program music. The headphone switch is strictly local.
fn output(status: &Status, open: bool, width: f32) -> El {
    let mute = status.music_muted;
    let mut b = line()
        .gap(3.)
        .child(action(
            "music-mute",
            if mute { "volume-off" } else { "volume" },
            if mute { "Unmute music" } else { "Mute music" },
            mute,
            Audio::MuteMusic { muted: !mute },
        ))
        .child(
            col().w(0.).grow(1.).min_w(0.).child(
                compact_slider(
                    "gain-Music",
                    "Music volume",
                    status.music_gain,
                    |s, value| {
                        s.send(send(Audio::Gain {
                            bus: Bus::Music,
                            value,
                        }))
                    },
                )
                .h(24.)
                .help(format!("Music volume · {}", percent(status.music_gain))),
            ),
        );
    if width >= 176. {
        b = b.child(
            title(
                percent(status.music_gain),
                10.,
                560.,
                if mute { MUTED } else { TEXT },
            )
            .w(31.)
            .center(),
        );
    }
    let mut mix = row()
        .key("dj-mix-settings")
        .items_center()
        .justify_center()
        .gap(4.)
        .h(25.)
        .px(5.)
        .radius(frame::CONTROL)
        .role("button")
        .focusable(true)
        .checked(open)
        .label("Mix settings")
        .help("Dual decks and automatic music ducking")
        .fill(color(if open {
            theme::TOOL_SELECTED
        } else {
            theme::SEAM
        }))
        .hover_fill(color(theme::SELECTED_HOVER))
        .focus_ring(2., 2., color(theme::SLIDER_VALUE))
        .child(glyph("mixer", 15., if open { MINT } else { TEXT }))
        .on_press(|s: &mut Studio| s.audio_ui.mix_open = !s.audio_ui.mix_open);
    if width >= 196. {
        mix = mix.child(title("Mix", 11., 580., TEXT));
    }
    b.child(
        action(
            "music-monitor",
            "headphones",
            if status.monitor {
                "Stop monitoring DJ music locally"
            } else {
                "Monitor DJ music locally"
            },
            status.monitor,
            Audio::Monitor {
                enabled: !status.monitor,
            },
        )
        .checked(status.monitor),
    )
    .child(mix)
}

fn mix_settings(status: &Status, width: f32) -> El {
    let switch =
        |key: &'static str, name: &'static str, hint: &'static str, on: bool, command: Audio| {
            let mut rail = row()
                .items_center()
                .size(26., 15.)
                .radius(7.5)
                .px(2.)
                .fill(color(if on { MINT } else { theme::SLIDER_RAIL }));
            if on {
                rail = rail.justify_end();
            }
            row()
                .key(key)
                .role("switch")
                .checked(on)
                .label(name)
                .help(hint)
                .focusable(true)
                .focus_ring(2., 1., color(theme::SLIDER_VALUE))
                .gap(5.)
                .h(24.)
                .items_center()
                .radius(frame::CONTROL)
                .hover_fill(color(theme::GRIP_HOVER))
                .child(
                    rail.child(el().size(11., 11.).radius(5.5).fill(color(if on {
                        BG
                    } else {
                        TEXT
                    }))),
                )
                .child(title(name, 11., 540., TEXT))
                .on_press(move |s: &mut Studio| s.send(send(command.clone())))
        };
    let decks = switch(
        "mix",
        "Dual decks",
        "Show decks A and B. Turning off stops deck B.",
        status.mixing,
        Audio::Mix {
            enabled: !status.mixing,
        },
    );
    let duck = switch(
        "duck-music",
        "Auto duck",
        "Lower music while speaking",
        status.duck_music,
        Audio::DuckMusic {
            enabled: !status.duck_music,
        },
    );
    let group = col().key("dj-config").w_full().gap(3.).child(divider());
    let mut toggles = if width >= 212. {
        line().gap(14.).child(decks).child(duck)
    } else {
        col().gap(2.).child(decks).child(duck)
    };
    if status.duck_music {
        let amount = control(
            "Depth",
            "gain-Duck",
            status.duck_amount,
            percent(status.duck_amount),
            |amount| Audio::DuckAmount { amount },
        );
        if width >= 371. {
            toggles = toggles.child(amount.w(0.).grow(1.));
        } else {
            return group.child(toggles).child(amount);
        }
    }
    group.child(toggles)
}

fn crossfader(value: f32) -> El {
    let fraction = ((value + 1.) * 0.5).clamp(0., 1.);
    // Reserve thumb width before distributing the remainder between the two sides.
    let set = |s: &mut Studio, v: f32| {
        s.send(send(Audio::Crossfade {
            value: v.clamp(0., 1.) * 2. - 1.,
        }))
    };
    let slider = row()
        .key("gain-Crossfade")
        .w(0.)
        .min_w(0.)
        .grow(1.)
        .h(24.)
        .items_center()
        .role("slider")
        .focusable(true)
        .label("Crossfade from A to B")
        .range_value(value.into(), -1., 1.)
        .range_step(0.04)
        .help(format!("Crossfade · {:.0}% toward B", fraction * 100.))
        .child(
            el().h(3.)
                .w(0.)
                .grow(fraction)
                .radius(1.5)
                .fill(color(MINT).alpha(0.7)),
        )
        .child(el().size(7., 14.).radius(2.).fill(color(TEXT)))
        .child(
            el().h(3.)
                .w(0.)
                .grow(1. - fraction)
                .radius(1.5)
                .fill(color(AMBER).alpha(0.7)),
        )
        .on_drag(move |s: &mut Studio, d, _| {
            if !d.cancelled() && d.w > 7. {
                let v = (d.x - 3.5) / (d.w - 7.);
                set(s, if (v - 0.5).abs() < 0.02 { 0.5 } else { v })
            }
        })
        .on_step(move |s, delta, _| set(s, fraction + delta as f32 * 0.02))
        .on_set_value(move |s, v, _| set(s, (v as f32 + 1.) * 0.5));
    line()
        .child(title("A", 10., 650., MINT))
        .child(slider)
        .child(title("B", 10., 650., AMBER))
}

pub(in crate::rune_studio::panels) fn dj_panel(s: &Studio, w: f32, h: f32) -> El {
    let desk = &s.live.as_ref().unwrap().handle.studio_audio;
    let status = desk.status();
    let selected = if status.mixing && s.dj_deck == 1 {
        DeckId::B
    } else {
        DeckId::A
    };
    let view = s.panel_view(PanelId::Dj);
    let dual = status.mixing && view != PanelView::Player;
    let split = w >= 626.;
    let width = if split {
        (w * 0.59).min(674.).floor()
    } else {
        w
    };
    let inner = (width - 2. * frame::INSET).max(1.);
    let side = dual && inner >= 304.;
    let inline = !dual && inner >= 312.;
    let wave_h = match view {
        PanelView::Compact => 0.,
        PanelView::Expanded => 36.,
        _ if h < 186. => 18.,
        _ => 26.,
    };
    let mut face = col()
        .key("dj-player")
        .w_full()
        .min_w(0.)
        .gap(5.)
        .padding(frame::INSET)
        .fill(color(theme::TRANSPORT))
        .radius(frame::RADIUS);
    if dual {
        let mut players = if side { row() } else { col() }.w_full().gap(frame::GAP);
        for deck in [DeckId::A, DeckId::B] {
            if deck == DeckId::B {
                players = players.child(if side {
                    el().w(1.).h_full().fill(color(theme::SEAM))
                } else {
                    divider()
                });
            }
            let player = deck_body(
                desk,
                deck,
                &status.decks[deck.index()],
                deck == selected,
                if side { (inner - 13.) * 0.5 } else { inner },
                wave_h,
                false,
            );
            players = players.child(if side { player.w(0.).grow(1.) } else { player });
        }
        face = face.child(players);
    } else {
        face = face.child(deck_body(
            desk,
            selected,
            &status.decks[selected.index()],
            true,
            inner,
            wave_h,
            inline,
        ));
    }
    let open = s.audio_ui.mix_open;
    let horizontal_mix = status.mixing && !inline && inner >= 327.;
    if status.mixing && !horizontal_mix {
        face = face.child(crossfader(status.crossfade));
    }
    let mut bar = line().gap(frame::INSET);
    let mut remaining = inner;
    if inline {
        bar = bar.child(transport(selected, &status.decks[selected.index()]));
        remaining -= 142.;
    } else if horizontal_mix {
        let span = (inner * 0.39).min(242.).floor();
        bar = bar.child(crossfader(status.crossfade).w(span));
        remaining -= span + frame::INSET;
    }
    face = face.child(bar.child(output(&status, open, remaining).w(0.).grow(1.)));
    if open {
        face = face.child(mix_settings(&status, inner));
    }
    if status.monitor_error {
        face = face.child(title("Monitor unavailable", 11., 500., 0xffadb3).wrap());
    }

    let library = tracks(
        s,
        desk,
        &status,
        selected,
        if split { w - width - frame::INSET } else { w },
    );
    let base = col()
        .w_full()
        .min_w(0.)
        .h(0.)
        .grow(1.)
        .min_h(0.)
        .gap(frame::GAP);
    if split {
        return row()
            .min_w(0.)
            .h(0.)
            .grow(1.)
            .min_h(0.)
            .w_full()
            .gap(frame::INSET)
            .child(
                col()
                    .w(width)
                    .h_full()
                    .min_h(0.)
                    .child(face)
                    .scroll(Default::default()),
            )
            .child(
                col()
                    .w(0.)
                    .grow(1.)
                    .min_w(0.)
                    .h_full()
                    .child(frame::scroll_body(PanelId::Dj, library)),
            );
    }
    // Keep transport at hand while browsing. Let the entire panel scroll when
    // pinning the deck would leave less than a few library rows in a low dock.
    let reserve = 155. + if dual && !side { 95. } else { 0. } + if open { 86. } else { 0. };
    if h >= reserve + 119. {
        base.child(face)
            .child(frame::scroll_body(PanelId::Dj, library))
    } else {
        // Short panels need one scroll region so the settings stay reachable.
        base.key("panel-scroll-dj")
            .child(face)
            .child(library)
            .scroll(Default::default())
    }
}
