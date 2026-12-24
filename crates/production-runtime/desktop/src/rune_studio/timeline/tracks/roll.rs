//! The score stays in fractional beats. Convert to frames only for the
//! viewport, so moving a note never bakes a 30fps rounding error into PCM.
use super::*;
use crate::music::{root_key, Note, Part};
use rune::{Key, KeyEvent};
use std::collections::BTreeSet;
mod draw;
pub(super) use draw::{canvas, layout, ruler};

#[derive(Clone, Copy)]
struct Grid {
    origin: f64,
    fpb: f64,
    step: f32,
    swing: f32,
    lo: f32,
    hi: f32,
}
impl Grid {
    fn new(c: &Clip, p: &Part, fps: u32, ui: &State) -> Self {
        let fpb = 60. * fps as f64 / p.bpm as f64;
        Self {
            origin: c.start as f64 - c.source_in as f64,
            fpb,
            step: ui.step(),
            swing: ui.swing as f32 / 100.,
            lo: (c.source_in as f64 / fpb) as f32,
            hi: ((c.source_in + c.duration) as f64 / fpb).min(p.beats as f64) as f32,
        }
    }
    fn frame(self, b: f32) -> f64 {
        self.origin + b as f64 * self.fpb
    }
    fn beat(self, f: f64) -> f32 {
        ((f - self.origin) / self.fpb) as f32
    }
    fn x(self, v: View, b: f32) -> f32 {
        ((self.frame(b) - v.first) / v.span) as f32 * v.width
    }
    fn tick(self, i: i32) -> f32 {
        (i as f32 + (i & 1) as f32 * self.swing) * self.step
    }
    fn snap(self, b: f32) -> f32 {
        let i = (b / self.step).floor() as i32;
        let a = self.tick(i);
        let c = self.tick(i + 1);
        if (b - a).abs() < (c - b).abs() {
            a
        } else {
            c
        }
    }
    fn visible(self, n: &Note) -> bool {
        n.beat >= self.lo && n.beat < self.hi
    }
}
#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Mode {
    #[default]
    Arrangement,
    Drums,
    Piano,
}

