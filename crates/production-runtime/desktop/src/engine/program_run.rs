//! A Set Controls start freezes the chosen editorial order for Program.
//! The renderer remains the only clock. Nothing here starts a broadcast.
use super::*;
use producer_production_contract::{editorial::ShowRun, Authority};
use producer_production_core::timeline_graph::{samples, SAMPLE_RATE};
use std::collections::BTreeMap;

// Occurrences reference immutable local cues. The timeline may change when
// they fire but cannot introduce a new action or a value from an agent.
pub(crate) type Schedule = BTreeMap<u64, Arc<show_lane::Cue>>;

pub(super) fn cue_tick(seconds: f64) -> u64 {
    (seconds * SAMPLE_RATE as f64).round() as u64
}

#[derive(Clone, Debug)]
pub struct ProgramRun {
    pub tab: String,
    pub run: Arc<ShowRun>,
    pub fps: u32,
    pub index: usize,
    pub(crate) schedules: Option<Arc<Vec<Schedule>>>,
}

impl ProgramRun {
    pub fn seconds(&self, index: usize) -> f64 {
        self.run.segments[index].duration as f64 / f64::from(self.fps)
    }

    pub fn start(&self) -> u64 {
        self.run.segments[..self.index]
            .iter()
            .map(|s| s.duration)
            .sum()
    }

    pub fn command(&self, index: usize, paused: bool, restart: bool) -> RoomCommand {
        RoomCommand::RunBlock {
            link: Self {
                index,
                ..self.clone()
            },
            paused,
            restart,
        }
    }

    pub fn compatible(&self, project: &RoomProject) -> bool {
        let Some(show) = project.production.shows.get(&self.run.show) else {
            return false;
        };
        let Some(set) = project.production.sets.get(&show.set) else {
            return false;
        };
        if self.index >= self.run.segments.len()
            || !(1..=240).contains(&self.fps)
            || self.run.set != show.set
            || show.authority != Authority::Local
        {
            return false;
        }
        self.run.segments.iter().enumerate().all(|(i, b)| {
            let Some(part) = show.segments.iter().find(|p| p.id == b.segment) else {
                return false;
            };
            let Some(limit) = project.segment_duration(&self.run.show, part) else {
                return false;
            };
            if b.duration == 0 || self.seconds(i) > limit + 0.5 / f64::from(self.fps) {
                return false;
            }
            let Some(lane) = show_lane::lane(project, &self.run.show, &b.segment) else {
                return b.cues.is_empty();
            };
            // Permit retiming, never invention, duplication or deletion of a live
            // action. Trimming removes source cues beyond the new out point.
            let mut expected = lane
                .keys()
                .copied()
                .take_while(|&ms| {
                    (ms.saturating_mul(u64::from(self.fps)).saturating_add(500)) / 1000 < b.duration
                })
                .collect::<std::collections::BTreeSet<_>>();
            if expected.len() != b.cues.len() || (!lane.is_empty() && b.cues.get(&0) != Some(&0)) {
                return false;
            }
            b.cues.iter().all(|(&frame, &ms)| {
                if frame >= b.duration || !expected.remove(&ms) {
                    return false;
                }
                let cue = &lane[&ms];
                cue.authorized(set)
                    && self.schedules.as_ref().is_none_or(|frozen| {
                        frozen
                            .get(i)
                            .and_then(|row| row.get(&samples(frame, self.fps)))
                            .is_some_and(|saved| saved.as_ref() == cue)
                    })
            })
        })
    }

    pub(super) fn pin(&self, project: &RoomProject) -> Result<Self> {
        anyhow::ensure!(
            self.compatible(project),
            "The show timing or source cues changed. Check the run before taking it."
        );
        let mut pinned = self.clone();
        if pinned.schedules.is_none() {
            // Repeated appearances of the same segment share their snapshots.
            let mut bank = BTreeMap::new();
            let mut rows = Vec::with_capacity(self.run.segments.len());
            for block in &self.run.segments {
                let mut row = Schedule::new();
                for (&frame, &ms) in &block.cues {
                    let cue = bank.entry((block.segment.as_str(), ms)).or_insert_with(|| {
                        Arc::new(project.show_cues[&self.run.show][&block.segment][&ms].clone())
                    });
                    row.insert(samples(frame, self.fps), cue.clone());
                }
                rows.push(row);
            }
            pinned.schedules = Some(Arc::new(rows));
        }
        Ok(pinned)
    }

