//! At most one outgoing scene. Keep its layout, motion clock and compiled
//! resources, but resample the live inputs on the same tick as the new scene.
use super::*;
use producer_production_core::compile::Sample;

pub(super) struct SceneMix {
    pub incoming: u64,
    pub previous: u64,
    pub project: Arc<RoomProject>,
    pub plan: Arc<Plan>,
    pub visuals: Arc<crate::visuals::Visuals>,
    pub directed: Option<usize>,
    pub transport: Transport,
    pub motion: SetMotionClock,
    pub layout: Option<crate::visuals::LayoutBlend>,
    pub reversible: Option<ReversibleLayout>,
    pub opacity: f32,
    pub stack: crate::live_sources::Stack,
    pub edits: crate::live_sources::FrameEdits,
    pub samples: Vec<Option<Sample>>,
    pub output: platform::OutgoingScene,
}

impl SceneMix {
    pub fn active(&self, host: f64, revision: u64) -> bool {
        self.incoming == revision && host < self.output.started + self.output.duration
    }
    pub fn evaluate(&mut self, now: OutputInstant) -> Option<Time> {
        let position = self.transport.position(now).ok()?;
        self.plan.sequences["main"]
            .evaluate_into(position, &mut self.samples)
            .ok()?;
        self.output.visuals = self
            .reversible
            .as_ref()
            .map(|b| &b.visuals)
            .or_else(|| {
                self.directed
                    .and_then(|index| self.visuals.host_shots[index].as_ref())
            })
            .unwrap_or_else(|| self.visuals.at(position))
            .clone();
        Some(position)
    }
}

/// A scene switch can keep the input transports only if the same live
/// placements will continue. Editorial playback and timed shows have independent
/// seek and media fences, so they always use the normal publish path.
pub(super) fn same_inputs(a: &RoomProject, b: &RoomProject) -> bool {
    let (x, y) = (&a.production, &b.production);
    !a.rendering_show
        && !b.rendering_show
        && a.canvas.landscape == b.canvas.landscape
        && a.canvas.vertical == b.canvas.vertical
        && x.sources == y.sources
        && x.assets == y.assets
        && x.sequences["main"].duration == y.sequences["main"].duration
        && x.sequences["main"].placements == y.sequences["main"].placements
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn continuous_mix_keeps_live_placements_only() -> Result<()> {
        let first = RoomProject::demo().live_set()?;
        let mut next = first.clone();
        next.active_scene = "another".into();
        assert!(same_inputs(&first, &next));
        next.rendering_show = true;
        assert!(!same_inputs(&first, &next));
        next.rendering_show = false;
        next.production
            .sequences
            .get_mut("main")
            .unwrap()
            .placements
            .clear();
        assert!(!same_inputs(&first, &next));
        Ok(())
    }

    #[test]
    fn continuous_mix_samples_both_moving_inputs_on_both_outputs() -> Result<()> {
        let root = tempfile::tempdir()?;
        let project = RoomProject::demo().live_set()?;
        let mut cache = crate::visuals::VisualCache::new(root.path());
        let plan = project.compile()?;
        let visuals = cache.prepare(&project, &plan)?;
        let native = NativeRoom::new()?;
        let sizes = [
            OutputSize {
                width: 128,
                height: 64,
            },
            OutputSize {
                width: 64,
                height: 128,
            },
        ];
        native.prepare(sizes)?;
        let video = |slot: u32| {
            sizes.map(|size| {
                let mut d = platform::Draw::solid([0., 0., 1., 1.], [1.; 4]);
                d.kind = 1;
                d.source = slot;
                d.metrics = [0., size.width as f32, size.height as f32, 0.];
                vec![d]
            })
        };
        let start = platform::host_time();
        let old = platform::OutgoingScene {
            draws: video(4),
            visuals: visuals.clone(),
            dj_title: None,
            started: start,
            duration: 1.,
        };
        let new = video(0);
        // Expected weights are the analytic smoothstep at each quarter.
        // Change both inputs and verify the luma of the actual paired NV12 buffers.
        for (tick, (a, b, weight)) in [
            (16u8, 204u8, 1.),
            (100, 150, 0.84375),
            (200, 120, 0.5),
            (36, 176, 0.15625),
            (224, 80, 0.),
        ]
        .into_iter()
        .enumerate()
        {
            let pts = start + tick as f64 / 4.;
            let expected = (f64::from(a) * weight + f64::from(b) * (1. - weight)).round() as u8;
            let mut frames = std::array::from_fn(|_| None);
            for (slot, level) in [(4, a), (0, b)] {
                frames[slot] = Some(Arc::new(
                    Frame::guest(&[level, level, level, 255].repeat(64), 8, 8).unwrap(),
                ));
            }
            for (i, size) in sizes.into_iter().enumerate() {
                assert!(native.target.render_scene(
                    i,
                    size.width,
                    size.height,
                    &new[i],
                    &frames,
                    &visuals.text,
                    None,
                    None,
                    pts,
                    2,
                    Some(&old), None
                ));
                let deadline = Instant::now() + Duration::from_secs(3);
                let frame = loop {
                    if let Some(f) = native.shared.frame(3 + i).filter(|f| f.at >= pts) {
                        break f;
                    }
                    assert!(Instant::now() < deadline, "missing output {i} at {tick}");
                    std::thread::sleep(Duration::from_millis(2));
                };
                let mut packet = Vec::new();
                assert!(frame.write_stage_packet(&mut packet));
                let y = packet[4 + (frame.height / 2) * frame.width + frame.width / 2];
                println!("tick {tick} output {i} luma {y}, expected {expected}");
                assert!(y.abs_diff(expected) <= 2);
            }
        }
        Ok(())
    }
}