#[derive(Default)]
pub(in crate::rune_studio::timeline) struct State {
    clip: String,
    indices: BTreeSet<usize>,
    notes: Vec<Note>,
    drag: Option<Lift>,
    div: usize,
    swing: u8,
    mode: Mode,
    hide_ghosts: bool,
    pub(super) y: Option<f32>,
    saved: Option<(f64, f64, f32)>,
}
#[derive(Clone, Copy, PartialEq)]
enum Action {
    Move,
    Left,
    Right,
}
struct Lift {
    index: usize,
    action: Action,
    copy: bool,
    rev: u64,
    pitch_row: f32,
    scroll: f32,
    preview: Vec<(usize, Note)>,
}
const DIVS: [(&str, f32); 5] = [
    ("1/16", 0.25),
    ("1/8", 0.5),
    ("1/32", 0.125),
    ("1/8 T", 1. / 3.),
    ("1/16 T", 1. / 6.),
];
fn drum(p: &Part) -> bool {
    matches!(
        p.instrument.as_str(),
        "kick" | "snare" | "clap" | "hat" | "open_hat" | "tom" | "crash"
    )
}
impl State {
    fn step(&self) -> f32 {
        DIVS[self.div].1
    }
    fn rack(&self, p: &Part) -> bool {
        self.mode == Mode::Arrangement || (self.mode == Mode::Drums && drum(p))
    }
    fn matches(&self, c: &Clip, p: &Part) -> bool {
        self.clip == c.id && self.notes == p.notes
    }
    fn clear(&mut self) {
        self.indices.clear();
        self.drag = None;
        self.notes.clear();
        self.clip.clear();
    }
}
pub(in crate::rune_studio::timeline) fn reset(ui: &mut Ui) {
    ui.score.clear();
    ui.score.y = None;
}
pub(in crate::rune_studio::timeline) fn enter(s: &mut Studio) {
    let n = &mut s.nle;
    n.ui.score.saved = Some((n.ui.zoom, n.ui.first, n.ui.track_y));
}
pub(in crate::rune_studio::timeline) fn leave(ui: &mut Ui) {
    reset(ui);
    ui.score.mode = Mode::Arrangement;
    if let Some((z, f, y)) = ui.score.saved.take() {
        ui.zoom = z;
        ui.first = f;
        ui.track_y = y;
    }
}
pub(in crate::rune_studio::timeline) fn current(s: &Studio) -> Option<(&Clip, &Part)> {
    if !instruments::active(s) {
        return None;
    }
    let c = instruments::part(s)?;
    Some((c, s.nle.music.part(&c.asset)?))
}
pub(in crate::rune_studio::timeline) fn zoom_part(s: &mut Studio) {
    let Some((c, p)) = current(s) else { return };
    let n = &s.nle;
    let g = Grid::new(c, p, n.edit.fps, &n.ui.score);
    let span = (g.fpb * 8.).min(c.duration as f64).max(2.);
    let first = if (c.start..c.end()).contains(&n.position) {
        c.start as f64 + ((n.position - c.start) as f64 / span).floor() * span
    } else {
        c.start as f64
    };
    let zoom = super::span(&n.edit, 1.) / span;
    s.nle.ui.zoom = zoom;
    s.nle.ui.first = first;
}
fn set_selection(s: &mut Studio, id: &str, p: &Part, indices: BTreeSet<usize>, primary: usize) {
    let ui = &mut s.nle.ui;
    ui.score.clip = id.to_owned();
    ui.score.notes.clone_from(&p.notes);
    ui.score.indices = indices;
    if ui.score.indices.contains(&primary) {
        ui.music.focus_note(id, p, primary);
    }
}
fn write(s: &mut Studio, id: &str, p: Part, ids: BTreeSet<usize>, primary: usize) {
    if let Err(e) = p.validate() {
        s.nle.status = e.to_string();
        return;
    }
    set_selection(s, id, &p, ids, primary);
    s.nle.edit_music(id, p);
}
fn pick(s: &mut Studio, id: &str) {
    if s.nle.selected.as_deref() != Some(id) {
        let offset = s.nle.ui.score.y;
        instruments::select(s, Some(id.into()));
        s.nle.ui.score.y = offset;
    }
}
fn add(s: &mut Studio, id: &str, g: Grid, beat: f32, key: f32) {
    pick(s, id);
    let Some((c, part)) = current(s) else { return };
    if c.id != id || s.nle.edit.lane(c.lane).locked || !(g.lo..g.hi).contains(&beat) {
        return;
    }
    let mut p = part.clone();
    let beat =
        if s.nle.ui.free { beat } else { g.snap(beat) }.clamp(g.lo, (g.hi - 0.001).max(g.lo));
    let k = p.notes.len();
    p.notes.push(Note {
        beat,
        key,
        length: g.step.min(g.hi - beat),
        velocity: 0.84,
        ..Default::default()
    });
    write(s, id, p, [k].into(), k);
}

