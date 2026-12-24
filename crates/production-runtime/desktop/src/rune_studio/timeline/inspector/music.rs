//! Sound and note editing for music sources. The clip's ordinary Audio tab
//! continues to address the rendered media, including fades and automation.
use super::*;
use crate::music::{root_key, Note, Part, INSTRUMENTS};

#[derive(Default, Clone, Copy, PartialEq)]
enum Page {
    #[default]
    Sound,
    Notes,
    Audio,
}

#[derive(Default)]
pub(crate) struct MusicUi {
    page: Page,
    // A step can contain multiple notes. Keep the selected voice within it.
    cursor: Option<(String, usize, usize)>,
    drag: Option<(String, &'static str, f32)>,
}

impl MusicUi {
    pub(in crate::rune_studio::timeline) fn focus_note(&mut self,id:&str,part:&Part,i:usize){
        if let Some(note)=part.notes.get(i){
            let step=step_of(note);
            let voice=part.notes[..i].iter().filter(|n|step_of(n)==step).count();
            self.cursor=Some((id.to_owned(),step,voice));
            self.page=Page::Notes;
        }
    }
}
pub(super) fn panel(s: &Studio, panel: El, width: f32, c: &Clip, asset: &Asset, part: &Part) -> El {
    let page = s.nle.ui.music.page;
    let mut bar = tabs();
    for (tab_page, label, key) in [
        (Page::Sound, "Sound", "inspect-sound"),
        (Page::Notes, "Notes", "inspect-notes"),
        (Page::Audio, "Audio", "inspect-audio"),
    ] {
        bar = bar.child(tab(key, label, page == tab_page, move |s| {
            s.nle.ui.music.page = tab_page;
            s.nle.ui.music.drag = None;
        }));
    }
    let panel = panel.child(bar);
    if page == Page::Audio {
        return panel.child(clip_body(s, width, c, asset));
    }
    let editor = Editor { s, c, part, width };
    let list = col()
        .key(if page == Page::Notes { "music-notes" } else { "music-sound" })
        .w_full()
        .h(0.)
        .min_h(0.)
        .grow(1.)
        .scroll(Default::default())
        .gap(4.)
        .child(
            row()
                .w_full()
                .items_center()
                .gap(6.)
                .h(20.)
                .child(title(format!("{} BPM", part.bpm), 11., 600., MINT))
                .child(
                    title(format!("{} beats · {} notes", part.beats, part.notes.len()), 11., 500., GRAY)
                        .shrink(),
                ),
        );
    if page == Page::Notes {
        return panel.child(list.child(editor.notes().disabled(s.nle.edit.lane(c.lane).locked)));
    }
    let list = group(s, list, 9, "Instrument", || editor.sound());
    let list = group(s, list, 10, "Envelope", || editor.envelope());
    panel.child(group(s, list, 11, "Mix & space", || editor.mix()))
}

// Resolve the latest draft on each commit. A background render or a native
// menu can outlive both the frame that opened it and the original selection.
fn edit(s: &mut Studio, id: &str, change: impl FnOnce(&mut Part)) {
    let Some(c) = selected(s).filter(|c| c.id == id) else { return };
    if s.nle.reviewed().is_some() || s.nle.edit.lane(c.lane).locked {
        return;
    }
    let Some(mut part) = s.nle.music.part(&c.asset).cloned() else { return };
    change(&mut part);
    s.nle.edit_music(id, part);
}

struct Editor<'a> {
    s: &'a Studio,
    c: &'a Clip,
    part: &'a Part,
    width: f32,
}

fn label(value: &str) -> String {
    let mut name = value.replace(['_', '-'], " ");
    if let Some(first) = name.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    name
}

fn percent(v: f32) -> String {
    format!("{:.0}%", v * 100.)
}
fn semitones(v: f32) -> String {
    format!("{v:+.0} st")
}
fn seconds(v: f32) -> String {
    if v < 1. {
        format!("{:.0} ms", v * 1000.)
    } else {
        format!("{v:.2} s")
    }
}

