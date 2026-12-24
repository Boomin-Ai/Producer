use super::*;
const NOTE_H: f32 = 18.;
const DRUM_H: f32 = 26.;
fn pitch(k: usize) -> String {
    format!(
        "{}{}",
        ["C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B"][k % 12],
        k as i32 / 12 - 1
    )
}
pub(super) fn voices(s: &Studio) -> Vec<(&Clip, &Part)> {
    parts(s)
        .filter(|(_, p)| s.nle.ui.score.mode == Mode::Arrangement || drum(p))
        .collect()
}
fn color_for(i: usize) -> u32 {
    const PALETTE: [u32; 9] = [
        0x6cd6bc, 0xffaf72, 0xe397bb, 0x8ac5f7, 0xb3a0ea, 0xeac562, 0x86d9db, 0xff8e84, 0x95d798,
    ];
    PALETTE[i % PALETTE.len()]
}
pub(super) fn lit(g: Grid, n: &Note, position: u64) -> bool {
    // Hold short hats for three video frames so even a sparse UI refresh
    // sees the onset. Never extend activity beyond the end of the clip.
    let frame = position as f64;
    let start = g.frame(n.beat);
    n.velocity > 0.
        && g.visible(n)
        && frame >= start
        && frame < g.frame(g.hi)
        && frame < g.frame(n.beat + n.length).max(start + 3.)
}
fn row_h(count: usize, viewport: f32) -> f32 {
    (viewport / count.max(1) as f32).floor().clamp(22., DRUM_H)
}
pub(in crate::rune_studio::timeline::tracks) fn layout(
    s: &Studio,
    v: &mut Vertical,
    first: f64,
    span: f64,
) {
    let Some((c, p)) = current(s) else { return };
    let st = &s.nle.ui.score;
    let (total, y) = if st.rack(p) {
        let voices = voices(s);
        let i = voices
            .iter()
            .position(|(clip, _)| clip.id == c.id)
            .unwrap_or(0);
        let h = row_h(voices.len(), v.viewport);
        (voices.len() as f32 * h, (i as f32 + 0.5) * h)
    } else {
        let g = Grid::new(c, p, s.nle.edit.fps, st);
        let mut lo = 128f32;
        let mut hi = -1f32;
        for n in &p.notes {
            if g.visible(n) && g.frame(n.beat) < first + span && g.frame(n.beat + n.length) > first
            {
                lo = lo.min(n.key.round());
                hi = hi.max(n.key.round());
            }
        }
        if hi < lo {
            lo = root_key(&p.instrument);
            hi = lo;
        }
        let h = (v.viewport / (hi - lo + 3.)).floor().clamp(6., NOTE_H);
        let center = (lo + hi) * 0.5;
        (h * 128., (127.5 - center) * h)
    };
    v.limit = (total - v.viewport).max(0.);
    v.offset = st.y.unwrap_or(y - v.viewport * 0.5).clamp(0., v.limit);
}