#[derive(Clone, Copy)]
enum Command {
    All,
    Delete,
    Duplicate,
    Quantize,
    Repeat,
    Clear,
    Velocity(f32),
    Pitch(f32),
    Nudge(f32),
}
fn command(s: &mut Studio, cmd: Command) {
    let Some((c, part)) = current(s) else { return };
    let id = c.id.clone();
    let mut p = part.clone();
    let state = &s.nle.ui.score;
    let g = Grid::new(c, &p, s.nle.edit.fps, state);
    let mut ids = if state.matches(c, &p) {
        state.indices.clone()
    } else {
        BTreeSet::new()
    };
    if matches!(cmd, Command::Clear) {
        s.nle.ui.score.clear();
        return;
    }
    if matches!(cmd, Command::All) || (ids.is_empty() && matches!(cmd, Command::Quantize)) {
        ids = p
            .notes
            .iter()
            .enumerate()
            .filter(|(_, n)| g.visible(n))
            .map(|(i, _)| i)
            .collect();
    }
    let Some(&first) = ids.first() else { return };
    if matches!(cmd, Command::All) {
        set_selection(s, &id, &p, ids, first);
        return;
    }
    if s.nle.edit.lane(c.lane).locked {
        return;
    }
    match cmd {
        Command::Delete => {
            let mut i = 0;
            p.notes.retain(|_| {
                i += 1;
                !ids.contains(&(i - 1))
            });
            ids.clear();
        }
        Command::Duplicate | Command::Repeat => {
            let left = ids
                .iter()
                .map(|&i| p.notes[i].beat)
                .fold(f32::INFINITY, f32::min);
            let end = ids
                .iter()
                .map(|&i| p.notes[i].beat + p.notes[i].length)
                .fold(0., f32::max);
            let unit = if matches!(cmd, Command::Repeat) {
                4.
            } else {
                g.step
            };
            let shift = (((end - left) / unit - 0.0001).ceil().max(1.)) * unit;
            if end + shift > g.hi + 0.0001 {
                s.nle.status = "Select a shorter phrase or move it earlier".into();
                return;
            }
            let mut next = BTreeSet::new();
            for i in ids {
                let mut note = p.notes[i].clone();
                note.beat += shift;
                next.insert(p.notes.len());
                p.notes.push(note);
            }
            ids = next;
        }
        _ => {
            for &i in &ids {
                let n = &mut p.notes[i];
                let max = (g.hi - n.length).max(n.beat).min(g.hi - 0.001).max(g.lo);
                match cmd {
                    Command::Quantize => n.beat = g.snap(n.beat).clamp(g.lo, max),
                    Command::Nudge(d) => n.beat = (n.beat + d * g.step).clamp(g.lo, max),
                    Command::Velocity(d) => n.velocity = (n.velocity + d).clamp(0., 1.),
                    Command::Pitch(d) => n.key = (n.key + d).clamp(0., 127.),
                    _ => {}
                }
            }
        }
    }
    let primary = ids.first().copied().unwrap_or_default();
    if p != *part {
        write(s, &id, p, ids, primary);
    }
}
pub(in crate::rune_studio::timeline) fn key(s: &mut Studio, e: &KeyEvent, text: &str) -> bool {
    if current(s).is_none() {
        return false;
    }
    let action = match (&e.key, text) {
        (Key::Command('a'), _) => Command::All,
        (Key::Command('d'), _) => Command::Duplicate,
        (Key::Delete | Key::Backspace, _) => Command::Delete,
        (Key::Escape, _) => Command::Clear,
        (_, "q") => Command::Quantize,
        (_, ",") => Command::Nudge(-1.),
        (_, ".") => Command::Nudge(1.),
        (Key::Command('x' | 'v' | 'g' | 'c' | 'k' | 'b'), _) | (_, "s" | "d" | "w") => return true,
        _ => return false,
    };
    command(s, action);
    true
}
fn parts(s: &Studio) -> impl Iterator<Item = (&Clip, &Part)> {
    s.nle.edit.clips.iter().filter_map(|c| {
        let p = s.nle.music.part(&c.asset)?;
        s.nle.edit.audio_lane(c.lane).then_some((c, p))
    })
}

pub(in crate::rune_studio::timeline) fn selected_part(s: &mut Studio) {
    if s.nle.ui.score.mode == Mode::Drums && current(s).is_some_and(|(_, p)| !drum(p)) {
        s.nle.ui.score.mode = Mode::Piano;
    }
}

