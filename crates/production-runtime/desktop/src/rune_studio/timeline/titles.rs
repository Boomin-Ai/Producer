//! Overlays use project frames. Transcript cues use source frames, so each
//! placement must be clipped to its source interval before translation.
use super::*;

pub(super) struct State {
    id: String,
    pub(super) base: String,
    pub(super) text: TextEdit,
    word: Option<usize>,
    custom: Option<(Paint, TextEdit)>,
    pub(super) plate: bool,
    pub(super) portrait: bool,
    pub(super) motion: super::inspector::MotionState,
}

pub(super) fn selected(s: &Studio) -> Option<&Title> {
    if s.nle.selected.is_some() {
        return None;
    }
    let state = s.nle.ui.title.as_ref()?;
    s.nle.edit.titles.iter().find(|item| item.id == state.id)
}

pub(super) fn select(s: &mut Studio, id: &str) {
    select_here(s, id);
    if let Some(t) = selected(s) {
        let start = t.start;
        s.nle.seek(start);
    }
}

pub(super) fn select_here(s: &mut Studio, id: &str) {
    let n = &mut s.nle;
    let Some(t) = n.edit.titles.iter().find(|t| t.id == id) else {
        return;
    };
    n.selected = None;
    n.ui.transition = None;
    n.ui.inspect_text_animate = false;
    n.ui.title = Some(State {
        id: id.to_owned(),
        base: t.text.clone(),
        text: TextEdit::new(t.text.clone()),
        word: None,
        custom: None,
        plate: false,
        portrait: false,
        motion: Default::default(),
    });
}

fn title_id() -> String {
    format!("text-{}", uuid::Uuid::new_v4().simple())
}

pub(super) fn graphic(text: String, start: u64, duration: u64, caption: bool) -> Title {
    Title {
        id: title_id(),
        text,
        start,
        duration,
        kind: if caption { "caption" } else { "title" }.into(),
        x: 0.5,
        y: if caption { 0.82 } else { 0.5 },
        size: if caption { 0.05 } else { 0.09 },
        color: "#FFFFFF".into(),
        background: caption,
        ..Title::default()
    }
}

pub(super) fn add(s: &mut Studio, caption: bool) {
    preset(s, if caption { "Caption" } else { "Title" }, s.nle.position);
}

fn styled_graphic(name: &str, start: u64, duration: u64) -> Title {
    let mut item = graphic("New title".into(), start, duration, name == "Caption");
    match name {
        "Adjustment" => {
            item.kind = "adjustment".into();
            item.text = "Adjustment".into();
        }
        "Aerie" | "Meridian" | "Orbit" | "Beacon" | "Chapter" => {
            crate::nle::set_overlays::artwork(&mut item, name);
        }
        "Lower third" => {
            item.text = "Speaker name\nRole or location".into();
            crate::nle::set_overlays::lower_third(&mut item);
        }
        "Headline" => {
            item.text = "Headline".into();
            item.style.uppercase = true;
            item.style.shadow = true;
            item.size = 0.10;
        }
        "Caption" => item.text = "New caption".into(),
        "Label" => {
            item.text = "Location".into();
            item.x = 0.08;
            item.y = 0.12;
            item.size = 0.04;
            item.style.align = "left".into();
            item.style.font = "mono".into();
            item.background = true;
        }
        "Sticker" => {
            item.text = "★".into();
            item.color = "#FFDC46".into();
            item.x = 0.76;
            item.y = 0.25;
            item.size = 0.12;
            item.style.stroke = true;
            item.style.shadow = true;
        }
        _ => {}
    }
    item
}

pub(super) fn preset_duration(edit: &Edit, name: &str, start: u64) -> u64 {
    let usual = u64::from(edit.fps) * 3;
    let remaining = edit.duration().saturating_sub(start);
    if remaining == 0 {
        usual
    } else if name == "Adjustment" {
        remaining
    } else {
        usual.min(remaining)
    }
}

pub(super) fn preset(s: &mut Studio, name: &str, start: u64) {
    let item = styled_graphic(name, start, preset_duration(&s.nle.edit, name, start));
    insert(s, item);
}

pub(super) fn place_composition(s: &mut Studio, mut item: Title, start: u64) {
    item.id = title_id();
    item.start = start;
    insert(s, item);
}

