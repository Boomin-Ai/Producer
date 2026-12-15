//! Portable, straight-alpha artwork for the editorial compositor. Only the
//! static material is cached. Typography, pose, opacity and the timeline
//! clock remain live, and no image paths are accepted from an edit.
use anyhow::{ensure, Context, Result};
use image::RgbaImage;
use producer_production_contract::editorial::{
    OverlayDesign as Design, OverlayGraph, OverlayLayer, OverlayMask as Mask,
    OverlayPaint as Paint, TitlePlate,
};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, OnceLock},
};

pub(crate) const DESIGNS: [(&str, Design); 5] = [
    ("Aerie", Design::Aerie),
    ("Meridian", Design::Meridian),
    ("Orbit", Design::Orbit),
    ("Beacon", Design::Beacon),
    ("Chapter", Design::Chapter),
];

pub(crate) fn preset(name: &str) -> Option<TitlePlate> {
    let design = DESIGNS.iter().find(|(label, _)| *label == name)?.1;
    let (fill, accent) = match design {
        Design::Aerie => ("#08232B", "#FFCB77"),
        Design::Meridian => ("#24181B", "#FF774B"),
        Design::Orbit => ("#071225", "#65E7DC"),
        Design::Beacon => ("#09151B", "#FF6556"),
        Design::Chapter => ("#0F182E", "#FFD397"),
        Design::Custom => return None,
    };
    let (width, height) = match design {
        Design::Beacon => (0.225, 0.064),
        Design::Chapter => (0.74, 0.32),
        _ => (0.49, 0.119),
    };
    Some(TitlePlate {
        fill: fill.into(),
        accent: accent.into(),
        width,
        height,
        opacity: 0.98,
        graph: Some(OverlayGraph {
            design,
            still: false,
            layers: vec![],
        }),
    })
}

fn texture(paint: Paint) -> Option<&'static RgbaImage> {
    macro_rules! packaged {
        ($name:literal) => {{
            static IMAGE: OnceLock<Option<RgbaImage>> = OnceLock::new();
            IMAGE
                .get_or_init(|| {
                    image::load_from_memory(include_bytes!(concat!(
                        "../../starter-sets/",
                        $name,
                        ".png"
                    )))
                    .ok()
                    .map(|im| im.into_rgba8())
                })
                .as_ref()
        }};
    }
    match paint {
        Paint::Sky => packaged!("aerie-sky"),
        Paint::Relief => packaged!("aerie-relief"),
        Paint::Street => packaged!("meridian-shopfront"),
        Paint::Rooftop => packaged!("meridian-rooftop"),
        _ => None,
    }
}

fn rgb(ink: &str) -> Result<[u8; 3]> {
    ensure!(
        ink.len() == 7 && ink.starts_with('#'),
        "Invalid artwork color"
    );
    let value = u32::from_str_radix(&ink[1..], 16)?.to_be_bytes();
    Ok([value[1], value[2], value[3]])
}

fn layer(paint: Paint, mask: Mask, rect: [f64; 4], opacity: f64) -> OverlayLayer {
    OverlayLayer {
        paint,
        mask,
        rect,
        opacity,
    }
}

