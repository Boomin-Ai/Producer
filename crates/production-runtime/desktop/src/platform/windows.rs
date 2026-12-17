//! Windows presentation over the shared Studio control and program clock.
use super::{
    AudioConsumer, Draw, GradeSlots, GraphSpec, InputShared, ScreenCaptureTarget, Shared, TextSpec,
};
use anyhow::{bail, ensure, Context, Result};
use producer_native_media::boundary::OutputSize;
use std::{
    ffi::CStr,
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::Instant,
};

#[path="windows_encoder.rs"]
mod encoder;
pub(crate) use encoder::Encoder as WindowsEncoder;
use encoder::{Destination,Encoder,Track};
#[path = "capture.rs"]
mod capture;
#[path = "windows_graph.rs"]
mod graph;
pub(crate) use graph::{MotionShapes, motion_world};
#[path = "movie.rs"]
mod movie;
pub(super) use capture::Input;
pub(crate) use movie::ffmpeg;
pub use movie::{Movie, MovieAudio};

pub fn host_time() -> f64 {
    static NOW: OnceLock<Instant> = OnceLock::new();
    1. + NOW.get_or_init(Instant::now).elapsed().as_secs_f64()
}

pub fn opaque_controls_preferred() -> bool {
    use windows::Win32::UI::Accessibility::{HIGHCONTRASTW,HCF_HIGHCONTRASTON};
    use windows::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW,SPI_GETHIGHCONTRAST,SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS};
    let mut setting=HIGHCONTRASTW::default();
    setting.cbSize=std::mem::size_of_val(&setting) as u32;
    unsafe {SystemParametersInfoW(SPI_GETHIGHCONTRAST,setting.cbSize,Some((&mut setting as *mut HIGHCONTRASTW).cast()),SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)).is_ok() && setting.dwFlags.contains(HCF_HIGHCONTRASTON)}
}
pub fn camera_inventory_revision()->u64 {
    use std::sync::{Once,atomic::{AtomicU64,Ordering}};
    static START:Once=Once::new();
    static REV:AtomicU64=AtomicU64::new(0);
    START.call_once(|| {std::thread::spawn(|| {
        let mut previous=Vec::new();
        loop {
            if let Ok(devices)=crate::camera_mf::list() {
                let mut ids:Vec<_>=devices.into_iter().map(|d|d.id).collect();
                ids.sort();
                if ids!=previous {previous=ids;REV.fetch_add(1,Ordering::Release);}
            }
            std::thread::sleep(std::time::Duration::from_secs(2));
        }
    });});
    REV.load(Ordering::Acquire)
}
pub fn cameras() -> serde_json::Value {
    let devices = crate::camera_mf::list().unwrap_or_default();
    let preferred = capture::default_camera(&devices);
    serde_json::Value::Array(
        devices
            .iter()
            .map(|d| {
                serde_json::json!({
                    "id": d.id,
                    "name": d.label,
                    "default": preferred.is_some_and(|current| current.id == d.id),
                })
            })
            .collect(),
    )
}

pub fn microphones() -> serde_json::Value {
    capture::microphones()
}

pub fn camera_controls(_: &str, _: i32, _: i32) -> serde_json::Value {
    serde_json::Value::Null
}

pub fn camera_effects() {}

pub fn preview_clip(path: &Path) -> Result<()> {
    crate::desktop_os::open(path)
}

pub struct Frame {
    pub bgra: Box<[u8]>,
    pub at: f64,
    pub generation: u64,
    pub width: usize,
    pub height: usize,
}

