//! Sparse, absolute segment snapshots. A seek resolves once, without replaying
//! intermediate changes. Only the local Program operator may write a cue.
use super::*;
use producer_production_contract::{Action, Authority, Segment, Show, Value};
use std::collections::BTreeMap;

pub type Lane = BTreeMap<u64, Cue>;
pub type Lanes = BTreeMap<String, BTreeMap<String, Lane>>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cue {
    pub layout: SetLayoutPair,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera: Option<model::SetCamera>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage_look: Option<model::StageLook>,
    pub fields: BTreeMap<String, Value>,
    pub visible: crate::global_cues::Visibility,
    #[serde(default)]
    framing: BTreeMap<String, BTreeMap<String, u16>>,
    #[serde(default)]
    hosts: model::MfmFraming,
    stage: Option<crate::render_graph::resonance::Controls>,
    zoom: [f32; 2],
    pan: [f32; 2],
}

/// Visibility is sampled alongside the frame, before the two canvases branch.
/// A manual toggle survives until the next boundary. A seek gets a fresh cursor.
#[derive(Default)]
pub(super) struct OverlayTrack {
    entries: BTreeMap<u64, crate::global_cues::Visibility>,
    pub(super) cameras: set_camera::CameraTrack,
    last: Option<u64>,
    sample_clock: bool,
}

impl OverlayTrack {
    pub(super) fn new(p: &RoomProject) -> Self {
        let Some((id, part)) = &p.playing_segment else {
            return Self::default();
        };
        let Some(cues) = lane(p, id, part) else {
            return Self::default();
        };
        let Some(set) = p.production.sets.get(&p.scene) else {
            return Self::default();
        };
        let mut track = Self::default();
        for (&t, cue) in cues {
            track.cameras.insert_ms(t, cue);
            let mut visible = cue.visible.clone();
            visible.retain(|key, _| crate::global_cues::declares(set, key));
            track.entries.insert(t, visible);
        }
        track
    }

    pub(super) fn from_run(run: &program_run::ProgramRun) -> Self {
        let mut cameras = set_camera::CameraTrack::default();
        for (&at, cue) in run.schedule() {
            cameras.insert(at, cue);
        }
        Self {
            cameras,
            sample_clock: true,
            entries: run
                .schedule()
                .iter()
                .map(|(&at, cue)| (at, cue.visible.clone()))
                .collect(),
            last: None,
        }
    }

    pub(super) fn replace(&mut self, mut updated: Self) {
        // Editing a future cue must not undo a manual override at the playhead.
        if let Some(t) = self.last {
            if self.entries.get(&t) == updated.entries.get(&t) {
                updated.last = Some(t);
                updated.cameras.manual = self.cameras.manual;
                updated.cameras.manual_stage = self.cameras.manual_stage;
            }
        }
        *self = updated;
    }

    pub(super) fn sample(
        &mut self,
        position: Time,
        scene: &str,
        out: &mut crate::global_cues::BySet,
    ) {
        let now = if self.sample_clock {
            program_run::cue_tick(position.as_f64())
        } else {
            (i128::from(position.ticks().max(0)) * 1000 / i128::from(position.rate()))
                .min(i128::from(u64::MAX)) as u64
        };
        let Some((&t, values)) = self.entries.range(..=now).next_back() else {
            return;
        };
        if self.last == Some(t) {
            return;
        }
        self.last = Some(t);
        self.cameras.manual = false;
        self.cameras.manual_stage = false;
        if !values.is_empty() {
            out.entry(scene.to_owned())
                .or_default()
                .extend(values.clone());
        }
    }
}

pub fn lane<'a>(project: &'a RoomProject, show: &str, part: &str) -> Option<&'a Lane> {
    project.show_cues.get(show)?.get(part)
}

pub(super) fn at(project: &RoomProject, ms: u64) -> Option<(u64, Cue)> {
    let (show, part) = project.playing_segment.as_ref()?;
    lane(project, show, part)?
        .range(..=ms)
        .next_back()
        .map(|(t, c)| (*t, c.clone()))
}

