//! Independent audio edits reuse the same original file and source clock.
//! A split edit is a detach plus an audio-only roll in one transaction.
use super::*;
use producer_production_contract::editorial::{FadeCurve, Transform};

const CURVES: [(FadeCurve, &str); 3] = [
    (FadeCurve::Linear, "Linear"),
    (FadeCurve::Smooth, "Smooth"),
    (FadeCurve::Power, "Power"),
];

pub(super) fn shape(c: &Clip, rising: bool) -> El {
    let mut bar = row().w_full().gap(2.).flex_wrap();
    for (curve, label) in CURVES {
        let mut next = c.transform.clone();
        let edge = if rising {
            &mut next.fade_in_curve
        } else {
            &mut next.fade_out_curve
        };
        let on = *edge == curve;
        *edge = curve;
        let id = c.id.clone();
        bar = bar.child(
            chip(&format!("fade-{rising}-{label}"), label, on, move |s| {
                s.nle.apply(vec![Op::Transform {
                    id: id.clone(),
                    value: next.clone(),
                }]);
            })
            .help(match curve {
                FadeCurve::Linear => "Constant gain change",
                FadeCurve::Smooth => "Softer start and finish",
                FadeCurve::Power => "Equal-power sine fade",
            }),
        );
    }
    bar
}

fn previous<'a>(edit: &'a Edit, c: &Clip) -> Option<&'a Clip> {
    edit.clips
        .iter()
        .find(|p| p.lane == c.lane && p.end() == c.start)
}

pub(super) fn crossfade(s: &Studio, c: &Clip) -> El {
    let Some(p) = previous(&s.nle.edit, c) else {
        return el();
    };
    let mut bar = row().w_full().gap(2.).flex_wrap();
    for (curve, label) in CURVES {
        let on = c.transform.fade_in_curve == curve && p.transform.fade_out_curve == curve;
        let (left, right) = (p.id.clone(), c.id.clone());
        let (mut a, mut b) = (p.transform.clone(), c.transform.clone());
        a.fade_out_curve = curve;
        b.fade_in_curve = curve;
        bar = bar.child(
            chip(&format!("crossfade-{label}"), label, on, move |s| {
                s.nle.apply(vec![
                    Op::Transform {
                        id: left.clone(),
                        value: a.clone(),
                    },
                    Op::Transform {
                        id: right.clone(),
                        value: b.clone(),
                    },
                ]);
                select_cut(s, &right);
            })
            .help("Set both touching audio fade curves"),
        );
    }
    bar
}

fn eligible(e: &Edit, c: &Clip) -> bool {
    c.lane > 0
        && !c.muted
        && !e.lane(c.lane).locked
        && e.assets.get(&c.asset).is_some_and(|a| a.audio && a.video)
        && !c.transition.as_ref().is_some_and(|t| t.audio_crossfade)
        && !e.outgoing_transition(c).is_some_and(|t| t.audio_crossfade)
}

fn handles(e: &Edit, c: &Clip) -> Option<(u64, u64)> {
    let p = previous(e, c)?;
    if !eligible(e, p) || !eligible(e, c) {
        return None;
    }
    let room = |clip: &Clip| {
        clip.duration
            .saturating_sub((clip.fade_in + clip.fade_out).max(1))
    };
    let target = (u64::from(e.fps) / 2).max(1);
    Some((
        target.min(c.source_in).min(room(p)),
        target
            .min(
                e.assets[&p.asset]
                    .frames
                    .saturating_sub(p.source_in + p.duration),
            )
            .min(room(c)),
    ))
}

fn detach_ops(e: &Edit, c: &Clip, delta: i64) -> Result<(Vec<Op>, String), &'static str> {
    if !eligible(e, c) {
        return Err(
            "Select an unlocked picture with unmuted audio and turn off linked crossfades.",
        );
    }
    let mut clips = vec![c];
    if delta != 0 {
        let Some((before, after)) = handles(e, c) else {
            return Err("Choose a cut with unmuted sound on both sides.");
        };
        if delta < -(before as i64) || delta > after as i64 {
            return Err("Trim to leave more sound around this cut.");
        }
        clips.insert(0, previous(e, c).unwrap());
    }
    let start = clips[0].start;
    let lane = (-8..=-1)
        .rev()
        .find(|&lane| {
            let flags = e.lane(lane);
            !flags.locked
                && !flags.muted
                && flags.solo == e.lane(c.lane).solo
                && !e
                    .clips
                    .iter()
                    .any(|p| p.lane == lane && start < p.end() && p.start < c.end())
        })
        .ok_or("Free an unlocked audio lane for this range with the same solo setting.")?;
    let mut ops = Vec::new();
    let mut ids = (1..)
        .map(|i| format!("sound-{}-{i}", e.revision))
        .filter(|id| !e.clips.iter().any(|c| &c.id == id) && !e.titles.iter().any(|t| &t.id == id));
    let mut placed = Vec::new();
    for clip in clips {
        let id = ids.next().unwrap();
        let value = Transform {
            pan: clip.transform.pan,
            fade_in_curve: clip.transform.fade_in_curve,
            fade_out_curve: clip.transform.fade_out_curve,
            keys: clip
                .transform
                .keys
                .iter()
                .filter(|k| k.property == "gainDb")
                .cloned()
                .collect(),
            ..Default::default()
        };
        ops.extend([
            Op::Insert {
                id: id.clone(),
                asset: clip.asset.clone(),
                lane,
                start: clip.start,
                source_in: clip.source_in,
                duration: clip.duration,
            },
            Op::Transform {
                id: id.clone(),
                value,
            },
            Op::Fades {
                id: id.clone(),
                fade_in: clip.fade_in,
                fade_out: clip.fade_out,
                video_in: 0,
                video_out: 0,
            },
            Op::Audio {
                id: id.clone(),
                gain_db: clip.gain_db,
                muted: false,
            },
            Op::Audio {
                id: clip.id.clone(),
                gain_db: clip.gain_db,
                muted: true,
            },
        ]);
        placed.push(id);
    }
    if delta != 0 {
        ops.push(Op::Roll {
            left: placed[0].clone(),
            right: placed[1].clone(),
            at: c.start.saturating_add_signed(delta),
        });
    }
    Ok((ops, placed.pop().unwrap()))
}