impl Frame {
    #[cfg(test)]
    pub fn write_stage_packet(&self, packet: &mut Vec<u8>) -> bool {
        let (w,h)=(self.width,self.height);
        if !Self::valid_stage_size(w,h) {return false;}
        packet.clear();
        packet.extend_from_slice(&(w as u16).to_le_bytes());
        packet.extend_from_slice(&(h as u16).to_le_bytes());
        packet.resize(4+w*h*3/2,128);
        let (y,uv)=packet[4..].split_at_mut(w*h);
        for (i,c) in self.bgra.chunks_exact(4).enumerate(){
            let l=0.299*c[2] as f32+0.587*c[1] as f32+0.114*c[0] as f32;
            y[i]=l.round() as u8;
            if i%2==0 && (i/w)%2==0 {
                let j=i/w/2*w+i%w;
                uv[j]=(128.+(c[0] as f32-l)/1.772).round() as u8;
                uv[j+1]=(128.+(c[2] as f32-l)/1.402).round() as u8;
            }
        }
        true
    }
    pub fn valid_stage_size(w:usize,h:usize)->bool { (2..=4096).contains(&w) && (2..=4096).contains(&h) && (w|h)%2==0 && w*h<=8_847_360 }
    pub fn stage(nv12:&[u8],width:usize,height:usize)->Option<Self>{
        if !Self::valid_stage_size(width,height) || nv12.len()!=width*height*3/2 {return None;}
        let mut pixels=Vec::with_capacity(width*height*4);
        let (y,uv)=nv12.split_at(width*height);
        for (i,&luma) in y.iter().enumerate(){
            let chroma=(i/width/2)*width+(i%width & !1);
            let u=uv[chroma] as f32-128.;let v=uv[chroma+1] as f32-128.;let l=luma as f32;
            pixels.extend_from_slice(&[(l+1.772*u) as u8,(l-0.344136*u-0.714136*v) as u8,(l+1.402*v) as u8,255]);
        }
        Some(Self::new(pixels,width,height,host_time(),0))
    }
    pub fn guest(bgra: &[u8], width: usize, height: usize) -> Option<Self> {
        (width > 0
            && height > 0
            && width.max(height) <= 1920
            && width.min(height) <= 1080
            && bgra.len() == width * height * 4)
            .then(|| Self::new(bgra.to_vec(), width, height, host_time(), 0))
    }

    fn new(bgra: Vec<u8>, width: usize, height: usize, at: f64, generation: u64) -> Self {
        Self {
            bgra: bgra.into_boxed_slice(),
            width,
            height,
            at,
            generation,
        }
    }

    pub fn write_png(&self, path: &Path, max_dimension: u32) -> Result<()> {
        let mut rgba = self.bgra.to_vec();
        for pixel in rgba.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        let buffer = image::RgbaImage::from_raw(self.width as u32, self.height as u32, rgba)
            .context("Invalid rendered picture dimensions")?;
        let picture = image::DynamicImage::ImageRgba8(buffer);
        if max_dimension > 0 && self.width.max(self.height) > max_dimension as usize {
            picture
                .resize(
                    max_dimension,
                    max_dimension,
                    image::imageops::FilterType::Triangle,
                )
                .save(path)?;
        } else {
            picture.save(path)?;
        }
        Ok(())
    }
}

fn font(bold: bool) -> Result<&'static fontdue::Font> {
    static REGULAR: OnceLock<Option<fontdue::Font>> = OnceLock::new();
    static BOLD: OnceLock<Option<fontdue::Font>> = OnceLock::new();
    let (cache, file) = if bold {
        (&BOLD, "segoeuib.ttf")
    } else {
        (&REGULAR, "segoeui.ttf")
    };
    cache
        .get_or_init(|| {
            let root = std::path::PathBuf::from(std::env::var_os("WINDIR")?);
            let bytes = std::fs::read(root.join("Fonts").join(file)).ok()?;
            fontdue::Font::from_bytes(bytes, fontdue::FontSettings::default()).ok()
        })
        .as_ref()
        .context("Segoe UI font is unavailable")
}

pub fn text_width(text: &str, size: f32) -> Result<f32> {
    let font = font(true)?;
    Ok(text
        .chars()
        .map(|c| font.metrics(c, size).advance_width)
        .sum())
}

struct Texture {
    bgra: Box<[u8]>,
    width: usize,
    height: usize,
    gpu: OnceLock<graph::Surface>,
}