pub(super) fn create(p: &mut RoomProject, set: &str, layout: &SetLayoutPair) -> Result<()> {
    anyhow::ensure!(
        p.production
            .sets
            .get(set)
            .is_some_and(|s| layout.exists_in(s)),
        "Choose a valid layout"
    );
    let id = (1..)
        .map(|i| format!("program-{i}"))
        .find(|id| !p.production.shows.contains_key(id))
        .unwrap();
    p.production.shows.insert(
        id.clone(),
        Show {
            set: set.into(),
            authority: Authority::Local,
            segments: vec![Segment {
                id: "main".into(),
                title: "Program".into(),
                landscape: layout.landscape.clone(),
                vertical: layout.vertical.clone(),
                sequence: Some("main".into()),
                layout_changes: vec![],
            }],
        },
    );
    p.imported_show_entries.insert(set.into(), id);
    p.compile()?;
    Ok(())
}

pub(super) fn edit(
    s: &Snapshot,
    h: &Handle,
    show: &str,
    part: &str,
    ms: u64,
    remove: bool,
    from: Option<u64>,
) -> Result<RoomProject> {
    let p = &s.project;
    anyhow::ensure!(
        s.program_run.is_none(),
        "Leave the active timeline run before editing source cues"
    );
    anyhow::ensure!(
        s.program_kind == "show" && p.playing_segment.as_ref() == Some(&(show.into(), part.into())),
        "Show changed"
    );
    let segment = p.active_segment()?.context("Missing segment")?;
    let duration = p
        .segment_duration(show, segment)
        .context("Enable segment timing first")?;
    anyhow::ensure!(
        remove || (ms as f64) < duration * 1000.,
        "Cue must precede the segment end"
    );
    let mut next = p.clone();
    let cues = next
        .show_cues
        .entry(show.into())
        .or_default()
        .entry(part.into())
        .or_default();
    if let Some(old) = from {
        anyhow::ensure!(
            !s.program_playing && old > 0 && ms > 0 && !cues.contains_key(&ms),
            "Pause and choose an unused time after the opening"
        );
        let cue = cues.remove(&old).context("Cue no longer exists")?;
        cues.insert(ms, cue);
        return Ok(next);
    }
    if remove {
        anyhow::ensure!(
            ms != 0 || cues.len() == 1,
            "Replace the opening cue or remove later cues first"
        );
        cues.remove(&ms);
        return Ok(next);
    }
    anyhow::ensure!(
        ms == 0 || cues.contains_key(&0),
        "Save the opening cue at zero first"
    );
    cues.insert(ms, capture(s, h)?);
    Ok(next)
}

pub(super) fn capture(s: &Snapshot, h: &Handle) -> Result<Cue> {
    let p = &s.project;
    let set = &p.production.sets[&p.scene];
    let fields = set
        .controller
        .fields
        .iter()
        .map(|(id, f)| {
            let value = p
                .controller_values
                .get(&p.scene)
                .and_then(|v| v.get(id))
                .filter(|v| f.input.accepts(v))
                .cloned()
                .unwrap_or_else(|| f.input.default_value());
            (id.clone(), value)
        })
        .collect();
    let visible = set
        .controls
        .iter()
        .filter_map(|control| {
            let [Action::EmitCue { cue }] = set.actions.get(&control.action)?.as_slice() else {
                return None;
            };
            if !crate::global_cues::declares(set, cue) {
                return None;
            }
            let default = crate::global_cues::default_visibility(set, cue)?;
            Some((
                cue.clone(),
                s.global_cues
                    .get(&p.scene)
                    .and_then(|v| v.get(cue))
                    .copied()
                    .unwrap_or(default),
            ))
        })
        .collect();
    let layout = s.program_layout.clone().context("Missing Program layout")?;
    Ok(Cue {
        stage_look: s.stage_look(&p.scene, &layout),
        camera: p
            .set_camera_override(&p.scene, &layout)
            .and_then(|_| s.set_camera(&p.scene, &layout)),
        layout,
        fields,
        visible,
        framing: p.camera_framing.get(&p.scene).cloned().unwrap_or_default(),
        hosts: if p.scene == "my-first-million" {
            p.mfm_framing.clone()
        } else {
            Default::default()
        },
        stage: crate::authored_set::motion::resonance(p)?,
        zoom: [&h.host_zoom, &h.screen_zoom].map(|v| f32::from_bits(v.load(Ordering::Relaxed))),
        pan: h.screen_pan(),
    })
}

