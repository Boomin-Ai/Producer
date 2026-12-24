//! Render a set through the same native preparation and output path as the room.
use crate::{engine, model, platform, root, visuals};
use anyhow::{ensure, Context, Result};
use std::{
    path::Path,
    time::Instant,
};

/// Select a frame in a source segment on the private copy. Program's retimed
/// editorial occurrences are evaluated separately by the Program renderer.
pub(crate) fn select_show_frame(
    project: &mut model::RoomProject,
    show: &str,
    segment: &str,
    seconds: f64,
) -> Result<model::SetLayoutPair> {
    let time = model::time(seconds)?;
    project.enter_segment(show, segment)?;
    let part = project.active_segment()?.context("Missing show segment")?;
    ensure!(
        project.segment_duration(show, part).is_none_or(|duration| seconds <= duration),
        "Preview time exceeds the segment duration"
    );
    if let Some(cue) = cue_at(project, time).cloned() {
        cue.apply(project)?;
    }
    let pair = project.show_layout_at(seconds).context("Missing Show layout")?;
    project.shot_override = Some(pair.clone());
    Ok(pair)
}

fn cue_at(project: &model::RoomProject, time: producer_production_contract::Time) -> Option<&engine::show_lane::Cue> {
    let (show, segment) = project.playing_segment.as_ref()?;
    let ms = time.ticks().max(0) as u64 * 1000 / u64::from(time.rate());
    engine::show_lane::lane(project, show, segment)?.range(..=ms).next_back().map(|(_, cue)| cue)
}

pub(crate) fn camera_at(
    project: &model::RoomProject,
    pair: &model::SetLayoutPair,
    seconds: f64,
) -> Option<model::SetCamera> {
    project.timed_set_camera(pair, seconds)
        .or_else(|| project.set_camera_override(&project.scene, pair))
}

pub(crate) fn stage_look_at(
    project: &model::RoomProject,
    pair: &model::SetLayoutPair,
    seconds: f64,
) -> Option<model::StageLook> {
    project.timed_stage_look(pair, seconds)
        .or_else(|| project.stage_look(&project.scene, pair))
}

pub fn run(args: &[String], rehearsal: bool, outputs: bool) -> Result<()> {
    let out = Path::new(args.first().context("Expected output directory")?);
    let room: model::RoomProject =
        serde_json::from_slice(&std::fs::read(root().join("room.json"))?)?;
    let mut project = room.live_set()?;
    let mut cache = visuals::VisualCache::new(&root());
    let native = platform::NativeRoom::new()?;
    native.prepare([project.canvas.landscape, project.canvas.vertical])?;
    if rehearsal {
        let candidate = args.get(1).context("Expected candidate set JSON")?;
        let draft = serde_json::from_slice(&std::fs::read(candidate)?)?;
        if let Some(baseline) = args.get(2) {
            let baseline = serde_json::from_slice(&std::fs::read(baseline)?)?;
            project = engine::set_edit_project(&project, &project.scene, &baseline)?;
        }
        capture(
            &native,
            &mut cache,
            &project,
            &out.join(if outputs { "orbital" } else { "pressure" }),
            2.,
            1,
        )?;
        let next = engine::set_edit_project(&project, &project.scene, &draft)?;
        capture(
            &native,
            &mut cache,
            &next,
            &out.join(if outputs { "jetstream" } else { "aurora" }),
            2.,
            2,
        )?;
        capture(
            &native,
            &mut cache,
            &next,
            &out.join(if outputs {
                "jetstream-motion"
            } else {
                "aurora-motion"
            }),
            4.,
            3,
        )?;
        if outputs {
            for (i, choice) in project
                .set_layout_choices(&project.scene)
                .into_iter()
                .enumerate()
            {
                let mut alternate = project.clone();
                alternate.mount_set(Some(project.scene.clone()), Some(choice.pair))?;
                capture(
                    &native,
                    &mut cache,
                    &alternate,
                    &out.join(choice.label.to_lowercase()),
                    2.,
                    4 + i as u64,
                )?;
            }
        }
        return Ok(());
    }
    if args.get(1).is_some_and(|s| s == "--show") {
        ensure!(args.len() == 5, "Expected destination --show SHOW SEGMENT SECONDS");
        let seconds = args[4].parse::<f64>()?;
        let mut timed = room;
        select_show_frame(&mut timed, &args[2], &args[3], seconds)?;
        return capture(&native, &mut cache, &timed.live_set()?, out, seconds, 1);
    }
    if let Some(label) = args.get(1) {
        let pair = project
            .set_layout_choices(&project.scene)
            .into_iter()
            .find(|c| c.label == *label || c.pair.ids().contains(&label.as_str()))
            .context("Unknown layout")?
            .pair;
        project.mount_set(Some(project.scene.clone()), Some(pair))?;
    }
    let time = args
        .get(2)
        .map(|s| s.parse::<f64>())
        .transpose()?
        .unwrap_or(2.);
    capture(&native, &mut cache, &project, out, time, 1)
}

