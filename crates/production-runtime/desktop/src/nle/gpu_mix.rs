//! Frame sampling for the interactive viewer. This receives decoded
//! NV12 pictures in paint order and full-canvas straight-alpha graphics. An
//! unsupported stack falls back as a whole to the delivery graph.
use super::{curves, playback::Mixed, render, Edit, MotionPlan};
use producer_production_contract::editorial::{
    Clip, Effect, Grade, TransitionCurve, WipeDirection,
};

use std::{
    mem::MaybeUninit,
    sync::{Arc, Mutex, Weak},
};

#[path = "motion_job.rs"]
mod motion_job;
pub(super) use motion_job::Motion;
use motion_job::NativeMotion;

#[cfg(debug_assertions)]
pub(super) static SCHEDULED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

const SHADER: &str = concat!(include_str!("../../native/interactive_mix.metal"), "\0");
const SOURCES: usize = 6;
const OVERLAYS: usize = 4;
const LAYERS: usize = 8;

#[repr(C)]
#[derive(Clone, Copy)]
struct Source {
    bytes: *const u8,
    width: u32,
    height: u32,
    stamp: u64,
    rgba: u32,
}

const _: () = assert!(size_of::<Source>() == 32);

impl Source {
    const EMPTY: Self = Self {
        bytes: std::ptr::null(),
        width: 0,
        height: 0,
        stamp: 0,
        rgba: 0,
    };

    fn image(bytes: &[u8], width: usize, height: usize, nv12: bool) -> Option<Self> {
        if !(1..=8192).contains(&width) || !(1..=8192).contains(&height) {
            return None;
        }
        let needed = if nv12 {
            if (width | height) & 1 != 0 {
                return None;
            }
            width * height * 3 / 2
        } else {
            width * height * 4
        };
        (bytes.len() >= needed).then_some(Self {
            bytes: bytes.as_ptr(),
            width: width as u32,
            height: height as u32,
            stamp: 0,
            rgba: u32::from(!nv12),
        })
    }
}

// Weak identity protects against both allocator address reuse and in-place
// mutation via Arc::get_mut. A recycled or relinked image gets a fresh stamp.
// Native compares stamps under the canvas lock, so concurrent seek/prefetch
// submissions can arrive in either order. Zero always requests an upload.
struct Stamp<T: ?Sized> {
    image: Option<Weak<T>>,
    serial: u64,
}

impl<T: ?Sized> Stamp<T> {
    const EMPTY: Self = Self {
        image: None,
        serial: 0,
    };

    fn observe(&mut self, image: &Arc<T>) -> u64 {
        let weak = Arc::downgrade(image);
        if self.image.as_ref().is_none_or(|old| !old.ptr_eq(&weak)) {
            self.image = Some(weak);
            // One serial space for video, Motion and captions, which can
            // exchange texture slots between consecutive frames.
            static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
            self.serial = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        self.serial
    }
}

#[cfg(debug_assertions)]
mod timings {
    use std::sync::{Mutex, OnceLock};
    use std::time::Instant;
    static ACTIVE: OnceLock<bool> = OnceLock::new();
    static DRAWS: Mutex<Vec<[f64; 2]>> = Mutex::new(Vec::new());

    pub(super) fn start() -> Option<Instant> {
        ACTIVE.get_or_init(|| std::env::var_os("PRODUCER_DEV_MOTION_BENCH").is_some()).then(Instant::now)
    }

    pub(super) fn record(start: Instant) {
        unsafe extern "C" { fn producer_interactive_gpu_seconds() -> f64; }
        let wall = start.elapsed().as_secs_f64();
        // SAFETY: reads the calling thread's last completed Metal submission.
        let gpu = unsafe { producer_interactive_gpu_seconds() };
        if gpu > 0. && gpu.is_finite() {
            let mut v = DRAWS.lock().unwrap();
            if v.len() < 8192 { v.push([gpu,wall]); }
        }
    }

