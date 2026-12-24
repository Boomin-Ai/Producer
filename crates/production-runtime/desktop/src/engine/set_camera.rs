//! Sample a single Set camera on the picture clock. Program and the private
//! Editor own separate schedules, including retimed timeline occurrences.
use super::*;
use model::{SetCamera, SetCameraAction, StageLook};
use producer_production_contract::{geometry::ShotKey, GraphClock, GraphPass};
use producer_production_core::timeline_graph::SAMPLE_RATE;
use std::{collections::BTreeMap, sync::RwLock};

struct Key {
    layout: SetLayoutPair,
    camera: Option<SetCamera>,
    stage: Option<StageLook>,
}

#[derive(Default)]
pub(super) struct CameraTrack {
    keys: BTreeMap<u64, Key>,
    pub manual: bool,
    pub manual_stage: bool,
}

impl CameraTrack {
    pub fn insert_ms(&mut self, ms: u64, cue: &show_lane::Cue) {
        self.insert(ms.saturating_mul(SAMPLE_RATE / 1000), cue);
    }

    pub fn insert(&mut self, ticks: u64, cue: &show_lane::Cue) {
        self.keys.insert(
            ticks,
            Key {
                layout: cue.layout.clone(),
                camera: cue.camera.filter(|pose| pose.valid()),
                stage: cue.stage_look.filter(|pose| model::valid_stage_look(*pose)),
            },
        );
    }

    fn interval(
        &self,
        layout: &SetLayoutPair,
        seconds: f64,
    ) -> Option<(&Key, Option<(&Key, f32)>)> {
        let now = program_run::cue_tick(seconds);
        let (&start, key) = self.keys.range(..=now).next_back()?;
        if layout != &key.layout {
            return None;
        }
        let next = self
            .keys
            .range(now.saturating_add(1)..)
            .next()
            .filter(|(end, next)| &next.layout == layout && **end > start)
            .map(|(&end, next)| (next, (now - start) as f32 / (end - start) as f32));
        Some((key, next))
    }

    pub fn sample(&self, layout: &SetLayoutPair, seconds: f64) -> Option<SetCamera> {
        if self.manual {
            return None;
        }
        let (key, next) = self.interval(layout, seconds)?;
        let from = key.camera?;
        if let Some((to, u)) = next.and_then(|(key, u)| Some((key.camera?, u))) {
            return Some(crate::visuals::camera_mix(from, to, u));
        }
        Some(from)
    }

    pub fn stage_look(&self, layout: &SetLayoutPair, seconds: f64) -> Option<StageLook> {
        if self.manual_stage {
            return None;
        }
        let (key, next) = self.interval(layout, seconds)?;
        let mut look = key.stage?;
        if let Some((to, u)) = next.and_then(|(key, u)| Some((key.stage?, u))) {
            // The card is an index. Only the three continuous controls fade.
            let mix = u * u * (3. - 2. * u);
            for i in 0..3 {
                look[i] += (to[i] - look[i]) * mix;
            }
        }
        Some(look)
    }
}

impl RoomProject {
    fn control_track(&self) -> Option<CameraTrack> {
        let (show, segment) = self.playing_segment.as_ref()?;
        let mut track = CameraTrack::default();
        for (&ms, cue) in show_lane::lane(self, show, segment)? {
            track.insert_ms(ms, cue);
        }
        Some(track)
    }

    pub fn timed_set_camera(&self, layout: &SetLayoutPair, seconds: f64) -> Option<SetCamera> {
        self.control_track()?.sample(layout, seconds)
    }

    pub fn timed_stage_look(&self, layout: &SetLayoutPair, seconds: f64) -> Option<StageLook> {
        self.control_track()?.stage_look(layout, seconds)
    }
}

#[derive(Default)]
pub(super) struct PreviewClock {
    pub ticks: AtomicU64,
    pub cameras: CameraTrack,
}

pub(super) struct Preview<T = SetCamera>(RwLock<Option<(String, SetLayoutPair, T)>>);