// Stack concurrent chord tones into separate grab targets in Arrangement.
// Keep the slot assignment stable while the playhead scrolls through a chord.
fn slots(p: &Part) -> (Vec<usize>, usize) {
    let mut slots = vec![0; p.notes.len()];
    let mut order: Vec<_> = (0..p.notes.len()).collect();
    order.sort_by(|&a, &b| p.notes[a].beat.total_cmp(&p.notes[b].beat));
    let mut ends = [-1f32; 5];
    for i in order {
        let n = &p.notes[i];
        let slot = ends.iter().position(|&end| end <= n.beat).unwrap_or(4);
        ends[slot] = n.beat + n.length;
        slots[i] = slot;
    }
    let count = ends.iter().filter(|&&end| end >= 0.).count().max(1);
    (slots, count)
}
fn lines(g: Grid, v: View) -> impl Iterator<Item = (i32, f32)> {
    let px = (g.fpb / v.span) as f32 * v.width;
    let mut step = 1i32;
    while px * (step as f32) < 6. && step < 512 {
        step *= 2
    }
    let begin = ((g.beat(v.first).max(g.lo).floor() as i32) / step) * step;
    let end = g.beat(v.first + v.span).min(g.hi).ceil() as i32;
    (begin..=end)
        .step_by(step as usize)
        .map(move |i| (i, g.x(v, i as f32)))
}
pub(in crate::rune_studio::timeline::tracks) fn ruler(s: &Studio, v: View, mut rail: El) -> El {
    let Some((c, p)) = current(s) else {
        return rail;
    };
    let g = Grid::new(c, p, s.nle.edit.fps, &s.nle.ui.score);
    let mut last = -55.;
    for (i, x) in lines(g, v) {
        if i % 4 == 0 && x - last >= 48. {
            rail = rail
                .child(title(format!("Bar {}", i / 4 + 1), 10., 600., TEXT).absolute(x + 4., 1.));
            last = x;
        }
        rail = rail.child(
            el().absolute(x, 15.)
                .size(1., 8.)
                .fill(color(if i % 4 == 0 { MINT } else { GRAY })),
        );
    }
    rail
}
fn voice(s: &Studio, c: &Clip, p: &Part, selected: bool, h: f32, active: bool, ink: u32) -> El {
    let id = c.id.clone();
    let lane = c.lane;
    let flags = s.nle.edit.lane(lane);
    let mut header = row()
        .size(HEADER, h)
        .items_center()
        .px(3.)
        .gap(1.)
        .fill(color(if selected {
            theme::TRACK_SELECTED
        } else {
            PANEL
        }));
    header = header
        .child(
            el().key(format!("meter-{id}"))
                .size(3., h - 6.)
                .radius(1.5)
                .fill(color(if active { WHITE } else { ink }).alpha(if active {
                    1.
                } else {
                    0.62
                })),
        )
        .child(
            chip(
                &format!("rack-{id}"),
                &p.instrument.replace('_', " "),
                selected,
                move |s| pick(s, &id),
            )
            .px(2.)
            .h(h - 1.)
            .w(0.)
            .grow(1.)
            .help(p.name.clone()),
        );
    for (solo, label, on) in [(false, "M", flags.muted), (true, "S", flags.solo)] {
        header = header.child(
            chip(
                &format!("rack-{label}-{lane}-{}", c.id),
                label,
                on,
                move |s| {
                    let mut value = s.nle.edit.lane(lane);
                    if solo {
                        value.solo ^= true
                    } else {
                        value.muted ^= true
                    }
                    s.nle.apply(vec![Op::Lane { lane, value }])
                },
            )
            .px(1.)
            .h(h - 1.)
            .w(20.)
            .help(if solo { "Solo lane" } else { "Mute lane" }),
        );
    }
    header
}
fn note_box(
    v: View,
    g: Grid,
    n: &Note,
    h: f32,
    ink: u32,
    selected: bool,
    ghost: bool,
    on: bool,
    offset: f32,
) -> (El, f32) {
    let x = g.x(v, n.beat);
    let end = g.x(v, (n.beat + n.length).min(g.hi));
    let a = x.max(0.);
    let w = (end.min(v.width) - a - 1.).max(3.);
    let ink = if on {
        WHITE
    } else if ghost {
        MINT
    } else {
        ink
    };
    let mut b = el()
        .absolute(a, offset + 0.75)
        .size(w, (h - 1.5).max(2.))
        .clip_rounded(3.)
        .radius(3.)
        .fill(color(ink).alpha(if ghost || on {
            0.94
        } else {
            0.27 + n.velocity * 0.54
        }))
        .border(
            if selected || ghost { 1.5 } else { 0.75 },
            color(if selected { WHITE } else { ink }),
        )
        .child(
            el().absolute(1., (h - 6.).max(0.))
                .size(((w - 2.) * n.velocity).max(1.), 2.)
                .radius(1.)
                .fill(color(ink)),
        );
    if w > 39. && h >= 15. {
        b = b.child(title(pitch(n.key.round() as usize), 10., 650., BG).absolute(5., 0.));
    }
    (b, w)
}
pub(in crate::rune_studio::timeline::tracks) fn canvas(s: &Studio, v: View, width: f32) -> El {
    let (focus, part) = current(s).unwrap();
    let st = &s.nle.ui.score;
    let rack = st.rack(part);
    let voices = if rack { voices(s) } else { vec![] };
    let h = if rack {
        row_h(voices.len(), v.vertical.viewport)
    } else {
        (v.vertical.limit + v.vertical.viewport) / 128.
    };
    let mut ghosts: Vec<Vec<_>> = (0..128).map(|_| Vec::new()).collect();
    if !rack && !st.hide_ghosts {
        for (j, (other, score)) in parts(s).enumerate() {
            if other.id == focus.id || !s.nle.edit.audible(other) {
                continue;
            }
            let g = Grid::new(other, score, s.nle.edit.fps, st);
            for (k, n) in score.notes.iter().enumerate() {
                if !g.visible(n) {
                    continue;
                }
                let x = g.x(v, n.beat).max(0.);
                let right = g.x(v, (n.beat + n.length).min(g.hi)).min(v.width);
                if right <= x {
                    continue;
                }
                let on = s.nle.playing && lit(g, n, s.nle.position);
                ghosts[127 - (n.key.round() as usize).min(127)].push((j, k, x, right - x, on));
            }
        }
    }
    let mut rows = el().instant_changes().fill(color(CANVAS));
    let top = v.vertical.offset;
    let bottom = top + v.vertical.viewport;
    let count = if rack { voices.len() } else { 128 };
    for index in 0..count {
        let (c, p) = if rack { voices[index] } else { (focus, part) };
        let y = index as f32 * h;
        let key = if rack {
            root_key(&p.instrument)
        } else {
            (127 - index) as f32
        };
        let matched = st.matches(c, p);
        let lift = st.drag.as_ref().filter(|_| matched);
        let in_row = |n: &Note| rack || n.key.round() == key;
        let active = lift.filter(|l| p.notes.get(l.index).is_some_and(in_row));
        if (y + h < top || y > bottom) && active.is_none() {
            continue;
        }
        let g = Grid::new(c, p, s.nle.edit.fps, st);
        let black = !rack && matches!(key as i32 % 12, 1 | 3 | 6 | 8 | 10);
        let picked = c.id == focus.id;
        let ink = if rack { color_for(index) } else { MINT };
        let playing = s.nle.playing && s.nle.edit.audible(c);
        let sounding = playing
            && p.notes
                .iter()
                .any(|n| in_row(n) && lit(g, n, s.nle.position));
        let header = if rack {
            voice(s, c, p, picked, h, sounding, ink)
        } else {
            let base = key as usize % 12 == 0;
            let show_name = base || h >= 14.;
            row()
                .size(HEADER, h)
                .clip_rounded(0.)
                .items_center()
                .px(7.)
                .fill(color(if black { CANVAS } else { theme::ROW }))
                .child(
                    title(
                        if show_name {
                            pitch(key as usize)
                        } else {
                            String::new()
                        },
                        10.,
                        if base { 700. } else { 500. },
                        if base { MINT } else { GRAY },
                    )
                    .grow(1.),
                )
                .child(
                    el().size(if black { 46. } else { 66. }, h - 2.)
                        .radius(2.)
                        .fill(
                            color(if sounding {
                                MINT
                            } else if black {
                                BG
                            } else {
                                TEXT
                            })
                            .alpha(if sounding {
                                1.
                            } else if base {
                                0.7
                            } else {
                                0.34
                            }),
                        ),
                )
        };
        let id = c.id.clone();
        let mut strip = el()
            .key(format!("score-line-{index}"))
            .size(v.width, h)
            .clip_rounded(0.)
            .fill(
                color(if black {
                    CANVAS
                } else if rack && picked {
                    theme::TRACK_SELECTED
                } else {
                    theme::ROW
                })
                .alpha(if rack { 0.55 } else { 0.68 }),
            )
            .child(el().absolute(0., h - 1.).size(v.width, 1.).fill(color(BG)))
            .on_drag(move |s: &mut Studio, d, tx| {
                if d.phase == Phase::Down {
                    tx.focus("sequence", false);
                }
                if d.phase == Phase::Up && !d.cancelled() && d.dx.abs() < 3. && d.dy.abs() < 3. {
                    add(s, &id, g, g.beat(v.first + v.delta(d.x)), key);
                }
            });
        for (i, x) in lines(g, v) {
            strip = strip.child(el().absolute(x, 0.).size(1., h).fill(
                color(if i % 4 == 0 { GRAY } else { theme::GRIP }).alpha(if i % 4 == 0 {
                    0.43
                } else {
                    0.31
                }),
            ));
            if g.x(v, 1.) - g.x(v, 0.) > 40. {
                let parts = (1. / g.step).round() as i32;
                for j in 1..parts {
                    let x = g.x(v, g.tick(i * parts + j));
                    strip = strip.child(
                        el().absolute(x, 0.)
                            .size(1., h)
                            .fill(color(theme::GRIP).alpha(0.18)),
                    );
                }
            }
        }
        if !rack {
            for &(j, k, x, w, on) in &ghosts[index] {
                strip = strip.child(
                    el().key(format!("ghost-part-{j}-{k}"))
                        .absolute(x, h * 0.18)
                        .size(w.max(2.), h * 0.64)
                        .radius(2.)
                        .fill(color(color_for(j)).alpha(if on { 0.76 } else { 0.21 })),
                );
            }
        }
        let (slots, count) = if rack && !drum(p) {
            slots(p)
        } else {
            (Vec::new(), 1)
        };
        let nh = h / count as f32;
        let offset = |i: usize| slots.get(i).copied().unwrap_or(0) as f32 * nh;
        for (i, n) in p.notes.iter().enumerate() {
            if !in_row(n) || !g.visible(n) {
                continue;
            }
            let x = g.x(v, n.beat);
            let end = g.x(v, n.beat + n.length);
            if (end < 0. || x >= v.width) && active.is_none_or(|l| l.index != i) {
                continue;
            }
            let id = c.id.clone();
            let (b, w) = note_box(
                v,
                g,
                n,
                nh,
                ink,
                matched && st.indices.contains(&i),
                false,
                playing && lit(g, n, s.nle.position),
                offset(i),
            );
            let mut b = b
                .key(format!("note-{id}-{i}"))
                .role("button")
                .label(format!(
                    "{} · {} · beat {:.3}",
                    p.name,
                    pitch(n.key.round() as usize),
                    n.beat + 1.
                ))
                .cursor(Cursor::Grab)
                .hover_fill(color(ink))
                .help(format!(
                    "{} · {:.2} beats · {}%   ⇧ select  ⌥ copy",
                    pitch(n.key.round() as usize),
                    n.length,
                    (n.velocity * 100.).round()
                ))
                .on_drag(move |s: &mut Studio, d, tx| {
                    gesture(s, tx, d, v, &id, i, Action::Move, h)
                });
            if w >= 10. {
                let handle = (w / 4.).min(5.);
                for (a, pos, label) in
                    [(Action::Left, 0., "in"), (Action::Right, w - handle, "out")]
                {
                    if (a == Action::Left && x < 0.) || (a == Action::Right && end > v.width) {
                        continue;
                    }
                    let id = c.id.clone();
                    b = b.child(
                        el().key(format!("note-{label}-{id}-{i}"))
                            .absolute(pos, 0.)
                            .size(handle, (nh - 1.5).max(2.))
                            .cursor(Cursor::ResizeEw)
                            .hover_fill(color(WHITE).alpha(0.65))
                            .on_drag(move |s: &mut Studio, d, tx| {
                                gesture(s, tx, d, v, &id, i, a, h)
                            }),
                    );
                }
            }
            strip = strip.child(b);
        }
        if let Some(l) = lift {
            for (i, n) in &l.preview {
                let x = g.x(v, n.beat);
                if !in_row(n) || x > v.width || g.x(v, n.beat + n.length) < 0. {
                    continue;
                }
                strip = strip.child(
                    note_box(v, g, n, nh, ink, true, true, false, offset(*i))
                        .0
                        .key(format!("note-ghost-{i}")),
                );
                if *i == l.index {
                    let at = if l.action == Action::Right {
                        n.beat + n.length
                    } else {
                        n.beat
                    };
                    strip = strip.child(
                        el().absolute(g.x(v, at), 0.)
                            .size(1.5, h)
                            .fill(color(WHITE)),
                    );
                }
            }
        }
        let head = v.x(s.nle.position);
        strip = strip.child(el().absolute(head, 0.).size(1., h).fill(color(HEAD)));
        rows = rows.child(
            row()
                .absolute(0., y)
                .size(width, h)
                .child(header)
                .child(strip),
        );
    }
    v.vertical.wrap(rows, width)
}
