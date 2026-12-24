//! Render the editor, independently of the window, device clock and Program.
use super::*;
use anyhow::{ensure, Context, Result};
use rune::render::{Gpu, Offscreen, Renderer, OFFSCREEN_FORMAT};
use std::{
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(super) enum Panel {
    Studio,
    Timeline,
    Monitor,
    Assets,
    Inspector,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Shot {
    panel: Panel,
    width: u32,
    height: u32,
    scale: u32,
    start: u64,
    end: u64,
    frames: u32,
    select: Option<String>,
}
impl Shot {
    fn dimensions(&self) -> Result<(u32, u32)> {
        ensure!(
            (1..=4).contains(&self.scale)
                && (240..=4096).contains(&self.width)
                && (160..=4096).contains(&self.height),
            "Invalid point dimensions or scale"
        );
        let (w, h) = (self.width * self.scale, self.height * self.scale);
        ensure!(
            w <= 8192 && h <= 8192 && w * h <= 20_000_000 && w % 2 == 0 && h % 2 == 0,
            "Use even dimensions up to 20 MP and 8192 pixels per side"
        );
        ensure!(
            (1..=18000).contains(&self.frames) && (self.frames > 1 || self.start == self.end),
            "Invalid capture length"
        );
        Ok((w, h))
    }
    fn at(&self, i: u32) -> u64 {
        let n = u128::from((self.frames - 1).max(1));
        let i = u128::from(i);
        ((u128::from(self.start) * (n - i) + u128::from(self.end) * i + n / 2) / n) as u64
    }
}

fn draw(s: &Studio, cx: &mut Cx<Studio>) -> El {
    let Some((panel, w, h)) = s.capture_view else {
        return view(s, cx);
    };
    theme::with(
        s.live.as_ref().unwrap().snapshot.project.workspace.theme,
        || {
            col().w_full().h_full().fill(color(BG)).child(match panel {
                Panel::Studio => return view(s, cx),
                Panel::Timeline => timeline::panel(s, w, h),
                Panel::Monitor => panels::capture_monitor(s, w, h),
                Panel::Inspector => timeline::inspector(s, w, h),
                Panel::Assets => timeline::assets_panel(s, w, h),
            })
        },
    )
}

// Only initialize the model. No control thread, IPC, camera, network presence
// or operator commands. Any cache writes are confined to the temporary room.
fn session(path: &Path, shot: &Shot) -> Result<Studio> {
    let (handle, _, _) = engine::initial_room(path)?;
    handle.done.store(true, Ordering::Release);
    let snapshot = handle.snapshot();
    let mut s = Studio::new(path.to_owned());
    s.page = Page::Studio;
    timeline::setup(Arc::new(|| {}));
    s.set_library.setup(Arc::new(|| {}));
    s.monitor_routes
        .sync_project(&snapshot.project, &handle.monitor_taps);
    s.live = Some(Live {
        handle,
        snapshot,
        performance: StudioPerformance::new(0),
        clip_view: None,
        broadcast_view: Default::default(),
        surfaces: std::array::from_fn(|_| NativeSurface::new()),
        guest_thumbnail: NativeSurface::new(),
        worker: None,
        guest_view: Default::default(),
        reviewing: Default::default(),
        previewing: Default::default(),
        updated: Instant::now(),
    });
    s.nle.attach(path);
    s.nle.visible = true;
    s.nle.monitor(true);
    let e = &s.nle.edit;
    ensure!(
        shot.start.max(shot.end) < e.duration(),
        "Seek beyond saved timeline"
    );
    ensure!(
        e.show_run.is_none(),
        "Use a file-based timeline for offline capture"
    );
    for c in &e.clips {
        ensure!(s.nle.online(&c.asset), "Offline media in {}", c.id);
    }
    if let Some(id) = &shot.select {
        ensure!(e.clips.iter().any(|c| &c.id == id), "Unknown clip {id}");
        s.nle.selected = Some(id.clone());
    }
    if shot.panel != Panel::Studio {
        s.capture_view = Some((shot.panel, shot.width as f32, shot.height as f32));
    }
    Ok(s)
}

pub(crate) fn run(args: &[String]) -> Result<()> {
    let [source, recipe, dest] = args else {
        anyhow::bail!("studio-capture ROOM SHOT.json OUTPUT.png|mp4")
    };
    let shot: Shot = serde_json::from_slice(&std::fs::read(recipe)?)?;
    let (w, h) = shot.dimensions()?;
    let out = Path::new(dest);
    let movie = shot.frames > 1;
    ensure!(
        !out.exists()
            && out.extension().and_then(|x| x.to_str()) == Some(if movie { "mp4" } else { "png" }),
        "Choose a new .png for one frame or .mp4 for a sequence"
    );
    let tmp = tempfile::tempdir()?;
    std::fs::create_dir(tmp.path().join("Editorial"))?;
    for f in ["room.json", "Editorial/current.json"] {
        std::fs::copy(Path::new(source).join(f), tmp.path().join(f))?;
    }
    let mut state = session(tmp.path(), &shot)?;
    let fps = state.nle.edit.fps;
    ensure!((1..=120).contains(&fps), "Invalid timeline rate");
    let pictures = matches!(shot.panel, Panel::Studio | Panel::Monitor);
    state.nle.capture_seek(shot.start, pictures)?;
    let mut rt = rune::Runtime::new(
        state,
        draw,
        (shot.width as f32, shot.height as f32),
        rune::Env::new(true, shot.scale as f32),
    );
    let gpu = Gpu::headless();
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let target = Offscreen::new(&gpu.device, w, h);
    for step in 0..320 {
        rt.state.nle.pump_import();
        rt.invalidate();
        rt.frame(0.016);
        let n = &rt.state.nle;
        let audio_ready = n
            .edit
            .assets
            .values()
            .filter(|a| a.audio && n.online(&a.id))
            .all(|a| n.peaks(&a.id).is_some());
        if step >= 12 && timeline::posters_ready(&rt.state) && audio_ready {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let absolute = std::env::current_dir()?.join(out);
    let file = tempfile::NamedTempFile::new_in(absolute.parent().context("Output directory")?)?;
    let mut encoder = if movie {
        Some(
            Command::new(crate::nle::ffmpeg())
                .args([
                    "-v",
                    "error",
                    "-y",
                    "-f",
                    "rawvideo",
                    "-pix_fmt",
                    "rgba",
                    "-s",
                    &format!("{w}x{h}"),
                    "-r",
                    &fps.to_string(),
                    "-i",
                    "pipe:0",
                    "-an",
                    "-c:v",
                    "libx264",
                    "-crf",
                    "12",
                    "-threads",
                    "3",
                    "-preset",
                    "veryfast",
                    "-pix_fmt",
                    "yuv420p",
                    "-movflags",
                    "+faststart",
                    "-f",
                    "mp4",
                ])
                .arg(file.path())
                .stdin(Stdio::piped())
                .spawn()?,
        )
    } else {
        None
    };
    let result = (|| -> Result<()> {
        for i in 0..shot.frames {
            let at = shot.at(i);
            if i > 0 {
                rt.state.nle.capture_seek(at, pictures)?;
            }
            rt.invalidate();
            // Only paint the running transport. Exact seeks above own the clock.
            rt.state.nle.playing = movie && shot.end > shot.start;
            // A captured frame is a seek, so never ease the ruler toward its timestamp.
            rt.settle_all();
            rt.frame(1. / fps as f64);
            rt.state.nle.playing = false;
            renderer.render_runtime_to_offscreen(&gpu.device, &gpu.queue, &target, &mut rt);
            let pixels = target.read(&gpu.device);
            if let Some(child) = encoder.as_mut() {
                child
                    .stdin
                    .as_mut()
                    .context("Encoder input")?
                    .write_all(&pixels)?;
            } else {
                rune::render::write_png(file.path(), w, h, &pixels)?;
            }
            println!("output={i} timeline={at}");
        }
        Ok(())
    })();
    if let Some(mut child) = encoder {
        let status = child.wait()?;
        result?;
        ensure!(status.success(), "Studio encoder failed: {status}");
    } else {
        result?;
    }
    file.persist_noclobber(out)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn studio_capture_frames() {
        let mut q = Shot {
            panel: Panel::Studio,
            width: 1280,
            height: 720,
            scale: 3,
            start: 17,
            end: 23,
            frames: 4,
            select: None,
        };
        assert_eq!(q.dimensions().unwrap(), (3840, 2160));
        assert_eq!(
            (0..4).map(|i| q.at(i)).collect::<Vec<_>>(),
            [17, 19, 21, 23]
        );
        q.end = 10;
        assert_eq!(
            (0..4).map(|i| q.at(i)).collect::<Vec<_>>(),
            [17, 15, 12, 10]
        );
        q.scale = u32::MAX;
        assert!(q.dimensions().is_err());
    }
}

static BUSY: AtomicBool = AtomicBool::new(false);

pub(super) fn menu(s: &Studio) -> El {
    let mut list = col()
        .w_full()
        .gap(6.)
        .child(title("Capture studio", 15., 650., TEXT))
        .child(title("PNG at playhead · 3×", 11., 550., MUTED));
    let busy = BUSY.load(Ordering::Acquire);
    for (panel, label) in [
        (Panel::Studio, "Full studio"),
        (Panel::Monitor, "Monitor"),
        (Panel::Timeline, "Timeline"),
        (Panel::Inspector, "Inspector"),
        (Panel::Assets, "Assets"),
    ] {
        list = list.child(
            button(format!("still-{label}"), label, false, move |s| {
                start(s, panel, false)
            })
            .disabled(busy),
        );
    }
    let left = s.nle.edit.duration().saturating_sub(s.nle.position);
    list = list.child(title(
        "Silent video · next 3 seconds · 2×",
        11.,
        550.,
        MUTED,
    ));
    for (panel, label) in [
        (Panel::Studio, "Studio scrub"),
        (Panel::Timeline, "Timeline scrub"),
    ] {
        list = list.child(
            button(format!("movie-{label}"), label, false, move |s| {
                start(s, panel, true)
            })
            .disabled(busy || left < 2),
        );
    }
    list.child(title(
        if busy {
            "Rendering…"
        } else {
            "Saves to Movies / Producer Captures"
        },
        11.,
        500.,
        MUTED,
    ))
}

fn start(s: &mut Studio, panel: Panel, movie: bool) {
    s.desk_ui.monitor_menu = None;
    let Some(live) = &s.live else { return };
    let n = &s.nle;
    let length = n.edit.duration();
    if length == 0 || BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    let start = n.position.min(length - 1);
    let frames = if movie {
        (length - start).min(u64::from(n.edit.fps) * 3) as u32
    } else {
        1
    };
    let (width, height) = match panel {
        Panel::Assets | Panel::Inspector => (400, 900),
        Panel::Timeline => (1440, 388),
        Panel::Monitor => (1440, 810),
        Panel::Studio => (1440, 900),
    };
    let shot = Shot {
        panel,
        width,
        height,
        start,
        frames,
        end: start + u64::from(frames) - 1,
        scale: if movie { 2 } else { 3 },
        select: None,
    };
    let save = n.capture_snapshot();
    let project = live.snapshot.project.clone();
    let root = live.handle.root.clone();
    let tx = s.job_tx.clone();
    s.error = "Rendering studio capture…".into();
    std::thread::spawn(move || {
        let result = (|| -> Result<String> {
            let room = tempfile::tempdir()?;
            save(room.path())?;
            std::fs::write(room.path().join("room.json"), serde_json::to_vec(&project)?)?;
            let config = room.path().join("shot.json");
            std::fs::write(&config, serde_json::to_vec(&shot)?)?;
            let dir = PathBuf::from(std::env::var_os("HOME").context("Home folder unavailable")?)
                .join("Movies/Producer Captures");
            std::fs::create_dir_all(&dir)?;
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_millis();
            let dst = dir.join(format!(
                "Studio {stamp}.{}",
                if frames > 1 { "mp4" } else { "png" }
            ));
            let result = Command::new(std::env::current_exe()?)
                .arg("studio-capture")
                .arg(room.path())
                .arg(config)
                .arg(&dst)
                .env_remove("PRODUCER_DEV_MOTION_BENCH")
                .stdout(Stdio::null())
                .output()?;
            ensure!(
                result.status.success(),
                "Capture failed · {}",
                String::from_utf8_lossy(&result.stderr)
                    .lines()
                    .last()
                    .unwrap_or("renderer exited")
            );
            let _ = Command::new("/usr/bin/open").arg("-R").arg(&dst).status();
            Ok(format!("Saved {}", dst.display()))
        })();
        BUSY.store(false, Ordering::Release);
        let _ = tx.send((root, result));
    });
}