impl<T> Default for Preview<T> {
    fn default() -> Self {
        Self(RwLock::default())
    }
}

impl<T: Copy> Preview<T> {
    fn read(&self, scene: &str, layout: &SetLayoutPair) -> Option<T> {
        let state = self.0.try_read().ok()?;
        let (set, pair, value) = state.as_ref()?;
        (set == scene && pair == layout).then_some(*value)
    }
}

impl Handle {
    pub fn preview_stage_look(&self, set: &str, layout: &SetLayoutPair, look: Option<StageLook>) {
        *self.stage_preview.0.write().unwrap() = look
            .filter(|v| model::valid_stage_look(*v))
            .map(|v| (set.into(), layout.clone(), v));
    }

    pub fn preview_set_camera(&self, set: &str, layout: &SetLayoutPair, camera: Option<SetCamera>) {
        *self.camera_preview.0.write().unwrap() = camera
            .filter(|c| c.valid())
            .map(|camera| (set.into(), layout.clone(), camera));
    }
}

impl Snapshot {
    fn camera_layout_matches(&self, layout: &SetLayoutPair) -> bool {
        self.program_layout
            .as_ref()
            .or(self.project.mounted_layout.as_ref())
            .map_or_else(
                || layout == &SetLayoutPair::default(),
                |current| current == layout,
            )
    }

    fn live_layout(&self, set: &str, layout: &SetLayoutPair) -> bool {
        matches!(self.program_kind.as_str(), "set" | "show")
            && !self.previewing
            && self.project.mounted_set.as_deref() == Some(set)
            && self.camera_layout_matches(layout)
    }

    pub fn can_move_set_camera(&self, set: &str, layout: &SetLayoutPair) -> bool {
        self.live_layout(set, layout) && self.project.set_camera(set, layout).is_some()
    }

    pub fn can_move_stage_look(&self, set: &str, layout: &SetLayoutPair) -> bool {
        self.live_layout(set, layout) && self.project.stage_look(set, layout).is_some()
    }

    pub fn stage_look(&self, set: &str, layout: &SetLayoutPair) -> Option<StageLook> {
        let current = self.project.stage_look(set, layout)?;
        if self.project.scene == set && self.camera_layout_matches(layout) {
            if let Some((revision, look)) = self.sampled_stage {
                if revision == self.program_revision {
                    return Some(look);
                }
            }
        }
        Some(current)
    }

    pub fn set_camera(&self, set: &str, layout: &SetLayoutPair) -> Option<SetCamera> {
        let current = self.project.set_camera(set, layout)?;
        if self.project.scene == set && self.camera_layout_matches(layout) {
            if let Some((revision, pose)) = self.sampled_camera {
                if revision == self.program_revision {
                    return Some(pose);
                }
            }
        }
        Some(current)
    }
}

pub(super) enum Adjustment {
    Camera(SetCameraAction),
    Stage(StageLook),
}