impl Cue {
    /// Camera motion and continuous lighting are sampled by CameraTrack on
    /// both render paths. Dropping an override must still rebuild the layout
    /// so the fallback comes from the set instead of a previous shot.
    pub(super) fn same_prepared_shot(&self, before: &Self) -> bool {
        self.layout == before.layout
            && self.camera.is_some() == before.camera.is_some()
            && self.stage_look.is_some() == before.stage_look.is_some()
            && self.fields == before.fields
            && self.visible == before.visible
            && self.framing == before.framing
            && self.hosts == before.hosts
            && self.stage == before.stage
            && self.zoom == before.zoom
            && self.pan == before.pan
    }

    pub(super) fn authorized(&self, set: &producer_production_contract::Set) -> bool {
        self.layout.exists_in(set)
            && self
                .stage_look
                .is_none_or(|v| model::valid_stage_look(v) && self.layout.supports_stage_look(set))
            && self
                .camera
                .is_none_or(|pose| pose.valid() && self.layout.supports_set_camera(set))
            && self.fields.iter().all(|(id, value)| {
                set.controller
                    .fields
                    .get(id)
                    .is_some_and(|field| field.input.accepts(value))
            })
            && self
                .visible
                .keys()
                .all(|id| crate::global_cues::declares(set, id))
    }

    pub(crate) fn framing_changed(&self, before: &Self) -> bool {
        self.framing != before.framing
            || self.camera != before.camera
            || self.hosts != before.hosts
            || self.zoom != before.zoom
            || self.pan != before.pan
    }

    pub(crate) fn stage_changed(&self, before: &Self) -> bool {
        self.stage != before.stage || self.stage_look != before.stage_look
    }

    pub(crate) fn apply(&self, p: &mut RoomProject) -> Result<()> {
        let set = &p.production.sets[&p.scene];
        anyhow::ensure!(self.layout.exists_in(set), "A scheduled layout is missing");
        anyhow::ensure!(
            self.stage_look
                .is_none_or(|v| model::valid_stage_look(v) && self.layout.supports_stage_look(set)),
            "A scheduled stage look is unavailable"
        );
        anyhow::ensure!(
            self.camera
                .is_none_or(|pose| pose.valid() && self.layout.supports_set_camera(set)),
            "A scheduled 3D camera is unavailable"
        );
        p.shot_override = Some(self.layout.clone());
        let values = p.controller_values.entry(p.scene.clone()).or_default();
        for (id, value) in &self.fields {
            if set
                .controller
                .fields
                .get(id)
                .is_some_and(|f| f.input.accepts(value))
            {
                values.insert(id.clone(), value.clone());
            }
        }
        p.restore_set_camera(&p.scene.clone(), &self.layout, self.camera);
        p.restore_stage_look(&p.scene.clone(), &self.layout, self.stage_look);
        p.camera_framing
            .insert(p.scene.clone(), self.framing.clone());
        if p.scene == "my-first-million" {
            p.mfm_framing.clone_from(&self.hosts)
        }
        if let Some(stage) = self.stage {
            crate::authored_set::motion::restore_stage(p, stage)?;
        }
        Ok(())
    }

    pub(super) fn controls(
        &self,
        p: &RoomProject,
        visible: &mut crate::global_cues::BySet,
        h: &Handle,
    ) {
        for (v, zoom) in [&h.host_zoom, &h.screen_zoom].into_iter().zip(self.zoom) {
            v.store(zoom.clamp(1., 3.).to_bits(), Ordering::Relaxed);
        }
        h.set_screen_pan(self.pan.map(|v| v.clamp(-2., 2.)));
        *h.camera_framing.write().unwrap() = Arc::new(p.camera_framing.clone());
        *h.framing.write().unwrap() = Arc::new(p.mfm_framing.clone());
        let current = visible.entry(p.scene.clone()).or_default();
        for (cue, &on) in &self.visible {
            if current.get(cue) == Some(&on)
                || !crate::global_cues::declares(&p.production.sets[&p.scene], cue)
            {
                continue;
            }
            // The renderer already sampled this value. Only mirror it for the desk.
            current.insert(cue.clone(), on);
        }
    }
}

