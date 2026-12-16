//! Borrow sampled Motion uniforms and immutable NV12 inputs for one Metal
//! submission. Keep the owners alive through the composite and its fence.
use crate::render_graph::composition::{Frame, SOURCE};
use producer_production_contract::editorial::Title;
use std::{ffi::{c_char, CString}, ptr, sync::Arc};

type Input = (Arc<Vec<u8>>, usize, usize);
pub(in crate::nle) struct Motion {
    frame: Frame,
    world: Option<CString>,
    inputs: Vec<Input>,
    pub(super) size: (usize, usize),
}

#[repr(C)]
pub(super) struct NativeMotion {
    shader: *const c_char,
    geometry: *const c_char,
    scene: *const c_char,
    layers: *const f32,
    a: *const u8,
    b: *const u8,
    aw: u32,
    ah: u32,
    bw: u32,
    bh: u32,
    seed: u32,
    count: u32,
    seconds: f32,
}
const _: () = assert!(size_of::<NativeMotion>() == 80);

impl Motion {
    pub(in crate::nle) fn sample(
        t: &Title, fps: u32, local: u64, w: usize, h: usize, inputs: Vec<Input>,
    ) -> Option<Self> {
        if !(1..=1920).contains(&w) || !(1..=1920).contains(&h) || inputs.len() > 2 ||
            inputs.iter().any(|(nv, iw, ih)| {
                !(2..=1920).contains(iw) || !(2..=1920).contains(ih) ||
                (iw | ih) & 1 != 0 || nv.len() != iw * ih * 3 / 2
            }) {
            return None;
        }
        let frame = Frame::sample(t, fps, local, w as _, h as _).ok()?;
        let world = match &t.style.motion.as_ref()?.world {
            Some(scene) => {
                // A separately faded world needs the split-layer compositor.
                let pose = crate::nle::MotionPlan::new(&t.style.animation, t.duration);
                let opacity = (t.sample("opacity", local) * (1. + pose.opacity.value(local))).clamp(0., 1.) as f32;
                if opacity != 1. { return None; }
                Some(CString::new(serde_json::to_vec(scene).ok()?).ok()?)
            }
            None => None,
        };
        Some(Self { frame, world, inputs, size: (w, h) })
    }

    pub(super) fn native(&self) -> NativeMotion {
        let nv = |i: usize| self.inputs.get(i).map_or((ptr::null(), 0, 0), |(bytes, iw, ih)| {
            (bytes.as_ptr(), *iw as u32, *ih as u32)
        });
        let (a, aw, ah) = nv(0);
        let (b, bw, bh) = nv(1);
        NativeMotion {
            shader: SOURCE.as_ptr(),
            geometry: concat!(include_str!("../../native/geometry.metal"), "\0").as_ptr().cast(),
            scene: self.world.as_ref().map_or(ptr::null(), |s| s.as_ptr()),
            layers: self.frame.layers.as_ptr().cast(),
            a, b, aw, ah, bw, bh,
            seed: self.frame.seed,
            count: self.frame.count,
            seconds: self.frame.seconds,
        }
    }
}
