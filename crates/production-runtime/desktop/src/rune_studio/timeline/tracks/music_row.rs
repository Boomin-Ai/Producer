//! A view of the scored audio lanes, never another clip or audio bus.
use super::*;
use std::collections::BTreeSet;

pub(super) fn lanes(s: &Studio) -> BTreeSet<i32> {
    let n = &s.nle;
    if instruments::active(s) || n.reviewed().is_some() {
        return BTreeSet::new();
    }
    let mut scores = BTreeSet::new();
    let mut other = BTreeSet::new();
    for c in &n.edit.clips {
        if n.music.part(&c.asset).is_some() && n.edit.audio_lane(c.lane) {
            scores.insert(c.lane);
        } else {
            other.insert(c.lane);
        }
    }
    if let Some((lane, _, _)) = n.voice.recording() {
        other.insert(lane);
    }
    // Mixed lanes must never conceal a recording or an occupied drop target.
    scores.retain(|l| !other.contains(l));
    scores
}

pub(super) fn hidden(s: &Studio) -> BTreeSet<i32> {
    if s.nle.ui.music_expanded {
        BTreeSet::new()
    } else {
        lanes(s)
    }
}

pub(in crate::rune_studio::timeline) fn clear_hidden_selection(s: &mut Studio) {
    if selected(s).is_some_and(|c| hidden(s).contains(&c.lane)) {
        groups::clear(s);
        s.nle.selected = None;
    }
}

fn toggle(s: &mut Studio) {
    groups::clear(s);
    s.nle.ui.music_expanded ^= true;
    clear_hidden_selection(s);
    // Reveal the newly exposed channels, even below a tall stack of video.
    if s.nle.ui.music_expanded {
        s.nle.ui.track_y = 1e5;
    } else {
        s.nle.ui.track_y = 0.;
    }
}

pub(super) fn draw(s: &Studio, view: View) -> Option<El> {
    let lanes = lanes(s);
    if lanes.is_empty() {
        return None;
    }
    let n = &s.nle;
    let expanded = n.ui.music_expanded;
    let mut strip = el()
        .size(view.width, TEXT_ROW)
        .clip_rounded(0.)
        .instant_changes();
    // Bound drawing cost by screen width, even when zoomed out over long songs.
    let count = (view.width / 5.).ceil().clamp(1., 512.) as usize;
    let mut bars = vec![0u16; count];
    let mut muted = true;
    for c in n.edit.clips.iter().filter(|c| lanes.contains(&c.lane)) {
        let Some(part) = n.music.part(&c.asset) else {
            continue;
        };
        muted &= c.muted || n.edit.lane(c.lane).muted;
        let left = view.x(c.start).max(0.);
        let right = view.x(c.end()).min(view.width);
        if right <= left {
            continue;
        }
        let fpb = 60. * n.edit.fps as f64 / part.bpm as f64;
        for note in &part.notes {
            let at = c.start as f64 - c.source_in as f64 + note.beat as f64 * fpb;
            let x = ((at - view.first) / view.span) as f32 * view.width;
            if x >= left && x < right {
                let i = ((x / view.width) * count as f32) as usize;
                if let Some(b) = bars.get_mut(i) {
                    *b = b.saturating_add(1);
                }
            }
        }
    }
    let ink = if muted { GRAY } else { MINT };
    let step = view.width / count as f32;
    for (i, hits) in bars.into_iter().enumerate() {
        if hits == 0 {
            continue;
        }
        let h = 4. + hits.min(6) as f32 * 3.;
        strip = strip.child(
            el().absolute(i as f32 * step, (TEXT_ROW - h) / 2.)
                .size((step - 2.).max(1.), h)
                .radius(1.)
                .fill(color(ink).alpha(0.74)),
        );
    }
    let label = if muted {
        "Music · Muted".to_owned()
    } else {
        format!("Music · {}", lanes.len())
    };
    let header = row()
        .size(HEADER, TEXT_ROW)
        .items_center()
        .px(3.)
        .child(
            chip("music-fold", &label, expanded, toggle).help(if expanded {
                "Collapse instrument tracks"
            } else {
                "Expand instrument tracks"
            }),
        )
        .child(
            chip("music-notes", "Edit", false, |s| {
                if !s.nle.voice.active() {
                    instruments::enter(s);
                }
            })
            .help("Edit notes in Instruments"),
        );
    Some(
        row()
            .key("music-row")
            .w_full()
            .h(TEXT_ROW)
            .min_h(TEXT_ROW)
            .fill(color(PANEL))
            .child(header)
            .child(
                strip
                    .on_drag(move |s: &mut Studio, d, tx| {
                        if !d.cancelled() {
                            seek(s, tx, view, d.x, d.phase == Phase::Up);
                        }
                    })
                    .child(playhead(s, view, TEXT_ROW, "head-music".into())),
            ),
    )
}

#[cfg(all(test, debug_assertions, target_os = "macos"))]
mod tests {
    use super::*;
    #[test]
    fn music_fold_keeps_recordings_and_never_rewrites_the_score() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("score");
        let mut argv = vec![root.display().to_string()];
        for name in ["kick", "hat"] {
            let file = dir.path().join(format!("{name}.json"));
            std::fs::write(
                &file,
                serde_json::to_vec(&crate::music::Part::starter(name, 150.)).unwrap(),
            )
            .unwrap();
            argv.push(file.display().to_string());
        }
        crate::nle::instruments::create_project(&argv).unwrap();
        let mut s = Studio::new(dir.path().to_owned());
        s.nle.bench_load(&root).unwrap();
        s.nle.ui.instruments = false;
        let mut rec = s.nle.edit.clips[0].clone();
        rec.id = "mic".into();
        rec.asset = "audio".into();
        rec.lane = -3;
        let doc = Arc::make_mut(&mut s.nle.edit);
        let mut asset = doc.assets[&doc.clips[0].asset].clone();
        asset.id = rec.asset.clone();
        doc.assets.insert(asset.id.clone(), asset);
        doc.clips.push(rec);
        let before = s.nle.edit.clone();
        assert_eq!(hidden(&s).len(), 2);
        assert_eq!(lane_rows(&s), vec![(-3, true)]);
        toggle(&mut s);
        assert_eq!(lane_rows(&s), vec![(-1, true), (-2, true), (-3, true)]);
        toggle(&mut s);
        assert_eq!(before, s.nle.edit);
        assert!(s.nle.selected.is_none());
        let doc = Arc::make_mut(&mut s.nle.edit);
        doc.clips[2].lane = -1;
        doc.clips[2].start = doc.clips[0].end();
        assert_eq!(hidden(&s), BTreeSet::from([-2]));
    }
}