// One private GPU context per process, recreated on room or canvas change.
// Its writable targets are never shared with the live render queue.
struct ReviewRenderer {
    room: std::path::PathBuf,
    sizes: [producer_native_media::boundary::OutputSize; 2],
    native: platform::NativeRoom,
    cache: visuals::VisualCache,
    generation: u64,
    posters: std::collections::VecDeque<ReviewPair>,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct PosterSample {
    pub seconds: f64,
    pub connected: bool,
    pub max_dimension: u32,
}

struct ReviewPair {
    sample: PosterSample,
    camera: Option<model::SetCamera>,
    stage_look: Option<model::StageLook>,
    resources: std::sync::Weak<visuals::Visuals>,
    samples: Vec<Option<producer_production_core::compile::Sample>>,
    wave: bool,
    images: [Vec<u8>; 2],
}

impl ReviewRenderer {
    fn render(
        &mut self,
        live: &model::RoomProject,
        plan: &producer_production_core::compile::Plan,
        samples: &[Option<producer_production_core::compile::Sample>],
        wave: bool,
        dir: &Path,
        sample: PosterSample,
    ) -> Result<serde_json::Value> {
        let start = Instant::now();
        let prepared = self.cache.prepare(live, plan)?;
        // Viewpoint and stage controls change pixels while reusing GPU resources.
        let camera = camera_at(live, &prepared.pair, sample.seconds);
        let stage_look = stage_look_at(live, &prepared.pair, sample.seconds);
        let prepare_ms = start.elapsed().as_secs_f64() * 1000.;
        let files = ["landscape.png", "portrait.png"].map(|name| dir.join(name));
        self.posters.retain(|p| p.resources.strong_count() > 0);
        if let Some(hit) = self.posters.iter().find(|p| {
            p.sample == sample
                && p.camera == camera
                && p.stage_look == stage_look
                && p.wave == wave
                && p.samples == samples
                && p.resources.ptr_eq(&std::sync::Arc::downgrade(&prepared))
        }) {
            std::fs::create_dir_all(dir)?;
            for (path, bytes) in files.iter().zip(&hit.images) {
                std::fs::write(path, bytes)?;
            }
            return Ok(serde_json::json!({"reused":true,"prepareMs":prepare_ms,"captureMs":0.}));
        }
        self.generation += 1;
        let capture = Instant::now();
        capture_prepared(
            &self.native,
            live,
            plan,
            &prepared,
            dir,
            sample.seconds,
            self.generation,
            sample.connected,
            wave,
            sample.max_dimension,
            None,
        )?;
        let capture_ms = capture.elapsed().as_secs_f64() * 1000.;
        let images = [std::fs::read(&files[0])?, std::fs::read(&files[1])?];
        if images.iter().map(Vec::len).sum::<usize>() <= 4 * 1024 * 1024 {
            self.posters.push_front(ReviewPair {
                camera,
                stage_look,
                resources: std::sync::Arc::downgrade(&prepared),
                samples: samples.to_vec(),
                wave,
                images,
                sample,
            });
            self.posters.truncate(3);
        }
        Ok(serde_json::json!({"reused":false,"prepareMs":prepare_ms,"captureMs":capture_ms}))
    }
}

fn with_review_renderer<T>(
    room: &Path,
    sizes: [producer_native_media::boundary::OutputSize; 2],
    f: impl FnOnce(&mut ReviewRenderer) -> Result<T>,
) -> Result<T> {
    use std::sync::{Mutex, OnceLock};
    static WORKER: OnceLock<Mutex<Option<ReviewRenderer>>> = OnceLock::new();
    with_renderer_slot(WORKER.get_or_init(Default::default), room, sizes, f)
}

fn with_renderer_slot<T>(
    slot: &std::sync::Mutex<Option<ReviewRenderer>>,
    room: &Path,
    sizes: [producer_native_media::boundary::OutputSize; 2],
    f: impl FnOnce(&mut ReviewRenderer) -> Result<T>,
) -> Result<T> {
    let mut worker = slot
        .lock()
        .map_err(|_| anyhow::anyhow!("Private renderer stopped"))?;
    if worker
        .as_ref()
        .is_none_or(|r| r.room != room || r.sizes != sizes)
    {
        let native = platform::NativeRoom::new()?;
        native.prepare(sizes)?;
        let cache = visuals::VisualCache::for_inspection(&room);
        *worker = Some(ReviewRenderer {
            room: room.to_path_buf(),
            sizes,
            native,
            cache,
            generation: 0,
            posters: Default::default(),
        });
    }
    let renderer = worker.as_mut().context("Private renderer unavailable")?;
    f(renderer)
}

/// Compile at the authored canvas dimensions, then rasterize the same draw list
/// directly into a small, disconnected GPU target owned by the layout browser.
pub(crate) fn layout_thumbnail(
    room: &Path, mut project: model::RoomProject, id: &str, landscape: &str, max_dimension: u32,
) -> Result<image::RgbaImage> {
    use producer_native_media::boundary::OutputSize;
    use std::sync::{Mutex, OnceLock};

    static THUMBNAILS: OnceLock<Mutex<Option<ReviewRenderer>>> = OnceLock::new();
    let pair = project.set_layout_choices(id).into_iter()
        .find(|c| c.pair.ids().contains(&landscape)).context("Unknown layout thumbnail")?.pair;
    let portrait = landscape == pair.vertical;
    project.mount_set(Some(id.to_owned()), Some(pair))?;
    let mut live = project.live_set()?;
    let plan = live.compile()?;
    let small = |size: OutputSize| {
        let ratio = f64::from(max_dimension) / f64::from(size.width.max(size.height).max(1));
        let dimension = |v: u32| ((f64::from(v) * ratio / 2.).round() as u32 * 2).max(64);
        OutputSize { width: dimension(size.width), height: dimension(size.height) }
    };
    let targets = [small(live.canvas.landscape), small(live.canvas.vertical)];
    // The terminal pass of an output graph writes directly to the destination.
    // Its Metal surface must match that destination exactly. Keep the authored
    // plan intact and prepare only the private thumbnail copy at poster size.
    let set = &live.production.sets[&live.scene];
    if live.output_layouts().iter().any(|(name, _)| {
        set.output_graphs.get(*name).is_some_and(|id| !set.graphs[id].is_composite())
    }) {
        live.canvas.landscape = targets[0];
        live.canvas.vertical = targets[1];
    }
    let scratch = tempfile::tempdir()?;
    with_renderer_slot(THUMBNAILS.get_or_init(Default::default), room, targets, |r| {
        let prepared = r.cache.prepare(&live, &plan)?;
        r.generation += 1;
        let (pictures, screen) = preview_pictures()?;
        let sample = FrameSample {
        voice: 0.,
            live: 2., timeline: 2., set_motion: 2., progress: None, fixture_time: 2.,
            host: true, guest: true, pictures: Some(pictures), screen: Some(screen),
        };
        capture_outputs(&r.native, &live, &plan, &prepared, scratch.path(), r.generation,
            engine::camera_border_wave(room)?, 0, sample, &targets[..if portrait { 2 } else { 1 }], None)
    })?;
    Ok(image::open(scratch.path().join(if portrait { "portrait.png" } else { "landscape.png" }))?.into_rgba8())
}

pub(crate) fn inspect_pair(
    room: &Path,
    live: &model::RoomProject,
    dest: &Path,
    seconds: f64,
    connected: bool,
    max_dimension: u32,
    profile_gpu: bool,
    audience_member: Option<&platform::TextCache>,
    uhd: bool,
) -> Result<(u64, Option<serde_json::Value>)> {
    let sizes = [live.canvas.landscape, live.canvas.vertical];
    let draw = |r: &mut ReviewRenderer| -> Result<_> {
        let plan = live.compile()?;
        let prepared = r.cache.prepare(live, &plan)?;
        r.generation += 1;
        let wave = engine::camera_border_wave(room)?;
        if profile_gpu { r.native.set_rehearsal_timing(true); }
        let captured = capture_prepared(
            &r.native,
            live,
            &plan,
            &prepared,
            dest,
            seconds,
            r.generation,
            connected,
            wave,
            max_dimension,
            audience_member,
        );
        if profile_gpu { r.native.set_rehearsal_timing(false); }
        captured?;
        let profile = if profile_gpu {
            let mut report = serde_json::Map::new();
            for (output, view) in ["landscape", "portrait"].iter().enumerate() {
                let mut measured = r.native.rehearsal_timing(output as u32, r.generation)?;
                if let Some(rows) = measured["renderEncoders"].as_array_mut() {
                    for row in rows {
                        let name = row["preparedSlot"].as_u64()
                            .and_then(|i| prepared.pass_labels.get(i as usize))
                            .map_or("scene composite", String::as_str);
                        row["pass"] = serde_json::json!(name);
                    }
                }
                report.insert((*view).to_owned(), measured);
            }
            Some(serde_json::Value::Object(report))
        } else { None };
        Ok((r.native.device_registry_id(), profile))
    };
    if !uhd {
        return with_review_renderer(room, sizes, draw);
    }

    // The native renderer retains intermediate Metal surfaces between draws.
    // Serialize UHD captures and drop the entire slot on both success and error.
    static UHD: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = UHD.lock().map_err(|_| anyhow::anyhow!("4K renderer stopped"))?;
    with_renderer_slot(&std::sync::Mutex::new(None), room, sizes, |r| {
        r.cache = visuals::VisualCache::for_uhd_inspection(room);
        draw(r)
    })
}

/// Private rehearsal uses generated calibration pictures in the normal video slots.
pub(crate) fn authored_pairs_in(
    room: &Path,
    project: &model::RoomProject,
    id: &str,
    out: &Path,
    max_dimension: u32,
    check: impl FnMut(&str) -> Result<()>,
) -> Result<Vec<(String, std::path::PathBuf)>> {
    let choices = project.set_layout_choices(id);
    let sample = PosterSample { seconds: 2., connected: true, max_dimension };
    let (rendered, receipt) = inspect_layout_pairs(room, project, id, out, &choices, sample, check)?;
    std::fs::write(out.join("rehearsal.json"), serde_json::to_vec_pretty(&receipt)?)?;
    Ok(rendered)
}

pub(crate) fn inspect_layout_pairs(
    room: &Path,
    project: &model::RoomProject,
    id: &str,
    out: &Path,
    choices: &[model::SetLayoutChoice],
    sample: PosterSample,
    mut check: impl FnMut(&str) -> Result<()>,
) -> Result<(Vec<(String, std::path::PathBuf)>, serde_json::Value)> {
    let sizes = [project.canvas.landscape, project.canvas.vertical];
    with_review_renderer(room, sizes, |renderer| {
        let first = choices.first().context("No layout pairs to rehearse")?;
        check(&first.label)?;
        let mut mounted = project.clone();
        mounted.mount_set(Some(id.into()), Some(first.pair.clone()))?;
        let mut live = mounted.live_set()?;
        // A set compiles once into a plan containing all its layouts. Changing the output
        // pair selects different nodes from that plan; its timeline and bindings stay fixed.
        let started = Instant::now();
        let plan = live.compile()?;
        let sequence = &plan.sequences["main"];
        let mut samples = vec![None; sequence.tracks.len()];
        sequence.evaluate_into(model::time(sample.seconds)?, &mut samples)
            .map_err(|e| anyhow::anyhow!("{e:?}"))?;
        let compile_ms = started.elapsed().as_secs_f64() * 1000.;
        let wave = engine::camera_border_wave(room)?;
        let mut rendered = Vec::new();
        let mut receipts = Vec::new();
        for (index, choice) in choices.iter().enumerate() {
            if index != 0 { check(&choice.label)?; }
            let start = Instant::now();
            let dir = out.join(&choice.pair.landscape);
            live.mounted_layout = Some(choice.pair.clone());
            let mut pair_receipt = renderer
                .render(&live, &plan, &samples, wave, &dir, sample)
                .with_context(|| format!("{} output rehearsal", choice.label))?;
            pair_receipt["pair"] = serde_json::json!(&choice.pair);
            if let Some(camera) = camera_at(&live, &choice.pair, sample.seconds) {
                pair_receipt["setCamera"] = serde_json::json!(camera);
            }
            if let Some(look) = stage_look_at(&live, &choice.pair, sample.seconds) {
                pair_receipt["stageLook"] = serde_json::json!(look);
            }
            pair_receipt["prepareAndRenderMs"] =
                serde_json::json!(start.elapsed().as_secs_f64() * 1000.);
            receipts.push(pair_receipt);
            rendered.push((choice.label.clone(), dir));
        }
        use sha2::{Digest, Sha256};
        let receipt = serde_json::json!({"set":id,"compiledSha256":format!("{:x}",Sha256::digest(serde_json::to_vec(&project.production.sets[id])?)),
        "backend":"Metal","deviceRegistryId":renderer.native.device_registry_id(),"canvas":sizes,"maxPosterDimension":sample.max_dimension,
        "sourceSha256":project.authored_designs.get(id).map(|s| s.verified_revision(id,&project.production.sets[id])).transpose()?,
        "assetCatalogSha256":format!("{:x}",Sha256::digest(serde_json::to_vec(&project.production.assets)?)),
        "seconds":sample.seconds,"inputs":if sample.connected { "synthetic host and guest" } else { "disconnected" },"compileAndSampleMs":compile_ms,"pairs":receipts});
        Ok((rendered, receipt))
    })
}

pub(crate) fn authored_pairs(
    project: &model::RoomProject,
    id: &str,
    out: &Path,
    check: impl FnMut(&str) -> Result<()>,
) -> Result<Vec<(String, std::path::PathBuf)>> {
    authored_pairs_in(&root(), project, id, out, 0, check)
}

// Distinct BGRA charts expose swapped roles, stretching, cropping and UV displacement.
// Motion derives solely from the requested time. The private renderer never opens a device.
type Picture = std::sync::Arc<platform::Frame>;
fn preview_pictures() -> Result<&'static ([Picture; 2], Picture)> {
    static FRAMES: std::sync::OnceLock<([Picture; 2], Picture)> = std::sync::OnceLock::new();
    if let Some(frames) = FRAMES.get() { return Ok(frames); }
    let decode = |bytes: &[u8]| -> Result<_> {
        let mut image = image::load_from_memory(bytes)?.into_rgba8();
        for px in image.pixels_mut() { px.0.swap(0, 2); }
        Ok(std::sync::Arc::new(platform::Frame::guest(image.as_raw(), image.width() as usize, image.height() as usize)
            .context("Unable to allocate layout preview image")?))
    };
    let frames = [decode(include_bytes!("../starter-studios/layouts/host.jpg"))?,
        decode(include_bytes!("../starter-studios/layouts/guest.jpg"))?];
    let screen = decode(include_bytes!("../starter-studios/layouts/screen.jpg"))?;
    Ok(FRAMES.get_or_init(|| (frames, screen)))
}

