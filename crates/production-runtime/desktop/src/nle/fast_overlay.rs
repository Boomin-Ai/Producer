//! Interactive title pass. Sample the same title placement, animation and
//! frame-relative time as export. A seek never spins up the PNG worker, waits
//! for a render job, or reads prepared media. The Metal pass consumes one
//! transparent texture in document order, above the graph composition.
use super::{compositor, render, Edit, MotionPlan};
use crate::render_graph::overlay;
use image::RgbaImage;
use producer_production_contract::editorial::Title;
use std::{
    borrow::Cow,
    collections::VecDeque,
    sync::{Arc, Mutex},
};

#[derive(serde::Serialize)]
struct Pose<'a> {
    title: Cow<'a, Title>,
    x: f64,
    y: f64,
    size: f64,
    alpha: f64,
    sx: f64,
    sy: f64,
    angle: f64,
    left: f64,
    seconds: f64,
    remaining: f64,
    active: i32,
    appear: f64,
    pulse: f64,
}

fn ease(x: f64) -> f64 {
    1. - (1. - x.clamp(0., 1.)).powi(4)
}

fn sample(t: &Title, portrait: bool, fps: u32, at: u64) -> Option<Pose<'_>> {
    let frame = at.checked_sub(t.start)?;
    let title = t.projected(portrait);
    let plan = MotionPlan::new(&title.style.animation, title.duration);
    let mut pose = Pose {
        x: title.sample("x", frame) + plan.x.value(frame),
        y: title.sample("y", frame) + plan.y.value(frame),
        size: title.sample("size", frame),
        alpha: title.sample("opacity", frame) * (1. + plan.opacity.value(frame)).clamp(0., 1.),
        sx: 1. + plan.width.value(frame),
        sy: 1. + plan.height.value(frame),
        angle: plan.angle.value(frame),
        left: title.style.plate.as_ref().map_or(0., |p| p.left(0., &title.style.align)),
        seconds: 0.,
        remaining: 0.,
        active: -1,
        appear: 1.,
        pulse: 0.,
        title,
    };
    let fps = f64::from(fps.max(1));
    let style = &pose.title.style;
    match style.motion.as_ref() {
        Some(m) if m.design == "spoken" => {
            // Match spokenPose in motion.js. Omit the raw frame from the key:
            // after entry and pulse settle, reuse until the next word beat.
            let count = pose.title.text.split_whitespace().count();
            let now = frame as f64;
            pose.appear = ease((now + 1.) / (0.16 * fps));
            for i in (0..count).rev() {
                let beat = if m.beats.len() == count {
                    m.beats[i] as f64
                } else {
                    i as f64 * t.duration as f64 / count as f64
                };
                if beat <= now {
                    pose.active = i as i32;
                    pose.pulse = ease((now - beat + 1.) / (0.112 * fps));
                    break;
                }
            }
        }
        Some(m) if matches!(m.design.as_str(), "wind" | "orbit") => {
            pose.seconds = frame as f64 / fps;
            pose.remaining = t.duration.saturating_sub(frame) as f64 / fps;
        }
        Some(_) => return None,
        None => {
            if style.plate.as_ref().and_then(|p| p.graph.as_ref()).is_some_and(|g| !g.still) {
                pose.seconds = frame as f64 / fps;
            }
        }
    }
    Some(pose)
}

// Keep the graph's exact static plate and animated dial artwork. Their Rust
// allocations remain alive for the synchronous CoreGraphics draw.
#[derive(Default)]
struct Artwork {
    plate: Option<Arc<RgbaImage>>,
    dial: Option<overlay::Dial>,
}

#[repr(C)]
struct NativePlate {
    pixels: *const u8,
    point: *const u8,
    width: u32,
    height: u32,
    side: u32,
    radius: f32,
    seconds: f32,
}

impl Artwork {
    fn new(t: &Title, w: usize, h: usize) -> Option<Self> {
        let Some(p) = t.style.plate.as_ref().filter(|p| p.graph.is_some() && p.opacity > 0.) else {
            return Some(Self::default());
        };
        let width = ((w as f64 * p.width * 0.5).round() as u32).max(1) * 2;
        let height = ((h as f64 * p.height * 0.5).round() as u32).max(1) * 2;
        Some(Self {
            plate: Some(overlay::raster(p, width, height).ok()?),
            dial: overlay::dial(p, height).ok()?,
        })
    }

    fn native(&self) -> NativePlate {
        let p = self.plate.as_ref();
        let d = self.dial.as_ref();
        NativePlate {
            pixels: p.map_or(std::ptr::null(), |p| p.as_ptr()),
            point: d.map_or(std::ptr::null(), |d| d.point.as_ptr()),
            width: p.map_or(0, |p| p.width()),
            height: p.map_or(0, |p| p.height()),
            side: d.map_or(0, |d| d.point.width()),
            radius: d.map_or(0., |d| d.radius),
            seconds: d.map_or(0., |d| d.seconds as f32),
        }
    }
}

