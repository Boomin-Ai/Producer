//! Only a local operator can record a Set viewpoint. Existing marks own
//! their original source times, including after a timeline retime.
use super::*;
use producer_production_contract::{
    editorial::{Edit, ShowRun},
    Authority,
};

#[derive(Clone, Debug)]
pub(crate) struct CameraCue {
    pub ms: u64,
    pub opening: bool,
    pub update: bool,
    source_ms: u64,
    show: String,
    segment: String,
    layout: SetLayoutPair,
    revision: u64,
    program_revision: u64,
    // Keep a reference to the selected tab for the asynchronous acknowledgement.
    timeline: Option<(String, Arc<Edit>, u64)>,
}

impl Snapshot {
    pub(crate) fn camera_cue(&self, n: &crate::nle::Session) -> Result<CameraCue> {
        let p = &self.project;
        let (show, part) = p.playing_segment.as_ref().context("Select a Show first.")?;
        let layout = self
            .program_layout
            .as_ref()
            .context("Choose a live layout.")?;
        anyhow::ensure!(
            self.program_kind == "show"
                && (self.can_move_set_camera(&p.scene, layout)
                    || self.can_move_stage_look(&p.scene, layout)),
            "Take the Show to Program first."
        );
        anyhow::ensure!(!self.program_playing && !n.playing, "Pause to save a cue.");
        anyhow::ensure!(
            p.production
                .shows
                .get(show)
                .is_some_and(|s| s.authority == Authority::Local),
            "Use a local Show to save cues."
        );
        let duration = p
            .active_segment()?
            .and_then(|seg| p.segment_duration(show, seg))
            .context("Enable timing for this segment.")?;
        let lane = show_lane::lane(p, show, part);
        let run = n
            .edit
            .show_run
            .as_ref()
            .filter(|r| &r.show == show && r.set == p.scene);
        if let Some(link) = &self.program_run {
            anyhow::ensure!(
                link.tab == n.timeline_id()
                    && link.fps == n.edit.fps
                    && Some(link.run.as_ref()) == run,
                "Open the Show timeline on Program."
            );
        }
        let mut ms = (self.program_position * 1000.).round() as u64;
        let mut source_ms = ms;
        let mut timeline = None;
        if let Some(run) = run {
            anyhow::ensure!(!n.reviewing_run(), "Open an editable Show timeline.");
            let fps = u64::from(n.edit.fps.max(1));
            let (block, frame) = if n.visible {
                let (i, frame) = run.at(n.position).context("Move inside a Show segment.")?;
                (&run.segments[i], frame)
            } else {
                let block = self
                    .program_run
                    .as_ref()
                    .and_then(|r| run.segments.get(r.index))
                    .or_else(|| run.segments.iter().find(|b| &b.segment == part))
                    .context("Open this segment in the timeline.")?;
                (block, (self.program_position * fps as f64).round() as u64)
            };
            anyhow::ensure!(
                &block.segment == part && frame < block.duration,
                "Select the current Show segment."
            );
            ms = (frame * 1000 + fps / 2) / fps;
            if let Some(&source) = block.cues.get(&frame) {
                source_ms = source;
                anyhow::ensure!(
                    lane.is_some_and(|l| l.contains_key(&source)),
                    "Reset this segment to refresh its cues."
                );
            } else {
                source_ms = ms;
                anyhow::ensure!(
                    !lane.is_some_and(|l| l.contains_key(&source_ms)),
                    "Select the retimed cue marker."
                );
            }
            timeline = Some((n.timeline_id().into(), n.edit.clone(), frame));
        } else {
            anyhow::ensure!(
                !n.visible || n.edit.show_run.is_none(),
                "Open this Show timeline."
            );
        }
        anyhow::ensure!(
            (source_ms as f64) < duration * 1000.,
            "Move before the end of this segment."
        );
        anyhow::ensure!(
            source_ms == 0 || lane.is_some_and(|l| l.contains_key(&0)),
            "Set the first cue at 0:00."
        );
        let existing = lane.and_then(|l| l.get(&source_ms));
        anyhow::ensure!(
            existing.is_none_or(|c| &c.layout == layout),
            "Select the layout used by this cue."
        );
        Ok(CameraCue {
            ms,
            opening: ms == 0,
            update: existing.is_some(),
            source_ms,
            show: show.clone(),
            segment: part.clone(),
            layout: layout.clone(),
            revision: self.revision,
            program_revision: self.program_revision,
            timeline,
        })
    }
}