pub(crate) fn test_picture(guest: bool, time: f64) -> Result<std::sync::Arc<platform::Frame>> {
    // The standard rehearsal always samples at two seconds. Retain its two immutable
    // surfaces in the private process; arbitrary cue times still get their own pixels.
    static FIXED: [std::sync::OnceLock<std::sync::Arc<platform::Frame>>; 2] =
        [const { std::sync::OnceLock::new() }; 2];
    let fixed = &FIXED[usize::from(guest)];
    if time == 2. {
        if let Some(frame) = fixed.get() {
            return Ok(frame.clone());
        }
    }
    let (w, h) = (320usize, 180usize);
    let mut bgra = Vec::with_capacity(w * h * 4);
    let phase = (time * 48.).rem_euclid(w as f64) as usize;
    for y in 0..h {
        for x in 0..w {
            let dx = x as i32 - 160;
            let dy = y as i32 - 90;
            let radius = dx * dx + dy * dy;
            let grid = x % 24 <= 1 || y % 24 <= 1;
            let bar = (x + w - phase) % w < 4;
            let mut color = if guest {
                [56, 99, 168, 255]
            } else {
                [145, 88, 32, 255]
            };
            if (44 * 44..=46 * 46).contains(&radius) || bar {
                color = [245, 245, 245, 255];
            } else if grid {
                color = [58, 58, 58, 255];
            }
            bgra.extend_from_slice(&color);
        }
    }
    let frame = std::sync::Arc::new(platform::Frame::guest(&bgra, w, h)
        .context("Unable to allocate private review input")?);
    if time == 2. {
        return Ok(fixed.get_or_init(|| frame).clone());
    }
    Ok(frame)
}