// Switch views without moving the playhead. Entering the piano roll from
// percussion prefers a sounding piano, then another sounding melodic part.
// The part picker can still explicitly target a pitched drum.
fn switch(s: &mut Studio, mode: Mode) {
    let Some((_, p)) = current(s) else { return };
    let change = mode == Mode::Piano && drum(p) && s.nle.ui.score.mode != mode
        || mode == Mode::Drums && !drum(p);
    if change {
        let pos = s.nle.position as f64;
        let target = parts(s)
            .filter(|(_, p)| drum(p) == (mode == Mode::Drums))
            .max_by_key(|(c, p)| {
                let g = Grid::new(c, p, s.nle.edit.fps, &s.nle.ui.score);
                let active = p.notes.iter().any(|n| {
                    g.visible(n)
                        && g.frame(n.beat + n.length) > pos
                        && g.frame(n.beat) < pos + 4. * g.fpb
                });
                (
                    s.nle.edit.audible(c) && active,
                    p.instrument == "piano" || p.instrument == "kick",
                    active,
                )
            })
            .map(|(c, _)| c.id.clone());
        if let Some(id) = target {
            instruments::select(s, Some(id));
        }
    }
    let st = &mut s.nle.ui.score;
    st.mode = mode;
    st.y = None;
    st.drag = None;
}
pub(in crate::rune_studio::timeline) fn tools(s: &Studio, mut bar: El) -> El {
    let Some((c, p)) = current(s) else { return bar };
    let ui = &s.nle.ui;
    let state = &ui.score;
    let count = if state.matches(c, p) {
        state.indices.len()
    } else {
        0
    };
    for (mode, name, key) in [
        (Mode::Arrangement, "Arrangement", "roll-all"),
        (Mode::Drums, "Drums", "roll-drums"),
        (Mode::Piano, "Piano roll", "roll-piano"),
    ] {
        if mode == Mode::Drums && !parts(s).any(|(_, p)| drum(p)) {
            continue;
        }
        bar = bar.child(chip(key, name, mode == state.mode, move |s| {
            switch(s, mode)
        }));
    }
    if state.mode == Mode::Piano {
        bar = bar.child(
            chip("roll-ghosts", "Ghosts", !state.hide_ghosts, |s| {
                s.nle.ui.score.hide_ghosts ^= true;
            })
            .help("Show the other instruments behind your notes"),
        );
    }
    bar = bar.child(divider());
    bar = bar
        .child(chip("roll-snap", "Snap", !ui.free, |s| {
            s.nle.ui.free ^= true
        }))
        .child(instruments::menu_button(
            "roll-grid",
            DIVS[state.div].0,
            DIVS.iter()
                .map(|(k, _)| (k.to_string(), k.to_string()))
                .collect(),
            DIVS[state.div].0.into(),
            |s, key| {
                if let Some(i) = DIVS.iter().position(|d| d.0 == key) {
                    s.nle.ui.score.div = i;
                }
            },
        ))
        .child(
            instruments::menu_button(
                "roll-swing",
                &format!("Swing {}%", state.swing),
                [0, 10, 20, 30, 40, 50]
                    .iter()
                    .map(|i| (i.to_string(), format!("{}%", i)))
                    .collect(),
                state.swing.to_string(),
                |s, key| {
                    if let Ok(v) = key.parse() {
                        s.nle.ui.score.swing = v;
                    }
                },
            )
            .help("Delay alternate steps when drawing, snapping or quantizing"),
        )
        .child(
            chip("roll-q", "Quantize", false, |s| {
                command(s, Command::Quantize)
            })
            .help(if count > 0 {
                "Quantize selected notes  Q"
            } else {
                "Quantize this part  Q"
            }),
        );
    if count > 0 {
        bar = bar.child(instruments::menu_button(
            "roll-actions",
            &format!("{} selected", count),
            [
                ("all", "Select all"),
                ("dup", "Duplicate"),
                ("loop", "Repeat phrase by bars"),
                ("up", "Pitch up"),
                ("down", "Pitch down"),
                ("loud", "Velocity +10%"),
                ("soft", "Velocity −10%"),
                ("delete", "Delete"),
            ]
            .iter()
            .map(|(id, t)| (id.to_string(), t.to_string()))
            .collect(),
            String::new(),
            |s, key| {
                command(
                    s,
                    match key.as_str() {
                        "all" => Command::All,
                        "dup" => Command::Duplicate,
                        "loop" => Command::Repeat,
                        "up" => Command::Pitch(1.),
                        "down" => Command::Pitch(-1.),
                        "loud" => Command::Velocity(0.1),
                        "soft" => Command::Velocity(-0.1),
                        "delete" => Command::Delete,
                        _ => return,
                    },
                );
            },
        ));
    }
    bar.child(chip("roll-zoom", "2 bars", false, zoom_part))
}