fn insert(s: &mut Studio, item: Title) {
    let n = &mut s.nle;
    let id = item.id.clone();
    // Newly added motion graphics should open on the first readable frame.
    let preview = item.start + item.style.animation.edge_frames(item.duration).0;
    n.apply(vec![Op::Title { value: item }]);
    if n.edit.titles.iter().any(|t| t.id == id) {
        n.seek(preview);
        select_here(s, &id);
        show_inspector(s);
    }
}

pub(super) fn show_inspector(s: &mut Studio) {
    if let Some(live) = s.live.as_ref() {
        let ws = &live.snapshot.project.workspace;
        let inspector = &ws.panels[&PanelId::Inspector];
        let dock = &ws.docks[&inspector.edge];
        if !inspector.visible || dock.hidden || dock.collapsed {
            s.send(RoomCommand::Workspace {
                command: WorkspaceCommand::Activate {
                    panel: PanelId::Inspector,
                },
            });
        }
    }
}

pub(super) fn split(s: &mut Studio) -> bool {
    let Some(mut left) = selected(s).cloned() else {
        return false;
    };
    let at = s.nle.position;
    if left.start >= at || left.end() <= at {
        s.nle.status = "Place the playhead in the selected text first.".into();
        return true;
    }
    let mut right = left.clone();
    right.id = title_id();
    right.style.animation.enter = None;
    left.style.animation.exit = None;
    let id = right.id.clone();
    right.trim_to(at, left.end() - at);
    left.trim_to(left.start, at - left.start);
    s.nle
        .apply(vec![Op::Title { value: left }, Op::Title { value: right }]);
    select(s, &id);
    true
}

pub(super) fn remove(s: &mut Studio) {
    if let Some(item) = selected(s) {
        s.nle.apply(vec![Op::DeleteTitle {
            id: item.id.clone(),
        }]);
        s.nle.ui.title = None;
    }
}

// Use exact asset timing only when this placement accounts for every word.
// A changed phrase, different take or unmatched transcript uses even spacing.
fn matched_beats(edit: &Edit, t: &Title) -> Vec<u64> {
    for clip in &edit.clips {
        if clip.start > t.start || clip.end() < t.end() { continue; }
        let Some(asset) = edit.assets.get(&clip.asset) else { continue };
        let from = clip.source_in + t.start - clip.start;
        let until = from + t.duration;
        let mut text = String::new();
        let mut beats = Vec::new();
        for token in asset.words.iter().skip_while(|w| w.end <= from).take_while(|w| w.start < until) {
            let part = token.text.trim();
            if part.is_empty() { continue; }
            if text.is_empty() || !part.starts_with([',', '.', '!', '?', ':', ';']) {
                if !text.is_empty() { text.push(' '); }
                beats.push(token.start.saturating_sub(from));
            }
            text.push_str(part);
        }
        if text == t.text && beats.len() == text.split_whitespace().count() && beats.len() <= 64 {
            return beats;
        }
    }
    Vec::new()
}

fn groups(asset: &Asset, clip: &Clip, fps: u32) -> Vec<Title> {
    let mut result: Vec<Title> = Vec::new();
    let source_end = clip.source_in + clip.duration;
    for word in &asset.words {
        if word.start >= source_end {
            break;
        }
        let text = word.text.trim();
        if text.is_empty() || word.end <= clip.source_in {
            continue;
        }
        let start = clip.start + word.start.max(clip.source_in) - clip.source_in;
        let end = clip.start + word.end.min(source_end) - clip.source_in;
        if let Some(last) = result.last_mut() {
            let gap = start.saturating_sub(last.end());
            let punctuation = text.starts_with([',', '.', '!', '?', ':', ';']);
            let merge = !last.text.ends_with(['.', '?', '!'])
                && gap <= u64::from(fps) / 2
                && end - last.start <= 4 * u64::from(fps)
                && last.text.chars().count() + text.chars().count() < 48
                && last.text.split_whitespace().count() < 9;
            // Simultaneous adapter tokens share one caption. Never generate
            // overlapping events for parts of the same spoken phrase.
            if merge || (punctuation && gap <= u64::from(fps) / 2) || start < last.end() {
                if !punctuation {
                    last.text.push(' ');
                }
                last.text.push_str(text);
                last.duration = last.duration.max(end - last.start);
                continue;
            }
        }
        result.push(graphic(text.to_owned(), start, end - start, true));
    }
    result
}