    pub(in crate::nle) fn report() -> String {
        let mut draws = std::mem::take(&mut *DRAWS.lock().unwrap());
        let count = draws.len();
        if count == 0 { return "no Metal timestamps".into(); }
        let [gpu,wall] = [0,1].map(|i| {
            draws.sort_unstable_by(|a,b| a[i].total_cmp(&b[i]));
            draws[(count * 95).div_ceil(100)-1][i] * 1000.
        });
        format!("draws={count} gpu_p95_ms={gpu:.2} mix_p95_ms={wall:.2}")
    }
}
#[cfg(debug_assertions)]
pub(super) use timings::report as timing_report;

struct Inputs {
    scheduled: Stamp<Motion>,
    video: [Stamp<Vec<u8>>; SOURCES],
    motion: [Stamp<Vec<u8>>; SOURCES],
    text: [Stamp<[u8]>; SOURCES],
}

impl Inputs {
    const EMPTY: Self = Self {
        scheduled: Stamp::EMPTY,
        video: [Stamp::EMPTY; SOURCES],
        motion: [Stamp::EMPTY; SOURCES],
        text: [Stamp::EMPTY; SOURCES],
    };
}

// Keep in sync with interactive_mix.metal. All vectors are 16 bytes and the
// Metal buffer starts at offset zero. No Rust padding or pointer fields.
type Vector = [f32; 4];
#[repr(C)]
#[derive(Clone, Copy)]
struct Layer {
    source: Vector,
    destination: Vector,
    rotation: Vector,
    flip: Vector,
    reveal: Vector,
    grade: Vector,
    shadows: Vector,
    midtones: Vector,
    highlights: Vector,
    flags: [u32; 4],
    effects: [[Vector; 2]; 8],
    curves: [Vector; 256],
}

#[repr(C)]
struct Frame {
    counts: [u32; 4],
    opacity: Vector,
    layers: [Layer; LAYERS],
}
const _: () = assert!(size_of::<Frame>() == 32 + LAYERS * 282 * 16);

// Pipeline IDs shared with interactive_mix.inc. Keep selection beside the
// typed layer fields so changes to the uniform layout cannot bypass a grade.
impl Frame {
    fn pipeline(&self, graphics: bool) -> i32 {
        let [_, _, videos, layers] = self.counts;
        if videos != layers {
            return 0;
        }
        let first = &self.layers[0];
        if self.layers[..videos as usize].iter().all(Layer::neutral) {
            return 1;
        }
        if videos == 1 && !graphics && first.flags[1] == 0 && first.flags[2] == 0 {
            return 2;
        }
        0
    }
}

unsafe extern "C" {
    #[cfg(debug_assertions)]
    fn producer_interactive_mix_error() -> *const std::ffi::c_char;
    fn producer_interactive_submit(
        shader: *const u8,
        params: *const Frame,
        len: usize,
        clips: *const Source,
        overlays: *const Source,
        output: *mut u8,
        pipeline: i32,
        result: *mut *mut std::ffi::c_void,
        motion: *const NativeMotion,
        token: *mut *mut std::ffi::c_void,
    ) -> i32;
    fn producer_interactive_finish(
        token: *mut std::ffi::c_void,
        result: *mut *mut std::ffi::c_void,
    ) -> i32;
}

fn completed(ok: i32) -> bool {
    #[cfg(debug_assertions)]
    if ok == 0 {
        use std::io::Write;
        static REPORT: std::sync::Once = std::sync::Once::new();
        REPORT.call_once(|| {
            if std::env::var_os("PRODUCER_DEV_MOTION_BENCH").is_none()
                || std::env::var_os("PRODUCER_NATIVE_ROOM_HOME").is_none()
            {
                return;
            }
            let path = crate::workspace_root().join("metal-error.txt");
            if let Ok(mut log) = std::fs::File::create_new(path) {
                // SAFETY: the native diagnostic is a nonnull nul-terminated
                // string owned by this thread until the next draw.
                let message = unsafe { std::ffi::CStr::from_ptr(producer_interactive_mix_error()) };
                let _ = log.write_all(message.to_bytes());
            }
        });
    }
    ok != 0
}

/// Can be called from a worker before any media has been opened.
pub(super) fn warm() -> bool {
    // SAFETY: a null frame only compiles the static, nul-terminated shader.
    unsafe {
        completed(producer_interactive_submit(
            SHADER.as_ptr(),
            std::ptr::null(),
            0,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null_mut(),
        ))
    }
}

impl Layer {
    // Single video with no grade or effects. Transform, wipe, fades and
    // overlay opacity still run in the specialized kernel.
    fn neutral(&self) -> bool {
        self.grade[..3] == [1.; 3] && self.flags[..3] == [0; 3]
    }