pub struct TextCache(Vec<Texture>, Option<graph::GraphBank>);

impl TextCache {
    pub fn dj_title(value: &str) -> Result<Self> {
        let value = std::ffi::CString::new(value)?;
        Self::with_graphs(
            &[TextSpec {
                rgba: std::ptr::null(),
                value: value.as_ptr(),
                width: 920,
                height: 54,
                font_size: 35.,
                weight: 600,
                align: 0,
                single_line: 1,
            }],
            &[],
        )
    }

    pub fn with_graphs(specs: &[TextSpec], graphs: &[GraphSpec]) -> Result<Self> {
        let mut total = 0;
        let mut images = Vec::with_capacity(specs.len());
        for spec in specs {
            let (width, height) = (spec.width as usize, spec.height as usize);
            ensure!(
                (1..=4096).contains(&width) && (1..=4096).contains(&height),
                "Invalid Set texture size"
            );
            total += width * height;
            ensure!(total <= 8_388_608, "Set texture budget exceeded");
            let bgra = if !spec.rgba.is_null() {
                // VisualCache retains all matching RGBA buffers until preparation returns.
                let mut pixels =
                    unsafe { std::slice::from_raw_parts(spec.rgba, width * height * 4) }.to_vec();
                for pixel in pixels.chunks_exact_mut(4) {
                    pixel.swap(0, 2);
                }
                pixels
            } else {
                raster_text(spec, width, height)?
            };
            images.push(Texture {
                bgra: bgra.into_boxed_slice(),
                width,
                height,
                gpu: OnceLock::new(),
            });
        }
        let graph = graph::GraphBank::prepare(graphs, &images)?;
        Ok(Self(images, graph))
    }
}

fn raster_text(spec: &TextSpec, width: usize, height: usize) -> Result<Vec<u8>> {
    ensure!(
        !spec.value.is_null() && (6. ..=512.).contains(&spec.font_size),
        "Invalid Set text"
    );
    // The caller retains the whole string until preparation returns.
    let text = unsafe { CStr::from_ptr(spec.value) }.to_str()?;
    let font = font(spec.weight >= 600)?;
    let measure = |text: &str, size| -> f32 {
        text.chars()
            .map(|c| font.metrics(c, size).advance_width)
            .sum()
    };
    let mut size = spec.font_size;
    if spec.single_line != 0 {
        let original = measure(text, size);
        if original > width as f32 {
            size *= (width as f32 / original).max(0.6);
        }
    }
    let line = font
        .horizontal_line_metrics(size)
        .context("Missing font metrics")?;
    let mut pixels = vec![0; width * height * 4];
    let mut baseline = line.ascent;
    for content in text.lines() {
        if baseline - line.ascent >= height as f32 {
            break;
        }
        let remaining = (width as f32 - measure(content, size)).max(0.);
        let mut x = match spec.align {
            1 => remaining / 2.,
            2 => remaining,
            _ => 0.,
        };
        for c in content.chars() {
            let (m, glyph) = font.rasterize(c, size);
            let start_y = baseline.round() as i32 - m.height as i32 - m.ymin;
            let start_x = x.round() as i32 + m.xmin;
            for (idx, alpha) in glyph.into_iter().enumerate() {
                let dx = start_x + (idx % m.width) as i32;
                let dy = start_y + (idx / m.width) as i32;
                if (0..width as i32).contains(&dx) && (0..height as i32).contains(&dy) {
                    let index = (dy as usize * width + dx as usize) * 4;
                    pixels[index..index + 4].copy_from_slice(&[255, 255, 255, alpha]);
                }
            }
            x += m.advance_width;
        }
        baseline += line.new_line_size;
    }
    Ok(pixels)
}

#[derive(Default)]
struct Output {
    last: f64,
    graph: graph::Scratch,
    timing: Option<(u64, serde_json::Value)>,
}