fn placement<'a>(s: &'a Studio, asset: &str) -> Option<&'a Clip> {
    let n = &s.nle;
    super::selected(s).filter(|c| c.asset == asset).or_else(|| {
        n.edit
            .clips
            .iter()
            .filter(|c| c.asset == asset)
            .min_by_key(|c| {
                if (c.start..c.end()).contains(&n.position) {
                    0
                } else {
                    c.start.abs_diff(n.position) + 1
                }
            })
    })
}

fn from_transcript(s: &mut Studio, asset: &str) {
    let Some(c) = placement(s, asset) else {
        s.nle.status = "Place this media on the timeline first.".into();
        return;
    };
    let n = &s.nle;
    let mut captions = groups(&n.edit.assets[asset], c, n.edit.fps);
    if captions.is_empty() {
        s.nle.status = "No speech overlaps this cut.".into();
        return;
    }
    // Protect hand-edited captions against an accidental second run.
    let mut occupied = n
        .edit
        .titles
        .iter()
        .filter(|t| t.kind == "caption")
        .collect::<Vec<_>>();
    occupied.sort_by_key(|t| t.start);
    let mut next_existing = occupied.into_iter().peekable();
    captions.retain(|next| {
        while next_existing.peek().is_some_and(|t| t.end() <= next.start) {
            next_existing.next();
        }
        !next_existing.peek().is_some_and(|t| t.start < next.end())
    });
    if captions.is_empty() {
        s.nle.status = "Existing captions already cover this selection.".into();
        return;
    }
    let first = captions[0].id.clone();
    let count = captions.len();
    let ops = captions
        .into_iter()
        .map(|value| Op::Title { value })
        .collect::<Vec<_>>();
    if s.nle.apply_caption_blocks(&ops) {
        select(s, &first);
        s.nle.status = format!("Added {count} captions · Undo to remove");
        show_inspector(s);
    }
}

pub(super) fn caption_button(s: &Studio, a: &Asset) -> El {
    if a.words.is_empty() {
        return el().size(0., 0.);
    }
    let id = a.id.clone();
    let target = placement(s, &id);
    let hint = match target {
        Some(c) => format!("Caption this cut at {}", timecode(c.start, s.nle.edit.fps)),
        None => "Place this media first".into(),
    };
    chip(&format!("caption-{id}"), "Add captions", false, move |s| {
        from_transcript(s, &id)
    })
    .help(hint)
    .disabled(target.is_none())
}

pub(super) fn commit_text(s: &mut Studio) {
    let Some(mut item) = selected(s).cloned() else {
        return;
    };
    let state = s.nle.ui.title.as_ref().unwrap();
    if state.base != item.text {
        return;
    }
    item.text = state.text.text.trim().to_string();
    let count = item.text.split_whitespace().count();
    item.style.words.retain(|w| w.index < count);
    if let Some(m) = &mut item.style.motion {
        if m.beats.len() != count { m.beats.clear(); }
    }
    let id = item.id.clone();
    let revision = s.nle.edit.revision;
    s.nle.apply(vec![Op::Title { value: item }]);
    if revision != s.nle.edit.revision {
        let value = &s.nle.edit.titles.iter().find(|t| t.id == id).unwrap().text;
        let state = s.nle.ui.title.as_mut().unwrap();
        state.word = None;
        state.base = value.clone();
        state.text = TextEdit::new(value.clone());
    }
}

fn word_style(
    t: &mut Title,
    index: usize,
) -> &mut producer_production_contract::editorial::WordStyle {
    use producer_production_contract::editorial::WordStyle;
    let runs = &mut t.style.words;
    let at = if let Some(i) = runs.iter().position(|a| a.index == index) {
        i
    } else {
        runs.push(WordStyle {
            index,
            ..Default::default()
        });
        runs.len() - 1
    };
    &mut runs[at]
}

#[path="inspector/paint.rs"]
mod paint;
use paint::Paint;

