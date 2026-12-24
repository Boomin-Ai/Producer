use super::*;
use producer_production_contract::editorial::{GraphChange, GraphId, Op, ShowRun};
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Kind {
    Move,
    Trim,
    Cue(u64),
}
#[derive(Clone, Copy)]
pub(in crate::rune_studio::timeline) struct RunDrag {
    rev: u64,
    index: usize,
    kind: Kind,
    copy: bool,
    // Absolute destination time and the still-attached pointer ghost.
    at: u64,
    ghost: u64,
    dest: usize,
    moved: bool,
}
impl RunDrag {
    fn apply(self, n: &mut crate::nle::Session, start: u64) {
        if n.reviewing_run() {
            return;
        }
        let Some(run) = n.edit.show_run.as_ref() else {
            return;
        };
        let Some(block) = run.segments.get(self.index) else {
            return;
        };
        if self.copy {
            n.edit_run(|run| {
                let mut copy = run.segments[self.index].clone();
                copy.occurrence = format!("block-{}", uuid::Uuid::new_v4());
                run.segments.insert(self.dest, copy);
            });
            return;
        }
        let change = match self.kind {
            Kind::Move if self.dest != self.index => GraphChange::Order(self.dest),
            Kind::Trim if self.at - start != block.duration => {
                GraphChange::Duration(self.at - start)
            }
            Kind::Cue(from) if self.at - start != from => GraphChange::Cue {
                from,
                to: self.at - start,
            },
            _ => return,
        };
        // Resolve legacy identity once on release. No allocation on pointer moves.
        let id = if block.occurrence.is_empty() {
            run.occurrence_ids().swap_remove(self.index)
        } else {
            block.occurrence.clone()
        };
        n.apply(vec![Op::Property {
            target: GraphId::Occurrence(id),
            change,
        }]);
    }
    fn plan(&mut self, run: &ShowRun, at: u64, raw: u64) {
        let b = &run.segments[self.index];
        self.ghost = raw;
        match self.kind {
            Kind::Move => {
                // A run has no gaps. Snap to the closest *insertion* slot
                // after lifting the source, including unequal length blocks.
                let mut sum = 0;
                let mut pos = 0;
                for (j, other) in run.segments.iter().enumerate() {
                    if !self.copy && j == self.index {
                        continue;
                    }
                    if raw < sum + other.duration.div_ceil(2) {
                        break;
                    }
                    sum += other.duration;
                    pos += 1;
                }
                self.at = sum;
                self.dest = pos;
            }
            Kind::Trim => self.at = raw.max(at + 1),
            Kind::Cue(old) => {
                let before = b.cues.range(..old).next_back().map_or(0, |(&t, _)| t);
                let after = b
                    .cues
                    .range(old + 1..)
                    .next()
                    .map_or(b.duration, |(&t, _)| t);
                self.at = at + raw.saturating_sub(at).clamp(before + 1, after - 1);
            }
        }
    }
}
pub(super) fn handle(
    s: &mut Studio,
    tx: &mut Tx,
    d: &mut rune::Drag,
    v: View,
    index: usize,
    kind: Kind,
    editable: bool,
) {
    drag::begin(d, v, tx);
    let n = &mut s.nle;
    if d.cancelled() {
        n.ui.first = f64::from(d.data);
        n.ui.run_drag = None;
        return;
    }
    let Some(run) = n.edit.show_run.as_ref() else {
        return;
    };
    let Some(block) = run.segments.get(index) else {
        return;
    };
    let start = run.segments[..index]
        .iter()
        .map(|b| b.duration)
        .sum::<u64>();
    let origin = start
        + match kind {
            Kind::Move => 0,
            Kind::Trim => block.duration,
            Kind::Cue(frame) => frame,
        };
    if d.phase == Phase::Down {
        n.ui.run_drag = Some(RunDrag {
            rev: n.edit.revision,
            index,
            kind,
            copy: kind == Kind::Move && tx.mods().alt,
            at: origin,
            ghost: start,
            dest: index,
            moved: false,
        });
        return;
    }
    let Some(mut g) = n.ui.run_drag.take() else {
        return;
    };
    if g.rev != n.edit.revision || g.index != index || g.kind != kind {
        return;
    }
    if !editable || kind == Kind::Cue(0) || (!g.moved && d.dx.abs() < 3.) {
        if d.phase == Phase::Up {
            if kind == Kind::Move {
                n.seek(v.frame(v.x(start).max(0.) + d.x));
            } else if matches!(kind, Kind::Cue(_)) {
                n.seek(origin);
            }
        } else {
            n.ui.run_drag = Some(g);
        }
        return;
    }
    let delta = drag::travel(&mut n.ui, v, d, tx, origin as f64, kind == Kind::Move);
    let raw = origin.saturating_add_signed(delta.round() as i64);
    let target = if kind == Kind::Move {
        raw
    } else {
        drag::snap(s, v, raw)
    };
    g.moved = true;
    let n = &mut s.nle;
    g.plan(n.edit.show_run.as_ref().unwrap(), start, target);
    if d.phase == Phase::Up {
        g.apply(n, start);
    } else {
        n.ui.run_drag = Some(g);
    }
}
pub(super) fn preview(s: &Studio, v: View, mut strip: El, run: &ShowRun) -> El {
    let Some(g) = s
        .nle
        .ui
        .run_drag
        .filter(|g| g.rev == s.nle.edit.revision && g.moved)
    else {
        return strip;
    };
    let Some(block) = run.segments.get(g.index) else {
        return strip;
    };
    let start = run.segments[..g.index]
        .iter()
        .map(|b| b.duration)
        .sum::<u64>();
    let x = v.x(g.at);
    let mark = match g.kind {
        Kind::Move => {
            let a = v.x(g.ghost).max(0.);
            let w = v.x(g.ghost + block.duration).min(v.width) - a;
            if w > 0. {
                strip = strip.child(
                    el().key("run-ghost")
                        .absolute(a, 1.)
                        .size(w, TEXT_ROW - 2.)
                        .radius(4.)
                        .clip_rounded(4.)
                        .fill(color(theme::TRACK_SELECTED).alpha(0.94))
                        .border(1.5, color(MINT))
                        .child(title(readable(&block.segment), 11., 650., TEXT).absolute(6., 3.)),
                );
            }
            format!(
                "{} {:02}",
                if g.copy { "Copy to" } else { "Move to" },
                g.dest + 1
            )
        }
        Kind::Trim => {
            let a = v.x(start).max(0.);
            if x > a {
                strip = strip.child(
                    el().absolute(a, 1.)
                        .size(x - a, TEXT_ROW - 2.)
                        .fill(color(MINT).alpha(0.16))
                        .border(1., color(MINT))
                        .radius(4.),
                );
            }
            format_duration(g.at - start, s.nle.edit.fps.into())
        }
        Kind::Cue(_) => timecode(g.at, s.nle.edit.fps),
    };
    let w = (mark.len() as f32 * 7. + 12.).min(v.width);
    strip
        .child(
            el().key("run-guide")
                .absolute(x - 1., 0.)
                .size(2., TEXT_ROW)
                .fill(color(MINT)),
        )
        .child(
            row()
                .absolute((x + 3.).clamp(0., (v.width - w).max(0.)), 6.)
                .size(w, 18.)
                .radius(3.)
                .fill(color(BG))
                .center()
                .child(title(mark, 10., 650., MINT)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use producer_production_contract::editorial::ShowBlock;
    #[test]
    fn show_drag_reorders_repeated_segments_and_trims_cues() {
        let r = ShowRun {
            set: "studio".into(),
            show: "show".into(),
            segments: [900, 120, 450]
                .into_iter()
                .map(|duration| ShowBlock {
                    occurrence: format!("item-{duration}"),
                    segment: "host".into(),
                    duration,
                    cues: [(0, 0), (30, 1000), (50, 1600)].into(),
                })
                .collect(),
        };
        let mut n = crate::nle::Session::default();
        std::sync::Arc::make_mut(&mut n.edit).show_run = Some(r);
        let mut g = RunDrag {
            rev: 0,
            index: 0,
            kind: Kind::Move,
            at: 0,
            ghost: 0,
            dest: 0,
            copy: false,
            moved: true,
        };
        g.plan(n.edit.show_run.as_ref().unwrap(), 0, 61);
        assert_eq!(g.at, 120);
        g.apply(&mut n, 0);
        let r = n.edit.show_run.as_ref().unwrap();
        assert_eq!(r.segments[1].duration, 900);
        g.kind = Kind::Cue(30);
        g.plan(n.edit.show_run.as_ref().unwrap(), 0, 51);
        g.apply(&mut n, 0);
        let r = n.edit.show_run.as_ref().unwrap();
        assert_eq!(r.segments[0].cues[&49], 1000);
        g.kind = Kind::Trim;
        g.plan(n.edit.show_run.as_ref().unwrap(), 0, 50);
        g.apply(&mut n, 0);
        let r = n.edit.show_run.as_ref().unwrap();
        assert_eq!(r.segments[0].cues.len(), 2);
        g.kind = Kind::Move;
        g.copy = true;
        g.plan(n.edit.show_run.as_ref().unwrap(), 0, 5000);
        g.apply(&mut n, 0);
        let r = n.edit.show_run.as_ref().unwrap();
        assert_ne!(r.segments[3].occurrence, r.segments[0].occurrence);
        assert_eq!(r.segments[3].duration, r.segments[0].duration);
        assert_eq!(r.segments[3].cues, r.segments[0].cues);
    }
}
