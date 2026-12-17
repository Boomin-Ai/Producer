//! Timed words stay in source coordinates. Selecting words is private UI
//! state. A removal is a single checked edit, even when it needs two cuts.
use super::*;
use producer_production_contract::editorial::Word;

#[derive(Default)]
pub(super) struct State {
    pub(super) open: bool,
    range: Option<Range>,
}

#[derive(Clone)]
struct Range {
    project: String,
    tab: String,
    revision: u64,
    clip: String,
    anchor: usize,
    tip: usize,
}

impl Range {
    fn current(&self, s: &Studio, c: &Clip) -> bool {
        self.revision == s.nle.edit.revision
            && self.clip == c.id
            && self.project == s.nle.project_id()
            && self.tab == s.nle.timeline_id()
    }
}

fn scope(s: &Studio) -> Option<&Clip> {
    selected(s).or_else(|| {
        s.nle
            .edit
            .clips
            .iter()
            .filter(|c| {
                (c.start..c.end()).contains(&s.nle.position)
                    && !s.nle.edit.assets[&c.asset].words.is_empty()
            })
            .max_by_key(|c| c.lane)
    })
}

fn bounds(c: &Clip, words: &[Word], a: usize, b: usize) -> Option<(u64, u64)> {
    let slice = words.get(a.min(b)..=a.max(b))?;
    let start = slice.first()?.start.max(c.source_in);
    let end = slice
        .iter()
        .map(|w| w.end)
        .max()?
        .min(c.source_in + c.duration);
    (start < end).then(|| {
        (
            c.start + (start - c.source_in),
            c.start + (end - c.source_in),
        )
    })
}

fn select(s: &mut Studio, index: usize, extend: bool) {
    let Some(c) = scope(s) else { return };
    let Some((at, _)) = bounds(c, &s.nle.edit.assets[&c.asset].words, index, index) else {
        return;
    };
    let anchor = s
        .nle
        .ui
        .stories
        .range
        .as_ref()
        .filter(|r| extend && r.current(s, c))
        .map_or(index, |r| r.anchor);
    let range = Range {
        project: s.nle.project_id().into(),
        tab: s.nle.timeline_id().into(),
        revision: s.nle.edit.revision,
        clip: c.id.clone(),
        anchor,
        tip: index,
    };
    s.nle.selected = Some(range.clip.clone());
    s.nle.ui.clear_titles();
    s.nle.ui.stories.range = Some(range);
    s.nle.seek(at);
}

fn removal(doc: &Edit, c: &Clip, start: u64, end: u64) -> Vec<Op> {
    if start < c.start || end > c.end() || start >= end || doc.lane(c.lane).locked {
        return Vec::new();
    }
    let mut ops = Vec::new();
    let mut id = c.id.clone();
    let mut index = 0;
    let mut fresh = || loop {
        index += 1;
        let key = format!("word-{}-{index}", doc.revision);
        if !doc.clips.iter().any(|v| v.id == key) && !doc.titles.iter().any(|v| v.id == key) {
            break key;
        }
    };
    if end < c.end() {
        ops.push(Op::Split {
            id: id.clone(),
            at: end,
            right: fresh(),
        });
    }
    if start > c.start {
        let right = fresh();
        ops.push(Op::Split {
            id,
            at: start,
            right: right.clone(),
        });
        id = right;
    }
    ops.push(Op::Delete { id, ripple: true });
    ops
}

fn commit(s: &mut Studio, caption: bool) {
    if s.nle.reviewed().is_some() || s.nle.source_preview() {
        return;
    }
    let Some(c) = scope(s) else { return };
    let Some(r) = s.nle.ui.stories.range.as_ref().filter(|r| r.current(s, c)) else {
        return;
    };
    let words = &s.nle.edit.assets[&c.asset].words;
    let Some((a, b)) = bounds(c, words, r.anchor, r.tip) else {
        return;
    };
    let rev = r.revision;
    let ops = if caption {
        let mut text = String::new();
        for word in &words[r.anchor.min(r.tip)..=r.anchor.max(r.tip)] {
            let token = word.text.trim();
            if !text.is_empty() && !token.starts_with([',', '.', '!', '?', ':', ';']) {
                text.push(' ');
            }
            text.push_str(token);
            if text.len() > 512 {
                s.nle.status = "Choose fewer words for this caption.".into();
                return;
            }
        }
        if s.nle
            .edit
            .titles
            .iter()
            .any(|t| t.kind == "caption" && t.start < b && t.end() > a)
        {
            s.nle.status = "A caption already covers this range.".into();
            return;
        }
        vec![Op::Title {
            value: titles::graphic(text, a, b - a, true),
        }]
    } else {
        if s.nle.edit.groups.iter().flatten().any(|id| id == &c.id) {
            s.nle.status = "Ungroup before cutting individual words.".into();
            return;
        }
        removal(&s.nle.edit, c, a, b)
    };
    if ops.is_empty() {
        return;
    }
    s.nle.apply(ops);
    if s.nle.edit.revision != rev {
        s.nle.ui.stories.range = None;
        s.nle.seek(a);
    }
}

fn rail() -> El {
    row()
        .w_full()
        .h(29.)
        .px(6.)
        .gap(4.)
        .items_center()
        .fill(color(theme::ROW))
}