pub(super) fn apply(
    state: &mut Snapshot,
    set: &str,
    layout: &SetLayoutPair,
    action: Adjustment,
    root: &Path,
    render: &Renderer,
) -> Result<()> {
    let mut next = state.project.clone();
    let (changed, save, stage) = match action {
        Adjustment::Camera(action) => {
            anyhow::ensure!(
                state.can_move_set_camera(set, layout),
                "Select this Set layout on Program before moving its camera"
            );
            let current = state
                .set_camera(set, layout)
                .context("Select a 3D Set layout")?;
            let changed = next.move_set_camera_from(set, layout, action, current)?;
            (
                changed,
                matches!(action, SetCameraAction::Save { .. }),
                false,
            )
        }
        Adjustment::Stage(look) => {
            anyhow::ensure!(
                state.can_move_stage_look(set, layout),
                "Select this Set layout on Program before changing the stage"
            );
            anyhow::ensure!(
                model::valid_stage_look(look),
                "Invalid Set lighting, reveal or card"
            );
            let changed = next.stage_look(set, layout) != Some(look);
            if changed {
                next.restore_stage_look(set, layout, Some(look));
            }
            (changed, false, true)
        }
    };
    if changed {
        anyhow::ensure!(
            serde_json::to_vec_pretty(&next)?.len() < 8 * 1024 * 1024,
            "Room is full"
        );
        persist(root, &next)?;
    }
    if !save {
        // No GPU rebuild, transport seek or input reset.
        let mut live = (*render.prepared.lock().unwrap().0).clone();
        // Mix changes bypass the prepared picture. Carry the currently
        // applied mixer forward when swapping the camera on the render thread.
        live.lanes.clone_from(&next.lanes);
        live.channel_fx.clone_from(&next.channel_fx);
        live.set_cameras.clone_from(&next.set_cameras);
        live.stage_looks.clone_from(&next.stage_looks);
        if let Err(error) = render.request(RenderOp::SetControls {
            project: Arc::new(live),
            stage,
        }) {
            if changed {
                persist(root, &state.project)?;
            }
            return Err(error);
        }
        if stage {
            state.sampled_stage = None;
        } else {
            state.sampled_camera = None;
        }
    }
    if changed {
        state.revision += 1;
    }
    state.project = next;
    Ok(())
}

/// Time, tangents and easing match native/geometry.inc. This is used for
/// takeover and bookmarking only. Native rendering retains its portrait path.
fn authored(keys: &[ShotKey], time: f32, layout: bool) -> Option<SetCamera> {
    if keys.len() < 2 {
        return None;
    }
    let end = keys.last()?.seconds;
    let t = if layout {
        time.clamp(0., end)
    } else {
        time.max(0.) % end
    };
    let i = keys
        .partition_point(|k| k.seconds < t)
        .clamp(1, keys.len() - 1);
    let (a, b) = (&keys[i - 1], &keys[i]);
    let (prev, next) = (
        &keys[i.saturating_sub(2)],
        &keys[(i + 1).min(keys.len() - 1)],
    );
    let dt = b.seconds - a.seconds;
    let u = (t - a.seconds) / dt;
    let h1 = u * (1. - u) * (1. - u) * dt / (b.seconds - prev.seconds);
    let h2 = u * u * (u - 1.) * dt / (next.seconds - a.seconds);
    let mix = u * u * (3. - 2. * u);
    let sample = |values: fn(&ShotKey) -> [f32; 3]| {
        std::array::from_fn(|i| {
            let (x, y) = (values(a)[i], values(b)[i]);
            x + (y - x) * mix + (y - values(prev)[i]) * h1 + (values(next)[i] - x) * h2
        })
    };
    let pose = SetCamera {
        eye: sample(|k| k.eye),
        target: sample(|k| k.target),
        fov: a.fov + mix * (b.fov - a.fov),
    };
    pose.valid().then_some(pose)
}

/// The saved value is always the destination. Only the picture thread sees
/// in-between angles, so the next button press can advance from that target.
#[derive(Default)]
struct CarouselMotion {
    count: usize,
    target: f32,
    started: f64,
    duration: f32,
    travel: f32,
    tangent: f32,
}

impl CarouselMotion {
    fn still(target: f32, count: usize) -> Self {
        Self {
            count,
            target,
            ..Self::default()
        }
    }

    fn retarget(&mut self, target: f32, host: f64) {
        if target == self.target {
            return;
        }
        let (current, velocity) = self.sample(host);
        let mut travel = target - current;
        if travel.abs() > 0.5 {
            travel -= travel.signum();
        }
        if travel.abs() < f32::EPSILON {
            *self = Self::still(target, self.count);
            return;
        }
        let steps = travel.abs() * self.count as f32;
        let duration = 0.28 + 0.12 * steps;
        // Carry velocity through repeated clicks, bounded to keep the cubic
        // monotone. A direction change brakes at the current position.
        let tangent = (velocity * duration / travel).clamp(0., 3.) * travel;
        *self = Self {
            count: self.count,
            target,
            started: host,
            duration,
            travel,
            tangent,
        };
    }