    pub(super) fn schedule(&self) -> &Schedule {
        &self.schedules.as_ref().expect("admitted Program run")[self.index]
    }

    pub(super) fn at(&self, seconds: f64) -> Option<(u64, &show_lane::Cue)> {
        self.schedule()
            .range(..=cue_tick(seconds))
            .next_back()
            .map(|(&t, c)| (t, c.as_ref()))
    }

    pub(super) fn next_cue_soon(&self, seconds: f64) -> bool {
        let tick = cue_tick(seconds);
        self.schedule()
            .range(tick.saturating_add(1)..)
            .next()
            .is_some_and(|(&at, _)| at - tick < SAMPLE_RATE / 10)
    }

    pub(super) fn next(&self) -> RoomCommand {
        if self.index + 1 < self.run.segments.len() {
            self.command(self.index + 1, false, false)
        } else {
            RoomCommand::ShowPlayback {
                show: self.run.show.clone(),
                segment: self.run.segments[self.index].segment.clone(),
                playing: false,
            }
        }
    }

    fn upcoming_shot(&self, mut snapshot: RoomProject) -> Result<RoomProject> {
        let next = self
            .run
            .segments
            .get(self.index + 1)
            .context("Final block")?;
        snapshot.enter_segment(&self.run.show, &next.segment)?;
        let pinned = self.pin(&snapshot)?;
        if let Some(cue) = pinned.schedules.as_ref().unwrap()[self.index + 1].get(&0) {
            cue.apply(&mut snapshot)?;
        }
        snapshot.live_set()
    }

    /// Prepare only static visual resources. The actual transition still
    /// validates the current document, selects the cue and samples live inputs.
    /// No playback, guest, device, mixer or persistent room state is changed.
    pub(super) fn warm_next(
        &self,
        project: &RoomProject,
        root: &Path,
    ) -> Option<std::thread::JoinHandle<crate::visuals::VisualCache>> {
        self.run.segments.get(self.index + 1)?;
        let run = self.clone();
        let root = root.to_owned();
        let snapshot = project.clone();
        std::thread::Builder::new()
            .name("producer-upcoming-shot".into())
            .spawn(move || {
                let mut cache = crate::visuals::VisualCache::new(&root);
                let prepare = || -> Result<()> {
                    let live = run.upcoming_shot(snapshot)?;
                    let plan = live.compile()?;
                    cache.prepare(&live, &plan)?;
                    Ok(())
                };
                // Any failure is retried with the ordinary error handling on
                // the current revision when the operator actually takes it.
                let _ = prepare();
                cache
            })
            .ok()
    }
}

#[cfg(test)]
#[test]
fn warm_up_respects_run_order_without_changing_the_live_room() -> Result<()> {
    let mut room = RoomProject::demo();
    let show = room.production.shows.get_mut("native-show").unwrap();
    let mut next = show.segments[0].clone();
    next.id = "additional-shot".into();
    show.segments.push(next);
    room.enter_segment("native-show", "additional-shot")?;
    let segments = ["additional-shot", "teaching"]
        .map(|segment| {
            crate::nle::show_run::block(&room, "native-show", segment, 30, Some(5)).unwrap()
        })
        .to_vec();
    let mut link = ProgramRun {
        tab: "run".into(),
        run: Arc::new(ShowRun {
            set: "studio".into(),
            show: "native-show".into(),
            segments,
        }),
        fps: 30,
        index: 0,
        schedules: None,
    };
    let ready = link.upcoming_shot(room.clone())?;
    assert_eq!(ready.active_segment()?.unwrap().id, "teaching");
    assert_eq!(room.active_segment()?.unwrap().id, "additional-shot");
    link.index = 1;
    assert!(link.warm_next(&room, Path::new(".")).is_none());
    Ok(())
}