#[derive(Clone)]
pub struct RenderTarget(
    Arc<Shared>,
    Arc<[Mutex<Output>; 2]>,
    GradeSlots,
    Arc<AtomicBool>,
    Option<crate::engine::motion_output::Bus>,
);

impl RenderTarget {
    pub(crate) fn set_motion(&mut self, bus: crate::engine::motion_output::Bus) { self.4 = Some(bus); }
    pub fn set_grades(&mut self, grades: GradeSlots) {
        self.2 = grades;
    }

    pub fn render(
        &self,
        output: usize,
        w: u32,
        h: u32,
        draws: &[Draw],
        frames: &[Option<Arc<Frame>>; 8],
        text: &TextCache,
        at: f64,
        revision: u64,
    ) -> bool {
        self.render_with_dj(output, w, h, draws, frames, text, None, None, at, revision)
    }

    pub fn render_with_dj(
        &self,
        output: usize,
        w: u32,
        h: u32,
        draws: &[Draw],
        frames: &[Option<Arc<Frame>>; 8],
        text: &TextCache,
        dj: Option<&TextCache>,
        input_grades: Option<&crate::live_sources::GradeTable>,
        at: f64,
        revision: u64,
    ) -> bool {
        self.render_scene(output,w,h,draws,frames,text,dj,input_grades,at,revision,None)
    }

    pub(crate) fn render_scene(
        &self,
        output: usize,
        w: u32,
        h: u32,
        draws: &[Draw],
        frames: &[Option<Arc<Frame>>; 8],
        text: &TextCache,
        dj: Option<&TextCache>,
        input_grades: Option<&crate::live_sources::GradeTable>,
        at: f64,
        revision: u64,
        outgoing: Option<&super::OutgoingScene>,
    ) -> bool {
        if output >= 2 || !valid_size(w, h) || draws.len() > 1024 {
            return false;
        }
        // The shared clock can try relief rendering on a second worker. Only one
        // worker should rasterize a given orientation at any instant.
        let Ok(mut state) = self.1[output].try_lock() else {
            return false;
        };
        if at <= state.last {
            return false;
        }
        let title = dj.and_then(|t| t.0.first());
        let grades = *self.2.read().unwrap();
        let profile = self.3.load(Ordering::Relaxed);
        let mut buffer = match state.graph.render(
            w,
            h,
            draws,
            frames,
            &grades, input_grades,
            &text.0,
            title,
            text.1.as_ref(),
            profile,
        ) {
            Ok((pixels, timing)) => {
                if profile {
                    state.timing = timing.map(|receipt| (revision, receipt));
                }
                pixels
            }
            Err(error) if text.1.is_some() || profile => {
                self.0
                    .set_status(9, format!("Windows Set renderer: {error}"));
                return false;
            }
            Err(_) => {
                // Flat scenes can still open on a system without a D3D12 device.
                state.graph.clear();
                software_frame(w as usize, h as usize, draws, frames, &grades, &text.0, title)
            }
        };
        if let Some(old) = outgoing.filter(|scene| scene.weight(at) > 0.) {
            let previous = &old.visuals.text;
            let label = old.dj_title.as_ref().and_then(|t| t.0.first());
            if let Ok((pixels, _)) = state.graph.render(w, h, &old.draws[output], frames,
                    &grades, input_grades, &previous.0, label, previous.1.as_ref(), false) {
                let weight = old.weight(at);
                for (dst, src) in buffer.iter_mut().zip(pixels) {
                    *dst = (*dst as f32 * (1. - weight) + src as f32 * weight).round() as u8;
                }
            }
        }
        if let Some(pass) = self.4.as_ref().and_then(|bus| bus.frame(revision, at, w, h)) {
            if let Ok(layer) = pass.pixels(w, h) {
                for (dst, src) in buffer.chunks_exact_mut(4).zip(layer.pixels()) {
                    let alpha = src[3] as u32;
                    for c in 0..3 {
                        dst[c] = ((src[2-c] as u32 * alpha + dst[c] as u32 * (255-alpha) + 127)/255) as u8;
                    }
                }
            }
        }
        let (w, h) = (w as usize, h as usize);
        if let Some(panel)=draws.iter().find(|d|d.kind==6) {
            crate::aic_layout::win::paint(output,&mut buffer,w,h,panel.rect);
        }
        let frame = Arc::new(Frame::new(buffer, w, h, at, revision));
        if let Some(private) = self.0.poster_frames.get() {
            private.publish(output, &frame);
        }
        if let Ok(mut slot) = self.0.frames[output + 3].try_lock() {
            if slot.as_ref().map(|f| f.generation) != Some(revision) {
                self.0.first_revision_at[output].store(host_time().to_bits(), Ordering::Relaxed);
            }
            let previous = slot.replace(frame);
            self.0.counts[output + 3].fetch_add(1, Ordering::Relaxed);
            drop(slot);
            self.0.output_ready[output].notify_all();
            drop(previous);
        }
        state.last = at;
        true
    }
}

