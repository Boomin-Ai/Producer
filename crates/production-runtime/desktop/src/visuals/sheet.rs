//! A prepared per-output view of a single uploaded texture.
use anyhow::{ensure, Result};
#[derive(Clone, Copy)]
pub(super) struct Sheet {
    step: [f32; 2],
    pixel: [f32; 2],
    columns: u32,
    frames: u32,
    fps: u16,
    looping: bool,
}

impl Sheet {
    pub fn new(w: u32, h: u32, columns: u16, frames: u16, fps: u16, looping: bool) -> Result<Self> {
        ensure!(
            (1..=256).contains(&frames)
                && (1..=frames).contains(&columns)
                && (1..=120).contains(&fps),
            "Invalid frame sheet cadence"
        );
        let columns = u32::from(columns);
        let frames = u32::from(frames);
        let rows = frames.div_ceil(columns);
        ensure!(
            w >= columns && h >= rows && w % columns == 0 && h % rows == 0,
            "Frame sheet requires whole pixel cells"
        );
        Ok(Self {
            columns,
            frames,
            fps,
            looping,
            step: [1. / columns as f32, 1. / rows as f32],
            pixel: [1. / w as f32, 1. / h as f32],
        })
    }
    pub fn uv(self, seconds: f64) -> [f32; 4] {
        if self.frames == 1 {
            return [0., 0., 1., 1.];
        }
        let index = (seconds.max(0.) * f64::from(self.fps) + 1e-7).floor() as u64;
        let n = u64::from(self.frames);
        let index = (if self.looping {
            index % n
        } else {
            index.min(n - 1)
        }) as u32;
        let [sx, sy] = self.step;
        let [px, py] = self.pixel;
        // Clamp filtering to the centers of edge texels. No bleed from neighboring frames.
        [
            (index % self.columns) as f32 * sx + px * 0.5,
            (index / self.columns) as f32 * sy + py * 0.5,
            sx - px,
            sy - py,
        ]
    }
}
#[test]
fn sheet_seeks_by_time_and_never_samples_padding() {
    let s = Sheet::new(200, 160, 2, 3, 30, true).unwrap();
    let zero = s.uv(0.);
    let second = s.uv(1. / 30.);
    assert!(second[0] > 0.5 && second[0] + second[2] < 1.);
    assert!(s.uv(2. / 30.)[1] > 0.5);
    assert_eq!(s.uv(0.1), zero);
    assert_eq!(s.uv(1. / 30.), second);
    assert_eq!(s.uv(-1.), zero);
    assert_eq!(
        Sheet {
            looping: false,
            ..s
        }
        .uv(12.),
        s.uv(2. / 30.)
    );
    assert!(Sheet::new(201, 160, 2, 3, 30, true).is_err());
    assert!(Sheet::new(0, 0, 0, 0, 0, false).is_err());
}
