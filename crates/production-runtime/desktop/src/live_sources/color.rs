//! Bind immutable color parameters to a physical input for one Program frame.
//! Slot numbers can change on reconnection. Resolve the stable source id on
//! every tick, but only recompute the curves when the operator changes color.
use super::{FrameEdits, Transform, INPUTS};
use crate::{model::RoomProject, nle::curves};
use producer_production_contract::editorial::Grade;
use std::sync::Arc;

pub(crate) type GradeTable = [Option<Arc<Uniform>>; 8];

/// NRInputGrade and Metal InputGrade copy this exact layout. Half-width
/// fixed-point tables keep the upload below Metal's 4 KiB setBytes limit.
#[repr(C)]
pub(crate) struct Uniform {
    flags: [u32; 4],
    eq: [f32; 4],
    shadows: [f32; 4],
    midtones: [f32; 4],
    highlights: [f32; 4],
    curves: [[u16; 4]; 256],
}
const _: () = assert!(std::mem::size_of::<Uniform>() == 2128);

impl Uniform {
    pub(crate) fn new(g: &Grade, slog3: bool) -> Self {
        let balance = |[r, gain, b]: [f64; 3]| {
            let channel = |x: f64| x.clamp(-1., 1.) as f32;
            [
                channel(r + 0.24 * g.warmth),
                channel(gain - 0.24 * g.tint),
                channel(b - 0.24 * g.warmth),
                0.,
            ]
        };
        let mut value = Self {
            flags: [slog3 as u32, 0, 0, 1],
            eq: [
                g.exposure.exp2() as f32,
                1. + g.contrast as f32,
                1. + g.saturation as f32,
                0.,
            ],
            shadows: balance(g.shadows),
            midtones: balance(g.midtones),
            highlights: balance(g.highlights),
            curves: [[0; 4]; 256],
        };
        value.flags[1] = u32::from(
            [value.shadows, value.midtones, value.highlights]
                .into_iter()
                .any(|v| v != [0.; 4]),
        );
        let c = &g.curves;
        for (i, points) in [&c.luma, &c.red, &c.green, &c.blue].into_iter().enumerate() {
            if points.iter().all(|[x, y]| x == y) {
                continue;
            }
            value.flags[2] |= 1 << i;
            let spline = curves::spline(points);
            let last = if i == 0 { 219 } else { 255 };
            for (k, row) in value.curves[..=last].iter_mut().enumerate() {
                row[i] = (curves::sample(&spline, k as f64 / last as f64).clamp(0., 1.) * 65535.)
                    .round() as u16;
            }
        }
        value
    }
}

#[derive(Default)]
pub(super) struct Cache([Option<(Grade, bool, Arc<Uniform>)>; 8]);
impl Cache {
    fn resolve(&mut self, slot: usize, v: &Transform) -> Option<Arc<Uniform>> {
        if v.grade_bypass || (!v.slog3 && v.grade == Grade::default()) {
            return None;
        }
        let entry = self.0.get_mut(slot)?;
        if let Some((g, slog3, u)) = entry {
            if *slog3 == v.slog3 && g == &v.grade {
                return Some(u.clone());
            }
        }
        if !v.grade.valid() {
            return None;
        }
        let u = Arc::new(Uniform::new(&v.grade, v.slog3));
        *entry = Some((v.grade.clone(), v.slog3, u.clone()));
        Some(u)
    }
}

