//! Headless replay through the program's set clock, reversible layout handoff and Metal output.
use super::{ReversibleLayout, SetMotionClock};
use crate::{
    model::RoomProject, platform::{Frame, NativeRoom}, posters, root, set_slots, visuals::VisualCache,
};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::json;
use std::{fs, path::{Path, PathBuf}, sync::Arc};

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Sequence {
    set: String,
    start: String,
    cues: Vec<Cue>,
    sample_pictures: Option<[PathBuf; 2]>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Cue {
    at: f64,
    #[serde(default)]
    voice: f32,
    layout: Option<String>,
    playing: Option<bool>,
    host: bool,
    guest: bool,
}

fn sample_picture(path: &Path) -> Result<Arc<Frame>> {
    let mut reader = image::ImageReader::open(path)?.with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    reader.limits(limits);
    let mut picture = reader.decode()?.thumbnail(640, 360).to_rgba8();
    let (width, height) = picture.dimensions();
    for pixel in picture.pixels_mut() {
        pixel.0.swap(0, 2);
        pixel.0[3] = 255;
    }
    Frame::guest(picture.as_raw(), width as usize, height as usize)
        .map(Arc::new)
        .context("Unable to prepare rehearsal picture")
}

fn mount(studio: &mut RoomProject, set: &str, choice: &str) -> Result<()> {
    let pair = studio
        .set_layout_choices(set)
        .into_iter()
        .find(|c| c.label.eq_ignore_ascii_case(choice) || c.pair.landscape == choice)
        .context("Unknown rehearsal layout")?
        .pair;
    studio.mount_set(Some(set.to_owned()), Some(pair))
}

fn mounted(studio: &RoomProject, set: &str, choice: &str) -> Result<RoomProject> {
    let mut copy = studio.clone();
    mount(&mut copy, set, choice)?;
    copy.live_set()
}

pub(crate) fn run(args: &[String]) -> Result<()> {
    ensure!(
        args.len() == 2 || (args.len() == 4 && args[2] == "--candidate"),
        "Expected cue sheet, new frames directory and optional --candidate design JSON"
    );
    let seq: Sequence = serde_json::from_slice(&fs::read(&args[0])?)?;
    let out = Path::new(&args[1]);
    ensure!((1..=120).contains(&seq.cues.len()), "Expected 1..120 cues");
    let pictures = seq.sample_pictures.as_ref()
        .map(|paths| -> Result<_> { Ok([sample_picture(&paths[0])?, sample_picture(&paths[1])?]) })
        .transpose()?;
    let mut studio: RoomProject = serde_json::from_slice(&fs::read(root().join("room.json"))?)?;
    if let Some(path) = args.get(3) {
        let design = serde_json::from_slice(&fs::read(path)?)?;
        let candidate = crate::authored_set::prepare(&studio, design)?;
        ensure!(candidate.id() == seq.set, "Cue sheet and candidate must select the same set");
        candidate.install(&mut studio)?;
        crate::render_graph::inspect(&studio.production.sets[&seq.set])?;
    }
    let mut project = mounted(&studio, &seq.set, &seq.start)?;
    let mut plan = project.compile()?;
    let mut cache = VisualCache::new(&root());
    let mut visuals = cache.prepare(&project, &plan)?;
    let renderer = NativeRoom::new()?;
    renderer.prepare([project.canvas.landscape, project.canvas.vertical])?;
    fs::create_dir(out).context("Choose a fresh destination for rehearsal frames")?;
    let mut transition: Option<ReversibleLayout> = None;
    let mut set_clock = SetMotionClock::Timeline;
    let mut last_sample = 0.;
    let mut last_time = 0.;
    let mut trace = Vec::new();
    for (i, cue) in seq.cues.into_iter().enumerate() {
        ensure!(
            (last_time..=3600.).contains(&cue.at),
            "Cue times must increase"
        );
        ensure!((0. ..=1.).contains(&cue.voice), "Rehearsal voice must be 0..1");
        last_time = cue.at;
        if let Some(choice) = cue.layout {
            let next = mounted(&studio, &seq.set, &choice)?;
            let next_plan = next.compile()?;
            let next_visuals = cache.prepare(&next, &next_plan)?;
            if next.output_layout_pair() != project.output_layout_pair() {
                transition = ReversibleLayout::between(
                    &project,
                    &next,
                    &visuals,
                    &next_visuals,
                    transition.as_ref(),
                    cue.at,
                );
            }
            project = next;
            plan = next_plan;
            visuals = next_visuals;
        }
        if let Some(playing) = cue.playing {
            set_clock.set_playing(playing, cue.at, last_sample, true);
        }
        last_sample = set_clock.sample(cue.at, cue.at, true).0;
        if transition.as_ref().is_some_and(|b| b.done(b.phase(cue.at))) {
            transition = None;
        }
        let progress = transition.as_ref().map(|b| b.graph_progress(cue.at));
        let frame_visuals = transition.as_ref().map_or(&visuals, |b| &b.visuals);
        let pair = project.output_layout_pair();
        let slots = set_slots::for_pair(&project, &project.production.sets[&seq.set], &pair)
            .into_iter()
            .map(|s| json!({"key":s.key, "source":s.source}))
            .collect::<Vec<_>>();
        posters::capture_sample(
            &renderer,
            &project,
            &plan,
            frame_visuals,
            &out.join(format!("{i:03}")),
            i as u64 + 1,
            false,
            0,
            posters::FrameSample {
                live: cue.at,
                voice: cue.voice,
                timeline: cue.at,
                set_motion: last_sample,
                progress,
                fixture_time: 1.,
                host: cue.host,
                guest: cue.guest,
                pictures: pictures.as_ref(),
                screen: None,
            },
        )?;
        trace.push(
            json!({"time":cue.at, "setMotion":last_sample, "transitionProgress":progress,
            "layout":pair, "rendered":frame_visuals.pair, "slots":slots,
            "placesGuest":frame_visuals.places_guest, "host":cue.host, "guest":cue.guest}),
        );
    }
    fs::write(out.join("trace.json"), serde_json::to_vec_pretty(&trace)?)?;
    Ok(())
}

mod live;

/// The default benchmark uses only deterministic fixtures. Only the explicit
/// --live form opens devices and writes two private Program stills.
pub(crate) fn benchmark(args: &[String]) -> Result<()> {
    let record = args.get(2).is_some_and(|flag| flag == "--live-record");
    let live = record || args.get(2).is_some_and(|flag| flag == "--live");
    let inspect_layout = args.len() == 4 && args[2] == "--layout";
    ensure!(
        args.len() == 2 || inspect_layout || (live && matches!(args.len(), 5 | 6)),
        "Expected a portable set and set ID, optionally --layout LAYOUT or --live LAYOUT NEW_DIRECTORY [SECONDS]"
    );
    let dir = tempfile::tempdir()?;
    let package = Path::new(&args[0]);
    super::persist(dir.path(), &RoomProject::demo())?;
    crate::authored_set::package::import(dir.path(), package, None)?;
    let studio: RoomProject = serde_json::from_slice(&fs::read(dir.path().join("room.json"))?)?;
    if live {
        let seconds = args.get(5).map(|v| v.parse::<u64>()).transpose()?.unwrap_or(12);
        return live::run(dir.path(), studio, &args[1], &args[3], Path::new(&args[4]), seconds, record);
    }
    let choices=studio.set_layout_choices(&args[1]);
    let set = studio.production.sets.get(&args[1]).context("Unknown set")?;
    let choice = if inspect_layout {
        choices.iter().find(|c| c.pair.landscape == args[3] || c.label.eq_ignore_ascii_case(&args[3]))
            .context("Requested layout is missing from the portable set")?
    } else {
        // Prefer the geometry stage when a set also provides a cheaper fallback.
        choices.iter().find(|c| {
            set.output_graphs.get(&c.pair.landscape).and_then(|id| set.graphs.get(id))
                .is_some_and(|graph| graph.profile == producer_production_contract::GraphProfile::Geometry)
        }).or_else(|| choices.iter().find(|c| c.pair.landscape == "conversation-landscape"))
            .or_else(|| choices.first()).context("No layout for this Set")?
    };
    let project = mounted(&studio, &args[1], &choice.pair.landscape)?;
    let plan = project.compile()?;
    let visuals = VisualCache::new(dir.path()).prepare(&project, &plan)?;
    let badge = visuals.motion_badge.as_ref();
    let scene = visuals.motion_scene.as_ref();
    let stage=visuals.resonance;
    // Native scene passes are submitted by visuals.draws on both outputs.
    // Require a real graph on each side so a plain composite cannot pass
    // this check merely because it has an output layout.
    let paired_graph = [&choice.pair.landscape, &choice.pair.vertical].iter().all(|name| {
        set.output_graphs.get(*name).and_then(|id| set.graphs.get(id))
            .is_some_and(|graph| !graph.is_composite())
    });
    ensure!(paired_graph || badge.is_some() || scene.is_some() || stage.is_some(),
        "Set has no paired scene or Motion artwork");
    let renderer = NativeRoom::new()?;
    let sizes = [project.canvas.landscape, project.canvas.vertical];
    renderer.prepare(sizes)?;
    let completions = renderer.shared.poster_frames.get_or_init(Default::default);
    let mut frames = std::array::from_fn(|_| None);
    frames[0] = Some(posters::test_picture(false, 1.)?);
    if paired_graph && inspect_layout {
        frames[1] = Some(posters::test_picture(false, 0.5)?);
    }
    if let Some(slot)=project.rtc_video_slot() {
        frames[slot] = Some(posters::test_picture(true, 1.)?);
    }
    if scene.is_some() || stage.is_some(){ensure!(renderer.target.prepare_motion_scene(stage.is_some()),"Motion scene shader unavailable");}
    let active = std::array::from_fn(|i| frames[i].is_some());
    let seq = &plan.sequences["main"];
    let mut samples = vec![None; seq.tracks.len()];
    let mut draws = vec![];
    let mut gaps = [0u32; 2];
    let mut peak = [0.0_f64; 2];
    let mut last = [0.0; 2];
    let mut first = [0.0; 2];
    let origin = std::time::Instant::now();
    let mut late = [0u64; 2];
    const WARM: u64 = 15;
    const N: u64 = 180;
    for n in 0..N + WARM {
        // Keep the same absolute clock across warmup and measurement. Restarting
        // it here would render two consecutive frames without a frame interval.
        let elapsed = n as f64 / 30.;
        std::thread::sleep(
            (origin + std::time::Duration::from_secs_f64(elapsed))
                .saturating_duration_since(std::time::Instant::now()),
        );
        let sec = n as f64 / 30.;
        seq.evaluate_into(crate::model::time(sec)?, &mut samples)
            .map_err(|e| anyhow::anyhow!("{e:?}"))?;
        let pts = crate::platform::host_time();
        for (i, size) in sizes.iter().enumerate() {
            visuals.draws(
                &plan, &samples, i, *size, &frames, active, sec, false, &mut draws,
            );
            ensure!(
                renderer.target.render_world(
                    i,
                    size.width,
                    size.height,
                    &draws,
                    &frames,
                    &visuals.text,
                    None,
                    None,
                    pts,
                    n + 1,
                    None,
                    badge.map(|track|(track, sec)),
                    scene.map(|scene|crate::render_graph::procedural::Sample {
                        scene,live:sec,timeline:sec,voice:(0.5+0.5*(sec*5.).sin()) as f32,
                    }).map(crate::platform::World::Undertow).or_else(||stage.map(|c|
                        crate::platform::World::Resonance(c.still(sec,(0.5+0.5*(sec*5.).sin()) as f32)))),
                    None
                ),
                "Paired output refused frame {n}"
            );
        }
        for (i, size) in sizes.iter().enumerate() {
            let frame = completions.wait(i, n + 1, pts)?;
            ensure!(
                (frame.width, frame.height) == (size.width as usize, size.height as usize),
                "Incorrect frame dimensions"
            );
            let now = origin.elapsed().as_secs_f64();
            if n >= WARM && now > elapsed + 1. / 30. {
                late[i] += 1;
            }
            if n == WARM {
                first[i] = now;
            }
            if n > WARM {
                let ms = (now - last[i]) * 1000.;
                peak[i] = peak[i].max(ms);
                if ms > 50. {
                    gaps[i] += 1;
                }
            }
            last[i] = now;
        }
    }
    let summary = |i: usize| {
        json!({"width":sizes[i].width,"height":sizes[i].height,
        "drawn":N,"missedDeadlines":late[i],"fps":((N-1) as f64/(last[i]-first[i])*100.).round()/100.,
        "gaps":gaps[i],"maxGapMs":(peak[i]*10.).round()/10.})
    };
    println!(
        "{}",
        json!({"layout":choice.pair.landscape,"pairedGraph":paired_graph,"landscape":summary(0),"portrait":summary(1),"target":30,"inputs":if paired_graph && inspect_layout {"static host, screen and guest fixtures"} else if scene.is_some() || stage.is_some() {"static fixtures with simulated voice"} else {"static host and guest fixtures"},"capture":false})
    );
    Ok(())
}