fn word_controls(t: &Title, i: usize) -> El {
    let mut buttons = row().w_full().gap(3.).scroll_x().items_center();
    for label in ["Bold", "Italic", "Underline", "Clear"] {
        let mut value = t.clone();
        let run = word_style(&mut value, i);
        let on = match label {
            "Bold" => {
                let on = run
                    .bold
                    .unwrap_or(matches!(t.style.font.as_str(), "bold" | "mono"));
                run.bold = Some(!on);
                on
            }
            "Italic" => {
                let on = run.italic.unwrap_or(t.style.font == "italic");
                run.italic = Some(!on);
                on
            }
            "Underline" => {
                let on = run.underline;
                run.underline = !on;
                on
            }
            _ => {
                value.style.words.retain(|w| w.index != i);
                false
            }
        };
        buttons = buttons.child(chip(&format!("word-{label}"), label, on, move |s| {
            s.nle.apply(vec![Op::Title {
                value: value.clone(),
            }]);
        }));
    }
    buttons
}

pub(super) fn inspector(s: &Studio, width: f32, panel: El, saved: &Title) -> El {
    let n = &s.nle;
    let state = n.ui.title.as_ref().unwrap();
    let t = match &n.ui.changing {
        Some(Op::Title { value }) if value.id == saved.id => value,
        _ => saved,
    };
    if t.kind == "adjustment" {
        return panel.child(
            col()
                .h(0.)
                .min_h(0.)
                .grow(1.)
                .w_full()
                .scroll(Default::default())
                .gap(6.)
                .child(title("Adjustment layer", 13., 650., WHITE))
                .child(title(
                    format!(
                        "{} – {}",
                        timecode(t.start, n.edit.fps),
                        timecode(t.end(), n.edit.fps)
                    ),
                    11.,
                    500.,
                    GRAY,
                ))
                .child(
                    title(
                        "Applies to video beneath text and captions.",
                        11.,
                        450.,
                        GRAY,
                    )
                    .wrap(),
                )
                .child(inspector::layer(s, t, width)),
        );
    }
    let fresh = TextEdit::new(saved.text.clone());
    let input = if state.base == saved.text {
        &state.text
    } else {
        &fresh
    };
    let base = saved.text.clone();
    let text = field("Overlay text", input, move |s| {
        let state = s.nle.ui.title.as_mut().unwrap();
        if state.base != base {
            state.base = base.clone();
            state.text = TextEdit::new(base.clone());
        }
        &mut state.text
    })
    .h(76.)
    .placeholder("Type title or caption", color(GRAY));
    let mut body = col()
        .w_full()
        .min_h(0.)
        .grow(1.)
        .h(0.)
        .gap(5.)
        .scroll(Default::default())
        .child(title(
            if t.kind == "caption" {
                "Caption"
            } else {
                "Title"
            },
            13.,
            600.,
            WHITE,
        ))
        .child(text)
        .child(
            row()
                .w_full()
                .items_center()
                .child(title(format!("{} / 512 bytes", input.text.len()), 10., 450., GRAY).grow(1.))
                .child(
                    button("overlay-commit", "Apply", true, commit_text).disabled(
                        input.text.trim().is_empty()
                            || input.text == saved.text
                            || input.text.len() > 512,
                    ),
                ),
        )
        ;
    if t.style.plate.is_none() && cfg!(target_os = "macos") {
        body = body.child(title("PRODUCER MOTION", 10., 650., GRAY));
        let mut designs = row().w_full().gap(3.).scroll_x();
        for (id, label) in [("", "Still"), ("wind", "Wind"), ("orbit", "Orbit"), ("spoken", "Spoken")] {
            let mut value = t.clone();
            let current = t.style.motion.as_ref().map_or("", |m| m.design.as_str());
            let active = current == id;
            if !active {
                value.style.motion = if id.is_empty() { None } else {
                    let mut scene = value.style.motion.take().unwrap_or_default();
                    scene.design = id.into();
                    scene.beats = if id == "spoken" { matched_beats(&n.edit, t) } else { vec![] };
                    Some(scene)
                };
            }
            designs = designs.child(chip(&format!("motion-design-{label}"), label, active, move |s| {
                if !active { s.nle.apply(vec![Op::Title {value: value.clone()}]); }
            }));
        }
        body = body.child(designs);
        if let Some(scene) = &t.style.motion {
            let mut tones = row().w_full().items_center().gap(6.).child(title("Accent", 11., 500., GRAY));
            for (label, tint) in [("Gold", 0xffcc65u32), ("Coral", 0xe35438), ("Ice", 0x86e6ff), ("Mint", 0x77e4bf), ("Ivory", 0xfff8df)] {
                let mut value = t.clone();
                let hex = format!("#{tint:06X}");
                let active = scene.accent.eq_ignore_ascii_case(&hex);
                value.style.motion.as_mut().unwrap().accent = hex;
                tones = tones.child(el().key(format!("accent-{label}")).role("button")
                    .focusable(true).label(label).size(19., 19.).radius(10.)
                    .border(if active {2.} else {1.},color(if active {WHITE} else {LINE})).fill(color(tint))
                    .on_press(move |s: &mut Studio| { s.nle.apply(vec![Op::Title { value: value.clone() }]); }));
            }
            body = body.child(tones).child(paint::controls(t, state, Paint::Accent));
            if !scene.beats.is_empty() {
                body = body.child(title("Synced to word timings", 11., 500., MINT));
            } else if scene.design == "spoken" {
                body = body.child(title("Even spacing · No matching word timings", 10., 500., GRAY).wrap());
            }
        }
    }
    body = body.child(title("STYLE", 10., 650., GRAY));
    let word = state
        .word
        .filter(|i| *i < t.text.split_whitespace().count());
    let mut tokens = row().w_full().gap(3.).scroll_x();
    tokens = tokens.child(chip("style-all", "All", word.is_none(), |s| {
        if let Some(state) = s.nle.ui.title.as_mut() {
            state.word = None;
        }
    }));
    for (i, token) in t.text.split_whitespace().enumerate() {
        tokens = tokens.child(chip(
            &format!("style-word-{i}"),
            token,
            word == Some(i),
            move |s| {
                if let Some(state) = s.nle.ui.title.as_mut() {
                    state.word = Some(i);
                }
            },
        ));
    }
    body = body.child(tokens);
    if let Some(i) = word {
        body = body.child(word_controls(t, i));
    }
    let mut palette = row().gap(6.).items_center().w_full().scroll_x();
    for (name, tint) in [
        ("White", 0xffffffu32),
        ("Black", 0x101010),
        ("Yellow", 0xffdc46),
        ("Mint", 0x77e4bf),
        ("Orange", 0xff8046),
        ("Blue", 0x6fbcff),
    ] {
        let mut value = t.clone();
        let color_hex = format!("#{tint:06X}");
        let active = if let Some(i) = word {
            let attr = word_style(&mut value, i);
            let current = attr
                .color
                .as_ref()
                .unwrap_or(&t.color)
                .eq_ignore_ascii_case(&color_hex);
            attr.color = Some(color_hex);
            current
        } else {
            value.color = color_hex;
            t.color.eq_ignore_ascii_case(&value.color)
        };
        palette = palette.child(
            el().key(format!("ink-{name}"))
                .role("button")
                .focusable(true)
                .label(name)
                .size(22., 22.)
                .radius(11.)
                .border(
                    if active { 2. } else { 1. },
                    color(if active { MINT } else { LINE }),
                )
                .fill(color(tint))
                .on_press(move |s: &mut Studio| {
                    s.nle.apply(vec![Op::Title {
                        value: value.clone(),
                    }])
                }),
        );
    }
    let mut bg = t.clone();
    bg.background ^= true;
    body = body
        .child(palette)
        .child(paint::controls(t, state, Paint::Ink(word)))
        .child(chip("title-bg", "Background", t.background, move |s| {
            s.nle.apply(vec![Op::Title { value: bg.clone() }])
        }));
    body = body.child(inspector::creative::type_controls(s, t, width));
    if t.background {
        let mut options = row().w_full().scroll_x().gap(3.);
        for (name, color) in [
            ("Black", "#000000"),
            ("Ink", "#152C31"),
            ("Paper", "#FFFFFF"),
            ("Gold", "#FFDC46"),
        ] {
            let mut value = t.clone();
            value.style.background_color = color.into();
            options = options.child(chip(
                &format!("paper-{name}"),
                name,
                t.style.background_color.eq_ignore_ascii_case(color),
                move |s| {
                    s.nle.apply(vec![Op::Title {
                        value: value.clone(),
                    }])
                },
            ));
        }
        body = body
            .child(title("BACKGROUND", 10., 650., GRAY))
            .child(options)
            .child(paint::controls(t, state, Paint::Background));
    }
    panel
        .child(
            body.child(title("TIMING", 10., 650., GRAY))
                .child(title(
                    format!(
                        "{}  –  {}",
                        timecode(t.start, n.edit.fps),
                        timecode(t.end(), n.edit.fps)
                    ),
                    11.,
                    500.,
                    WHITE,
                ))
                .child(title("Drag the text block or trim its edges.", 11., 450., GRAY).wrap()),
        )
        .child(button("overlay-delete", "Delete text", false, remove))
}
impl super::Ui {
    pub(crate) fn restore_title(&mut self, t: &Title) {
        self.title = Some(State {
            id: t.id.clone(),
            base: t.text.clone(),
            text: TextEdit::new(t.text.clone()),
            word: None,
            custom: None,
            plate: false,
            portrait: false,
            motion: Default::default(),
        });
    }
    pub(crate) fn selected_title_id(&self) -> Option<&str> {
        self.title.as_ref().map(|x| x.id.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use producer_production_contract::editorial::Word;

    #[test]
    fn captions_clip_source_words_and_translate_to_sequence_time() {
        let asset = Asset {
            words: [
                ("before", 0, 12),
                ("Hello", 18, 25),
                ("there", 27, 31),
                (".", 31, 33),
                ("Second", 55, 80),
                ("after", 90, 100),
            ]
            .into_iter()
            .map(|(text, start, end)| Word {
                text: text.into(),
                start,
                end,
            })
            .collect(),
            ..Default::default()
        };
        let clip = Clip {
            source_in: 20,
            start: 100,
            duration: 40,
            ..Default::default()
        };
        let items = groups(&asset, &clip, 30);
        assert_eq!(
            items
                .iter()
                .map(|t| (t.start, t.end(), t.text.as_str()))
                .collect::<Vec<_>>(),
            vec![(100, 113, "Hello there."), (135, 140, "Second")]
        );
    }

    #[test]
    fn captions_in_multiple_batches_undo_together_and_validate_before_saving() {
        let mut n = crate::nle::Session::default();
        let mut ops = (0..65)
            .map(|idx| Op::Title {
                value: graphic("spoken".into(), idx * 30, 30, true),
            })
            .collect::<Vec<_>>();
        assert!(n.apply_caption_blocks(&ops), "{}", n.status);
        assert_eq!(n.edit.titles.len(), 65);
        n.undo();
        assert!(n.edit.titles.is_empty());
        n.redo();
        assert_eq!(n.edit.titles.len(), 65);
        n.undo();
        let revision = n.edit.revision;
        ops.push(Op::Title {
            value: graphic(String::new(), 65 * 30, 30, true),
        });
        assert!(!n.apply_caption_blocks(&ops));
        assert!(n.edit.titles.is_empty());
        assert_eq!(n.edit.revision, revision);
    }

    #[test]
    fn title_tile_edits_text_and_keeps_timing_through_split() {
        let tmp = tempfile::tempdir().unwrap();
        let mut studio = Studio::new(tmp.path().into());
        add(&mut studio, false);
        assert_eq!(studio.nle.edit.titles.len(), 1);
        studio.nle.ui.title.as_mut().unwrap().text = TextEdit::new("Edited title".to_owned());
        commit_text(&mut studio);
        let t = &studio.nle.edit.titles[0];
        let id = t.id.clone();
        let end = t.end();
        assert_eq!(t.text, "Edited title");
        let mut ui = rune::Runtime::new(
            studio,
            |s, _| {
                col()
                    .w_full()
                    .h_full()
                    .child(
                        el().size(270., 480.)
                            .child(super::super::inspector(s, 270., 480.)),
                    )
                    .child(
                        el().size(1080., 200.)
                            .child(super::super::panel(s, 1080., 200.)),
                    )
            },
            (1080., 680.),
            rune::Env::default(),
        );
        ui.frame(0.);
        for key in [
            "overlay-commit",
            "title-bg",
            "ink-Yellow",
            "adjust-Size",
            &format!("overlay-{id}"),
        ] {
            assert!(ui.find(key).is_some(), "missing {key}");
        }
        ui.update(|s, _| {
            s.nle.seek(10);
            assert!(split(s));
        });
        assert_eq!(ui.state.nle.edit.titles.len(), 2);
        assert_eq!(ui.state.nle.edit.titles[0].end(), 10);
        assert_eq!(ui.state.nle.edit.titles[1].start, 10);
        assert_eq!(ui.state.nle.edit.titles[1].end(), end);
        assert_eq!(ui.state.nle.edit.titles[1].text, "Edited title");
    }
}