impl FrameEdits {
    pub(crate) fn input_grades(&mut self, project: &RoomProject) -> GradeTable {
        let mut table = GradeTable::default();
        let draft = self
            .values
            .draft
            .as_ref()
            .filter(|c| c.target.revision == self.revision && c.target.scene == self.scene);
        let mut bind = |source: &str, value: &Transform| {
            if let Ok(Some(slot)) = crate::visuals::live_slot(project, source) {
                let index = slot as usize;
                if let Some(dst) = table.get_mut(index) {
                    *dst = self.color.resolve(index, value);
                }
            }
        };
        if let Some(inputs) = self.values.book.get(INPUTS) {
            for (name, v) in inputs {
                if !draft.is_some_and(|d| d.target.input() == name) {
                    bind(name, v);
                }
            }
        }
        if let Some(d) = draft {
            bind(d.target.input(), &d.value);
        }
        table
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live_sources::{Change, Controls};
    use crate::platform::Draw;
    use producer_native_media::boundary::OutputSize;

    #[test]
    fn editorial_eq_wheels_curves_and_bypass_share_one_cached_uniform() {
        let mut cache = Cache::default();
        let mut v = Transform::default();
        assert!(cache.resolve(0, &v).is_none());
        v.grade.exposure = 1.;
        v.grade.saturation = -0.3;
        v.grade.contrast = 0.4;
        v.grade.tint = 0.5;
        v.grade.warmth = -0.5;
        v.grade.shadows[0] = -0.5;
        v.grade.midtones[1] = 0.7;
        v.grade.highlights[2] = 1.;
        v.slog3 = true;
        let c = &mut v.grade.curves;
        c.luma = vec![[0., 0.], [0.5, 0.75], [1., 1.]];
        c.red = vec![[0., 0.], [1., 0.3]];
        c.green = vec![[0., 0.7], [1., 0.2]];
        c.blue = vec![[0., 0.25], [1., 1.]];
        let a = cache.resolve(0, &v).unwrap();
        assert_eq!(a.flags, [1, 1, 15, 1]);
        assert_eq!(a.eq, [2., 1.4, 0.7, 0.]);
        assert_eq!(a.shadows[0], -0.62);
        assert_eq!(a.midtones[1], 0.58);
        assert_eq!(a.highlights[2], 1.);
        assert!(a.curves[110][0] > 49000);
        assert_eq!(a.curves[255][0], 0);
        assert!(a.curves[255][1].abs_diff(19661) <= 1);
        assert_eq!(a.curves[255][2], 13107);
        assert_eq!(a.curves[0][3], 16384);
        assert!(Arc::ptr_eq(&a, &cache.resolve(0, &v).unwrap()));
        v.grade_bypass = true;
        assert!(cache.resolve(0, &v).is_none());
        v.grade_bypass = false;
        v.slog3 = false;
        let b = cache.resolve(0, &v).unwrap();
        assert_ne!(a.flags, b.flags);
        assert!(!Arc::ptr_eq(&a, &b));
        v.grade.curves.red[0][0] = 0.5;
        assert!(!v.valid());
        assert!(cache.resolve(0, &v).is_none());
        let old: Transform = serde_json::from_str(r#"{"radius":42.0}"#).unwrap();
        assert!(old.valid() && old.grade == Grade::default() && !old.slog3);
    }

    #[test]
    fn live_grade_follows_camera_across_outputs_and_reload_without_lifting_or_touching_other_inputs(
    ) {
        let root = tempfile::tempdir().unwrap();
        let (h, _, _) = crate::engine::initial_room(root.path()).unwrap();
        let mut state = h.snapshot();
        let mut frame = FrameEdits::default();
        let controls = &h.live_sources;
        let stage = |frame: &mut FrameEdits, controls: &Controls| {
            frame.begin(
                controls,
                &state.project.active_scene,
                state.program_revision,
            );
            let mut d = Draw::solid([0., 0., 1., 1.], [1.; 4]);
            d.kind = 1;
            for (i, source) in ["camera", "camera", "screen"].into_iter().enumerate() {
                d.source = u32::from(i == 2);
                assert!(!frame.apply(
                    i % 2,
                    OutputSize {
                        width: 1920,
                        height: 1080
                    },
                    &format!("{i}/hero/{source}").into(),
                    1.,
                    &mut d
                ));
            }
            frame.publish(controls);
        };
        stage(&mut frame, controls);
        let mut change = Change {
            target: controls.visible()[0].target.clone(),
            token: 1,
            value: Transform::default(),
        };
        change.value.grade.exposure = 1.5;
        change.value.slog3 = true;
        controls.preview(change.clone());
        stage(&mut frame, controls);
        let table = frame.input_grades(&state.project);
        assert!(table[0].is_some() && table[1..].iter().all(Option::is_none));
        let hits = controls.visible();
        assert_eq!(hits[0].value, hits[1].value);
        assert_eq!(hits[1].value, change.value);
        assert_eq!(hits[2].value, Transform::default());
        assert!(state.project.live_sources.is_empty());
        controls.save(&change, &mut state, root.path()).unwrap();
        controls.finish(1, Some(state.project.live_sources.clone()));
        let (reopened, _, _) = crate::engine::initial_room(root.path()).unwrap();
        let saved = reopened.snapshot();
        let controls = &reopened.live_sources;
        frame.begin(controls, "another-scene", saved.program_revision);
        assert_eq!(
            frame.input_grades(&saved.project)[0]
                .as_ref()
                .unwrap()
                .flags[0],
            1
        );
        change.token = 2;
        change.target.scene = "another-scene".into();
        change.target.revision = saved.program_revision;
        change.value.grade_bypass = true;
        controls.preview(change);
        frame.begin(controls, "another-scene", saved.program_revision);
        assert!(frame.input_grades(&saved.project)[0].is_none());
        frame.begin(controls, "another-scene", saved.program_revision + 1);
        assert!(frame.input_grades(&saved.project)[0].is_some());
    }
}