// The named graphs are built out of the same passes available to an
// assistant. All coordinates are relative to the plate, never the export.
fn design(d: Design, aspect: f64) -> Vec<OverlayLayer> {
    use Mask::*;
    use Paint::*;
    let mut layers = Vec::new();
    if d == Design::Custom {
        return layers;
    }
    let mut add = |paint, mask, rect, opacity| layers.push(layer(paint, mask, rect, opacity));
    let unit = 1. / aspect.max(1.);
    let ring = |r: f64| [1. - unit * (0.61 + r * 0.5), 0.5 - r * 0.5, unit * r, r];
    add(Fill, Rect, [0., 0., 1., 1.], 1.);
    match d {
        Design::Aerie => {
            add(Sky, FadeLeft, [0.17, 0., 0.83, 1.], 1.);
            add(Fill, FadeRight, [0., 0., 0.82, 1.], 0.96);
            add(Black, Rect, [0., 0., 1., 1.], 0.12);
            add(Accent, Rect, [0., 0., 0.006, 1.], 1.);
            add(Accent, Rect, [0.032, 0.06, 0.936, 0.008], 0.66);
            add(Accent, Rect, [0.032, 0.93, 0.936, 0.008], 0.66);
            add(Fill, Ellipse, ring(0.80), 0.86);
            add(Relief, Ellipse, ring(0.68), 1.);
            add(Accent, Ring, ring(0.72), 1.);
            add(Accent, Ring, ring(0.80), 0.85);
        }
        Design::Orbit => {
            add(Accent, FadeLeft, [0.4, 0., 0.6, 1.], 0.13);
            add(Accent, Rect, [0., 0.982, 1., 0.018], 1.);
            add(Accent, Rect, [0., 0., 0.085, 0.035], 1.);
            add(Accent, Ring, ring(0.82), 0.98);
            add(Accent, Ring, ring(0.66), 0.42);
            add(Accent, Ring, ring(0.42), 0.42);
            add(Accent, Ellipse, ring(0.12), 1.);
            add(Accent, Rect, [1. - unit, 0.495, unit * 0.90, 0.01], 0.55);
            add(
                Accent,
                Rect,
                [1. - unit * 0.615, 0.04, unit * 0.01, 0.92],
                0.55,
            );
        }
        Design::Meridian => {
            add(Street, FadeLeft, [0.23, 0., 0.77, 1.], 1.);
            add(Fill, FadeRight, [0., 0., 0.84, 1.], 1.);
            add(Accent, Rect, [0., 0., 0.009, 1.], 1.);
            add(Accent, Rect, [0., 0.96, 1., 0.04], 1.);
            for x in [0.78, 0.818, 0.856] {
                add(Accent, Slash, [x, 0., 0.14, 0.96], 0.93);
            }
            for i in 0..14 {
                add(
                    White,
                    Rect,
                    [0.025 + i as f64 * 0.024, 0.068, 0.012, 0.015],
                    0.56,
                );
            }
        }
        Design::Beacon => {
            let diameter = (unit * 0.47).min(0.134);
            let h = diameter / unit;
            add(Accent, FadeRight, [0., 0., 0.42, 1.], 0.16);
            add(Accent, Rect, [0., 0., 0.012, 1.], 1.);
            add(
                Accent,
                Ring,
                [0.14 - diameter / 2., 0.5 - h / 2., diameter, h],
                0.8,
            );
            add(
                Accent,
                Ellipse,
                [
                    0.14 - diameter * 0.28,
                    0.5 - h * 0.28,
                    diameter * 0.56,
                    h * 0.56,
                ],
                1.,
            );
            add(White, Rect, [0.96, 0.26, 0.005, 0.48], 0.65);
        }
        Design::Chapter => {
            add(Relief, Rect, [0., 0., 1., 1.], 0.92);
            add(Fill, Rect, [0., 0., 1., 1.], 0.38);
            add(Black, Rect, [0., 0., 1., 1.], 0.26);
            for y in [0.10, 0.895] {
                add(Accent, Rect, [0.04, y, 0.92, 0.005], 0.7);
                add(Accent, Rect, [0.47, y - 0.006, 0.06, 0.017], 1.);
            }
            for x in [0.04, 0.958] {
                for y in [0.10, 0.82] {
                    add(Accent, Rect, [x, y, unit * 0.005, 0.08], 0.9);
                }
            }
            for i in 0..5 {
                add(
                    Accent,
                    Slash,
                    [
                        0.5 + (i as f64 - 2.) * unit * 0.068 - unit * 0.035,
                        0.20,
                        unit * 0.07,
                        0.09,
                    ],
                    1.,
                );
            }
        }
        Design::Custom => {}
    }
    layers
}

fn composite(dst: &mut [u8], color: &[u8], alpha: f32) {
    if alpha <= 0. {
        return;
    }
    if alpha >= 1. {
        dst[..3].copy_from_slice(&color[..3]);
        dst[3] = 255;
        return;
    }
    let under = dst[3] as f32 / 255. * (1. - alpha);
    let total = alpha + under;
    for c in 0..3 {
        dst[c] = ((color[c] as f32 * alpha + dst[c] as f32 * under) / total + 0.5) as u8;
    }
    dst[3] = (total * 255. + 0.5) as u8;
}