    // Cubic Hermite in turns. Wrap the result only after interpolation.
    fn sample(&self, host: f64) -> (f32, f32) {
        let elapsed = (host - self.started).max(0.) as f32;
        if elapsed >= self.duration {
            return (self.target, 0.);
        }
        let t = elapsed / self.duration;
        let u = 1. - t;
        let offset = u * u * (t * self.tangent - (1. + 2. * t) * self.travel);
        let velocity = u * (6. * t * self.travel + (1. - 3. * t) * self.tangent);
        ((self.target + offset).rem_euclid(1.), velocity / self.duration)
    }
}

#[derive(Default)]
pub(super) struct StageFrame {
    profile: Option<(u64, SetLayoutPair, Option<StageLook>)>,
    carousel: Option<CarouselMotion>,
}

impl StageFrame {
    pub fn set_controls(&mut self, project: &RoomProject, host: f64) {
        let Some((_, layout, base)) = &mut self.profile else {
            return;
        };
        *base = project.stage_look(&project.scene, layout);
        if let (Some(motion), Some(look)) = (&mut self.carousel, *base) {
            motion.retarget(look[2], host);
        }
    }

    pub fn sample(
        &mut self,
        project: &RoomProject,
        layout: &SetLayoutPair,
        revision: u64,
        host: f64,
        track: Option<&CameraTrack>,
        seconds: f64,
        preview: Option<&Preview<StageLook>>,
    ) -> (Option<StageLook>, Option<StageLook>) {
        if self
            .profile
            .as_ref()
            .is_none_or(|(rev, pair, _)| *rev != revision || pair != layout)
        {
            let base = project.stage_look(&project.scene, layout);
            self.carousel = base.and_then(|look| {
                let set = project.production.sets.get(&project.scene)?;
                let carousel = crate::post_carousel::for_pair(set, layout)?;
                Some(CarouselMotion::still(look[2], carousel.count))
            });
            self.profile = Some((revision, layout.clone(), base));
        }
        let Some(base) = self.profile.as_ref().and_then(|(_, _, v)| *v) else {
            return (None, None);
        };
        let drag = preview.and_then(|p| p.read(&project.scene, layout));
        let timed = track.and_then(|t| t.stage_look(layout, seconds));
        let mut shown = drag.or(timed).unwrap_or(base);
        if let Some(motion) = &mut self.carousel {
            // A drag, private monitor or new cue takes over immediately.
            // Program's host clock keeps manual turns moving even on hold.
            if preview.is_none()
                || drag.is_some()
                || track.is_some_and(|t| !t.manual_stage)
                || motion.target != shown[2]
            {
                *motion = CarouselMotion::still(shown[2], motion.count);
            } else {
                shown[2] = motion.sample(host).0;
            }
        }
        (Some(shown), timed)
    }
}

#[derive(Default)]
pub(super) struct CameraFrame {
    profile: Option<(
        u64,
        SetLayoutPair,
        Option<SetCamera>,
        Option<(GraphClock, Vec<ShotKey>)>,
    )>,
    slew: crate::visuals::CameraSlew,
}

impl CameraFrame {
    pub fn invalidate(&mut self) {
        self.profile = None;
    }