unsafe extern "C" {
    fn producer_fast_overlay(
        data: *const u8,
        len: usize,
        plates: *const NativePlate,
        count: usize,
        width: usize,
        height: usize,
        out: *mut u8,
    ) -> i32;
}

type Layer = (Arc<[u8]>, usize, usize, f32);
type Entry = (Vec<u8>, Arc<[u8]>);
// Both views share six 1080p slots (<48 MiB). Recycle only if no GPU upload
// still holds the pixels. Cache access never spans rasterization.
static CACHE: Mutex<VecDeque<Entry>> = Mutex::new(VecDeque::new());
const SLOTS: usize = 6;

#[path = "web_overlay.rs"]
mod web_overlay;

pub(super) fn layers(e: &Edit, at: u64, portrait: bool, full: bool) -> Option<Vec<Layer>> {
    let (w, h) = render::size(portrait, full);
    let mut poses = Vec::new();
    let mut result = Vec::new();
    let mut web = None;
    for t in e.titles.iter().filter(|t| {
        t.start <= at && at < t.end() && t.kind != "adjustment" && !compositor::composition(t)
    }) {
        if let Some(scene) = t.style.motion.as_ref().filter(|m| m.design == "web") {
            if !scene.valid_for(t) { return None }
            let local = at - t.start + scene.offset as u64;
            let dir = super::motion::root().join("web").join(&scene.label)
                .join(e.fps.to_string()).join(if portrait {"portrait"} else {"landscape"});
            let bounds = super::motion::web_bounds(&dir, portrait)?;
            let plane=web_overlay::load(&dir.join(format!("{local:06}.png")),bounds.2,bounds.3)?;
            if plane.blank || t.style.opacity == 0. { continue; }
            result.extend(raster(&poses, w, h)?);
            poses.clear();
            let view = t.projected(portrait);
            let first = web.is_none();
            let canvas = web.get_or_insert_with(|| web_overlay::clear(w*h*4));
            web_overlay::draw(Arc::get_mut(canvas)?, (w,h), render::size(portrait,true),
                &view, bounds, &plane, first)?;
            continue;
        }
        if let Some(canvas) = web.take() {
            result.push((canvas,w,h,1.));
        }
        let pose = sample(t, portrait, e.fps, at)?;
        if pose.alpha > 0. && pose.sx != 0. && pose.sy != 0. {
            poses.push(pose);
        }
    }
    if let Some(canvas) = web { result.push((canvas,w,h,1.)); }
    result.extend(raster(&poses,w,h)?);
    Some(result)
}