fn valid_size(w: u32, h: u32) -> bool {
    (64..=4096).contains(&w) && (64..=4096).contains(&h) && (w | h) % 2 == 0
}

fn software_frame(
    w: usize,
    h: usize,
    draws: &[Draw],
    frames: &[Option<Arc<Frame>>; 8],
    grades: &[[f32; 4];8],
    images: &[Texture],
    title: Option<&Texture>,
) -> Vec<u8> {
    let mut buffer = vec![0; w * h * 4];
    for pixel in buffer.chunks_exact_mut(4) {
        pixel[3] = 255;
    }
    for draw in draws {
        let index = draw.source as usize;
        let texture = match draw.kind {
            0 => None,
            1 => frames
                .get(index)
                .and_then(Option::as_ref)
                .map(|f| (&f.bgra[..], f.width, f.height)),
            2 | 3 => {
                let resource = if draw.source == u32::MAX {
                    title
                } else {
                    images.get(index)
                };
                resource.map(|f| (&f.bgra[..], f.width, f.height))
            }
            _ => continue,
        };
        if draw.kind == 0 || texture.is_some() {
            paint(&mut buffer, w, h, *draw, texture, if draw.kind == 1 {grades[index]} else {[0.;4]});
        }
    }
    buffer
}

fn paint(
    buffer: &mut [u8],
    w: usize,
    h: usize,
    draw: Draw,
    texture: Option<(&[u8], usize, usize)>,
    grade: [f32;4],
) {
    let [mut left, mut top, mut width, mut height] = draw.rect;
    if draw.kind == 1 && draw.reserved == 1 {
        let (_, sw, sh) = texture.unwrap();
        let ratio = (width * w as f32 / sw as f32).min(height * h as f32 / sh as f32);
        let fitted_width = sw as f32 * ratio / w as f32;
        let fitted_height = sh as f32 * ratio / h as f32;
        left += (width - fitted_width) / 2.;
        top += (height - fitted_height) / 2.;
        width = fitted_width;
        height = fitted_height;
    }
    let (left, top, width, height) = (
        left * w as f32,
        top * h as f32,
        width * w as f32,
        height * h as f32,
    );
    if width <= 0. || height <= 0. {
        return;
    }
    let xs = left.max(0.) as usize..((left + width).ceil() as usize).min(w);
    let ys = top.max(0.) as usize..((top + height).ceil() as usize).min(h);
    if xs.is_empty() || ys.is_empty() {
        return;
    }
    let [r, g, b, a] = draw.color;
    let (sin, cos) = draw.surface[0].sin_cos();
    let gradient = draw.color != draw.color_to;
    let border = draw.metrics[3] > 0. && draw.border[3] > 0.;
    let radius = draw.metrics[0].clamp(0., width.min(height) * 0.5);
    if texture.is_none() && !gradient && !border && radius == 0. && a * draw.opacity >= 1. {
        let pixel = [channel(b), channel(g), channel(r), 255];
        for y in ys {
            for dst in buffer[(y * w + xs.start) * 4..(y * w + xs.end) * 4].chunks_exact_mut(4) {
                dst.copy_from_slice(&pixel);
            }
        }
        return;
    }
    for y in ys {
        let dy = y as f32 + 0.5 - top;
        let row = y * w;
        for x in xs.clone() {
            let dx = x as f32 + 0.5 - left;
            let mut distance = 0.;
            if radius > 0. || border {
                let qx = (dx - width / 2.).abs() - width / 2. + radius;
                let qy = (dy - height / 2.).abs() - height / 2. + radius;
                distance = qx.max(0.).hypot(qy.max(0.)) + qx.max(qy).min(0.) - radius;
                if distance > 0. {
                    continue;
                }
            }
            let mut color = draw.color;
            if let Some((pixels, sw, sh)) = texture {
                let [u, v, du, dv] = if draw.kind == 2 {
                    [0., 0., 1., 1.]
                } else {
                    draw.uv
                };
                let sx = ((u + dx / width * du).clamp(0., 1.) * sw as f32) as usize;
                let sy = ((v + dy / height * dv).clamp(0., 1.) * sh as f32) as usize;
                let s = (sy.min(sh - 1) * sw + sx.min(sw - 1)) * 4;
                let src = &pixels[s..s + 4];
                if draw.kind == 2 {
                    color[3] *= src[3] as f32 / 255.;
                } else {
                    color = [
                        src[2] as f32 / 255.,
                        src[1] as f32 / 255.,
                        src[0] as f32 / 255.,
                        src[3] as f32 / 255.,
                    ];
                    if grade != [0.;4] {
                        let [exposure, contrast, saturation, warmth] = grade;
                        for (value, balance) in color[..3].iter_mut().zip([1.+0.2*warmth,1.,1.-0.2*warmth]) {
                            *value = (*value*(exposure/2.2).exp2()*balance-0.5)*(1.+contrast)+0.5;
                        }
                        let luma=color[0]*0.2126+color[1]*0.7152+color[2]*0.0722;
                        for value in &mut color[..3] { *value=(luma+(*value-luma)*(1.+saturation)).clamp(0.,1.); }
                    }
                }
            } else if gradient {
                let ratio = (0.5
                    + ((dx - width * 0.5) * cos + (dy - height * 0.5) * sin)
                        / (width * cos.abs() + height * sin.abs()).max(1.))
                .clamp(0., 1.);
                for (out, to) in color.iter_mut().zip(draw.color_to) {
                    *out += (to - *out) * ratio;
                }
            }
            if border && distance > -draw.metrics[3] {
                color = draw.border;
            }
            let opacity = (color[3] * draw.opacity).clamp(0., 1.);
            let dst = &mut buffer[(row + x) * 4..][..4];
            for (sample, line) in dst.iter_mut().zip([color[2], color[1], color[0]]) {
                *sample = (*sample as f32 * (1. - opacity) + line.clamp(0., 1.) * 255. * opacity)
                    .round() as u8;
            }
        }
    }
}