fn draw(output: &mut RgbaImage, node: &OverlayLayer, fill: [u8; 3], accent: [u8; 3]) -> Result<()> {
    let (w, h) = output.dimensions();
    let [x, y, width, height] = node.rect;
    let x0 = (x * w as f64).round() as u32;
    let y0 = (y * h as f64).round() as u32;
    let width = (width * w as f64).round().max(1.) as u32;
    let height = (height * h as f64).round().max(1.) as u32;
    let (color, source) = match node.paint {
        Paint::Fill => (fill, None),
        Paint::Accent => (accent, None),
        Paint::White => ([255; 3], None),
        Paint::Black => ([0; 3], None),
        p => (
            [0; 3],
            Some(texture(p).context("Missing packaged artwork")?),
        ),
    };
    let pixels = output.as_mut();
    let sample = source.map(|im| {
        let scale = (im.width() as f32 / width as f32).min(im.height() as f32 / height as f32);
        (
            im,
            scale,
            (im.width() as f32 - width as f32 * scale) * 0.5,
            (im.height() as f32 - height as f32 * scale) * 0.5,
        )
    });
    let short = width.min(height) as f32;
    for row in y0..(y0 + height).min(h) {
        let v = ((row - y0) as f32 + 0.5) / height as f32;
        for col in x0..(x0 + width).min(w) {
            let u = ((col - x0) as f32 + 0.5) / width as f32;
            let mask = match node.mask {
                Mask::Rect => 1.,
                Mask::FadeLeft => u * u * (3. - 2. * u),
                Mask::FadeRight => 1. - u * u * (3. - 2. * u),
                Mask::Slash => {
                    ((0.104 - (u - 0.80 + v * 0.6).abs()) * width as f32 + 0.5).clamp(0., 1.)
                }
                Mask::Ring | Mask::Ellipse => {
                    let edge = (0.5 - ((u - 0.5).powi(2) + (v - 0.5).powi(2)).sqrt()) * short;
                    let reach = if node.mask == Mask::Ring {
                        edge.min((short * 0.018).max(1.) - edge)
                    } else {
                        edge
                    };
                    (reach + 0.5).clamp(0., 1.)
                }
            } * node.opacity as f32;
            if mask <= 0. {
                continue;
            }
            let offset = ((row * w + col) * 4) as usize;
            let dst = &mut pixels[offset..offset + 4];
            if let Some((im, scale, left, top)) = sample {
                let ix = (left + scale * ((col - x0) as f32 + 0.5)) as u32;
                let iy = (top + scale * ((row - y0) as f32 + 0.5)) as u32;
                let sample = &im
                    .get_pixel(ix.min(im.width() - 1), iy.min(im.height() - 1))
                    .0;
                composite(dst, sample, mask * sample[3] as f32 / 255.);
            } else {
                composite(dst, &color, mask);
            }
        }
    }
    Ok(())
}

/// The moving point and its halo form a small independent pass. Only the
/// position is animated. The photographic surface remains cached.
pub(crate) struct Dial {
    pub point: RgbaImage,
    pub radius: f32,
    pub seconds: u8,
}

pub(crate) fn dial(plate: &TitlePlate, height: u32) -> Result<Option<Dial>> {
    let Some(graph) = &plate.graph else {
        return Ok(None);
    };
    let (radius, seconds, size) = match graph.design {
        Design::Aerie => (0.393, 12, 0.14),
        Design::Orbit => (0.402, 5, 0.23),
        _ => return Ok(None),
    };
    let side = ((height as f32 * size).round() as u32).clamp(6, 512);
    let mut point = RgbaImage::new(side, side);
    let accent = rgb(&plate.accent)?;
    for (r, alpha) in [(1., 0.14), (0.72, 0.34), (0.48, 0.96), (0.31, 1.)] {
        let inset = (1. - r) * 0.5;
        let paint = if r < 0.4 { Paint::White } else { Paint::Accent };
        draw(
            &mut point,
            &layer(paint, Mask::Ellipse, [inset, inset, r, r], alpha),
            [0; 3],
            accent,
        )?;
    }
    Ok(Some(Dial {
        point,
        radius,
        seconds,
    }))
}