fn shift(
    g: Grid,
    p: &Part,
    selection: &BTreeSet<usize>,
    anchor: usize,
    act: Action,
    db: f32,
    dk: f32,
    snap: bool,
) -> Vec<(usize, Note)> {
    let a = &p.notes[anchor];
    let t = if act == Action::Right {
        a.beat + a.length
    } else {
        a.beat
    };
    let mut delta = if snap && db != 0. {
        g.snap(t + db) - t
    } else {
        db
    };
    let mut pitch = if act == Action::Move { dk } else { 0. };
    // Clamp once for the whole gesture to preserve voicing and off-grid groove.
    for &i in selection {
        let n = &p.notes[i];
        let (lo, hi) = match act {
            Action::Move => (g.lo - n.beat, g.hi - n.beat - n.length),
            Action::Left => (g.lo - n.beat, n.length - 0.015625),
            Action::Right => (0.015625 - n.length, g.hi - n.beat - n.length),
        };
        delta = delta.clamp(lo.min(0.), hi.max(0.));
        pitch = pitch.clamp(-n.key, 127. - n.key);
    }
    selection
        .iter()
        .map(|&i| {
            let mut n = p.notes[i].clone();
            match act {
                Action::Move => {
                    n.beat += delta;
                    n.key += pitch;
                }
                Action::Left => {
                    n.beat += delta;
                    n.length -= delta;
                }
                Action::Right => n.length += delta,
            }
            (i, n)
        })
        .collect()
}
fn gesture(
    s: &mut Studio,
    tx: &mut Tx,
    d: &mut rune::Drag,
    v: View,
    id: &str,
    i: usize,
    action: Action,
    row_h: f32,
) {
    drag::begin(d, v, tx);
    if d.cancelled() {
        let ui = &mut s.nle.ui;
        ui.first = f64::from(d.data);
        if let Some(l) = ui.score.drag.take() {
            ui.score.y = Some(l.scroll);
        }
        return;
    }
    if d.phase == Phase::Down {
        pick(s, id);
    }
    let Some((c, p)) = current(s) else { return };
    if c.id != id || i >= p.notes.len() {
        return;
    }
    let g = Grid::new(c, p, s.nle.edit.fps, &s.nle.ui.score);
    let p = p.clone();
    let locked = s.nle.edit.lane(c.lane).locked;
    let matched = s.nle.ui.score.matches(c, &p);
    if d.phase == Phase::Down {
        let mut ids = if matched {
            s.nle.ui.score.indices.clone()
        } else {
            BTreeSet::new()
        };
        if tx.mods().cmd && ids.remove(&i) {
            s.nle.ui.score.indices = ids;
            s.nle.ui.score.drag = None;
            return;
        }
        if !tx.mods().cmd && !tx.mods().shift && !ids.contains(&i) {
            ids.clear();
        }
        ids.insert(i);
        set_selection(s, id, &p, ids, i);
        let st = &mut s.nle.ui.score;
        st.y = Some(v.vertical.offset);
        st.drag = Some(Lift {
            index: i,
            action,
            copy: tx.mods().alt && action == Action::Move,
            rev: s.nle.edit.revision,
            pitch_row: if st.rack(&p) { 0. } else { row_h },
            scroll: v.vertical.offset,
            preview: vec![],
        });
        return;
    }
    let ui = &mut s.nle.ui;
    let Some(mut lift) = ui.score.drag.take() else {
        return;
    };
    if !matched
        || lift.index != i
        || lift.action != action
        || locked
        || lift.rev != s.nle.edit.revision
    {
        return;
    }
    let n = &p.notes[i];
    let anchor = g.frame(
        n.beat
            + if action == Action::Right {
                n.length
            } else {
                0.
            },
    );
    let travel = drag::travel(ui, v, d, tx, anchor, action == Action::Move);
    let mut dy = d.dy;
    if lift.pitch_row > 0. && action == Action::Move && d.dy.abs() > 3. {
        let target = (127. - n.key.round()) * row_h + d.start_y + d.dy - lift.scroll;
        let mut scroll = v.vertical.offset;
        if d.phase != Phase::Up {
            let next =
                (scroll + drag::edge(target, v.vertical.viewport)).clamp(0., v.vertical.limit);
            if next != scroll {
                scroll = next;
                tx.drag_repeat_after(Duration::from_millis(30));
            }
        }
        ui.score.y = Some(scroll);
        dy += scroll - lift.scroll;
    }
    let pitch = if lift.pitch_row > 0. {
        -(dy / lift.pitch_row).round()
    } else {
        0.
    };
    let db = if d.dx.abs() >= 3. || (travel - v.delta(d.dx)).abs() > 0.1 {
        (travel / g.fpb) as f32
    } else {
        0.
    };
    lift.preview = shift(g, &p, &ui.score.indices, i, action, db, pitch, !ui.free);
    if d.phase != Phase::Up {
        ui.score.drag = Some(lift);
        return;
    }
    if lift.preview.iter().all(|(k, n)| n == &p.notes[*k]) {
        return;
    }
    let mut next = p;
    let mut selected = BTreeSet::new();
    let mut primary = i;
    for (k, note) in lift.preview {
        let j = if lift.copy {
            let j = next.notes.len();
            next.notes.push(note);
            j
        } else {
            next.notes[k] = note;
            k
        };
        if k == i {
            primary = j;
        }
        selected.insert(j);
    }
    write(s, id, next, selected, primary);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn group_drag_preserves_feel_pitch_and_bounds() {
        let mut p = Part::starter("piano", 90.);
        p.notes[0].beat = 0.034;
        p.notes[1].beat = 0.778;
        let mut c = Clip::default();
        c.start = 200;
        c.source_in = 20;
        c.duration = 140;
        let mut g = Grid::new(&c, &p, 30, &State::default());
        assert_eq!(g.frame(1.), 200.);
        assert_eq!(g.beat(210.), 1.5);
        assert!(!g.visible(&p.notes[0]));
        g.lo = 0.;
        let ids = [0, 1].into();
        let moved = shift(g, &p, &ids, 0, Action::Move, 0.47, 3., true);
        assert_eq!(moved[0].1.beat, 0.5);
        assert!((moved[1].1.beat - 1.244).abs() < 0.0001);
        assert_eq!(moved[1].1.key, p.notes[1].key + 3.);
        let resized = shift(g, &p, &ids, 0, Action::Left, 15., 0., true);
        assert!(resized.iter().all(|(_, n)| n.length >= 0.015625));
        let trim = shift(g, &p, &ids, 0, Action::Right, 0.25, 0., false);
        assert_eq!(trim[0].1.length, p.notes[0].length + 0.25);
        g.swing = 0.4;
        assert!((g.snap(0.31) - 0.35).abs() < 0.001);
        assert_eq!(g.snap(0.5), 0.5);
    }
    #[cfg(all(debug_assertions, target_os = "macos"))]
    #[test]
    fn arrangement_to_piano_at_bar_ten() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("demo");
        let mut args = vec![root.display().to_string()];
        for instrument in ["kick", "piano", "pad"] {
            let mut p = Part::starter(instrument, 90.);
            p.beats = 64.;
            if instrument != "kick" {
                p.notes = vec![
                    Note {
                        beat: 36.,
                        key: 72.,
                        ..Default::default()
                    },
                    Note {
                        beat: 36.,
                        key: 60.,
                        ..Default::default()
                    },
                ];
            }
            let path = dir.path().join(format!("{instrument}.json"));
            std::fs::write(&path, serde_json::to_vec(&p).unwrap()).unwrap();
            args.push(path.display().to_string());
        }
        crate::nle::instruments::create_project(&args).unwrap();
        let mut s = Studio::new(dir.path().to_owned());
        s.nle.bench_load(&root).unwrap();
        s.nle.position = 720;
        s.nle.ui.zoom = 8.28;
        s.nle.playing = true;
        super::super::follow_score(&mut s);
        assert!((s.nle.ui.first - 640.).abs() < 0.01);
        assert_eq!(draw::voices(&s).len(), 3);
        switch(&mut s, Mode::Drums);
        assert_eq!(draw::voices(&s).len(), 1);
        switch(&mut s, Mode::Piano);
        assert_eq!(current(&s).unwrap().1.instrument, "piano");
        let pad = parts(&s).position(|(_, p)| p.instrument == "pad").unwrap();
        let mut ui = rune::Runtime::new(
            s,
            |s, _| super::super::super::panel(s, 1250., 375.),
            (1250., 375.),
            rune::Env::default(),
        );
        rune::render::cpu_boot::attach_text(&mut ui.text.atlas);
        ui.frame(0.);
        ui.settle_all();
        let (c, p) = current(&ui.state).unwrap();
        assert!(ui.find(&format!("note-{}-0", c.id)).is_some());
        assert!(ui.find(&format!("note-{}-1", c.id)).is_some());
        assert!(ui.find(&format!("ghost-part-{pad}-0")).is_some());
        let g = Grid::new(c, p, 30, &ui.state.nle.ui.score);
        assert!(draw::lit(g, &p.notes[0], 720));
        assert!(!draw::lit(g, &p.notes[0], 719));
        assert!(!draw::lit(g, &p.notes[0], 730));
        ui.state.nle.playing = false;
        super::super::follow_score(&mut ui.state);
        assert!((ui.state.nle.ui.first - 640.).abs() < 0.01);
    }
    #[cfg(all(debug_assertions, target_os = "macos"))]
    #[test]
    fn native_note_drag_previews_then_commits() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("music");
        let file = dir.path().join("notes.json");
        let part = Part::starter("piano", 120.);
        std::fs::write(&file, serde_json::to_vec(&part).unwrap()).unwrap();
        crate::nle::instruments::create_project(&[
            root.display().to_string(),
            file.display().to_string(),
        ])
        .unwrap();
        let mut studio = Studio::new(dir.path().to_owned());
        // This isolated temporary project must allow the drop to schedule audio.
        studio.nle.bench_load(&root).unwrap();
        switch(&mut studio, Mode::Piano);
        let id = studio.nle.selected.clone().unwrap();
        let mut ui = rune::Runtime::new(
            studio,
            |s, _| super::super::super::panel(s, 1100., 322.),
            (1100., 322.),
            rune::Env::default(),
        );
        rune::render::cpu_boot::attach_text(&mut ui.text.atlas);
        ui.frame(0.);
        ui.settle_all();
        let before = ui.state.nle.edit.clone();
        let (x, y) = ui.find(&format!("note-{id}-0")).unwrap();
        ui.pointer_move(x, y);
        ui.pointer_down(x, y);
        ui.pointer_move(x + 61., y - 18.);
        ui.frame(0.05);
        assert!(ui.find("note-ghost-0").is_some());
        assert_eq!(ui.state.nle.edit, before);
        ui.pointer_up(x + 61., y - 18.);
        ui.frame(0.07);
        let (_, after) = current(&ui.state).unwrap();
        assert_eq!(after.notes[0].key, part.notes[0].key + 1.);
        assert_eq!(after.notes[0].beat, 0.5);
        assert_eq!(after.notes.len(), part.notes.len());
    }
}