pub(super) fn advance(
    s: &mut Snapshot,
    h: &Handle,
    render: &Renderer,
    cache: &mut crate::visuals::VisualCache,
    last: &mut Option<u64>,
) -> Result<()> {
    if s.program_kind != "show" || !s.program_playing {
        return Ok(());
    }
    let Some((show, part)) = s.project.playing_segment.as_ref() else {
        return Ok(());
    };
    let Some(position) = render
        .stats
        .try_lock()
        .ok()
        .filter(|v| v.clock_revision == s.program_revision && v.playing)
        .map(|v| v.position)
    else {
        return Ok(());
    };
    let active = if let Some(run) = &s.program_run {
        run.at(position)
    } else {
        lane(&s.project, show, part).and_then(|cues| {
            cues.range(..=((position * 1000.).floor() as u64))
                .next_back()
                .map(|(&t, cue)| (t, cue))
        })
    };
    let Some((t, cue)) = active else {
        return Ok(());
    };
    if *last == Some(t) {
        return Ok(());
    }
    // The paired renderer already has the entire sampled shot track. A
    // camera key alone must not allocate a new scene, recompile its plan or
    // increment the transport revision. Keep the controller's pose in sync.
    let previous = last.and_then(|at| match &s.program_run {
        Some(run) => run.schedule().get(&at).map(AsRef::as_ref),
        None => lane(&s.project, show, part)?.get(&at),
    });
    if cue.camera.is_some()
        && s.program_layout.as_ref() == Some(&cue.layout)
        && cue.fields.is_empty()
        && cue.framing.is_empty()
        && cue.stage.is_none()
        && s.project.scene != "my-first-million"
        && s.project.camera_framing.get(&s.project.scene).is_none_or(BTreeMap::is_empty)
        && previous.is_some_and(|old| cue.same_prepared_shot(old))
        && s.project.production.sets.get(&s.project.scene).is_some_and(|set| cue.authorized(set))
    {
        let scene = s.project.scene.clone();
        let (layout, camera, look) = (cue.layout.clone(), cue.camera, cue.stage_look);
        cue.controls(&s.project, &mut s.global_cues, h);
        s.project.restore_set_camera(&scene, &layout, camera);
        s.project.restore_stage_look(&scene, &layout, look);
        s.program_position = position;
        *last = Some(t);
        return Ok(());
    }
    let mut next = s.project.clone();
    cue.apply(&mut next)?;
    let live = next.live_set()?;
    let plan = live.compile()?;
    let visuals = cache.prepare(&live, &plan)?;
    let revision = s.program_revision + 1;
    render.request(RenderOp::Layout {
        editorial: None,
        project: Arc::new(live),
        plan,
        visuals,
        revision,
    })?;
    s.program_revision = revision;
    s.program_position = position;
    cue.controls(&next, &mut s.global_cues, h);
    s.program_layout = Some(cue.layout.clone());
    s.project = next;
    *last = Some(t);
    Ok(())
}