    fn color(
        &mut self,
        grade: &Grade,
        effects: &[Effect],
        clip: Option<(&Clip, u64)>,
    ) -> bool {
        let keyed = |name: &str, default: f64| {
            if let Some((clip, at)) = clip {
                if clip.transform.keys.iter().any(|k| k.property == name) {
                    return clip.transform.sample(name, at);
                }
            }
            default
        };
        self.grade[0] = grade.exposure.exp2() as f32;
        self.grade[1] = 1. + keyed("contrast", grade.contrast) as f32;
        self.grade[2] = 1. + keyed("saturation", grade.saturation) as f32;
        let balance = |stops: [f64; 3]| {
            let mut colors = [0.; 4];
            for (i, shift) in [grade.warmth, -grade.tint, -grade.warmth].into_iter().enumerate() {
                colors[i] = (stops[i] + 0.24 * shift).clamp(-1., 1.) as f32;
            }
            colors
        };
        self.shadows = balance(grade.shadows);
        self.midtones = balance(grade.midtones);
        self.highlights = balance(grade.highlights);
        self.flags[0] = u32::from(
            [self.shadows, self.midtones, self.highlights]
                .into_iter()
                .any(|v| v != [0.; 4]),
        );

        let c = &grade.curves;
        for (i, points) in [&c.luma, &c.red, &c.green, &c.blue].into_iter().enumerate() {
            if points.iter().all(|[x, y]| x == y) {
                continue;
            }
            self.flags[1] |= 1 << i;
            let spline = curves::spline(points);
            // Y is indexed by video-range code 16..235, RGB by 0..255.
            let last = if i == 0 { 219 } else { 255 };
            for (k, entry) in self.curves[..=last].iter_mut().enumerate() {
                entry[i] = curves::sample(&spline, k as f64 / last as f64).clamp(0., 1.) as f32;
            }
        }
        // In order, like render/creative.rs. Spatial filters with a large
        // neighborhood must go through the software renderer.
        for (i, fx) in effects.iter().filter(|fx| !fx.bypass && fx.amount > 0.).enumerate() {
            let Some([eq, tint]) = self.effects.get_mut(i) else {
                return false;
            };
            let v = fx.amount as f32;
            *eq = [1., 0., 1., 1.];
            match fx.kind.as_str() {
                "mono" => eq[2] = 1. - v,
                "warm" | "cool" => {
                    let t = if fx.kind == "warm" { 12. } else { -12. };
                    tint[0] = -v * t / 224.;
                    tint[1] = -tint[0];
                }
                "vivid" => *eq = [1. + 0.16 * v, 0., 1. + 0.65 * v, 1.],
                "punch" => *eq = [1. + 0.42 * v, 0., 1. + 0.18 * v, 1.],
                "fade" => *eq = [1. - 0.30 * v, 0.09 * v, 1. - 0.24 * v, 1.],
                "lift" => eq[3] = 1. + 0.8 * v,
                "noir" => *eq = [1. + 0.45 * v, -0.035 * v, 1. - v, 1.],
                "teal" => *tint = [v * 10. / 224., -v * 18. / 224., 0., 0.],
                "vignette" => tint[2] = v * 1.1,
                _ => return false,
            }
            self.flags[2] += 1;
        }
        true
    }

    fn picture(&mut self, clip: &Clip, image: Source, portrait: bool, at: u64, w: usize, h: usize) -> bool {
        let c = render::picture_clip(clip);
        let t = at.saturating_sub(c.start);
        let source = c.source_in.saturating_add(t);
        let m = &c.transform;
        if !self.color(&c.grade, &m.effects, Some((&c, source))) {
            return false;
        }
        let crop = if portrait { c.portrait.unwrap_or(c.crop) } else { c.crop };
        let (iw, ih) = (f64::from(image.width), f64::from(image.height));
        let even = |size: f64| (size * 0.5).floor().max(1.) * 2.;
        let (cw, ch) = (even(iw * crop.w), even(ih * crop.h));
        let anchor = |p: f64| (p.round() * 0.5).floor() * 2.;
        let x = anchor(iw * crop.x).min(iw - cw);
        let y = anchor(ih * crop.y).min(ih - ch);
        let (w,h) = (w as f64, h as f64);
        let factor = if m.fit { (w / cw).min(h / ch) } else { (w / cw).max(h / ch) };
        let bw = even((factor * cw).round()).min(w);
        let bh = even((factor * ch).round()).min(h);
        let sw = (bw / factor).min(cw);
        let sh = (bh / factor).min(ch);
        self.source = [
            ((x + 0.5 * (cw - sw)) / iw) as f32,
            ((y + 0.5 * (ch - sh)) / ih) as f32,
            (sw / iw) as f32,
            (sh / ih) as f32,
        ];
        let plan = MotionPlan::new(&m.animation, c.duration);
        let sample = |name| m.sample(name, source);
        let theta = (sample("rotation") + plan.angle.value(t)).to_radians();
        self.rotation = [theta.cos() as f32, theta.sin() as f32, bw as f32, bh as f32];
        self.flip = [
            if m.flip_x { -1. } else { 1. },
            if m.flip_y { -1. } else { 1. },
            1., 0.,
        ];
        let mut scale = sample("scale");
        let mut alpha = sample("opacity") * (1. + plan.opacity.value(t)).clamp(0., 1.);
        if t < c.video_in {
            alpha *= t as f64 / c.video_in as f64;
        }
        if c.video_out > 0 {
            alpha *= (c.duration.saturating_sub(t) as f64 / c.video_out as f64).min(1.);
        }
        let mut slide = None;
        if let Some(tr) = c.transition.as_ref().filter(|tr| t < tr.frames) {
            let mut p = t as f64 / tr.frames as f64;
            if tr.curve == TransitionCurve::Ease {
                p = p * p * (3. - 2. * p);
            }
            match tr.kind.as_str() {
                "dissolve" => alpha *= p,
                "slide" => slide = Some((tr.direction, p)),
                "zoom" => {
                    scale *= 1. + 0.35 * (1. - p);
                    alpha *= p;
                }
                "dip" | "flash" => {
                    self.flip[2] = p as f32;
                    self.flip[3] = if tr.kind == "flash" { 1. } else { 0. };
                }
                "wipe" => {
                    self.flags[3] = 1;
                    let p = p as f32;
                    self.reveal = match tr.direction {
                        WipeDirection::Right => [1., 0., 0., p],
                        WipeDirection::Left => [-1., 0., 1., p],
                        WipeDirection::Down => [0., 1., 0., p],
                        WipeDirection::Up => [0., -1., 1., p],
                    };
                }
                _ => return false,
            }
        }
        self.grade[3] = alpha.clamp(0., 1.) as f32;
        let scaled = |base: f64, value: f64| (base * (scale * value).min(3.) / 2.).round().max(1.) * 2.;
        let dw = scaled(bw, sample("width") * (1. + plan.width.value(t)));
        let dh = scaled(bh, sample("height") * (1. + plan.height.value(t)));
        let mut left = w * (sample("x") + plan.x.value(t)) - dw / 2.;
        let mut top = h * (sample("y") + plan.y.value(t)) - dh / 2.;
        if let Some((dir, p)) = slide {
            match dir {
                WipeDirection::Right => left = -dw + p * (dw + left),
                WipeDirection::Left => left = w + p * (left - w),
                WipeDirection::Down => top = -dh + p * (dh + top),
                WipeDirection::Up => top = h + p * (top - h),
            }
        }
        self.destination = [left as f32, top as f32, 1. / dw as f32, 1. / dh as f32];
        // A 1:1 source already has one chroma sample per output cell.
        // Linear sampling each luma center would blur even a plain cut.
        if self.flags[3] == 0 && iw == w && ih == h && dw == w && dh == h
            && left == 0. && top == 0. && theta == 0. && !m.flip_x && !m.flip_y
            && self.source == [0., 0., 1., 1.]
        {
            self.flags[3] = 2;
        }
        true
    }
}

type VideoInput<'a> = (&'a Clip, Arc<Vec<u8>>, (usize, usize));
type MotionInput = (Arc<Vec<u8>>, usize, usize, f32);
type TextInput = (Arc<[u8]>, usize, usize, f32);