impl Editor<'_> {
    fn picker(
        &self,
        key: &'static str,
        caption: &'static str,
        current: &str,
        choices: &'static [&'static str],
        set: fn(&mut Part, &str),
    ) -> El {
        let id = self.c.id.clone();
        let current = current.to_owned();
        row()
            .w_full()
            .items_center()
            .gap(5.)
            .h(28.)
            .child(title(caption, 11., 500., TEXT).w(72.).shrink())
            .child(
                row()
                    .key(key)
                    .role("button")
                    .focusable(true)
                    .label(format!("{caption} · {}", label(&current)))
                    .w(0.)
                    .grow(1.)
                    .min_w(0.)
                    .h(25.)
                    .px(7.)
                    .gap(4.)
                    .items_center()
                    .radius(panel_frame::CONTROL)
                    .fill(color(SURFACE))
                    .hover_fill(color(theme::GRIP_HOVER))
                    .focus_ring(2., 1., color(theme::SLIDER_VALUE))
                    .child(
                        title(label(&current), 12., 550., TEXT)
                            .w(0.)
                            .grow(1.)
                            .help_when_truncated(label(&current)),
                    )
                    .child(glyph("chevron-down", 12., GRAY))
                    .on_press_tx(move |_: &mut Studio, tx| {
                        let menu = rune::PopupMenu::picker(choices.iter().map(|&v| (v, label(v))), &current);
                        let id = id.clone();
                        tx.popup_menu(menu, key, move |s: &mut Studio, pick, _| {
                            if let Some(v) = pick.filter(|v| choices.contains(v)) {
                                edit(s, &id, |part| set(part, v));
                            }
                        });
                    }),
            )
    }

    fn knob(
        &self,
        caption: &'static str,
        value: f32,
        bounds: (f32, f32, f32),
        reset: f32,
        display: fn(f32) -> String,
        set: impl Fn(&mut Part, f32) + Clone + 'static,
    ) -> El {
        let id = self.c.id.clone();
        let (min, max, step) = bounds;
        let value = self
            .s
            .nle
            .ui
            .music
            .drag
            .as_ref()
            .filter(|(clip, name, _)| clip == &id && *name == caption)
            .map_or(value, |(_, _, v)| *v);
        // -1 selects the instrument's own envelope. Keep the accessible
        // slider value within its declared range until the first adjustment.
        let readout = if value < min { "Auto".into() } else { display(value) };
        let revision = self.s.nle.edit.revision;
        control(
            self.width - 4.,
            caption,
            value.clamp(min, max) as f64,
            min as f64,
            max as f64,
            step as f64,
            reset as f64,
            readout,
            move |s, drag, next| {
                let next = next as f32;
                s.nle.ui.music.drag = None;
                if let Some(d) = drag {
                    if d.cancelled() || s.nle.edit.revision != revision {
                        return;
                    }
                    if d.phase != Phase::Up {
                        s.nle.ui.music.drag = Some((id.clone(), caption, next));
                        return;
                    }
                }
                edit(s, &id, |p| set(p, next));
            },
        )
    }

    fn preset(&self) -> El {
        use crate::music::presets;
        use crate::rune_studio::timeline::instruments::{popup_button, sound_bank};
        let clip = self.c.id.clone();
        let current = presets::BANK.iter().find(|sound| sound.matches(self.part));
        let name = current.map_or("Custom", |sound| sound.name);
        let selected = current.map_or("", |sound| sound.id);
        row()
            .w_full()
            .items_center()
            .gap(5.)
            .h(28.)
            .child(title("Preset", 11., 500., TEXT).w(72.).shrink())
            .child(
                popup_button(
                    "music-preset",
                    name,
                    move || sound_bank(selected),
                    move |s, id| {
                        if let Some(sound) = presets::get(&id) {
                            edit(s, &clip, |part| sound.apply(part));
                        }
                    },
                )
                .help("Change tone, envelope and ambience. Keep notes, timing, pitch, level and pan.")
                .disabled(self.s.nle.edit.lane(self.c.lane).locked),
            )
    }

    fn sound(&self) -> El {
        let p = self.part;
        col()
            .w_full()
            .gap(2.)
            .child(self.preset())
            .child(self.picker("music-instrument", "Voice", &p.instrument, INSTRUMENTS, |p, v| {
                p.instrument = v.into()
            }))
            .child(self.picker(
                "music-wave",
                "Waveform",
                &p.wave,
                &["auto", "sine", "triangle", "saw", "square", "pulse"],
                |p, v| p.wave = v.into(),
            ))
            .child(self.knob("Pitch", p.pitch, (-24., 24., 1.), 0., semitones, |p, v| p.pitch = v))
            .child(self.knob("Touch", p.touch, UNIT, 0., percent, |p, v| p.touch = v))
            .child(self.knob("Swell", p.swell, UNIT, 0., percent, |p, v| p.swell = v)
                .help("Build intensity over the duration of each note"))
            .child(self.knob("Harshness", p.harshness, UNIT, 0., percent, |p, v| p.harshness = v))
            .child(self.knob(
                "Cutoff",
                p.cutoff,
                (40., 20000., 10.),
                20000.,
                |v| {
                    if v >= 1000. {
                        format!("{:.1} kHz", v / 1000.)
                    } else {
                        format!("{v:.0} Hz")
                    }
                },
                |p, v| p.cutoff = v,
            ))
            .child(self.knob("Resonance", p.resonance, UNIT, 0., percent, |p, v| p.resonance = v))
            .child(self.knob("Detune", p.detune, UNIT, 0., percent, |p, v| p.detune = v))
    }

    fn envelope(&self) -> El {
        let p = self.part;
        let time = (0., 2., 0.001);
        col()
            .w_full()
            .gap(2.)
            .child(self.knob("Attack", p.attack, time, -1., seconds, |p, v| p.attack = v))
            .child(self.knob("Decay", p.decay, time, -1., seconds, |p, v| p.decay = v))
            .child(self.knob("Sustain", p.sustain, UNIT, -1., percent, |p, v| p.sustain = v))
            .child(self.knob("Release", p.release, time, -1., seconds, |p, v| p.release = v))
    }

    fn mix(&self) -> El {
        let p = self.part;
        col()
            .w_full()
            .gap(2.)
            .child(self.knob("Level", p.gain, UNIT, 1., percent, |p, v| p.gain = v))
            .child(self.knob(
                "Pan",
                p.pan,
                (-1., 1., 0.01),
                0.,
                |v| {
                    if v.abs() < 0.005 {
                        "Center".into()
                    } else {
                        format!("{} {:.0}", if v < 0. { "L" } else { "R" }, v.abs() * 100.)
                    }
                },
                |p, v| p.pan = v,
            ))
            .child(self.knob("Low cut", p.low_cut, (0., 500., 1.), 0.,
                |v| if v < 1. { "Off".into() } else { format!("{v:.0} Hz") }, |p, v| p.low_cut = v))
            .child(self.knob("Punch", p.punch, UNIT, 0., percent, |p, v| p.punch = v))
            .child(self.knob("Compress", p.compression, UNIT, 0., percent, |p, v| p.compression = v))
            .child(self.knob("Width", p.width, UNIT, 0., percent, |p, v| p.width = v))
            .child(self.knob("Delay", p.delay, UNIT, 0., percent, |p, v| p.delay = v))
            .child(self.knob("Space", p.space, UNIT, 0., percent, |p, v| p.space = v))
    }
}

