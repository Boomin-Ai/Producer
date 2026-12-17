//! Timed Render Graph passes in the NLE. Feed the existing compositor one
//! bounded, transparent stream. A cancelled seek closes the reader, which
//! tears down its private decoder(s). No intermediate movie or PNG sequence.
use super::{ffmpeg, Edit, Paths, Result};
use crate::render_graph::composition::Frame;
use anyhow::{ensure, Context};
use image::RgbaImage;
use producer_production_contract::editorial::Title;
use std::{
    ffi::{c_char, CString},
    io::{Read, Write},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
};

unsafe extern "C" {
    #[cfg(target_os = "macos")]
    fn producer_motion_prepare_world(msl: *const c_char);
    fn producer_motion_over(dst: *mut u8, src: *const u8, w: u32, h: u32, opacity: f32) -> i32;
    fn producer_motion_world(
        msl: *const c_char,
        scene: *const c_char,
        w: u32,
        h: u32,
        seconds: f32,
        a: *const u8,
        aw: u32,
        ah: u32,
        b: *const u8,
        bw: u32,
        bh: u32,
        out: *mut u8,
    ) -> i32;
}

// Let Metal compile the shared mesh pipeline before a seek reaches a world.
// This never decodes media, prepares a frame or waits on the display thread.
#[cfg(target_os = "macos")]
pub(super) fn warm_world() {
    static REQUEST: std::sync::Once = std::sync::Once::new();
    REQUEST.call_once(|| {
        let _ = std::thread::Builder::new()
            .name("motion-world-prepare".into())
            .spawn(|| {
                let shader = concat!(include_str!("../../native/geometry.metal"), "\0");
                // SAFETY: The shader is a static NUL-terminated string, read only.
                unsafe { producer_motion_prepare_world(shader.as_ptr().cast()) };
            });
    });
}