// The native block owns all resources after submission. Only the resolver
// can create an immutable platform Frame, after checking the command status.
pub(super) enum Submission {
    Ready(Mixed),
    Pending(Ticket),
}

pub(super) struct Ticket {
    token: Option<std::ptr::NonNull<std::ffi::c_void>>,
    size: (usize, usize),
    #[cfg(debug_assertions)]
    started: Option<std::time::Instant>,
    #[cfg(debug_assertions)]
    scheduled: bool,
}

// SAFETY: the native reference is uniquely owned by this handle. It can be
// consumed on any worker and never points into borrowed Rust storage.
unsafe impl Send for Ticket {}

impl Drop for Ticket {
    fn drop(&mut self) {
        if let Some(token) = self.token.take() {
            // SAFETY: a null destination releases exactly one retain without
            // waiting. Metal keeps its independent retain through completion.
            unsafe { producer_interactive_finish(token.as_ptr(), std::ptr::null_mut()); }
        }
    }
}

fn surface(pixel: *mut std::ffi::c_void, (width, height): (usize, usize)) -> Option<Mixed> {
    let ptr = std::ptr::NonNull::new(pixel)?;
    Some(Mixed::Surface(Arc::new(crate::platform::Frame {
        ptr, width, height, at: 0., generation: 0,
    })))
}

impl Submission {
    pub(super) fn finish(self) -> Option<Mixed> {
        let mut ticket = match self {
            Self::Ready(mixed) => return Some(mixed),
            Self::Pending(ticket) => ticket,
        };
        let token = ticket.token.take()?;
        let mut pixel = std::ptr::null_mut();
        // SAFETY: finish consumes the sole token even on failure. Only success
        // transfers a completed, retained NV12 pixel buffer to this caller.
        if !completed(unsafe { producer_interactive_finish(token.as_ptr(), &mut pixel) }) {
            return None;
        }
        #[cfg(debug_assertions)]
        if let Some(t) = ticket.started { timings::record(t); }
        #[cfg(debug_assertions)]
        if ticket.scheduled { SCHEDULED.fetch_add(1, std::sync::atomic::Ordering::Relaxed); }
        surface(pixel, ticket.size)
    }
}