/// Cache only immutable artwork. No title text, frame data or user media is
/// retained. Bound the cache by bytes as well as count during slider drags.
pub(crate) fn raster(plate: &TitlePlate, w: u32, h: u32) -> Result<Arc<RgbaImage>> {
    type Key = (String, u32, u32);
    type Cache = VecDeque<(Key, Arc<RgbaImage>)>;
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    let graph = plate.graph.as_ref().context("No overlay graph")?;
    ensure!(
        graph.valid() && w > 0 && h > 0 && u64::from(w) * u64::from(h) <= 8_294_400,
        "Invalid overlay dimensions or layers"
    );
    let key = (
        serde_json::to_string(&(graph, &plate.fill, &plate.accent))?,
        w,
        h,
    );
    let cache = CACHE.get_or_init(Default::default);
    if let Some((_, frame)) = cache.lock().unwrap().iter().find(|(k, _)| *k == key) {
        return Ok(frame.clone());
    }
    let (fill, accent) = (rgb(&plate.fill)?, rgb(&plate.accent)?);
    let mut out = RgbaImage::new(w, h);
    for node in design(graph.design, w as f64 / h as f64)
        .iter()
        .chain(&graph.layers)
    {
        draw(&mut out, node, fill, accent)?;
    }
    let frame = Arc::new(out);
    let mut cache = cache.lock().unwrap();
    cache.push_front((key, frame.clone()));
    while cache.len() > 32 || cache.iter().map(|(_, im)| im.len()).sum::<usize>() > 32 * 1024 * 1024
    {
        cache.pop_back();
    }
    Ok(frame)
}

#[cfg(test)]
mod tests {
    use super::*;
    use producer_production_contract::editorial::{Edit, Op, Title};

    #[test]
    fn bounded_custom_layers_round_trip_composite_and_validate_atomically() -> Result<()> {
        let edit = Edit::default();
        let mut title = Title {
            id: "graph".into(),
            text: "Field report".into(),
            duration: 30,
            ..Default::default()
        };
        let mut apply = |plate: &TitlePlate| {
            title.style.plate = Some(plate.clone());
            edit.apply(
                0,
                &[Op::Title {
                    value: title.clone(),
                }],
            )
        };
        let mut plate = TitlePlate::default();
        ensure!(!serde_json::to_string(&plate)?.contains("graph"));
        let top = layer(Paint::White, Mask::Ellipse, [0.25, 0., 0.5, 1.], 0.5);
        plate.graph = Some(OverlayGraph {
            design: Design::Custom,
            still: false,
            layers: vec![layer(Paint::Black, Mask::Rect, [0., 0., 0.8, 1.], 1.), top],
        });
        let updated = apply(&plate).map_err(anyhow::Error::msg)?;
        assert_eq!(
            Edit::parse(&serde_json::to_vec(&updated)?).unwrap(),
            updated
        );
        let frame = raster(&plate, 200, 100)?;
        assert_eq!(frame.get_pixel(0, 0).0, [0, 0, 0, 255]);
        assert_eq!(frame.get_pixel(100, 50).0, [128, 128, 128, 255]);
        assert_eq!(frame.get_pixel(199, 50).0, [0; 4]);
        assert!(Arc::ptr_eq(&frame, &raster(&plate, 200, 100)?));
        plate.graph.as_mut().unwrap().layers = vec![top; 17];
        assert!(apply(&plate).is_err());
        assert!(raster(&plate, 200, 100).is_err());
        plate.graph.as_mut().unwrap().layers =
            vec![layer(Paint::Accent, Mask::Rect, [0.4, 0., 0.7, 1.], 1.)];
        assert!(apply(&plate).is_err());
        assert!(edit.titles.is_empty());
        Ok(())
    }
}