fn capture(
    native: &platform::NativeRoom,
    cache: &mut visuals::VisualCache,
    project: &model::RoomProject,
    out: &Path,
    time: f64,
    generation: u64,
) -> Result<()> {
    let plan = project.compile()?;
    let visuals = cache.prepare(project, &plan)?;
    capture_prepared(
        native,
        project,
        &plan,
        &visuals,
        out,
        time,
        generation,
        false,
        engine::camera_border_wave(&root())?,
        0,
        None,
    )
}

pub(crate) fn capture_prepared(
    native: &platform::NativeRoom,
    project: &model::RoomProject,
    plan: &producer_production_core::compile::Plan,
    visuals: &visuals::Visuals,
    out: &Path,
    time: f64,
    generation: u64,
    fixtures: bool,
    wave: bool,
    max_dimension: u32,
    audience_member: Option<&platform::TextCache>,
) -> Result<()> {
    let sample = FrameSample {
        voice: 0.,
        live: time,
        timeline: time,
        set_motion: time,
        progress: None,
        fixture_time: time,
        host: fixtures,
        guest: fixtures,
        pictures: None,
        screen: None,
    };
    let targets = [project.canvas.landscape, project.canvas.vertical];
    capture_outputs(
        native,
        project,
        plan,
        visuals,
        out,
        generation,
        wave,
        max_dimension,
        sample,
        &targets,
        audience_member,
    )
}

