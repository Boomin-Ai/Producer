//! Opaque face texture for a featured audience member. Built on member
//! changes, outside the frame loop. All inputs are already local.
use anyhow::{ensure, Result};
use image::{imageops, GrayImage, Rgba, RgbaImage};
use rune::{render::cpu_boot as cpu, tok::TextStyle};

const SIZE: u32 = 768;
type Rgb = [f32; 3];
const LIME: Rgb = [202., 255., 105.];

fn mix(a: Rgb, b: Rgb, amount: f32) -> Rgb {
    let t = amount.clamp(0., 1.);
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

fn face(x: u32, y: u32, avatar: Option<&RgbaImage>) -> Rgba<u8> {
    let dx = x as f32 + 0.5 - 384.;
    let dy = y as f32 + 0.5 - 384.;
    let r = (dx * dx + dy * dy).sqrt();
    let light = -(dx * 0.52 + dy * 0.85) / 384.;
    let reflection = (light.abs() * 1.15).powi(4);
    let steel = mix([41., 56., 83.], [191., 217., 243.], 0.18 + reflection);
    let mut c = mix([7., 12., 26.], [41., 57., 91.], 0.26 + light * 0.65);
    // Concentric lathe lines and the polished outer bevel.
    let groove = 1.3 * (r * 2.1).sin();
    c = c.map(|v| v + groove);
    c = mix(c, steel, (r / 352.).powi(16) * 0.22);
    c = mix(c, [3., 6., 15.], r - 336.);
    c = mix(c, steel, r - 339.);
    c = mix(c, [12., 18., 33.], (r - 342.) / 4.);
    c = mix(c, steel, (r - 347.) / 4.);

    let py = dy + 73.;
    let d = (dx * dx + py * py).sqrt();
    let edge = mix([32., 45., 69.], [208., 228., 243.], 0.45 - (dx + py) / 380.);
    c = mix(c, LIME, 0.08 * (1. - (d - 205.).abs() / 22.));
    c = mix(c, edge, 207.5 - d);
    c = mix(c, [4., 9., 21.], (204.5 - d) / 3.);
    c = mix(c, LIME, 198.5 - d);
    c = mix(c, [10., 15., 28.], 195.5 - d);
    if d < 192.5 {
        let mut portrait = mix(
            [43., 23., 102.],
            [159., 106., 254.],
            0.53 - (py + dx * 0.56) / 405.,
        );
        if let Some(image) = avatar {
            let Rgba([red, green, blue, alpha]) = *image.get_pixel(x - 192, y - 119);
            portrait = mix(
                portrait,
                [red as f32, green as f32, blue as f32],
                alpha as f32 / 255.,
            );
        }
        c = mix(c, portrait, 192.5 - d);
    }
    let [red, green, blue] = c.map(|v| v.round() as u8);
    Rgba([red, green, blue, 255])
}

// Shape with the same embedded fonts as the operator UI. Supersample at
// roughly twice the final size and fit the actual ink, including descenders.
fn label(text: &str, weight: f32, width: u32, height: u32, center: u32) -> Result<GrayImage> {
    let (advance, _) = rune::text::measure(text, &[], TextStyle::new(60., weight), None);
    let size = (height as f32 * 2.8)
        .min(120. * width as f32 / advance.max(1.))
        .max(4.);
    let style = TextStyle::new(size, weight);
    let (w, h) = (width * 2 + 96, height * 4 + 64);
    let mut rt = rune::Runtime::new(
        (text.to_owned(), style),
        |state, _| {
            rune::el().w_full().h_full().center().child(
                rune::text(state.0.clone())
                    .font(state.1)
                    .color(rune::Color::WHITE),
            )
        },
        (w as f32, h as f32),
        rune::Env::new(true, 1.),
    );
    cpu::attach_text(&mut rt.text.atlas);
    rt.frame(0.);
    rt.settle_all();
    rt.frame(0.);
    cpu::fill_masks(&mut rt.text.atlas, 1);
    let scene = cpu::Scene::new(&rt.instances, &rt.text.atlas, &rt.images, (w, h), [0.; 4])
        .font_smoothing(rt.font_smoothing());
    let mut pixels = vec![0; (w * h * 4) as usize];
    cpu::paint(&scene, &mut cpu::Target::new(&mut pixels, w, h), 1)
        .map_err(|e| anyhow::anyhow!("Could not render member name: {e:?}"))?;
    let mask = GrayImage::from_fn(w, h, |x, y| image::Luma([pixels[((y * w + x) * 4 + 3) as usize]]));
    let (mut left, mut top, mut right, mut bottom) = (w, h, 0, 0);
    for (x, y, a) in mask.enumerate_pixels() {
        if a[0] != 0 {
            left = left.min(x);
            top = top.min(y);
            right = right.max(x + 1);
            bottom = bottom.max(y + 1);
        }
    }
    ensure!(right > left && bottom > top, "Member label has no visible glyphs");
    let (cw, ch) = (right - left, bottom - top);
    let mut scale = (width as f32 / cw as f32).min(height as f32 / ch as f32);
    // Keep even the bottom corners of long handles inside the shader's
    // circular rim. Allow 10px of breathing room before the steel begins.
    let far_edge = center.abs_diff(SIZE / 2) as f32 + ch as f32 * scale * 0.5;
    let max_width = 2. * (326.0_f32.powi(2) - far_edge.powi(2)).sqrt();
    scale = scale.min(max_width / cw as f32);
    Ok(imageops::resize(
        &*imageops::crop_imm(&mask, left, top, cw, ch),
        ((cw as f32 * scale).round() as u32).max(1),
        ((ch as f32 * scale).round() as u32).max(1),
        imageops::FilterType::Lanczos3,
    ))
}

fn stamp(
    face: &mut RgbaImage,
    text: &str,
    weight: f32,
    width: u32,
    height: u32,
    center: u32,
    color: Rgb,
) -> Result<()> {
    let mask = label(text, weight, width, height, center)?;
    let left = (SIZE - mask.width()) / 2;
    let top = center - mask.height() / 2;
    for (x, y, a) in mask.enumerate_pixels() {
        let pixel = &mut face.get_pixel_mut(left + x, top + y).0;
        let src = [pixel[0] as f32, pixel[1] as f32, pixel[2] as f32];
        let dst = mix(src, color, a[0] as f32 / 255.);
        pixel[..3].copy_from_slice(&dst.map(|c| c.round() as u8));
    }
    Ok(())
}

pub(crate) fn badge(handle: &str, avatar: Option<&RgbaImage>, joined: Option<u32>) -> Result<RgbaImage> {
    let _fonts = rune::text::with_fonts(&[], ("Inter", "ui-monospace"));
    let avatar = avatar.and_then(|src| {
        let side = src.width().min(src.height());
        if side == 0 {
            return None;
        }
        let crop = imageops::crop_imm(
            src,
            (src.width() - side) / 2,
            (src.height() - side) / 2,
            side,
            side,
        );
        let square = imageops::resize(&*crop, 384, 384, imageops::FilterType::Lanczos3);
        square.pixels().any(|p| p[3] != 0).then_some(square)
    });
    let mut result = RgbaImage::from_fn(SIZE, SIZE, |x, y| face(x, y, avatar.as_ref()));
    if avatar.is_none() {
        let initial = handle
            .chars()
            .find(|c| c.is_alphanumeric())
            .unwrap_or('?')
            .to_uppercase()
            .to_string();
        stamp(&mut result, &initial, 810., 214, 183, 311, LIME)?;
    }
    stamp(&mut result, handle, 780., 560, 65, 573, [249., 251., 255.])?;
    if let Some(count) = joined {
        let footer = format!("#PRODUCER  ·  {count} joined");
        stamp(&mut result, &footer, 640., 384, 28, 647, LIME)?;
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn capture(name: &str, image: &RgbaImage) {
        if let Some(dir) = std::env::var_os("PRODUCER_TEST_AUDIENCE_BADGE") {
            image.save(std::path::Path::new(&dir).join(name)).unwrap();
        }
    }

    #[test]
    fn avatar_is_center_cropped_and_footer_is_optional() {
        let coral = Rgba([252, 109, 87, 255]);
        let photo = RgbaImage::from_fn(800, 400, |x, _| {
            if (200..600).contains(&x) {
                coral
            } else {
                Rgba([0, 0, 255, 255])
            }
        });
        let image = badge("@longer_member_handle", Some(&photo), None).unwrap();
        assert_eq!(image.dimensions(), (768, 768));
        assert!(image.pixels().all(|p| p[3] == 255));
        for x in [201, 384, 567] {
            assert_eq!(*image.get_pixel(x, 311), coral);
        }
        let mut white = 0;
        for (x, y, p) in image.enumerate_pixels() {
            if p[0] > 240 && p[1] > 240 && p[2] > 240 {
                assert!(y.abs_diff(573) < 33);
                assert!(x.abs_diff(384).pow(2) + y.abs_diff(384).pow(2) < 336 * 336);
                white += 1;
            }
        }
        assert!(white > 1000);
        assert!(!image
            .enumerate_pixels()
            .any(|(x, y, p)| x.abs_diff(384) <= 192 && y.abs_diff(647) < 15 && p[1] > 220));
        capture("badge-avatar.png", &image);
    }

    #[test]
    fn transparent_photo_uses_monogram_and_joined_label() {
        let image = badge("@Mira", Some(&RgbaImage::new(8, 8)), Some(12)).unwrap();
        for y in [311, 647] {
            assert!(image.enumerate_pixels().any(|(x, py, p)| {
                x.abs_diff(384) < 105 && py.abs_diff(y) < 14 && p[1] > 240 && p[2] < 130
            }));
        }
        capture("badge-initial.png", &image);
    }
}