impl CameraCue {
    // A segment is reusable. Add the new source reference to each untrimmed
    // occurrence while keeping its own other cue times and identity intact.
    fn revised_run(&self) -> Result<Option<ShowRun>> {
        let Some((_, edit, frame)) = &self.timeline else {
            return Ok(None);
        };
        let mut run = edit.show_run.clone().context("Missing Show timeline")?;
        if !self.update {
            for block in &mut run.segments {
                if block.segment == self.segment && *frame < block.duration {
                    anyhow::ensure!(
                        block.cues.insert(*frame, self.source_ms).is_none(),
                        "Another occurrence has a cue here. Choose a free frame."
                    );
                }
            }
            run.identify();
        }
        Ok(Some(run))
    }

    pub(crate) fn apply_timeline(&self, n: &mut crate::nle::Session) -> Result<()> {
        if self.update {
            return Ok(());
        }
        let Some((tab, edit, _)) = &self.timeline else {
            return Ok(());
        };
        anyhow::ensure!(
            n.timeline_id() == tab
                && n.edit.fps == edit.fps
                && n.edit.show_run == edit.show_run
                && !n.reviewing_run(),
            "Camera saved. Reset the original segment to refresh its cues."
        );
        let run = self.revised_run()?.context("Missing Show timeline")?;
        n.edit_run(|target| target.clone_from(&run));
        anyhow::ensure!(
            n.edit.show_run.as_ref() == Some(&run),
            "Camera saved. Reset the segment to refresh its cues."
        );
        Ok(())
    }

    fn prepare(
        &self,
        s: &Snapshot,
        h: &Handle,
    ) -> Result<(RoomProject, Option<program_run::ProgramRun>)> {
        let p = &s.project;
        anyhow::ensure!(
            self.revision == s.revision
                && self.program_revision == s.program_revision
                && !s.program_playing
                && s.program_kind == "show"
                && (s.can_move_set_camera(&p.scene, &self.layout)
                    || s.can_move_stage_look(&p.scene, &self.layout))
                && p.playing_segment.as_ref() == Some(&(self.show.clone(), self.segment.clone())),
            "Show changed. Choose the cue again."
        );
        let pose = s.set_camera(&p.scene, &self.layout);
        let look = s.stage_look(&p.scene, &self.layout);
        let mut next = p.clone();
        let lane = next
            .show_cues
            .entry(self.show.clone())
            .or_default()
            .entry(self.segment.clone())
            .or_default();
        anyhow::ensure!(
            lane.contains_key(&self.source_ms) == self.update,
            "The selected cue changed."
        );
        // Only an opening needs a fresh snapshot. A new camera mark between
        // cues carries forward its predecessor's overlays, fields and framing.
        let mut cue = match lane.range(..=self.source_ms).next_back() {
            Some((_, previous)) => previous.clone(),
            None => show_lane::capture(s, h)?,
        };
        cue.layout = self.layout.clone();
        cue.camera = pose;
        cue.stage_look = look;
        anyhow::ensure!(
            cue.authorized(&p.production.sets[&p.scene]),
            "This layout or its controls changed."
        );
        lane.insert(self.source_ms, cue);
        let revised = self.revised_run()?;
        if let (Some((_, edit, _)), Some(run)) = (&self.timeline, &revised) {
            if !self.update {
                edit.arrange_show(run.clone()).map_err(anyhow::Error::msg)?;
            }
        }
        let pinned = if let Some(link) = &s.program_run {
            let run = revised.context("Open the Show timeline on Program.")?;
            Some(
                program_run::ProgramRun {
                    run: Arc::new(run),
                    schedules: None,
                    ..link.clone()
                }
                .pin(&next)?,
            )
        } else {
            None
        };
        Ok((next, pinned))
    }