fn execute(s: &mut Studio, id: &str, delta: i64) {
    if s.nle.reviewed().is_some() {
        return;
    }
    let e = &s.nle.edit;
    let Some(c) = e.clips.iter().find(|c| c.id == id) else {
        return;
    };
    let revision = e.revision;
    match detach_ops(e, c, delta) {
        Err(reason) => s.nle.status = reason.into(),
        Ok((ops, audio)) => {
            s.nle.apply(ops);
            if s.nle.edit.revision != revision {
                tracks::groups::clear(s);
                s.nle.selected = Some(audio);
                s.nle.ui.inspect_audio = true;
                s.nle.ui.transition = None;
                s.nle.ui.title = None;
                s.nle.ui.motion_handles = false;
                s.nle.ui.crop_handles = false;
                s.nle.status = if delta == 0 {
                    "Audio detached · Original sound muted"
                } else {
                    "Audio cut moved · Roll the audio edge to fine-tune"
                }
                .into();
            }
        }
    }
}

pub(in crate::rune_studio::timeline) fn detach_audio(s: &mut Studio, id: &str) {
    execute(s, id, 0)
}

pub(super) fn controls(s: &Studio, c: &Clip, at_cut: bool) -> El {
    let mut bar = row().w_full().gap(3.).flex_wrap();
    if !at_cut {
        let id = c.id.clone();
        bar = bar.child(
            chip("detach-audio", "Detach audio", false, move |s| {
                detach_audio(s, &id)
            })
            .disabled(!eligible(&s.nle.edit, c))
            .help("Move sound to an independent lane · Original audio stays muted"),
        );
    }
    if let Some((before, after)) = handles(&s.nle.edit, c) {
        for (style, delta, tip) in [
            (
                "J",
                -(before as i64),
                "Incoming sound starts before the picture changes",
            ),
            (
                "L",
                after as i64,
                "Outgoing sound continues after the picture changes",
            ),
        ] {
            let id = c.id.clone();
            bar = bar.child(
                chip(
                    &format!("roll-audio-{style}"),
                    &format!("{style} cut · {}f", delta.unsigned_abs()),
                    false,
                    move |s| execute(s, &id, delta),
                )
                .disabled(delta == 0)
                .help(if delta == 0 {
                    "Trim the source to leave spare frames at the cut"
                } else {
                    tip
                }),
            );
        }
    }
    bar
}

#[cfg(test)]
mod tests {
    use super::*;
    use producer_production_contract::editorial::put_key;

    fn cut() -> Edit {
        let mut e = Edit::default();
        e.assets.insert(
            "a".into(),
            Asset {
                id: "a".into(),
                hash: "f".repeat(64),
                name: "Road".into(),
                video: true,
                audio: true,
                frames: 120,
                width: 1920,
                height: 1080,
                ..Default::default()
            },
        );
        for (i, at) in [0, 30].into_iter().enumerate() {
            e.clips.push(Clip {
                id: format!("clip-{i}"),
                asset: "a".into(),
                lane: 1,
                start: at,
                duration: 30,
                source_in: 20,
                ..Default::default()
            });
        }
        e
    }
    #[test]
    fn j_and_l_cuts_roll_only_sound_and_keep_sync() {
        let mut e = cut();
        put_key(&mut e.clips[1].transform.keys, "gainDb", 25, -3.);
        put_key(&mut e.clips[1].transform.keys, "x", 25, 0.6);
        for offset in [-10, 10] {
            let (ops, id) = detach_ops(&e, &e.clips[1], offset).unwrap();
            let next = e.apply(e.revision, &ops).unwrap();
            assert_eq!(next.clips.len(), 4);
            assert_eq!(next.duration(), e.duration());
            assert!(next
                .clips
                .iter()
                .filter(|c| c.lane == 1)
                .all(|c| c.muted && c.duration == 30));
            let right = next.clips.iter().find(|c| c.id == id).unwrap();
            assert_eq!(right.lane, -1);
            assert_eq!(right.start, 30_u64.saturating_add_signed(offset));
            assert_eq!(right.source_in + right.end() - right.start, 50);
            assert_eq!(right.transform.keys.len(), 1);
        }
    }
    #[test]
    fn split_edits_require_real_handles_and_respect_locks() {
        let mut e = cut();
        e.clips[1].source_in = 0;
        assert!(detach_ops(&e, &e.clips[1], -1).is_err());
        e.lanes.entry(-1).or_default().locked = true;
        let (ops, id) = detach_ops(&e, &e.clips[0], 0).unwrap();
        let out = e.apply(e.revision, &ops).unwrap();
        assert_eq!(out.clips.iter().find(|c| c.id == id).unwrap().lane, -2);
        e.lanes.entry(1).or_default().locked = true;
        assert!(detach_ops(&e, &e.clips[0], 0).is_err());
    }
}