const UNIT: (f32, f32, f32) = (0., 1., 0.01);

// A page spans four beats. Bucket by onset without quantizing the original
// performance when a note is selected, transposed, or deleted.
fn step_of(note: &Note) -> usize {
    (note.beat * 4.).floor() as usize
}

fn pitch_name(key: f32) -> String {
    let n = key.round().clamp(0., 127.) as usize;
    let names = ["C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B"];
    format!("{}{}", names[n % 12], n as i32 / 12 - 1)
}

impl Editor<'_> {
    fn notes(&self) -> El {
        let p = self.part;
        let id = &self.c.id;
        let total = ((p.beats * 4.).ceil() as usize).max(1);
        let (step, voice) = self
            .s
            .nle
            .ui
            .music
            .cursor
            .as_ref()
            .filter(|(clip, _, _)| clip == id)
            .map(|(_, step, voice)| ((*step).min(total - 1), *voice))
            .unwrap_or_else(|| (p.notes.first().map_or(0, step_of).min(total - 1), 0));
        let start = step / 16 * 16;
        let mut cells: [Vec<usize>; 16] = Default::default();
        for (index, n) in p.notes.iter().enumerate() {
            let position = step_of(n);
            if (start..start + 16).contains(&position) {
                cells[position - start].push(index);
            }
        }
        let active = &cells[step - start];
        let voice = voice.min(active.len().saturating_sub(1));
        let page_button = |next| {
            let id = id.clone();
            let target = if next { start + 16 } else { start.saturating_sub(16) };
            chip(
                if next { "notes-next" } else { "notes-back" },
                if next { "›" } else { "‹" },
                false,
                move |s| s.nle.ui.music.cursor = Some((id.clone(), target, 0)),
            )
            .w(25.)
            .disabled(target >= total || target == start)
            .label(if next { "Next four beats" } else { "Previous four beats" })
        };
        let mut body = col().w_full().gap(4.);
        if total > 16 {
            body = body.child(
                row()
                    .w_full()
                    .h(25.)
                    .items_center()
                    .gap(4.)
                    .child(page_button(false))
                    .child(
                        title(
                            format!("Beats {}–{}", start / 4 + 1, (start + 16).min(total).div_ceil(4)),
                            11.,
                            550.,
                            TEXT,
                        )
                        .grow(1.),
                    )
                    .child(page_button(true)),
            );
        }
        let play = (self.c.start..self.c.end()).contains(&self.s.nle.position).then(|| {
            let frame = self.c.source_in + (self.s.nle.position - self.c.start);
            (frame as f32 * p.bpm / (15. * self.s.nle.edit.fps.max(1) as f32)) as usize
        });
        for beat in (start..(start + 16).min(total)).step_by(4) {
            let mut line = row()
                .w_full()
                .gap(3.)
                .items_center()
                .h(28.)
                .child(title(format!("{}", beat / 4 + 1), 10., 550., GRAY).w(22.));
            for pos in beat..beat + 4 {
                if pos >= total {
                    line = line.child(el().w(0.).grow(1.));
                    continue;
                }
                let notes = &cells[pos - start];
                let selected = pos == step;
                let count = notes.len();
                let slot = if selected { voice } else { 0 };
                let note = notes.get(slot).map(|&i| &p.notes[i]);
                let name = note.map_or_else(|| "·".into(), |n| pitch_name(n.key));
                let hint = match count {
                    0 => "Add note".into(),
                    1 => format!("Select {name}"),
                    _ => format!("{name} · Note {} of {count} · Click to cycle", slot + 1),
                };
                let id = id.clone();
                let mut cell = col()
                    .key(format!("music-step-{pos}"))
                    .role("button")
                    .label(format!("Beat {} · Step {} · {hint}", beat / 4 + 1, pos % 4 + 1))
                    .help(hint)
                    .focusable(true)
                    .checked(selected)
                    .focus_ring(2., 1., color(theme::SLIDER_VALUE))
                    .w(0.)
                    .grow(1.)
                    .min_w(0.)
                    .h(27.)
                    .radius(4.)
                    .fill(color(if count > 0 { theme::TRACK_SELECTED } else { SURFACE }))
                    .border(
                        1.,
                        color(if play == Some(pos) {
                            WHITE
                        } else if selected {
                            MINT
                        } else {
                            LINE
                        }),
                    )
                    .hover_fill(color(theme::GRIP_HOVER))
                    .px(4.)
                    .child(el().w_full().h(21.).center().child(title(
                        name,
                        11.,
                        600.,
                        if count > 0 { MINT } else { GRAY },
                    )));
                if let Some(n) = note {
                    cell =
                        cell.child(el().w_frac(n.velocity.clamp(0., 1.)).h(2.).radius(1.).fill(color(MINT)));
                }
                line = line.child(cell.on_press(move |s: &mut Studio| {
                    let next = if selected && count > 1 { (slot + 1) % count } else { 0 };
                    s.nle.ui.music.cursor = Some((id.clone(), pos, next));
                    if count == 0 {
                        edit(s, &id, |p| {
                            let beat = pos as f32 / 4.;
                            let note = Note {
                                beat,
                                length: 0.25_f32.min(p.beats - beat),
                                key: root_key(&p.instrument),
                                velocity: 0.8,
                                ..Default::default()
                            };
                            let index = p.notes.iter().position(|n| n.beat > beat).unwrap_or(p.notes.len());
                            p.notes.insert(index, note);
                        });
                    }
                }));
            }
            body = body.child(line);
        }
        body = body.child(title("Click an empty step to add a note.", 11., 450., GRAY).wrap());
        let Some(&index) = active.get(voice) else { return body };
        let n = &p.notes[index];
        let mut heading = format!("Beat {}", n.beat + 1.);
        if active.len() > 1 {
            heading.push_str(&format!(" · {}/{}", voice + 1, active.len()));
        }
        let id = id.clone();
        let remove = chip("music-remove-note", "Remove", false, move |s| {
            edit(s, &id, |p| {
                if index < p.notes.len() {
                    p.notes.remove(index);
                }
            });
        })
        .label("Remove selected note");
        let field = |name, value, range, reset, display: fn(f32) -> String, setter: fn(&mut Note, f32)| {
            self.knob(name, value, range, reset, display, move |p, v| {
                if let Some(n) = p.notes.get_mut(index) {
                    setter(n, v);
                }
            })
        };
        let max = (p.beats - n.beat).max(n.length).max(0.0625);
        body.child(el().w_full().h(1.).fill(color(LINE)))
            .child(
                row()
                    .w_full()
                    .items_center()
                    .h(25.)
                    .child(title(heading, 11., 600., TEXT).w(0.).grow(1.))
                    .child(remove),
            )
            .child(field("Note", n.key, (0., 127., 1.), root_key(&p.instrument), pitch_name, |n, v| {
                n.key = v
            }))
            .child(field(
                "Length",
                n.length,
                (0.0625, max, 0.0625),
                0.25_f32.min(max),
                |v| format!("{v:.2} b"),
                |n, v| n.length = v,
            ))
            .child(field("Velocity", n.velocity, UNIT, 0.8, percent, |n, v| n.velocity = v))
            .child(field("Slide", n.slide, (-24., 24., 1.), 0., semitones, |n, v| n.slide = v))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn onset_buckets_preserve_swung_and_simultaneous_notes() {
        let position = |beat| step_of(&Note { beat, ..Default::default() });
        assert_eq!(
            [position(0.), position(0.24), position(0.25), position(3.99), position(4.)],
            [0, 0, 1, 15, 16]
        );
    }
    #[test]
    fn midi_octaves_start_at_c() {
        assert_eq!(pitch_name(0.), "C-1");
        assert_eq!(pitch_name(60.), "C4");
        assert_eq!(pitch_name(69.), "A4");
        assert_eq!(pitch_name(127.), "G9");
    }
}