    pub(super) fn commit(
        &self,
        s: &mut Snapshot,
        h: &Handle,
        root: &Path,
        render: &Renderer,
    ) -> Result<Option<u64>> {
        let (next, pinned) = self.prepare(s, h)?;
        let (track, last) = if let Some(link) = &pinned {
            (
                show_lane::OverlayTrack::from_run(link),
                link.at(s.program_position).map(|(t, _)| t),
            )
        } else {
            (
                show_lane::OverlayTrack::new(&next),
                show_lane::at(&next, (s.program_position * 1000.).floor() as u64).map(|(t, _)| t),
            )
        };
        if next.show_cues != s.project.show_cues {
            anyhow::ensure!(
                serde_json::to_vec_pretty(&next)?.len() < 8 * 1024 * 1024,
                "Room is full"
            );
            persist(root, &next)?;
            if let Err(error) = render.request(RenderOp::CueTrack(track)) {
                persist(root, &s.project)?;
                return Err(error);
            }
            s.project = next;
            s.program_run = pinned;
            s.revision += 1;
        }
        Ok(last)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::SetCamera;

    #[test]
    fn set_camera_cue_add_update_and_retime_on_paused_program_run() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let (h, _rx, _plan) = initial_room(dir.path())?;
        let mut s = h.snapshot();
        let (show, part, set) = ("native-show", "teaching", "studio");
        let pair = SetLayoutPair::default();
        let world = s.project.production.sets.get_mut(set).unwrap();
        world.graphs.insert(
            "world".into(),
            serde_json::from_value(serde_json::json!({
                "profile":"producer.render/1",
                "passes":[{"kind":"fragment","id":"room","shader":"return frame.cameraEye + frame.stageLook;"}]
            }))?,
        );
        for id in pair.ids() {
            world.output_graphs.insert(id.into(), "world".into());
        }
        s.project.enter_segment(show, part)?;
        s.program_kind = "show".into();
        s.program_playing = false;
        s.program_layout = Some(pair.clone());
        s.program_segment = s.project.playing_segment.clone();
        let mut n = crate::nle::Session::default();
        assert!(n.follow_show(&s.project, true));
        n.visible = true;
        n.edit_run(|r| {
            let repeat = r.segments[0].clone();
            r.segments.push(repeat);
        });
        let fps = u64::from(n.edit.fps);
        s.program_run = Some(n.program_candidate(&s, show).unwrap().pin(&s.project)?);
        n.position = fps;
        assert!(s.camera_cue(&n).is_err(), "opening is required");
        n.position = 0;
        let first = s.camera_cue(&n)?;
        assert!(first.opening && !first.update);
        (s.project, s.program_run) = first.prepare(&s, &h)?;
        first.apply_timeline(&mut n)?;
        let close = SetCamera {
            fov: 30.,
            ..SetCamera::WGSL_HOME
        };
        n.position = fps * 2;
        s.project.restore_set_camera(set, &pair, Some(close));
        s.project
            .restore_stage_look(set, &pair, Some([2., 1., 1., 3.]));
        let addition = s.camera_cue(&n)?;
        assert_eq!(addition.ms, 2000);
        assert!(!addition.update);
        s.program_playing = true;
        assert!(addition.prepare(&s, &h).is_err());
        s.program_playing = false;
        (s.project, s.program_run) = addition.prepare(&s, &h)?;
        addition.apply_timeline(&mut n)?;
        let pinned = s.program_run.as_ref().unwrap();
        assert_eq!(n.edit.show_run.as_ref(), Some(pinned.run.as_ref()));
        assert!(pinned.compatible(&s.project));
        let track = show_lane::OverlayTrack::from_run(pinned);
        assert_eq!(
            track.cameras.stage_look(&pair, 1.),
            Some([1.5, 0.5, 0.5, 0.])
        );
        for block in &pinned.run.segments {
            assert_eq!(block.cues.get(&(2 * fps)), Some(&2000));
        }
        n.edit_run(|run| {
            let times = &mut run.segments[0].cues;
            times.remove(&(fps * 2));
            times.insert(fps, 2000);
        });
        s.program_run = Some(n.program_candidate(&s, show).unwrap().pin(&s.project)?);
        n.position = fps;
        let update = s.camera_cue(&n)?;
        assert!(update.update && update.ms == 1000 && update.source_ms == 2000);
        let mut expected = s.project.show_cues[show][part][&2000].clone();
        let wide = SetCamera { fov: 55., ..close };
        expected.camera = Some(wide);
        expected.stage_look = Some([0., 0.5, 1., 5.]);
        s.project.restore_set_camera(set, &pair, Some(wide));
        s.project
            .restore_stage_look(set, &pair, expected.stage_look);
        h.set_screen_pan([0.5, 0.5]);
        (s.project, s.program_run) = update.prepare(&s, &h)?;
        update.apply_timeline(&mut n)?;
        let lane = &s.project.show_cues[show][part];
        assert_eq!(lane.len(), 2);
        assert_eq!(lane[&2000], expected);
        assert_eq!(s.program_run.as_ref().unwrap().at(1.).unwrap().1, &expected);
        let track = show_lane::OverlayTrack::from_run(s.program_run.as_ref().unwrap());
        assert_eq!(
            track.cameras.stage_look(&pair, 0.5),
            Some([0.5, 0.25, 0.5, 0.])
        );
        assert_eq!(track.cameras.stage_look(&pair, 1.), expected.stage_look);
        assert!(s.program_run.as_ref().unwrap().compatible(&s.project));
        Ok(())
    }
}