fn channel(v: f32) -> u8 {
    (v.clamp(0., 1.) * 255.).round() as u8
}

pub struct NativeRoom {
    pub target: RenderTarget,
    pub shared: Arc<Shared>,
    pub audio: AudioConsumer,
    encoders:[Mutex<Option<Encoder>>;3],
    capture: Mutex<capture::Primary>,
}

impl NativeRoom {
    pub fn new() -> Result<Self> {
        let (shared, audio) = Shared::new()?;
        let shared = Arc::new(shared);
        Ok(Self {
            target: RenderTarget(
                shared.clone(),
                Arc::new(Default::default()),
                Default::default(),
                Default::default(),
                None,
            ),
            encoders:Default::default(),
            capture: Mutex::new(capture::Primary::new(shared.clone())),
            shared,
            audio,
        })
    }

    pub fn prepare(&self, sizes: [OutputSize; 2]) -> Result<()> {
        ensure!(
            sizes.into_iter().all(|s| valid_size(s.width, s.height)),
            "Invalid Windows output size"
        );
        Ok(())
    }

    pub(crate) fn set_rehearsal_timing(&mut self, active: bool) {
        self.target.3.store(active, Ordering::Relaxed);
    }

    pub(crate) fn rehearsal_timing(
        &self,
        output: u32,
        generation: u64,
    ) -> Result<serde_json::Value> {
        let slot = self
            .target
            .1
            .get(output as usize)
            .context("Invalid rehearsal output")?;
        slot.lock()
            .unwrap()
            .timing
            .as_ref()
            .filter(|(revision, _)| *revision == generation)
            .map(|(_, receipt)| receipt.clone())
            .context("DX12 GPU timestamp queries are unavailable")
    }