pub(crate) struct FrameSample<'a> {
    pub live: f64,
    pub voice: f32,
    pub timeline: f64,
    pub set_motion: f64,
    pub progress: Option<f32>,
    pub fixture_time: f64,
    pub host: bool,
    pub guest: bool,
    pub screen: Option<&'a std::sync::Arc<platform::Frame>>,
    pub pictures: Option<&'a [std::sync::Arc<platform::Frame>; 2]>,
}

pub(crate) fn capture_sample(
    native: &platform::NativeRoom,
    project: &model::RoomProject,
    plan: &producer_production_core::compile::Plan,
    visuals: &visuals::Visuals,
    out: &Path,
    generation: u64,
    wave: bool,
    max_dimension: u32,
    sample: FrameSample<'_>,
) -> Result<()> {
    let targets = [project.canvas.landscape, project.canvas.vertical];
    capture_outputs(native, project, plan, visuals, out, generation, wave, max_dimension, sample, &targets, None)
}

fn capture_outputs(
    native: &platform::NativeRoom,
    project: &model::RoomProject,
    plan: &producer_production_core::compile::Plan,
    visuals: &visuals::Visuals,
    out: &Path,
    generation: u64,
    wave: bool,
    max_dimension: u32,
    sample: FrameSample<'_>,
    targets: &[producer_native_media::boundary::OutputSize],
    audience_member: Option<&platform::TextCache>,
) -> Result<()> {
    let mut frames = std::array::from_fn(|_| None);
    let picture = |guest| match sample.pictures {
        Some(pictures) => Ok(pictures[usize::from(guest)].clone()),
        None => test_picture(guest, sample.fixture_time),
    };
    if sample.host {
        frames[0] = Some(picture(false)?);
    }
    frames[1] = sample.screen.cloned();
    if let Some(slot) = project.rtc_video_slot().filter(|_| sample.guest) {
        frames[slot] = Some(picture(true)?);
    }
    let active = std::array::from_fn(|slot| frames[slot].is_some());
    let seq = &plan.sequences["main"];
    let mut samples = vec![None; seq.tracks.len()];
    let time = model::time(sample.timeline)?;
    seq.evaluate_into(time, &mut samples)
        .map_err(|e| anyhow::anyhow!("{e:?}"))?;
    std::fs::create_dir_all(out)?;
    let camera_zoom = project.camera_framing.get(&project.scene).and_then(|layouts| layouts.get(&visuals.pair.vertical));
    let set_camera = camera_at(project, &visuals.pair, sample.timeline);
    let stage_look = stage_look_at(project, &visuals.pair, sample.timeline);
    let visible = cue_at(project, time).map(|cue| &cue.visible);
    for (i, ((_, size), target)) in project.output_layouts().into_iter().zip(targets).enumerate() {
        let mut draws = Vec::new();
        visuals.draw_transition(
            plan,
            &samples,
            i,
            size,
            &frames,
            active,
            sample.live,
            sample.timeline,
            sample.set_motion,
            wave,
            &mut draws,
            None,
            sample.progress,
            crate::speaker_split::CENTER,
            [100; 3],
            camera_zoom, visible, None, set_camera, stage_look,
        );
        let completions = native.shared.poster_frames.get_or_init(Default::default);
        let submitted = platform::host_time();
        ensure!(
            native.target.render_world(
                i,
                target.width,
                target.height,
                &draws,
                &frames,
                &visuals.text, None, None,
                submitted,
                generation, None,
                visuals.motion_badge.as_ref().map(|t| (t,sample.set_motion)),
                visuals.motion_scene.as_ref().map(|scene| crate::render_graph::procedural::Sample {
                    scene,live:sample.live,timeline:sample.set_motion,voice:sample.voice,
                }).map(crate::platform::World::Undertow).or_else(||visuals.resonance.map(|c|
                    crate::platform::World::Resonance(c.still(sample.live,sample.voice)))) ,
                audience_member,
            ),
            "Render refused"
        );
        let frame = completions.wait(i, generation, submitted)?;
        unsafe extern "C" {
            fn nr_write_poster(
                pixel: *mut std::ffi::c_void,
                path: *const std::ffi::c_char,
                max_dimension: u32,
            ) -> bool;
        }
        let path = out.join(["landscape.png", "portrait.png"][i]);
        let cpath = std::ffi::CString::new(path.as_os_str().as_encoded_bytes())?;
        ensure!(
            unsafe { nr_write_poster(frame.ptr.as_ptr(), cpath.as_ptr(), max_dimension) },
            "PNG export failed"
        );
    }
    Ok(())
}

