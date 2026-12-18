// Adjacent web titles share one Metal texture. Keep straight alpha here,
// since the mixer multiplies RGB by alpha when drawing that texture.
use super::{Arc, Mutex, RgbaImage, Title, VecDeque};
use std::{os::unix::fs::MetadataExt, path::Path};

pub(super) fn clear(bytes: usize) -> Arc<[u8]> {
    let mut data = Arc::<[u8]>::new_uninit_slice(bytes);
    // SAFETY: this fresh allocation is exclusively owned and every byte
    // is initialized before exposing the slice.
    unsafe {
        Arc::get_mut(&mut data)
            .unwrap()
            .as_mut_ptr()
            .write_bytes(0, bytes);
        data.assume_init()
    }
}

// Repeated still frames are hard links. Avoid retaining unique animation
// frames, and cap the shared cache across both orientations at 32 MiB.
type Identity = (u64, u64, i64, i64, u32, u32);
pub(super) struct Plane {
    pixels: RgbaImage,
    pub(super) blank: bool,
}
static STILLS: Mutex<VecDeque<(Identity, Arc<Plane>)>> = Mutex::new(VecDeque::new());

pub(super) fn load(path: &Path, w: u32, h: u32) -> Option<Arc<Plane>> {
    let file = std::fs::File::open(path).ok()?;
    let m = file.metadata().ok()?;
    let key = (m.dev(), m.ino(), m.mtime(), m.mtime_nsec(), w, h);
    if m.nlink() > 1 {
        let mut cache = STILLS.lock().ok()?;
        if let Some(i) = cache.iter().position(|(k, _)| *k == key) {
            let hit = cache.remove(i)?;
            let pixels = hit.1.clone();
            cache.push_front(hit);
            return Some(pixels);
        }
    }
    let mut reader =
        image::ImageReader::with_format(std::io::BufReader::new(file), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(w);
    limits.max_image_height = Some(h);
    reader.limits(limits);
    let pixels = reader.decode().ok()?.into_rgba8();
    if pixels.dimensions() != (w, h) {
        return None;
    }
    // Held PNGs share an inode. Detect empty holds once without scanning
    // unique animation frames on the playback thread.
    let blank = m.nlink() > 1 && pixels.chunks_exact(4).all(|p| p[3] == 0);
    let pixels = Arc::new(Plane { pixels, blank });
    if m.nlink() > 1 {
        let mut cache = STILLS.lock().ok()?;
        cache.push_front((key, pixels.clone()));
        while cache.len() > 64
            || cache.iter().map(|(_, p)| p.pixels.len()).sum::<usize>() > 32 * 1024 * 1024
        {
            cache.pop_back();
        }
    }
    Some(pixels)
}

pub(super) fn draw(
    dst: &mut [u8],
    (w, h): (usize, usize),
    (fw, fh): (usize, usize),
    view: &Title,
    (bx, by, bw, bh): (u32, u32, u32, u32),
    plane: &Plane,
    first: bool,
) -> Option<()> {
    let src = &plane.pixels;
    let axis = |n: usize, full: usize, base: u32, len: u32, pos: f64| {
        let span = n as f64 / full as f64 * view.size * 10.;
        let start = (pos * n as f64 + (base as f64 - full as f64 * 0.5) * span).round() as i64;
        let extent = (len as f64 * span * 0.5).round().max(1.) as u32 * 2;
        (start, extent)
    };
    let (x, sw) = axis(w, fw, bx, bw, view.x);
    let (y, sh) = axis(h, fh, by, bh, view.y);
    let left = x.max(0);
    let right = (x + sw as i64).min(w as i64);
    let top = y.max(0);
    let bottom = (y + sh as i64).min(h as i64);
    if left >= right || top >= bottom {
        return Some(());
    }
    let scaled;
    let pixels = if (sw, sh) == (bw, bh) {
        src.as_raw()
    } else {
        scaled = image::imageops::resize(src, sw, sh, image::imageops::FilterType::Triangle);
        scaled.as_raw()
    };
    let opacity = (view.style.opacity * 255.).round() as u8;
    let bytes = (right - left) as usize * 4;
    for row in top..bottom {
        let i = (row as usize * w + left as usize) * 4;
        let j = ((row - y) as usize * sw as usize + (left - x) as usize) * 4;
        // The first layer lands on a cleared straight-alpha surface. A row
        // copy is equivalent to compositing it over transparent black.
        if first && opacity == 255 {
            dst[i..i + bytes].copy_from_slice(&pixels[j..j + bytes]);
        } else {
            blend(&mut dst[i..i + bytes], &pixels[j..j + bytes], opacity);
        }
    }
    Some(())
}

pub(super) fn blend(dst: &mut [u8], src: &[u8], opacity: u8) {
    for (d, s) in dst.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
        if s[3] == 0 {
            continue;
        }
        let a = (s[3] as u32 * opacity as u32 + 127) / 255;
        if a == 255 || d[3] == 0 {
            d.copy_from_slice(s);
            d[3] = a as u8;
            continue;
        }
        let back = d[3] as u32 * (255 - a);
        let front = a * 255;
        let sum = back + front;
        for c in 0..3 {
            d[c] = ((s[c] as u32 * front + d[c] as u32 * back + sum / 2) / sum) as u8;
        }
        d[3] = ((sum + 127) / 255) as u8;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn straight_alpha_in_document_order() {
        let mut dst = [0; 4];
        blend(&mut dst, &[255, 0, 0, 255], 128);
        blend(&mut dst, &[0, 0, 255, 128], 255);
        blend(&mut dst, &[0, 255, 0, 0], 255);
        assert_eq!(dst, [85, 0, 170, 192]);
    }
    #[test]
    fn hardlinks_reuse_pixels_and_bounds_are_checked() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let bounds = crate::nle::motion::web_bounds;
        assert_eq!(bounds(dir, true), Some((0, 0, 1080, 1920)));
        std::fs::write(
            dir.join("bounds.json"),
            r#"{"x":1100,"y":0,"width":2,"height":2}"#,
        )
        .unwrap();
        assert_eq!(bounds(dir, true), None);
        assert_eq!(bounds(dir, false), Some((1100, 0, 2, 2)));
        let a = dir.join("a.png");
        let b = dir.join("b.png");
        RgbaImage::new(2, 2).save(&a).unwrap();
        std::fs::hard_link(&a, &b).unwrap();
        assert!(Arc::ptr_eq(
            &load(&a, 2, 2).unwrap(),
            &load(&b, 2, 2).unwrap()
        ));
        assert!(load(&b, 1, 2).is_none());
        assert!(load(&b, 2, 2).unwrap().blank);
        let c = dir.join("visible.png");
        RgbaImage::from_pixel(2, 2, image::Rgba([0, 0, 0, 1]))
            .save(&c)
            .unwrap();
        std::fs::hard_link(&c, dir.join("dup.png")).unwrap();
        assert!(!load(&c, 2, 2).unwrap().blank);
    }

    #[test]
    fn cropped_titles_clip_at_both_canvas_edges() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("crop.png");
        RgbaImage::from_pixel(2, 2, image::Rgba([1, 2, 3, 255]))
            .save(&path)
            .unwrap();
        for (w, h) in [(8, 4), (4, 8)] {
            let mut view = Title {
                x: 0.5,
                y: 0.5,
                size: 0.1,
                ..Title::default()
            };
            view.style.opacity = 1.;
            let mut canvas = clear(w * h * 4);
            for delta in [-1, 1] {
                view.x = 0.5 + delta as f64 / w as f64;
                view.y = 0.5 + delta as f64 / h as f64;
                let bounds = if delta < 0 {
                    (0, 0, 2, 2)
                } else {
                    (w as u32 - 2, h as u32 - 2, 2, 2)
                };
                draw(
                    Arc::get_mut(&mut canvas).unwrap(),
                    (w, h),
                    (w, h),
                    &view,
                    bounds,
                    &load(&path, 2, 2).unwrap(),
                    delta < 0,
                )
                .unwrap();
            }
            assert_eq!(&canvas[..4], &[1, 2, 3, 255]);
            assert_eq!(&canvas[canvas.len() - 4..], &[1, 2, 3, 255]);
            assert_eq!(canvas.chunks_exact(4).filter(|p| p[3] != 0).count(), 2);
        }
    }
}