    pub fn device_registry_id(&self) -> u64 {
        graph::device_id()
    }

    pub fn camera_device(&self, id: &str) -> Result<()> {
        self.capture.lock().unwrap().device(false, id)
    }

    pub fn captured_camera_id(&self)->Option<String>{ self.capture.lock().unwrap().captured_camera_id() }
    pub fn microphone_device(&self, id: &str) -> Result<()> {
        self.capture.lock().unwrap().device(true, id)
    }

    pub fn stop_capture(&self, source: i32) {
        self.capture.lock().unwrap().stop(source);
    }

    pub fn capture(&self, camera: bool, screen: bool, mic: bool) {
        let mut capture = self.capture.lock().unwrap();
        if camera {
            capture.enable(false);
        }
        if mic {
            capture.enable(true);
        }
        drop(capture);
        if screen {
            self.screen_capture(ScreenCaptureTarget::Any);
        }
    }

    pub fn screen_capture(&self, target: ScreenCaptureTarget) {
        let mut inputs=self.capture.lock().unwrap();
        match target {
            ScreenCaptureTarget::Stop => inputs.stop(1),
            _ => if let Err(error)=inputs.screen() {self.shared.set_status(1,error.to_string());}
        }
    }

    pub(crate) fn attach_encoder(&self, index: usize, encoder: Encoder) -> Result<()> {
        let mut slot = self.encoders[index].lock().unwrap();
        ensure!(slot.is_none(), "Encoder already running");
        *slot = Some(encoder);
        Ok(())
    }

    pub(crate) fn detach_encoder(&self, index: usize) -> Option<Encoder> {
        if index == 0 { self.shared.recorder.finalizing(); }
        self.encoders[index].lock().unwrap().take()
    }

    pub fn stop_record(&self){drop(self.detach_encoder(0));}
    pub fn stop_clips(&self){self.encoders[1].lock().unwrap().take();}
    pub fn stop_broadcast(&self){self.encoders[2].lock().unwrap().take();}
    pub fn audio(&self,samples:&[f32],original:&[f32],_:f64){
        let mut pcm=None;
        for slot in &self.encoders {
            let mut slot=slot.lock().unwrap();
            if let Some(enc)=slot.as_ref(){
                let (mixed,mic)=pcm.get_or_insert_with(||(Arc::<[f32]>::from(samples),Arc::<[f32]>::from(original)));
                if let Err(error) = enc.audio(&self.shared, mixed.clone(), mic.clone()) {
                    self.shared.set_status(9, error.to_string());
                    let failed = slot.take();
                    drop(slot);
                    // Closing a failed codec can wait for its queued packets
                    // and process exit. Other outputs must keep their audio clock.
                    std::thread::spawn(move || drop(failed));
                }
            }
        }
    }
}

pub(crate) fn prepare_record_encoder(shared: &Arc<Shared>, id: u64,
    header: &producer_native_media::recording::RecordingHeader) -> Result<Encoder> {
    let mut tracks = Vec::new();
    for track in &header.tracks {
        let source = match track.source.as_str() {
            "program-landscape" => 3, "program-vertical" => 4, "camera" => 0,
            "screen" => 1, "microphone" => 5, _ => bail!("Unsupported recording source"),
        };
        tracks.push(Track { source, width: track.width, height: track.height, audio: track.audio });
    }
    Encoder::start(shared, Destination::Take, id, tracks)
}