    pub fn sample(
        &mut self,
        project: &RoomProject,
        layout: &SetLayoutPair,
        revision: u64,
        host: f64,
        live: f64,
        timeline: f64,
        progress: f32,
        track: Option<&CameraTrack>,
        seconds: f64,
        preview: Option<&Preview>,
    ) -> (Option<SetCamera>, Option<SetCamera>) {
        if self
            .profile
            .as_ref()
            .is_none_or(|(rev, pair, ..)| *rev != revision || pair != layout)
        {
            let base = project.set_camera_override(&project.scene, layout);
            let path = layout.ids().into_iter().find_map(|id| {
                let set = project.production.sets.get(&project.scene)?;
                let graph = set.graphs.get(set.output_graphs.get(id)?)?;
                graph.passes.iter().find_map(|p| match p {
                    GraphPass::Geometry { scene, .. } => Some((graph.clock, scene.camera.clone())),
                    _ => None,
                })
            });
            self.profile = Some((revision, layout.clone(), base, path));
        }
        let (_, _, base, path) = self.profile.as_ref().unwrap();
        if base.is_none() && path.is_none() {
            self.slew = Default::default();
            return (None, None);
        }
        let drag = preview.and_then(|p| p.read(&project.scene, layout));
        if drag.is_none() {
            if let Some(pose) = track.and_then(|t| t.sample(layout, seconds)) {
                self.slew = Default::default();
                return (Some(pose), Some(pose));
            }
        }
        let camera = self
            .slew
            .sample(&project.scene, layout, drag.or(*base), host);
        let sampled = if camera.is_none() {
            path.as_ref().and_then(|(clock, keys)| {
                let t = match clock {
                    GraphClock::Live => live as f32,
                    GraphClock::Timeline => timeline as f32,
                    GraphClock::Layout => progress,
                };
                authored(keys, t, *clock == GraphClock::Layout)
            })
        } else {
            None
        };
        (camera, sampled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use SetCameraAction::*;

    #[test]
    fn carousel_wraps_both_ways_and_retargets_in_motion() {
        let count = 6;
        let step = 1. / count as f32;
        let last = 1. - step;
        let mut motion = CarouselMotion::still(last, count);
        motion.retarget(0., 1.);
        let (mid, velocity) = motion.sample(1.2);
        assert!((mid - (1. - step * 0.5)).abs() < 1e-6 && velocity > 0.);
        assert_eq!(motion.sample(1.5), (0., 0.));
        motion.retarget(last, 2.);
        let (mid, velocity) = motion.sample(2.2);
        assert!((mid - (1. - step * 0.5)).abs() < 1e-6 && velocity < 0.);
        motion.retarget(last - step, 2.2);
        let (start, speed) = motion.sample(2.2);
        assert!((start - mid).abs() < 1e-6 && (speed - velocity).abs() < 1e-6);
        let mut previous = start;
        for i in 1..=18 {
            let (current, speed) = motion.sample(2.2 + f64::from(i) / 30.);
            assert!(current <= previous && speed <= 0.);
            previous = current;
        }
        assert_eq!(previous, last - step);
    }

    #[test]
    fn carousel_uses_picture_time_and_yields_to_program_changes() {
        let mut p = RoomProject::demo();
        let layout = SetLayoutPair::default();
        crate::post_carousel::install_fixture(p.production.sets.get_mut("studio").unwrap(), &layout, 9);
        let mut frame = StageFrame::default();
        let preview = Preview::<StageLook>::default();
        let mut track = CameraTrack::default();
        let target = [1.3, 0.25, 1. / 9., 4.];
        track.manual_stage = true;
        let picture = |frame: &mut StageFrame, p: &RoomProject, track: &CameraTrack, host, rev| {
            frame
                .sample(p, &layout, rev, host, Some(track), 0., Some(&preview))
                .0
                .unwrap()
        };
        assert_eq!(picture(&mut frame, &p, &track, 0., 1)[2], 0.);
        p.restore_stage_look("studio", &layout, Some(target));
        frame.set_controls(&p, 1.);
        let [key, hue, z, card] = picture(&mut frame, &p, &track, 1.2, 1);
        assert_eq!([key, hue, card], [1.3, 0.25, 4.]);
        assert!((z - target[2] * 0.5).abs() < 1e-6);
        assert_eq!(p.stage_look("studio", &layout), Some(target));

        // Publishing the same layout at a new revision cancels the turn.
        assert_eq!(picture(&mut frame, &p, &track, 1.22, 2), target);
        let home = model::STAGE_LOOK_HOME;
        p.restore_stage_look("studio", &layout, Some(home));
        frame.set_controls(&p, 2.);
        *preview.0.write().unwrap() = Some(("studio".into(), layout.clone(), target));
        assert_eq!(picture(&mut frame, &p, &track, 2.1, 2), target);
        *preview.0.write().unwrap() = None;
        assert_eq!(picture(&mut frame, &p, &track, 2.2, 2), home);

        // A scheduled cue takes over immediately, even on the same layout.
        p.restore_stage_look("studio", &layout, Some(target));
        frame.set_controls(&p, 3.);
        track.manual_stage = false;
        track.keys.insert(
            0,
            Key {
                layout: layout.clone(),
                camera: None,
                stage: Some(home),
            },
        );
        assert_eq!(picture(&mut frame, &p, &track, 3.2, 2), home);
    }

    #[test]
    fn stage_look_independent_keys_seek_and_manual_preview() -> Result<()> {
        use model::STAGE_LOOK_HOME;
        let mut p = RoomProject::demo();
        let layout = SetLayoutPair::default();
        let id = "studio";
        assert_eq!(p.stage_look(id, &layout), None);
        let world = p.production.sets.get_mut(id).unwrap();
        world.graphs.insert(
            "light".into(),
            serde_json::from_value(serde_json::json!({
                "profile":"producer.render/1",
                "passes":[{"kind":"fragment","id":"glow","shader":"return frame.stageLook;"}]
            }))?,
        );
        for key in layout.ids() {
            world.output_graphs.insert(key.into(), "light".into());
        }
        let end = [2., 1., 1., 5.];
        let cue = |look: StageLook| {
            serde_json::json!({"layout":layout, "stageLook":look,
            "fields":{}, "visible":{}, "zoom":[1,1], "pan":[0,0]})
        };
        p.show_cues = serde_json::from_value(serde_json::json!({"native-show":{"teaching":{
            "0":cue(STAGE_LOOK_HOME), "2000":cue(end)
        }}}))?;
        p.enter_segment("native-show", "teaching")?;
        let mut overlay = show_lane::OverlayTrack::new(&p);
        assert!(overlay.cameras.sample(&layout, 0.5).is_none());
        assert_eq!(
            p.timed_stage_look(&layout, 0.5),
            Some([1.15625, 0.15625, 0.15625, 0.])
        );
        assert_eq!(p.timed_stage_look(&layout, 1.999).unwrap()[3], 0.);
        assert_eq!(p.timed_stage_look(&layout, 2.), Some(end));
        assert_eq!(p.timed_stage_look(&layout, 0.), Some(STAGE_LOOK_HOME));
        let mut other = layout.clone();
        other.landscape = "other".into();
        assert_eq!(p.timed_stage_look(&other, 1.), None);
        let mut frame = StageFrame::default();
        let preview = Preview(RwLock::new(Some((id.into(), layout.clone(), end))));
        overlay.cameras.manual = true;
        let middle = [1.5, 0.5, 0.5, 0.];
        assert_eq!(
            frame.sample(&p, &layout, 1, 0., Some(&overlay.cameras), 1., Some(&preview)),
            (Some(end), Some(middle))
        );
        assert!(p.stage_looks.is_empty());
        assert_eq!(
            frame.sample(&p, &layout, 1, 0., Some(&overlay.cameras), 1., None),
            (Some(middle), Some(middle))
        );
        overlay.cameras.manual_stage = true;
        assert_eq!(
            frame.sample(&p, &layout, 1, 0., Some(&overlay.cameras), 1., None),
            (Some(STAGE_LOOK_HOME), None)
        );
        p.restore_stage_look(id, &layout, Some(end));
        let reopened: RoomProject = serde_json::from_slice(&serde_json::to_vec(&p)?)?;
        assert_eq!(reopened.stage_look(id, &layout), Some(end));
        for bad in [
            [3., 0., 0., 0.],
            [1., 1.1, 0., 0.],
            [1., 0., f32::NAN, 0.],
            [1., 0., 0., 1.5],
            [1., 0., 0., 6.],
        ] {
            assert!(!model::valid_stage_look(bad));
        }
        Ok(())
    }

    #[test]
    fn set_camera_takeover_samples_the_authored_path_at_current_time() {
        let keys = [
            ShotKey {
                seconds: 0.,
                eye: [0., 0., 3.],
                target: [0.; 3],
                fov: 40.,
            },
            ShotKey {
                seconds: 2.,
                eye: [0., 0., 5.],
                target: [0.; 3],
                fov: 60.,
            },
        ];
        let half = authored(&keys, 1., false).unwrap();
        assert_eq!(half.eye, [0., 0., 4.]);
        assert_eq!(half.fov, 50.);
        assert_eq!(authored(&keys, 3., false), Some(half));
        assert_eq!(authored(&keys, 3., true).unwrap().fov, 60.);
    }

    #[test]
    fn set_camera_snapshot_retiming_seek_rewind_and_manual_takeover() -> Result<()> {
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
                "passes":[{"kind":"fragment","id":"room","shader":"return frame.cameraEye;"}]
            }))?,
        );
        for id in pair.ids() {
            world.output_graphs.insert(id.into(), "world".into());
        }
        s.project.enter_segment(show, part)?;
        s.program_kind = "show".into();
        s.program_layout = Some(pair.clone());
        assert!(s.can_move_set_camera(set, &pair));
        s.project = show_lane::edit(&s, &h, show, part, 0, false, None)?;
        let home = SetCamera::WGSL_HOME;
        let close = home.moved(Dolly { factor: 0.5 }).unwrap();
        assert!(s.project.set_cameras.is_empty());
        assert_eq!(s.project.set_camera_override(set, &pair), Some(home));
        let mut frame = CameraFrame::default();
        h.preview_set_camera(set, &pair, Some(close));
        assert_eq!(
            frame
                .sample(
                    &s.project,
                    &pair,
                    1,
                    0.,
                    0.,
                    0.,
                    1.,
                    None,
                    0.,
                    Some(&h.camera_preview)
                )
                .0,
            Some(close)
        );
        h.preview_set_camera(set, &pair, None);
        assert!(s.project.set_cameras.is_empty());
        s.project
            .move_set_camera_from(set, &pair, Pose { camera: close }, home)?;
        s.project = show_lane::edit(&s, &h, show, part, 2000, false, None)?;
        s.project.move_set_camera_from(set, &pair, Home, close)?;
        s.project
            .move_set_camera_from(set, &pair, Save { slot: 0 }, home)?;
        let mut p: RoomProject = serde_json::from_slice(&serde_json::to_vec(&s.project)?)?;
        p.enter_segment(show, part)?;
        let middle = crate::visuals::camera_mix(home, close, 0.5);
        assert_eq!(p.timed_set_camera(&pair, 1.), Some(middle));
        assert_eq!(p.timed_set_camera(&pair, 2.5), Some(close));
        assert_eq!(p.timed_set_camera(&pair, 0.), Some(home));
        let source = show_lane::lane(&p, show, part).unwrap();
        let mut retimed = CameraTrack::default();
        retimed.insert(0, &source[&0]);
        retimed.insert(48_000, &source[&2000]);
        assert_eq!(retimed.sample(&pair, 0.5), Some(middle));
        assert!(p.active_set_camera(set, &pair).is_none());
        assert_eq!(
            frame.sample(
                &p,
                &pair,
                2,
                0.5,
                0.5,
                0.5,
                1.,
                Some(&retimed),
                0.5,
                Some(&h.camera_preview)
            ),
            (Some(middle), Some(middle))
        );
        assert_eq!(retimed.sample(&pair, 1.), Some(close));
        let mut overlay = show_lane::OverlayTrack::new(&p);
        let mut out = crate::global_cues::BySet::new();
        overlay.sample(Time::ZERO, set, &mut out);
        overlay.cameras.manual = true;
        overlay.sample(Time::seconds(1), set, &mut out);
        assert_eq!(overlay.cameras.sample(&pair, 1.), None);
        overlay.sample(Time::seconds(2), set, &mut out);
        assert_eq!(overlay.cameras.sample(&pair, 2.), Some(close));
        Ok(())
    }
}