fn over(dst: &mut RgbaImage, src: &RgbaImage, opacity: f32) -> Result<()> {
    ensure!(dst.dimensions() == src.dimensions());
    #[cfg(windows)]
    for (d,s) in dst.pixels_mut().zip(src.pixels()) {
        let fg = s[3] as f32 * opacity;
        let bg = d[3] as f32 * (1. - fg/255.);
        let alpha = fg + bg;
        if alpha > 0. {
            for i in 0..3 { d[i] = ((fg*s[i] as f32 + bg*d[i] as f32)/alpha).round() as u8; }
            d[3] = alpha.round() as u8;
        }
    }
    #[cfg(target_os="macos")]
    // The two owned buffers cannot alias and have the same RGBA stride.
    ensure!(
        unsafe {
            producer_motion_over(
                dst.as_mut_ptr(),
                src.as_ptr(),
                dst.width(),
                dst.height(),
                opacity,
            )
        } == 1,
        "Motion blend failed"
    );
    Ok(())
}
struct Decoder {
    child: Child,
    buf: RgbaImage,
    last: Option<u64>,
}
impl Drop for Decoder {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
struct Input {
    file: std::path::PathBuf,
    w: u32,
    h: u32,
    frames: u64,
    stream: Option<Decoder>,
}
impl Input {
    fn read(&mut self, at: u64, fps: u32) -> Result<()> {
        let at = at.min(self.frames.saturating_sub(1));
        if let Some(s) = &self.stream {
            if s.last == Some(at) {
                return Ok(());
            }
        }
        if self
            .stream
            .as_ref()
            .is_none_or(|s| s.last.map(|n| n + 1) != Some(at))
        {
            let preroll = at.saturating_sub(u64::from(fps).div_ceil(8));
            let seek = format!("{:.9}", preroll as f64 / f64::from(fps));
            let filter = format!(
                "fps={fps},tpad=stop_mode=clone:stop=1,trim=start_pts={at},scale={}:{}:flags=bicubic,format=rgba",
                self.w, self.h
            );
            let child = Command::new(ffmpeg())
                .args([
                    "-nostdin",
                    "-loglevel",
                    "error",
                    "-protocol_whitelist",
                    "file,pipe",
                    "-filter_threads",
                    "1",
                    "-threads",
                    "1",
                    "-copyts",
                    "-start_at_zero",
                    "-ss",
                    &seek,
                    "-i",
                ])
                .arg(&self.file)
                .args([
                    "-map", "0:v:0", "-an", "-sn", "-dn", "-vf", &filter, "-fps_mode", "passthrough",
                    "-threads", "1", "-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1",
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .context("World input decoder unavailable")?;
            self.stream = Some(Decoder {
                child,
                buf: RgbaImage::new(self.w, self.h),
                last: None,
            });
        }
        let s = self.stream.as_mut().unwrap();
        s.child
            .stdout
            .as_mut()
            .context("Missing input stream")?
            .read_exact(s.buf.as_mut())
            .context("World input ended early")?;
        s.last = Some(at);
        Ok(())
    }
}
struct Pass {
    #[cfg(windows)]
    shapes: crate::platform::MotionShapes,
    title: Title,
    world: Option<CString>,
    inputs: Vec<Input>,
}
impl Pass {
    fn new(t: &Title, doc: Option<(&Edit, &Paths)>) -> Result<Self> {
        let scene = t.style.motion.as_ref().context("Missing Motion")?;
        let world = scene
            .world
            .as_ref()
            .map(|w| -> Result<_> { Ok(CString::new(serde_json::to_vec(w)?)?) })
            .transpose()?;
        let mut inputs = vec![];
        if let Some((edit, paths)) = doc {
            ensure!(scene.inputs.len() <= 2);
            for id in &scene.inputs {
                let a = edit.assets.get(id).context("Unknown world input")?;
                ensure!(
                    a.video && a.width > 0 && a.height > 0 && a.frames > 0,
                    "Invalid world input"
                );
                let file = paths
                    .get(id)
                    .context("Relink the world input before rendering")?
                    .clone();
                ensure!(file.is_file(), "World input is offline");
                let scale = (1280. / a.width as f64)
                    .min(1080. / a.height as f64)
                    .min(1.);
                let dim = |n| ((n as f64 * scale).round() as u32).max(1);
                inputs.push(Input {
                    file,
                    w: dim(a.width),
                    h: dim(a.height),
                    frames: a.frames,
                    stream: None,
                });
            }
        }
        Ok(Self {
            #[cfg(windows)]
            shapes: Default::default(),
            title: t.clone(),
            world,
            inputs,
        })
    }
    fn pixels(&mut self, fps: u32, local: u64, w: u32, h: u32) -> Result<RgbaImage> {
        let t = &self.title;
        let frame = Frame::sample(t, fps, local, w, h)?;
        #[cfg(windows)]
        let mut dst = self.shapes.paint(&frame, w, h)
            .or_else(|_| frame.pixels(w, h))?;
        #[cfg(not(windows))]
        let mut dst = frame.pixels(w, h)?;
        if let Some(world) = self.world.as_ref() {
            let at = local.saturating_add_signed(t.style.motion.as_ref().unwrap().offset);
            for decoder in &mut self.inputs {
                decoder.read(at, fps)?;
            }
            #[cfg(windows)]
            let fg = crate::platform::motion_world(world.as_bytes(), w, h, frame.seconds,
                std::array::from_fn(|i| self.inputs.get(i)?.stream.as_ref().map(|s| &s.buf)))?;
            #[cfg(target_os="macos")]
            let fg = {
            let source = |i: usize| {
                self.inputs
                    .get(i)
                    .and_then(|s| s.stream.as_ref())
                    .map_or((std::ptr::null(), 0, 0), |s| {
                        (s.buf.as_ptr(), s.buf.width(), s.buf.height())
                    })
            };
            let (a, aw, ah) = source(0);
            let (b, bw, bh) = source(1);
            let mut fg = RgbaImage::new(w, h);
            let shader = concat!(include_str!("../../native/geometry.metal"), "\0");
            // Native rendering is synchronous. Optional textures remain alive for the
            // whole call and are bounded by their owned image dimensions.
            ensure!(
                unsafe {
                    producer_motion_world(
                        shader.as_ptr().cast(),
                        world.as_ptr(),
                        w,
                        h,
                        frame.seconds,
                        a,
                        aw,
                        ah,
                        b,
                        bw,
                        bh,
                        fg.as_mut_ptr(),
                    )
                } == 1,
                "3D Motion renderer rejected this scene"
            );
                fg
            };
            let pose = super::MotionPlan::new(&t.style.animation, t.duration);
            over(
                &mut dst,
                &fg,
                (t.sample("opacity", local) * (1. + pose.opacity.value(local))).clamp(0., 1.)
                    as f32,
            )?;
        }
        Ok(dst)
    }
}
pub(super) fn swatch(t: &Title, fps: u32, local: u64, w: u32, h: u32) -> Result<RgbaImage> {
    Pass::new(t, None)?.pixels(fps, local, w, h)
}
pub(super) fn composition(t: &Title) -> bool {
    t.style
        .motion
        .as_ref()
        .is_some_and(|m| m.composition.is_some())
}
pub(super) type Failure = Arc<Mutex<Option<String>>>;
#[allow(clippy::too_many_arguments)]
pub(super) fn attach(
    e: &Edit,
    paths: &Paths,
    start: u64,
    frames: u64,
    w: u32,
    h: u32,
    cmd: &mut Command,
    graph: &mut Vec<String>,
    index: &mut usize,
    base: &mut String,
) -> Result<Option<Failure>> {
    let mut passes = e
        .titles
        .iter()
        .filter(|t| composition(t) && t.start < start + frames && t.end() > start)
        .map(|t| Pass::new(t, Some((e, paths))))
        .collect::<Result<Vec<_>>>()?;
    if passes.is_empty() {
        return Ok(None);
    }
    let first = start.max(passes.iter().map(|p| p.title.start).min().unwrap());
    let end = (start + frames).min(passes.iter().map(|p| p.title.end()).max().unwrap());
    let fps = e.fps;
    let (read, mut write) = std::io::pipe()?;
    let failure = Failure::default();
    let status = failure.clone();
    std::thread::Builder::new()
        .name("Motion frames".into())
        .spawn(move || {
            let paint = || -> Result<()> {
                for at in first..end {
                    let mut out = None;
                    for p in &mut passes {
                        if at < p.title.start || at >= p.title.end() {
                            if at == p.title.end() {
                                p.inputs.clear();
                            }
                            continue;
                        }
                        let pic = p.pixels(fps, at - p.title.start, w, h)?;
                        if let Some(dst) = &mut out {
                            over(dst, &pic, 1.)?
                        } else {
                            out = Some(pic)
                        }
                    }
                    write.write_all(&out.unwrap_or_else(|| RgbaImage::new(w, h)))?;
                }
                Ok(())
            };
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(paint))
                .unwrap_or_else(|_| Err(anyhow::anyhow!("Motion frame worker stopped")));
            if let Err(err) = result {
                *status.lock().unwrap_or_else(|e| e.into_inner()) = Some(format!("{err:#}"));
            }
            drop(write);
        })?;
    cmd.stdin(read).args([
        "-protocol_whitelist",
        "pipe",
        "-f",
        "rawvideo",
        "-pixel_format",
        "rgba",
        "-video_size",
        &format!("{w}x{h}"),
        "-framerate",
        &fps.to_string(),
        "-threads",
        "1",
        "-i",
        "pipe:0",
    ]);
    let delay = first - start;
    graph.push(format!("[{index}:v]format=yuva420p,settb=1/{fps},setpts=N+{delay}[mograph];[{base}][mograph]overlay=eof_action=pass:repeatlast=0[withart]"));
    *index += 1;
    *base = "withart".into();
    Ok(Some(failure))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nle::{render, storage};

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "requires a Metal device and IOSurface"]
    fn metal_scheduled_motion_matches_split_pass_in_both_views() -> Result<()> {
        use crate::nle::{gpu_mix, playback::Mixed, Edit};
        use serde_json::json;
        let mut t: Title = serde_json::from_value(json!({
            "kind":"title","text":"Test","id":"test","x":0.5,"y":0.5,"size":0.1,"start":0,"duration":90,
            "style":{"motion":{"design":"composition","composition":{"layers":[
                {"id":"back","kind":"sky","size":1.0,"color":"#117799","accent":"#6222CC"},
                {"id":"spark","kind":"particle","speed":0.35,"opacity":0.82}
            ]},"world":{
                "camera":[{"seconds":0,"eye":[0,0,3],"target":[0,0,0],"fov":60},
                          {"seconds":1,"eye":[1,0,3],"target":[0,0,0],"fov":60}],
                "lightDirection":[0,0,1],"lightColor":[0,0,0],"ambient":[0,0,0],
                "objects":[{"mesh":"panel","id":"panel","position":[0,0,0],"scale":[0.7,0.7,1],
                    "color":[1,0,0],"roughness":1,"metallic":0,"rotation":[0,0,30],"emission":1}]
            }}}
        }))?;
        let e = Edit::default();
        for world in [true, false] {
            if !world { t.style.motion.as_mut().unwrap().world = None; }
            for portrait in [false, true] {
                let (w,h) = render::size(portrait, true);
                let mut caption = vec![0u8; w*h*4];
                for p in caption[..4*w*50].chunks_exact_mut(4) { p.copy_from_slice(&[253,18,49,181]); }
                let text = [(Arc::<[u8]>::from(caption), w, h, 0.88)];
                for at in [3, 27] {
                    let layers = interactive(&t, 30, at, w, h, &[])?;
                    let split = gpu_mix::mix_owned(&e,at,portrait,true,&[],&layers,&text).unwrap().readback().unwrap();
                    let job = Arc::new(gpu_mix::Motion::sample(&t,30,at,w,h,vec![]).unwrap());
                    for _ in 0..2 {
                        let frame = gpu_mix::mix_scheduled(&e,at,portrait,true,&[],&[],&text,Some(&job)).unwrap();
                        assert!(matches!(frame, Mixed::Surface(_)));
                        let pixels = frame.readback().unwrap();
                        assert_eq!(pixels.len(), w*h*3/2);
                        assert_eq!(split.len(), pixels.len());
                        assert!(pixels.iter().any(|v| *v > 140));
                        let max = pixels.iter().zip(&split).map(|(a,b)| a.abs_diff(*b)).max().unwrap();
                        assert!(max<=2, "world {world}, {w}x{h} at {at}, delta {max}");
                    }
                }
            }
        }
        Ok(())
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn motion_world_sky_matches_export_after_reveal_and_seed_changes() -> Result<()> {
        use serde_json::json;
        for (seed, speed) in [(42, 0.0), (73, 0.11), (99, -0.3), (73, 0.11)] {
            let t: Title = serde_json::from_value(json!({
                "kind":"title","text":"Sky","id":"sky","x":0.5,"y":0.5,"size":0.1,
                "start":0,"duration":90,"style":{"motion":{"design":"composition",
                "composition":{"seed":seed,"layers":[
                    {"id":"sky","kind":"sky","speed":speed,"size":1.0},
                    {"id":"dust","kind":"particle","speed":0.35,"opacity":0.38}
                ]},"world":{
                    "camera":[{"seconds":0,"eye":[0,0,3],"target":[0,0,0],"fov":60},
                              {"seconds":1,"eye":[5,0,3],"target":[5,0,0],"fov":60}],
                    "lightDirection":[0,0,1],"lightColor":[0,0,0],"ambient":[0,0,0],
                    "objects":[{"mesh":"panel","id":"panel","position":[0,0,0],
                        "scale":[0.7,0.7,1],"color":[1,0,0],"roughness":1,"metallic":0,
                        "rotation":[0,0,0],"emission":1}]
                }}}
            }))?;
            for (w, h) in [(160,90),(90,160)] {
                // Initialize behind an opaque panel, pan entirely off it, then seek back.
                for at in [0, 41, 8] {
                    let mut result = RgbaImage::new(w,h);
                    for (layer, _, _, alpha) in interactive(&t, 30, at, w as _, h as _, &[])? {
                        over(&mut result, &RgbaImage::from_raw(w,h,(*layer).clone()).unwrap(), alpha)?;
                    }
                    let reference = swatch(&t,30,at,w,h)?;
                    assert!(result.as_raw().iter().zip(reference.as_raw())
                        .all(|(a,b)| a.abs_diff(*b)<=2), "frame {at}, seed {seed}, {w}x{h}");
                }
            }
        }
        Ok(())
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn motion_world_seeks_match_export_and_preserve_each_camera() -> Result<()> {
        use serde_json::json;
        let camera = |x: f32| {
            [0, 1].map(
                |seconds| json!({"seconds":seconds, "eye":[x,0,3], "target":[x,0,0], "fov":60}),
            )
        };
        let t: Title = serde_json::from_value(json!({
            "kind":"title","text":"Test","id":"test","x":0.5,"y":0.5,"size":0.1,"start":0,"duration":90,
            "style":{"motion":{"design":"composition","composition":{"layers":[
                {"id":"back","kind":"fill","size":1.0,"color":"#000000","accent":"#000000"}
            ]},"world":{
                "camera": camera(0.), "portraitCamera":camera(4.),
                "lightDirection":[0,0,1],"lightColor":[0,0,0],"ambient":[0,0,0],
                "objects":[{"mesh":"panel","id":"panel","position":[0,0,0],"scale":[0.7,0.7,1],
                    "color":[1,0,0],"roughness":1,"metallic":0,"rotation":[0,0,30],"emission":1}]
            }}}
        }))?;
        for (w, h, at) in [(160, 90, 20), (90, 160, 0), (160, 90, 20)] {
            let reference = swatch(&t, 30, at, w, h)?;
            let mut result = RgbaImage::new(w, h);
            for (layer, _, _, opacity) in interactive(&t, 30, at, w as _, h as _, &[])? {
                over(
                    &mut result,
                    &RgbaImage::from_raw(w, h, (*layer).clone()).unwrap(),
                    opacity,
                )?;
            }
            assert_eq!(result.get_pixel(w / 2, h / 2)[0] > 128, w > h);
            assert!(result
                .as_raw()
                .iter()
                .zip(reference.as_raw())
                .all(|(a, b)| a.abs_diff(*b) <= 2));
        }
        assert!(interactive(&t, 30, 0, 160, 90, &[(Arc::new(vec![0; 5]), 2, 2)]).is_err());
        Ok(())
    }

    #[test]
    #[ignore = "Uses the packaged media worker in LIVE_TEST_FFMPEG"]
    fn motion_input_random_access_matches_stream() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let file = tmp.path().join("input.mp4");
        ensure!(Command::new(ffmpeg())
            .args([
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=160x90:rate=30",
                "-frames:v",
                "30",
                "-threads",
                "1",
                "-c:v",
                "libx264"
            ])
            .arg(&file)
            .status()?
            .success());
        let input = || Input {
            file: file.clone(),
            w: 160,
            h: 90,
            frames: 30,
            stream: None,
        };
        let mut movie = input();
        for at in 0..30 {
            movie.read(at, 30)?;
            if matches!(at, 0 | 18 | 29) {
                let mut seek = input();
                seek.read(at, 30)?;
                assert_eq!(
                    movie.stream.as_ref().unwrap().buf,
                    seek.stream.as_ref().unwrap().buf
                );
            }
        }
        movie.read(30, 30)?;
        Ok(())
    }
    #[test]
    #[ignore = "Render a detached Motion composition and compare non-sequential seeks against the encoded timeline"]
    fn motion_check_delivery() -> Result<()> {
        use render::Target;
        let dir = std::path::PathBuf::from(
            std::env::var_os("PRODUCER_MOTION_PROOF").context("Choose proof directory")?,
        );
        let (e, paths, _) = storage::load_project(&dir)?.context("No project")?;
        e.validate().map_err(anyhow::Error::msg)?;
        ensure!(e.titles.iter().any(composition) && e.duration() >= 6 && e.duration() <= 1200);
        let portrait = std::env::var_os("PRODUCER_PORTRAIT").is_some();
        let count = e.duration();
        let out = dir.join(if portrait { "Tall.mp4" } else { "Wide.mp4" });
        if !out.exists() {
            let staged = dir.join(if portrait {
                "Tall.partial.mp4"
            } else {
                "Wide.partial.mp4"
            });
            render::execute(
                render::command(&e, &paths, 0, count, Target::Movie(portrait, &staged))?,
                &|| true,
            )?;
            std::fs::rename(staged, &out)?;
        }
        let active = e.titles.iter().filter(|t| composition(t));
        for layer in active {
            for at in [
                layer.end() - 1,
                layer.start,
                layer.start + layer.duration / 2,
            ] {
                let preview =
                    render::command(&e, &paths, at, 1, Target::FullPicture(portrait))?.output()?;
                let frame = Command::new(ffmpeg())
                    .args([
                        "-nostdin",
                        "-v",
                        "error",
                        "-ss",
                        &format!("{:.9}", at as f64 / e.fps as f64),
                        "-i",
                    ])
                    .arg(&out)
                    .args([
                        "-an",
                        "-frames:v",
                        "1",
                        "-f",
                        "rawvideo",
                        "-pix_fmt",
                        "nv12",
                        "pipe:1",
                    ])
                    .output()?;
                ensure!(
                    preview.status.success()
                        && frame.status.success()
                        && preview.stdout.len() == 1920 * 1080 * 3 / 2
                        && frame.stdout.len() == preview.stdout.len(),
                    "Incomplete image at {at}"
                );
                let delta = preview
                    .stdout
                    .iter()
                    .zip(&frame.stdout)
                    .map(|(x, y)| x.abs_diff(*y) as u64)
                    .sum::<u64>() as f64
                    / frame.stdout.len() as f64;
                eprintln!("Probe at {at} · mean encoded delta {delta:.4}");
                ensure!(delta < 4., "Preview discrepancy at {at}");
            }
        }
        Ok(())
    }
}

#[cfg(target_os = "macos")]
pub(super) fn interactive(
    t: &Title,
    fps: u32,
    local: u64,
    w: usize,
    h: usize,
    inputs: &[(Arc<Vec<u8>>, usize, usize)],
) -> Result<Vec<(Arc<Vec<u8>>, usize, usize, f32)>> {
    unsafe extern "C" {
        fn producer_world_input(src: *const u8, w: u32, h: u32, dst: *mut u8);
    }
    let frame = Frame::sample(t, fps, local, w as _, h as _)?;
    let Some(scene) = t.style.motion.as_ref().and_then(|m| m.world.as_ref()) else {
        let base = frame.pixels(w as _, h as _)?;
        return Ok(vec![(Arc::new(base.into_raw()), w, h, 1.)]);
    };
    let world = CString::new(serde_json::to_vec(scene)?)?;
    ensure!((1..=4096).contains(&w) && (1..=4096).contains(&h) && inputs.len() <= 2);
    for (nv, iw, ih) in inputs {
        ensure!(
            (2..=1920).contains(iw)
                && (2..=1920).contains(ih)
                && iw % 2 == 0
                && ih % 2 == 0
                && nv.len() == iw * ih * 3 / 2
        );
    }
    let shader = concat!(include_str!("../../native/geometry.metal"), "\0");
    let pose = super::MotionPlan::new(&t.style.animation, t.duration);
    let opacity =
        (t.sample("opacity", local) * (1. + pose.opacity.value(local))).clamp(0., 1.) as f32;
    let mut fg = RgbaImage::new(w as _, h as _);
    if opacity == 1. {
        unsafe extern "C" {
            fn producer_motion_interactive_world(
                msl: *const c_char,
                geometry: *const c_char,
                scene: *const c_char,
                w: u32,
                h: u32,
                seed: u32,
                seconds: f32,
                layers: *const f32,
                count: u32,
                a: *const u8,
                aw: u32,
                ah: u32,
                b: *const u8,
                bw: u32,
                bh: u32,
                out: *mut u8,
            ) -> i32;
        }
        let nv = |i: usize| {
            inputs
                .get(i)
                .map_or((std::ptr::null(), 0, 0), |(bytes, iw, ih)| {
                    (bytes.as_ptr(), *iw as u32, *ih as u32)
                })
        };
        let (a, aw, ah) = nv(0);
        let (b, bw, bh) = nv(1);
        // Borrow only validated, even-sized NV12 inputs. Native command
        // completion precedes the return of the one tightly packed RGBA layer.
        let drawn = unsafe {
            producer_motion_interactive_world(
                crate::render_graph::composition::SOURCE.as_ptr(),
                shader.as_ptr().cast(),
                world.as_ptr(),
                w as _,
                h as _,
                frame.seed,
                frame.seconds,
                frame.layers.as_ptr().cast(),
                frame.count,
                a,
                aw,
                ah,
                b,
                bw,
                bh,
                fg.as_mut_ptr(),
            )
        };
        if drawn == 1 {
            return Ok(vec![(Arc::new(fg.into_raw()), w, h, 1.)]);
        }
    }
    let base = frame.pixels(w as _, h as _)?;
    let mut layers = vec![(Arc::new(base.into_raw()), w, h, 1.)];
    let mut sources = Vec::new();
    for (nv, iw, ih) in inputs {
        let mut rgba = RgbaImage::new(*iw as _, *ih as _);
        // Synchronous conversion of a checked NV12 buffer into the
        // matching private RGBA allocation, retained through the draw.
        unsafe { producer_world_input(nv.as_ptr(), *iw as _, *ih as _, rgba.as_mut_ptr()) }
        sources.push(rgba);
    }
    let source = |i: usize| {
        sources.get(i).map_or((std::ptr::null(), 0, 0), |s| {
            (s.as_ptr(), s.width(), s.height())
        })
    };
    let (a, aw, ah) = source(0);
    let (b, bw, bh) = source(1);
    ensure!(
        unsafe {
            producer_motion_world(
                shader.as_ptr().cast(),
                world.as_ptr(),
                w as _,
                h as _,
                frame.seconds,
                a,
                aw,
                ah,
                b,
                bw,
                bh,
                fg.as_mut_ptr(),
            )
        } == 1
    );
    layers.push((Arc::new(fg.into_raw()), w, h, opacity));
    Ok(layers)
}