/// Deterministic two-document rehearsal through the normal room renderer.
pub fn filmstrip(args: &[String]) -> Result<()> {
    use sha2::{Digest, Sha256};
    ensure!(
        args.len() == 4,
        "Expected destination, baseline set, edited set, and duration in seconds"
    );
    let out = Path::new(&args[0]);
    let seconds: u64 = args[3].parse()?;
    ensure!((1..=30).contains(&seconds), "Expected 1..30 seconds");
    let room: model::RoomProject =
        serde_json::from_slice(&std::fs::read(root().join("room.json"))?)?;
    let mut project = room.live_set()?;
    let renderer = platform::NativeRoom::new()?;
    renderer.prepare([project.canvas.landscape, project.canvas.vertical])?;
    let mut cache = visuals::VisualCache::new(&root());
    let mut revision = 0;
    let mut documents = Vec::new();
    for (index, file) in args[1..=2].iter().enumerate() {
        let bytes = std::fs::read(file)?;
        let draft = serde_json::from_slice(&bytes)?;
        project = engine::set_edit_project(&project, &project.scene, &draft)?;
        let plan = project.compile()?;
        let visuals = cache.prepare(&project, &plan)?;
        let dir = out.join(["original", "edited"][index]);
        for n in 0..seconds * 15 {
            revision += 1;
            capture_prepared(
                &renderer,
                &project,
                &plan,
                &visuals,
                &dir.join(format!("{n:04}")),
                n as f64 / 15.,
                revision,
                false,
                engine::camera_border_wave(&root())?,
                0,
                None,
            )?;
        }
        documents.push(format!("{:x}", Sha256::digest(bytes)));
    }
    let executable = std::env::current_exe()?;
    let report = serde_json::json!({"pid":std::process::id(),"executableSha256":format!("{:x}",Sha256::digest(std::fs::read(executable)?)),
        "documentSha256":documents,"pairedFramesPerDocument":seconds*15,"fps":15,"source":"native Metal program output","inputs":"offline"});
    std::fs::write(
        out.join("verification.json"),
        serde_json::to_string_pretty(&report)?,
    )?;
    Ok(())
}