pub(crate) fn prepare_program_encoder(shared: &Arc<Shared>, id: u64,
    outputs: &[usize], sizes: [OutputSize; 2], clips: bool) -> Result<Encoder> {
    let tracks = outputs.iter().map(|&i| Track {
        source: i + 3, width: sizes[i].width, height: sizes[i].height, audio: true,
    }).collect();
    Encoder::start(shared, if clips { Destination::Clips } else { Destination::Stream }, id, tracks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camera_grade_affects_only_its_source_and_resets_on_both_outputs() {
        let mut native = NativeRoom::new().unwrap();
        let grades = GradeSlots::default();
        native.target.set_grades(grades.clone());
        let bank = TextCache::with_graphs(&[], &[]).unwrap();
        let color = [40, 64, 128, 255];
        let camera = Arc::new(Frame::guest(&color.repeat(64), 8, 8).unwrap());
        let mut frames: [Option<Arc<Frame>>; 8] = Default::default();
        frames[0] = Some(camera.clone());
        frames[4] = Some(camera);
        for (output, (w, h)) in [(128, 72), (72, 128)].into_iter().enumerate() {
            let mut first = Draw::solid([0., 0., 0.5, 1.], [1.; 4]);
            first.kind = 1;
            let mut second = first;
            second.rect[0] = 0.5;
            second.source = 4;
            for (i, exposure) in [0., 1., 0.].into_iter().enumerate() {
                grades.write().unwrap()[4][0] = exposure;
                assert!(native.target.render(
                    output,
                    w,
                    h,
                    &[first, second],
                    &frames,
                    &bank,
                    (i + 1) as f64,
                    (i + 1) as u64
                ));
                let frame = native.shared.frame(output + 3).unwrap();
                let center = ((h / 2) * w) as usize * 4;
                let left = center + (w / 4) as usize * 4;
                let right = center + (w * 3 / 4) as usize * 4;
                assert_eq!(&frame.bgra[left..left + 4], &color);
                if exposure == 0. {
                    assert_eq!(&frame.bgra[right..right + 4], &color);
                } else {
                    assert!(frame.bgra[right + 2] > color[2] + 35);
                }
            }
        }
    }

    #[test]
    fn both_orientations_publish_real_frames_and_reject_stale_submissions() {
        let native = NativeRoom::new().unwrap();
        let bank = TextCache::with_graphs(&[], &[]).unwrap();
        let source = Default::default();
        let sizes = [(128, 72), (72, 128)];
        for (index, (w, h)) in sizes.into_iter().enumerate() {
            let mut fill = Draw::solid([0., 0., 1., 1.], [1., 0.25, 0., 1.]);
            fill.metrics = [0., w as f32, h as f32, 0.];
            let draw = [fill];
            assert!(native
                .target
                .render(index, w, h, &draw, &source, &bank, 1., 9));
            assert!(!native
                .target
                .render(index, w, h, &draw, &source, &bank, 0.5, 8));
            let frame = native.shared.frame(index + 3).unwrap();
            assert_eq!(
                (frame.width, frame.height, frame.generation),
                (w as usize, h as usize, 9)
            );
            // Rounded coverage can vary at the image boundary on the GPU.
            // Check the opaque interior independently of edge antialiasing.
            for row in 2..h as usize - 2 {
                let start = (row * w as usize + 2) * 4;
                let end = ((row + 1) * w as usize - 2) * 4;
                for px in frame.bgra[start..end].chunks_exact(4) {
                    assert!(
                        px[0] == 0 && px[1].abs_diff(64) <= 1 && px[2] == 255 && px[3] == 255,
                        "Unexpected flat render pixel {px:?} in row {row}"
                    );
                }
            }
        }
    }
}