pub(super) fn bar(s: &Studio) -> El {
    let n = &s.nle;
    let mut line = rail().key("transcript-tools");
    let Some(c) = scope(s) else {
        return line.child(title("Select a clip with speech.", 11., 500., GRAY));
    };
    let words = &n.edit.assets[&c.asset].words;
    let first = words
        .partition_point(|w| w.start < c.source_in)
        .saturating_sub(1);
    let first = if words.get(first).is_some_and(|w| w.end <= c.source_in) {
        first + 1
    } else {
        first
    };
    let end = words.partition_point(|w| w.start < c.source_in + c.duration);
    if first >= end {
        return line.scroll_x().child(title("No timed words for this cut. Import a transcript or configure a local transcription adapter.",11.,500.,GRAY));
    }
    let range = n.ui.stories.range.as_ref().filter(|r| r.current(s, c));
    let hot = c.source_in + n.position.saturating_sub(c.start);
    let current = words
        .partition_point(|w| w.start <= hot)
        .saturating_sub(1)
        .clamp(first, end - 1);
    let focus = range.map_or(current, |r| r.tip).clamp(first, end - 1);
    let from = focus.saturating_sub(8).max(first);
    let to = (from + 32).min(end);
    let mut ribbon = row()
        .items_center()
        .h(27.)
        .min_w(0.)
        .grow(1.)
        .gap(1.)
        .scroll_x()
        .key(format!("words-{}-{from}", c.id));
    if from > first {
        ribbon = ribbon.child(
            chip("earlier-words", "‹", false, move |s| {
                select(s, from - 1, false)
            })
            .label("Earlier words"),
        );
    }
    for (i, w) in words.iter().enumerate().take(to).skip(from) {
        let on = range.is_some_and(|r| (r.tip.min(r.anchor)..=r.tip.max(r.anchor)).contains(&i));
        let tint = if w.start <= hot && hot < w.end && (c.start..c.end()).contains(&n.position) {
            MINT
        } else {
            WHITE
        };
        ribbon = ribbon.child(
            el().key(format!("word-{i}"))
                .role("button")
                .label(w.text.clone())
                .radius(4.)
                .h(22.)
                .px(4.)
                .center()
                .cursor(Cursor::Pointer)
                .help("Click to seek · Shift-click to select a phrase")
                .fill(if on {
                    color(theme::TOOL_SELECTED)
                } else {
                    Color::TRANSPARENT
                })
                .hover_fill(color(theme::GRIP_HOVER))
                .child(title(w.text.clone(), 11., 500., tint))
                .on_press_tx(move |s: &mut Studio, tx| select(s, i, tx.mods().shift)),
        );
    }
    if to < end {
        ribbon = ribbon.child(
            chip("later-words", "›", false, move |s| select(s, to, false)).label("Later words"),
        );
    }
    if range.is_some() {
        line = line
            .child(
                chip("word-caption", "Caption", false, |s| commit(s, true))
                    .help("Caption the selected words"),
            )
            .child(
                chip("word-cut", "Cut", false, |s| commit(s, false))
                    .disabled(
                        n.edit.lane(c.lane).locked
                            || n.edit.groups.iter().flatten().any(|id| id == &c.id),
                    )
                    .help("Remove speech and close this lane’s gap · Undo restores it"),
            )
            .child(
                chip("word-clear", "×", false, |s| s.nle.ui.stories.range = None)
                    .label("Clear selected words"),
            );
    }
    line.child(ribbon)
}

pub(super) fn live(s: &Studio, width: f32) -> El {
    let mut line = rail().key("live-transcript").scroll_x();
    if width >= 380. {
        line=line.child(chip("ask-quote","Find highlight",false,|s| {
            if s.chat.input.text.trim().is_empty() {
                s.chat.input=TextEdit::new("Inspect the sealed live transcript. Cut the strongest complete quote into a new private highlight timeline with timed captions.");
            }
            s.send(RoomCommand::Workspace{command:WorkspaceCommand::Visibility{panel:PanelId::Assistant,visible:true}});
        }).help("Draft a request in Assistant for your review"));
    }
    for q in s.nle.capture.quotes().into_iter().rev().take(16) {
        let range = (q.start, q.end);
        let label = if q.text.chars().count() > 48 {
            format!("{}…", q.text.chars().take(47).collect::<String>())
        } else {
            q.text.clone()
        };
        line = line.child(
            chip(
                &format!("speech-{}", q.start),
                &label,
                s.nle.capture.selection == Some(range),
                move |s| s.nle.capture.mark_quote(range.0, range.1),
            )
            .help(format!(
                "{} · {} · Select this phrase for a highlight",
                timecode(q.start, s.nle.edit.fps),
                q.text
            )),
        );
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn word_selection_clips_to_source_and_cuts_atomically() {
        let c = Clip {
            id: "take".into(),
            asset: "a".into(),
            start: 100,
            source_in: 15,
            duration: 40,
            lane: 1,
            ..Default::default()
        };
        let words = [(10, 20), (25, 30), (35, 40), (50, 60)].map(|(start, end)| Word {
            start,
            end,
            text: "a".into(),
        });
        assert_eq!(bounds(&c, &words, 3, 0), Some((100, 140)));
        assert_eq!(bounds(&c, &words, 2, 1), Some((110, 125)));
        let mut edit = Edit {
            fps: 30,
            name: "Interview".into(),
            ..Default::default()
        };
        edit.assets.insert(
            "a".into(),
            Asset {
                id: "a".into(),
                name: "Speech".into(),
                audio: true,
                video: true,
                width: 1920,
                height: 1080,
                frames: 120,
                hash: "a".repeat(64),
                ..Default::default()
            },
        );
        edit.clips.push(c.clone());
        let result = edit
            .apply(edit.revision, &removal(&edit, &c, 110, 125))
            .unwrap();
        assert_eq!(result.revision, edit.revision + 1);
        assert_eq!(result.clips.len(), 2);
        assert_eq!(result.clips[0].duration, 10);
        assert_eq!(
            (result.clips[1].start, result.clips[1].source_in),
            (110, 40)
        );
        edit.lanes.entry(1).or_default().locked = true;
        assert!(removal(&edit, &c, 110, 125).is_empty());
    }
}