fn raster(poses: &[Pose<'_>], w: usize, h: usize) -> Option<Vec<Layer>> {
    if poses.is_empty() {
        return Some(Vec::new());
    }
    let key = serde_json::to_vec(&(w, h, &poses)).ok()?;
    let bytes = w * h * 4;
    let mut recycle = {
        let mut cache = CACHE.lock().ok()?;
        if let Some(i) = cache.iter().position(|(k, _)| *k == key) {
            let entry = cache.remove(i)?;
            let hit = entry.1.clone();
            cache.push_front(entry);
            return Some(vec![(hit, w, h, 1.)]);
        }
        if cache.len() == SLOTS {
            cache.pop_back().map(|(_, pixels)| pixels).filter(|p| p.len() == bytes)
        } else {
            None
        }
    };
    let artwork = poses.iter().map(|p| Artwork::new(&p.title, w, h)).collect::<Option<Vec<_>>>()?;
    let plates = artwork.iter().map(Artwork::native).collect::<Vec<_>>();
    // SAFETY: Rust owns the JSON, plate images and output throughout this
    // call. The native renderer checks count and initializes all bytes on
    // success. Never assume initialization on failure.
    let render = |ptr| unsafe {
        producer_fast_overlay(key.as_ptr(), key.len(), plates.as_ptr(), plates.len(), w, h, ptr) == 1
    };
    let pixels = if let Some(dst) = recycle.as_mut().and_then(Arc::get_mut) {
        if !render(dst.as_mut_ptr()) {
            return None;
        }
        recycle?
    } else {
        let mut out = Arc::<[u8]>::new_uninit_slice(bytes);
        if !render(Arc::get_mut(&mut out)?.as_mut_ptr().cast()) {
            return None;
        }
        unsafe { out.assume_init() }
    };
    let mut cache = CACHE.lock().ok()?;
    cache.push_front((key, pixels.clone()));
    cache.truncate(SLOTS);
    Some(vec![(pixels, w, h, 1.)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use producer_production_contract::editorial::{MotionScene, OverlayDesign, OverlayGraph, TitlePlate};

    fn title() -> Title {
        Title {
            id: "test".into(),
            text: "Two stars".into(),
            duration: 60,
            start: 3,
            ..Title::default()
        }
    }

    #[test]
    fn settled_captions_reuse_one_picture_until_the_next_beat_or_edit() {
        let mut t = title();
        t.style.motion = Some(MotionScene {
            beats: vec![0, 24],
            ..MotionScene::default()
        });
        let mut e = Edit::default();
        e.titles.push(t);
        assert!(layers(&e, 2, false, true).unwrap().is_empty());
        let frame = |e: &Edit, at| layers(e, at, false, true).unwrap().remove(0).0;
        let a = frame(&e, 14);
        let b = frame(&e, 26);
        let key = |at| serde_json::to_vec(&sample(&e.titles[0], false, e.fps, at).unwrap()).unwrap();
        assert_eq!(key(14), key(26));
        assert!(a.as_ref() == b.as_ref());
        let c = frame(&e, 27);
        assert!(a.as_ref() != c.as_ref());
        e.titles[0].text = "Two worlds".into();
        assert!(c.as_ref() != frame(&e, 27).as_ref());
        assert!(layers(&e, 63, false, true).unwrap().is_empty());
    }

    #[test]
    fn animated_art_and_graph_plate_draw_in_both_views() {
        let mut e = Edit::default();
        let mut t = title();
        t.style.plate = Some(TitlePlate {
            graph: Some(OverlayGraph {
                design: OverlayDesign::Orbit,
                ..OverlayGraph::default()
            }),
            ..TitlePlate::default()
        });
        t.background = false;
        e.titles.push(t);
        for design in ["wind", "orbit"] {
            let mut text = title();
            text.y = 0.32;
            text.style.motion = Some(MotionScene {
                design: design.into(),
                ..MotionScene::default()
            });
            e.titles.push(text);
            for portrait in [false, true] {
                let (a, w, h, opacity) = layers(&e, 8, portrait, false).unwrap().remove(0);
                assert_eq!(opacity, 1.);
                assert_eq!((w, h), render::size(portrait, false));
                assert_eq!(a.len(), w * h * 4);
                let visible = |bytes: &[u8]| bytes.chunks_exact(4).any(|p| p[3] > 32);
                let (top, bottom) = a.split_at(w * h * 2);
                assert!(visible(top) && visible(bottom));
                let b = layers(&e, 32, portrait, false).unwrap().remove(0).0;
                assert!(a.as_ref() != b.as_ref());
            }
            e.titles.pop();
        }
    }
}

// Batch small, untextured markers above the first scheduled GPU composition.
// Keep the general graph for rotations, texture, geometry and large shapes.
pub(super) fn markers<'a>(titles: impl Iterator<Item=&'a Title>, fps:u32, at:u64,w:usize,h:usize) -> Option<Layer> {
    let mut pixels = web_overlay::clear(w*h*4);
    let out = Arc::get_mut(&mut pixels)?;
    for t in titles {
        if t.style.motion.as_ref()?.world.is_some() {return None}
        let f=crate::render_graph::composition::Frame::sample(t,fps,at-t.start,w as u32,h as u32).ok()?;
        for l in &f.layers[..f.count as usize] {
            // This shortcut paints one source-over disc at its centre pose.
            if l[18]!=0. || l[19]!=0. {return None}
            if l[0]!=7. || l[4]!=0. || l[8]!=0. || l[9..12]!=l[12..15] || l[3]>0.04 {return None}
            if l[3]<=0. || l[5]<=0. {continue}
            let (x,y)=(l[1]*w as f32,l[2]*h as f32);
            let r=(l[3]*w.min(h) as f32).max(0.25);
            let color=[(l[9]*255.).round() as u8,(l[10]*255.).round() as u8,(l[11]*255.).round() as u8,255];
            for row in (y-r-1.) as usize..((y+r+1.) as usize).min(h) {
                let dy=(row as f32+0.5-y)/l[6].max(0.002);
                for col in (x-r-1.) as usize..((x+r+1.) as usize).min(w) {
                    let dx=col as f32+0.5-x;
                    let a=(r+0.5-(dx*dx+dy*dy).sqrt()).clamp(0.,1.)*l[5];
                    let i=(row*w+col)*4;
                    if a>0. {web_overlay::blend(&mut out[i..i+4],&color,(a*255.).round() as u8);}
                }
            }
        }
    }
    Some((pixels,w,h,1.))
}