/// The normal path writes both planes directly into an IOSurface. Keep the
/// packed path for machines that cannot supply writable CoreVideo textures.
pub(super) fn mix_owned(
    e: &Edit,
    at: u64,
    portrait: bool,
    full: bool,
    clips: &[VideoInput<'_>],
    motion: &[MotionInput],
    text: &[TextInput],
) -> Option<super::playback::Mixed> {
    mix_scheduled(e, at, portrait, full, clips, motion, text, None)
}

pub(super) fn mix_scheduled(
    e: &Edit,
    at: u64,
    portrait: bool,
    full: bool,
    clips: &[VideoInput<'_>],
    motion: &[MotionInput],
    text: &[TextInput],
    scheduled: Option<&Arc<Motion>>,
) -> Option<super::playback::Mixed> {
    submit(e, at, portrait, full, clips, motion, text, scheduled, false)?.finish()
}

pub(super) fn submit(
    e: &Edit,
    at: u64,
    portrait: bool,
    full: bool,
    clips: &[VideoInput<'_>],
    motion: &[MotionInput],
    text: &[TextInput],
    scheduled: Option<&Arc<Motion>>,
    deferred: bool,
) -> Option<Submission> {
    let offset = usize::from(scheduled.is_some());
    if scheduled.is_some_and(|m| m.size != render::size(portrait, full) || !motion.is_empty()) ||
        clips.len() > SOURCES || motion.len() + text.len() + offset > OVERLAYS {
        return None;
    }
    let mut stamps = [0; SOURCES + OVERLAYS];
    let mut video = Vec::with_capacity(clips.len());
    let mut overlays = Vec::with_capacity(motion.len() + text.len());
    {
        static RECENT: [Mutex<Inputs>; 2] = [const { Mutex::new(Inputs::EMPTY) }; 2];
        let mut inputs = RECENT[usize::from(portrait)].lock().ok()?;
        if let Some(job) = scheduled {
            stamps[SOURCES] = inputs.scheduled.observe(job);
        }
        for (i, (clip, pixels, (w, h))) in clips.iter().enumerate() {
            stamps[i] = inputs.video[i].observe(pixels);
            video.push((*clip, pixels.as_slice(), *w, *h));
        }
        for (i, (pixels, w, h, alpha)) in motion.iter().enumerate() {
            stamps[SOURCES + i] = inputs.motion[i].observe(pixels);
            overlays.push((pixels.as_slice(), *w, *h, *alpha));
        }
        for (i, (pixels, w, h, alpha)) in text.iter().enumerate() {
            stamps[SOURCES + offset + motion.len() + i] = inputs.text[i].observe(pixels);
            overlays.push((pixels.as_ref(), *w, *h, *alpha));
        }
        // A Weak<[u8]> retains the allocation. Drop absent text immediately
        // so subsequent caption rendering can reclaim the raster cache.
        for entry in &mut inputs.text[text.len()..] {
            entry.image = None;
        }
    }
    let (w, h) = render::size(portrait, full);
    let mut pixel = std::ptr::null_mut();
    let job = scheduled.map(|m| m.native());
    #[cfg(debug_assertions)]
    let start = timings::start();
    let mut token = std::ptr::null_mut();
    let pending = if deferred { &mut token as *mut _ } else { std::ptr::null_mut() };
    if mix_into(e,at,portrait,full,&video,&overlays,stamps,&mut [],&mut pixel,job.as_ref(),pending) {
        if deferred {
            return Some(Submission::Pending(Ticket {
                token: Some(std::ptr::NonNull::new(token)?),
                size: (w,h),
                #[cfg(debug_assertions)]
                started: start,
                #[cfg(debug_assertions)]
                scheduled: job.is_some(),
            }));
        }
        #[cfg(debug_assertions)]
        if let Some(t) = start { timings::record(t); }
        #[cfg(debug_assertions)]
        if job.is_some() { SCHEDULED.fetch_add(1, std::sync::atomic::Ordering::Relaxed); }
        // Native transfers one retain only after the command has completed.
        return surface(pixel, (w,h)).map(Submission::Ready);
    }
    if job.is_some() { return None; }
    let mut out = Arc::<[u8]>::new_uninit_slice(w * h * 3 / 2);
    if !mix_into(
        e,
        at,
        portrait,
        full,
        &video,
        &overlays,
        stamps,
        Arc::get_mut(&mut out)?,
        std::ptr::null_mut(),
        None,
        std::ptr::null_mut(),
    ) {
        return None;
    }
    // SAFETY: native success means the completed kernel initialized the
    // entire output and copied back both planes. Failure drops uninit bytes.
    Some(Submission::Ready(Mixed::Bytes(unsafe { out.assume_init() })))
}

// Unstamped callers always upload their borrowed pixels.
#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn mix(
    e: &Edit,
    at: u64,
    portrait: bool,
    full: bool,
    clips: &[(&Clip, &[u8], usize, usize)],
    overlays: &[(&[u8], usize, usize, f32)],
    out: &mut [u8],
) -> bool {
    // SAFETY: mix_into only overwrites bytes with initialized u8 values.
    let dst = unsafe { std::slice::from_raw_parts_mut(out.as_mut_ptr().cast(), out.len()) };
    mix_into(
        e,
        at,
        portrait,
        full,
        clips,
        overlays,
        [0; SOURCES + OVERLAYS],
        dst,
        std::ptr::null_mut(),
        None,
        std::ptr::null_mut(),
    )
}

fn mix_into(
    e: &Edit,
    at: u64,
    portrait: bool,
    full: bool,
    clips: &[(&Clip, &[u8], usize, usize)],
    overlays: &[(&[u8], usize, usize, f32)],
    stamps: [u64; SOURCES + OVERLAYS],
    out: &mut [MaybeUninit<u8>],
    surface:*mut *mut std::ffi::c_void,
    job: Option<&NativeMotion>,
    token: *mut *mut std::ffi::c_void,
) -> bool {
    let (w, h) = render::size(portrait, full);
    let offset = usize::from(job.is_some());
    if clips.len() > SOURCES || overlays.len() + offset > OVERLAYS || (surface.is_null() && out.len() < w * h * 3 / 2) {
        return false;
    }
    // SAFETY: the entire uniform block consists of f32 and u32 arrays.
    let mut frame: Frame = unsafe { std::mem::zeroed() };
    frame.counts = [w as u32, h as u32, clips.len() as u32, clips.len() as u32];
    let mut video = [Source::EMPTY; SOURCES];
    for (i, &(clip, bytes, iw, ih)) in clips.iter().enumerate() {
        // Direct pictures are tightly packed. The bitmap path preserves
        // straight alpha. Video is always a pair of NV12 planes.
        let rgba = iw.checked_mul(ih).and_then(|n|n.checked_mul(4)) == Some(bytes.len());
        let Some(image) = Source::image(bytes, iw, ih, !rgba) else {
            return false;
        };
        video[i] = image;
        video[i].stamp = stamps[i];
        if !frame.layers[i].picture(clip, image, portrait, at, w, h) {
            return false;
        }
        if rgba { frame.layers[i].flags[3] |= 4; }
    }
    for title in e.titles.iter().filter(|t| {
        t.kind == "adjustment"
            && t.start <= at
            && t.end() > at
            && !t.style.bypass
            && t.style.opacity > 0.
    }) {
        let Some(layer) = frame.layers.get_mut(frame.counts[3] as usize) else {
            return false;
        };
        if !layer.color(&title.style.grade, &title.style.effects, None) {
            return false;
        }
        layer.grade[3] = title.style.opacity as f32;
        frame.counts[3] += 1;
    }
    let mut graphics = [Source::EMPTY; OVERLAYS];
    if job.is_some() {
        graphics[0].stamp = stamps[SOURCES];
        frame.opacity[0] = 1.;
    }
    for (i, &(bytes, iw, ih, alpha)) in overlays.iter().enumerate() {
        let i = i + offset;
        let Some(image) = Source::image(bytes, iw, ih, false) else {
            return false;
        };
        graphics[i] = image;
        graphics[i].stamp = stamps[SOURCES + i];
        frame.opacity[i] = alpha.clamp(0., 1.);
    }
    // SAFETY: row sizes were checked above. Native copies every input while
    // encoding. Packed outputs always complete before returning. A deferred
    // draw returns a retained token, never a pointer to an unfinished image.
    unsafe {
        completed(producer_interactive_submit(
            SHADER.as_ptr(),
            &frame,
            size_of::<Frame>(),
            video.as_ptr(),
            graphics.as_ptr(),
            if surface.is_null(){out.as_mut_ptr().cast()}else{std::ptr::null_mut()},
            frame.pipeline(job.is_some() || !overlays.is_empty()),
            surface,
            job.map_or(std::ptr::null(), std::ptr::from_ref),
            token,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use producer_production_contract::editorial::{Keyframe, Transition, TransitionAlignment};

    #[test]
    fn reuse_tracks_immutable_pixels_across_recycling_and_slot_changes() {
        let mut slot = Stamp::EMPTY;
        let mut art = Arc::<[u8]>::from([1, 2, 3, 4]);
        let first = slot.observe(&art);
        assert_ne!(first, 0);
        assert_eq!(slot.observe(&art.clone()), first);
        // get_mut must not recycle a texture whose stamp is still valid.
        assert!(Arc::get_mut(&mut art).is_none());
        Arc::make_mut(&mut art)[2] = 42;
        let changed = slot.observe(&art);
        assert_ne!(first, changed);
        let mut motion = Stamp::EMPTY;
        let third = motion.observe(&Arc::new(vec![1, 2, 42, 4]));
        assert_ne!(third, changed);
        // A reused allocation in the raster cache has a different owner.
        drop(art);
        assert_ne!(slot.observe(&Arc::<[u8]>::from([1, 2, 42, 4])), changed);
    }

    #[test]
    fn single_grade_never_skips_a_layer_curve_or_effect() {
        // SAFETY: Frame contains only float and integer arrays.
        let mut f: Frame = unsafe { std::mem::zeroed() };
        f.counts = [1920, 1080, 1, 1];
        f.layers[0].grade = [1., 1., 1., 1.];
        assert_eq!(f.pipeline(false), 1);
        f.layers[0].flags[0] = 1;
        assert_eq!(f.pipeline(false), 2);
        assert_eq!(f.pipeline(true), 0);
        for flag in [1, 2] {
            f.layers[0].flags[flag] = 1;
            assert_eq!(f.pipeline(false), 0);
            f.layers[0].flags[flag] = 0;
        }
        f.counts[3] = 2;
        assert_eq!(f.pipeline(false), 0);
        f.counts[2] = 2;
        assert_eq!(f.pipeline(false), 0);
    }

    #[test]
    #[ignore = "requires a Metal device"]
    fn metal_single_grade_matches_general_pass() {
        assert!(warm());
        let e = Edit::default();
        let mut c = Clip { duration: 15, ..Default::default() };
        c.grade.contrast = 0.05;
        c.grade.saturation = 0.07;
        c.grade.warmth = 0.015;
        c.grade.shadows = [0.12, -0.05, -0.07];
        let pixels = Arc::new((0..64*32*3/2).map(|i| (i*53%251) as u8).collect::<Vec<_>>());
        let art: TextInput = (Arc::from([0u8; 4]), 1, 1, 1.);
        for portrait in [false, true] {
            let sample = |text: &[TextInput]| {
                let frame = mix_owned(&e, 0, portrait, true, &[(&c, pixels.clone(), (64, 32))], &[], text).unwrap();
                assert!(matches!(frame, super::super::playback::Mixed::Surface(_)));
                frame.readback().unwrap()
            };
            let primary = sample(&[]);
            let general = sample(std::slice::from_ref(&art));
            assert_eq!(primary.len(), general.len());
            let max_delta = primary.iter().zip(general.iter()).map(|(a, b)| a.abs_diff(*b)).max();
            assert!(max_delta.unwrap() <= 1, "primary grade mismatch {max_delta:?}");
        }
    }

    #[test]
    fn neutral_pipeline_preserves_geometry_but_excludes_color_operations() {
        let mut c = Clip {
            duration: 10,
            ..Default::default()
        };
        c.crop.w = 0.75;
        let image = Source {
            width: 1920,
            height: 1080,
            ..Source::EMPTY
        };
        let neutral = |c: &Clip| {
            // SAFETY: all fields are integer and float arrays.
            let mut layer: Layer = unsafe { std::mem::zeroed() };
            assert!(layer.picture(c, image, false, 0, 1920, 1080));
            layer.neutral()
        };
        assert!(neutral(&c));
        c.grade.warmth = 0.1;
        assert!(!neutral(&c));
        c.grade.warmth = 0.;
        c.grade.curves.red = vec![[0., 0.], [0.5, 0.7], [1., 1.]];
        assert!(!neutral(&c));
        c.grade.curves.red.clear();
        c.transform.effects.push(Effect {
            kind: "mono".into(),
            amount: 1.,
            bypass: false,
        });
        assert!(!neutral(&c));
        c.transform.effects[0].bypass = true;
        assert!(neutral(&c));
    }

    #[test]
    #[ignore = "requires a Metal device"]
    fn metal_async_mixes_preserve_order_and_allow_cancellation() {
        assert!(warm());
        let e = Edit::default();
        let c = Clip { duration: 30, ..Default::default() };
        for portrait in [false, true] {
            let queue = |y| {
                let pixels = Arc::new(vec![y, y, y, y, 128, 128]);
                let item = submit(&e, 0, portrait, true, &[(&c, pixels, (2, 2))],
                                  &[], &[], None, true).unwrap();
                assert!(matches!(item, Submission::Pending(_)));
                item
            };
            // Drop the source owner immediately, cancel a draw, force slot
            // reuse, then resolve in reverse order on a different worker.
            let first = queue(51);
            drop(queue(99));
            let last = queue(179);
            std::thread::spawn(move || {
                for (draw, level) in [(last, 179), (first, 51)] {
                    let bytes = draw.finish().unwrap().readback().unwrap();
                    assert!(bytes[..1920 * 1080].iter().all(|&v| v == level));
                }
            }).join().unwrap();
        }
    }

    #[test]
    #[ignore = "requires a Metal device"]
    fn metal_held_pixels_regrade_and_refresh_when_inputs_change() {
        assert!(warm());
        let e = Edit::default();
        let mut c = Clip {
            duration: 15,
            ..Default::default()
        };
        let mut pixels = Arc::new(vec![100, 100, 100, 100, 128, 128]);
        for portrait in [false, true] {
            let sample = |c: &Clip, v: &Arc<Vec<u8>>| {
                let result = mix_owned(&e, 0, portrait, true, &[(c, v.clone(), (2, 2))], &[], &[]).unwrap();
                assert!(matches!(result,super::super::playback::Mixed::Surface(_)), "expected direct IOSurface");
                result.readback().unwrap()
            };
            let initial = sample(&c, &pixels);
            assert_eq!(initial[0], pixels[0]);
            c.grade.exposure = -1.;
            let darker = sample(&c, &pixels);
            assert!(darker[0] < initial[0]);
            c.grade.exposure = 0.;
            assert_eq!(sample(&c, &pixels), initial);
            Arc::make_mut(&mut pixels)[..4].fill(initial[0] + 20);
            assert_eq!(sample(&c, &pixels)[0], initial[0] + 20);
        }
    }

    #[test]
    #[ignore = "requires a Metal device"]
    fn metal_still_alpha_transform_and_same_size_video_switch() {
        assert!(warm());
        let edit=Edit::default();
        let mut clip=Clip { duration: 30, ..Default::default() };
        let nv12=[100,100,100,100,128,128];
        let white=[255,255,255,128].repeat(4);
        let transparent=[255,0,100,0].repeat(4);
        for portrait in [true,false] {
            let (w,h)=render::size(portrait,false);
            let mut out=vec![0;w*h*3/2];
            let video=(&clip,&nv12[..],2,2);
            let clear=(&clip,&transparent[..],2,2);
            let overlay=(&clip,&white[..],2,2);
            assert!(mix(&edit,0,portrait,false,&[video,clear,clear,clear,overlay],&[],&mut out));
            assert!(out[0].abs_diff(168)<=1);
            assert!(mix(&edit,1,portrait,false,&[overlay],&[],&mut out));
            assert_eq!(out[0],126);
            assert!(mix(&edit,2,portrait,false,&[video],&[],&mut out));
            assert_eq!(out[0],100);
            clip.transform.scale=0.5;
            assert!(mix(&edit,3,portrait,false,&[(&clip,&white,2,2)],&[],&mut out));
            assert_eq!(out[0],16);
            assert_eq!(out[w*h/2+w/2],126);
            clip.transform.scale=1.;
        }
    }

    #[test]
    fn invalid_images_and_unsupported_edits_fall_back_without_touching_output() {
        assert!(Source::image(&[0; 5], 2, 2, true).is_none());
        assert!(Source::image(&[0; 6], 2, 2, true).is_some());
        assert!(Source::image(&[0; 8], 1, 2, true).is_none());
        assert!(Source::image(&[0; 3], 1, 1, false).is_none());
        let mut clip = Clip::default();
        clip.transform.effects.push(Effect {
            kind: "blur".into(),
            amount: 0.25,
            bypass: false,
        });
        let mut out = vec![42; 960 * 540 * 3 / 2];
        assert!(!mix(&Edit::default(), 0, false, false, &[(&clip,&[0;6],2,2)], &[], &mut out));
        assert!(out.iter().all(|&v| v == 42));
    }

    #[test]
    fn sampled_parameters_follow_projected_source_time_and_portrait_framing() {
        let mut clip = Clip {
            start: 100,
            source_in: 12,
            duration: 50,
            transition: Some(Transition {
                kind: "dissolve".into(),
                alignment: TransitionAlignment::Center,
                frames: 10,
                ..Default::default()
            }),
            ..Default::default()
        };
        clip.grade.contrast = 0.2;
        clip.grade.curves.luma = vec![[0.,0.], [0.5,0.7], [1.,1.]];
        for (at, value) in [(10,0.), (14,1.)] {
            clip.transform.keys.push(Keyframe {
                property: "contrast".into(),
                at, value,
                easing: "linear".into(),
            });
        }
        let image = Source { width: 1920, height: 1080, ..Source::EMPTY };
        // SAFETY: only arrays of numeric primitives.
        let mut layer: Layer = unsafe { std::mem::zeroed() };
        assert!(layer.picture(&clip,image,true,100,1080,1920));
        assert_eq!(layer.grade, [1.,1.5,1.,0.5]);
        assert_eq!(layer.flags[1], 1);
        assert!((layer.curves[110][0]-0.7).abs() < 0.01);
        assert!((layer.source[2] - (9.0f32/16.).powi(2)).abs() < 0.001);
        assert_eq!(layer.source[3], 1.);
    }

    #[test]
    #[ignore = "requires a Metal device"]
    fn metal_blends_straight_alpha_and_clears_empty_frames_in_both_views() {
        assert!(warm());
        for portrait in [false,true] {
            let edit = Edit::default();
            let clip = Clip { duration: 30, ..Default::default() };
            let source = [100,100,100,100,128,128];
            let (w,h) = render::size(portrait,true);
            let mut out = vec![0; w*h*3/2];
            let (luma,chroma) = (w*h, w*h/2);
            assert!(mix(&edit,0,portrait,true,&[(&clip,&source,2,2)],&[],&mut out));
            assert_eq!(out[..luma], vec![100; luma]);
            assert_eq!(out[luma..], vec![128; chroma]);
            assert!(mix(&edit,1,portrait,true,&[],&[(&[255,255,255,128],1,1,1.)],&mut out));
            assert_eq!(out[..luma], vec![126; luma]);
            assert!(mix(&edit,2,portrait,true,&[],&[],&mut out));
            assert_eq!(out[..luma], vec![16; luma]);
            assert_eq!(out[luma..], vec![128; chroma]);
        }
    }
}