// A timed rundown has a deterministic total even after direct navigation.
// Keep operator elapsed time when the path includes an open-ended live hold.
pub(super) fn sync_clock(s: &mut Snapshot) {
    if s.program_kind == "show" {
        if let Some(link) = &s.program_run {
            s.segment_elapsed = s.program_position.clamp(0., link.seconds(link.index));
            s.show_elapsed = link.start() as f64 / f64::from(link.fps) + s.segment_elapsed;
            return;
        }
    }
    if s.program_kind != "show" {
        return;
    }
    let Some((id, part)) = s.project.playing_segment.as_ref() else {
        return;
    };
    let Some(show) = s.project.production.shows.get(id) else {
        return;
    };
    let mut base = 0.;
    for segment in &show.segments {
        let Some(duration) = s.project.segment_duration(id, segment) else {
            return;
        };
        if &segment.id == part {
            s.segment_elapsed = s.program_position.clamp(0., duration);
            s.show_elapsed = base + s.segment_elapsed;
            return;
        }
        base += duration;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_clock_driven_keys_can_reuse_a_prepared_shot() -> Result<()> {
        let mut cue: Cue = serde_json::from_value(serde_json::json!({
            "layout":SetLayoutPair::default(),"fields":{},"visible":{},
            "zoom":[1,1],"pan":[0,0],"camera":model::SetCamera::WGSL_HOME
        }))?;
        let before = cue.clone();
        cue.camera.as_mut().unwrap().eye[0] += 1.;
        assert!(cue.same_prepared_shot(&before));
        cue.visible.insert("logo".into(), true);
        assert!(!cue.same_prepared_shot(&before));
        cue.visible.clear();
        cue.pan = [0.2, 0.];
        assert!(!cue.same_prepared_shot(&before));
        cue.pan = [0., 0.];
        cue.camera = None;
        assert!(!cue.same_prepared_shot(&before));
        Ok(())
    }

    #[test]
    fn show_lane_frame_boundaries_hold_and_rewind() -> Result<()> {
        let mut track = OverlayTrack::default();
        for (ms, visible) in [(0, false), (2000, true), (4500, false), (178000, true)] {
            track
                .entries
                .insert(ms, BTreeMap::from([("crown".to_owned(), visible)]));
        }
        let mut out = crate::global_cues::BySet::new();
        for frame in 0..5400 {
            track.sample(Time::new(frame, 30)?, "set", &mut out);
            assert_eq!(
                out["set"]["crown"],
                (60..135).contains(&frame) || frame >= 5340,
                "frame {frame}"
            );
        }
        for (ticks, expected) in [
            (95999, false),
            (96000, true),
            (215999, true),
            (216000, false),
            (0, false),
        ] {
            track.sample(Time::new(ticks, 48000)?, "set", &mut out);
            assert_eq!(out["set"]["crown"], expected);
        }
        out.get_mut("set").unwrap().insert("crown".into(), true);
        track.sample(Time::ZERO, "set", &mut out);
        assert!(
            out["set"]["crown"],
            "a paused frame must respect a manual change"
        );
        Ok(())
    }

    #[test]
    fn show_lane_retimed_program_matches_graph_and_pins_source_snapshots() -> Result<()> {
        use producer_production_contract::{
            editorial::{Edit, ShowRun},
            Control, ControlScope,
        };
        use producer_production_core::timeline_graph::{samples, TimelineGraph};
        let dir = tempfile::tempdir()?;
        let (h, _rx, _plan) = initial_room(dir.path())?;
        let mut s = h.snapshot();
        let (show, part) = ("native-show", "teaching");
        s.project.enter_segment(show, part)?;
        s.program_kind = "show".into();
        s.program_layout = s.project.show_layout_at(0.);
        s.project = edit(&s, &h, show, part, 0, false, None)?;
        h.set_screen_pan([0.25, 0.]);
        s.project = edit(&s, &h, show, part, 500, false, None)?;
        let set = s.project.production.sets.get_mut("studio").unwrap();
        set.controls.push(Control {
            id: "bug".into(),
            label: "Bug".into(),
            action: "badge".into(),
            scope: ControlScope::EntireSet,
            compact: false,
            equal_width: false,
            primary: false,
        });
        set.actions
            .insert("badge".into(), vec![Action::EmitCue { cue: "bug".into() }]);
        let source = s
            .project
            .show_cues
            .get_mut(show)
            .unwrap()
            .get_mut(part)
            .unwrap();
        for (&ms, cue) in source.iter_mut() {
            cue.visible.insert("bug".into(), ms != 0);
        }
        let segments = [7, 29]
            .map(|frame| {
                let mut block =
                    crate::nle::show_run::block(&s.project, show, part, 30, Some(2)).unwrap();
                assert_eq!(block.cues.remove(&15), Some(500));
                block.cues.insert(frame, 500);
                block
            })
            .to_vec();
        let run = ShowRun {
            show: show.into(),
            set: "studio".into(),
            segments,
        };
        let edit_doc = Arc::new(Edit {
            show_run: Some(run.clone()),
            ..Edit::default()
        });
        let graph = TimelineGraph::compile(&edit_doc, None);
        let candidate = program_run::ProgramRun {
            tab: "show".into(),
            run: Arc::new(run),
            fps: 30,
            index: 0,
            schedules: None,
        };
        let mut link = candidate.pin(&s.project)?;
        for (index, frame) in [7, 29].into_iter().enumerate() {
            link.index = index;
            let edge = samples(frame, 30);
            let mut overlay = OverlayTrack::from_run(&link);
            let mut out = crate::global_cues::BySet::new();
            for tick in [0, edge - 1, edge, edge + 1, 0] {
                let t = Time::new(tick as i64, 48000)?;
                let (_, cue) = link.at(t.as_f64()).unwrap();
                let shot = graph
                    .shot(link.start() + graph.frame_from_seconds(t.as_f64()))
                    .unwrap();
                assert_eq!(shot.cue_ms, Some(if tick >= edge { 500 } else { 0 }));
                assert_eq!(cue, &s.project.show_cues[show][part][&shot.cue_ms.unwrap()]);
                overlay.sample(t, "studio", &mut out);
                assert_eq!(out["studio"]["bug"], tick >= edge);
            }
        }
        assert_eq!(at(&s.project, 499).unwrap().0, 0);
        s.program_run = Some(link.clone());
        assert!(edit(&s, &h, show, part, 500, true, None).is_err());
        let mut bad = candidate.clone();
        Arc::make_mut(&mut bad.run).segments[0].cues.remove(&7);
        assert!(bad.pin(&s.project).is_err());
        let source = s
            .project
            .show_cues
            .get_mut(show)
            .unwrap()
            .get_mut(part)
            .unwrap();
        source.get_mut(&500).unwrap().pan = [0., 0.];
        assert!(link.pin(&s.project).is_err());
        assert_eq!(link.at(1.).unwrap().1.pan, [0.25, 0.]);
        s.project
            .production
            .sets
            .get_mut("studio")
            .unwrap()
            .actions
            .remove("badge");
        assert!(candidate.pin(&s.project).is_err());
        Ok(())
    }

    #[test]
    fn show_lane_seek_rewind_delete_and_reopen() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let (h, _rx, _plan) = initial_room(dir.path())?;
        let mut s = h.snapshot();
        let (show, part) = ("native-show", "teaching");
        s.project.enter_segment(show, part)?;
        s.program_kind = "show".into();
        s.program_position = 0.75;
        sync_clock(&mut s);
        assert_eq!((s.segment_elapsed, s.show_elapsed), (0.75, 0.75));
        let opening = s.project.show_layout_at(0.).unwrap();
        s.program_layout = Some(opening.clone());
        assert!(edit(&s, &h, show, part, 500, false, None).is_err());
        s.project = edit(&s, &h, show, part, 0, false, None)?;
        h.set_screen_pan([0.5, -0.25]);
        s.project = edit(&s, &h, show, part, 500, false, None)?;
        assert_eq!(at(&s.project, 499).unwrap().0, 0);
        assert_eq!(at(&s.project, 500).unwrap().1.pan, [0.5, -0.25]);
        assert_eq!(at(&s.project, 0).unwrap().0, 0);
        assert!(edit(&s, &h, show, part, 0, true, None).is_err());
        s.program_playing = false;
        let moved = edit(&s, &h, show, part, 750, false, Some(500))?;
        assert_eq!(at(&moved, 749).unwrap().0, 0);
        assert_eq!(at(&moved, 750).unwrap().1.pan, [0.5, -0.25]);
        persist(dir.path(), &s.project)?;
        let mut saved: RoomProject =
            serde_json::from_slice(&fs::read(dir.path().join("room.json"))?)?;
        assert!(at(&saved, 700).is_none());
        saved.enter_segment(show, part)?;
        let (time, cue) = at(&saved, 700).unwrap();
        assert_eq!(time, 500);
        cue.apply(&mut saved)?;
        assert_eq!(saved.show_layout_at(0.7), Some(opening));
        saved.live_set()?.compile()?;
        s.project = edit(&s, &h, show, part, 500, true, None)?;
        assert_eq!(at(&s.project, 700).unwrap().0, 0);
        Ok(())
    }

    #[test]
    fn show_lane_create_uses_main_media_sequence() -> Result<()> {
        let mut room = RoomProject::demo();
        let layout = room.default_set_selection("studio");
        create(&mut room, "studio", &layout)?;
        let (id, part) = room.entry_show_for_set("studio").unwrap();
        assert_eq!(part.sequence.as_deref(), Some("main"));
        assert_eq!(
            room.segment_duration(id, part),
            Some(room.production.sequences["main"].duration.as_f64())
        );
        Ok(())
    }
}