#[cfg(test)]
mod thumbnail_tests {
    use super::*;
    use producer_production_contract::{Asset, AssetKind};
    use sha2::{Digest, Sha256};

    #[test]
    fn authored_image_fill_is_rasterized_into_a_small_layout_poster() {
        let room = tempfile::tempdir().unwrap();
        let assets = room.path().join("assets");
        std::fs::create_dir(&assets).unwrap();
        let mut png = std::io::Cursor::new(Vec::new());
        let img = image::RgbImage::from_pixel(16, 16, image::Rgb([215, 38, 28]));
        img.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let bytes = png.into_inner();
        let digest = format!("{:x}", Sha256::digest(&bytes));
        std::fs::write(assets.join(format!("{digest}.png")), bytes).unwrap();
        let mut room_project = model::RoomProject::demo();
        room_project.production.assets.insert("card-image".into(), Asset {
            hash: digest, kind: AssetKind::Image, available: None,
        });
        let layout = |orientation: &str, width: u32, height: u32| {
            let frame = serde_json::json!({"x":0,"y":0,"width":width,"height":height});
            serde_json::json!({"orientation":orientation,"width":width,"height":height,"root":{
                "id":"stage","frame":frame,"content":{"kind":"group"},"children":[{
                    "id":"art","frame":frame,"content":{"kind":"group"},
                    "style":{"fill":{"kind":"image","asset":"card-image","fit":"cover"}}
                }]
            }})
        };
        room_project.production.sets.insert("poster-set".into(), serde_json::from_value(
            serde_json::json!({"canvasFit":"contain","layouts":{
                "landscape":layout("landscape",1280,720), "vertical":layout("vertical",720,1280)
            }})).unwrap());
        let poster = layout_thumbnail(room.path(), room_project, "poster-set", "landscape", 288).unwrap();
        assert_eq!(poster.dimensions(), (288, 162));
        let [r,g,b,_] = poster.get_pixel(144, 81).0;
        assert!(r > 130 && r.saturating_sub(g) > 70 && r.saturating_sub(b) > 70,
            "Expected the authored red artwork, got {r}, {g}, {b}");
    }
}
