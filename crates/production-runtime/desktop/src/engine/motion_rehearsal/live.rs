//! Explicit, local-only device test. Use the normal Program renderer and audio
//! mixer, without opening a Studio profile or network session. Recording requires --live-record.
use crate::{
    engine::{self, Handle, RoomCommand},
    model::RoomProject,
    platform::{self, Frame, Shared},
};
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use std::{
    fs,
    os::unix::fs::DirBuilderExt,
    path::Path,
    sync::{atomic::Ordering, Arc},
    thread::sleep,
    time::{Duration, Instant},
};

const WARMUP: Duration = Duration::from_secs(3);
const SLOTS: [usize; 3] = [0, 3, 4]; // camera, landscape and portrait

pub(super) fn run(
    root: &Path,
    mut studio: RoomProject,
    set: &str,
    layout: &str,
    out: &Path,
    seconds: u64,
    record: bool,
) -> Result<()> {
    ensure!((3..=120).contains(&seconds), "Choose 3–120 seconds");
    ensure!(studio.inputs.is_empty(), "Expected unbound temporary studio");
    super::mount(&mut studio, set, layout)?;
    let cameras = platform::cameras();
    let camera = cameras.as_array().and_then(|devices| devices.iter().find(|d|
        d["name"].as_str().is_some_and(|name| name.contains("FaceTime"))
    )).context("FaceTime camera unavailable")?;
    let microphones = platform::microphones();
    let mic = microphones.as_array().and_then(|devices| devices.iter().find(|d| d["default"] == true))
        .context("Default microphone unavailable")?;
    let camera_id = camera["id"].as_str().context("Missing camera identifier")?;
    studio.configure_input("camera", "camera", camera_id, "FaceTime")?;
    studio.configure_input("microphone", "microphone",
        mic["id"].as_str().context("Missing microphone identifier")?, "Default microphone")?;
    engine::persist(root, &studio)?;
    fs::DirBuilder::new().mode(0o700).create(out)
        .context("Choose a fresh private directory for the two stills and report")?;

    let handle = engine::start(root.to_owned(), false)?;
    let result = measure(&handle, camera_id, Duration::from_secs(seconds), record);
    // Also release devices on permission denial, timeout or a rendering error.
    handle.closed.store(true, Ordering::Release);
    let deadline = Instant::now() + Duration::from_secs(8);
    while !handle.done.load(Ordering::Acquire) {
        ensure!(Instant::now() < deadline, "Timed out closing live check");
        sleep(Duration::from_millis(10));
    }
    let (mut report, pictures) = result?;
    if record {
        fs::rename(root.join("recordings"), out.join("recordings")).context("Save local benchmark take")?;
    }
    report["set"] = json!(set);
    report["layout"] = json!(studio.mounted_layout);
    fs::write(out.join("report.json"), serde_json::to_vec_pretty(&report)?)?;
    println!("{report}");
    for (frame, name) in pictures.iter().zip(["landscape.png", "portrait.png"]) {
        unsafe extern "C" {
            fn nr_write_poster(pixel: *mut std::ffi::c_void, path: *const std::ffi::c_char, max_dimension: u32) -> bool;
        }
        let path = std::ffi::CString::new(out.join(name).as_os_str().as_encoded_bytes())?;
        ensure!(unsafe { nr_write_poster(frame.ptr.as_ptr(), path.as_ptr(), 0) }, "PNG export failed");
    }
    Ok(())
}

fn measure(handle: &Handle, camera_id: &str, duration: Duration, record: bool) -> Result<(Value, [Arc<Frame>; 2])> {
    let reply = handle.request(RoomCommand::Capture { camera: true, screen: false, mic: true })?;
    ensure!(reply["ok"] == true, "Capture failed: {}", reply["error"]);
    let deadline = Instant::now() + Duration::from_secs(45);
    loop {
        let state = handle.snapshot();
        ensure!(!handle.closed.load(Ordering::Acquire), "Engine stopped: {:?}", state.error);
        if state.captured_camera_id.as_deref() == Some(camera_id)
            && state.source_frames[0] > 0 && state.microphone_ready
            && state.output_frames.iter().all(|&n| n > 0)
        {
            break;
        }
        ensure!(Instant::now() < deadline, "Device or output timeout: {:?}", state.native_status);
        sleep(Duration::from_millis(100));
    }
    sleep(WARMUP);
    let shared = handle.media.lock().unwrap().clone().context("Missing Program")?;
    if record {
        let reply = handle.request(RoomCommand::Record {enabled:true})?;
        ensure!(reply["ok"]==true, "Start recording failed: {}", reply["error"]);
    }
    let first_diag = shared.audio_diagnostics();
    let before = handle.snapshot();
    let mut last_audio = before.audio_frames;
    let mut raw = Vec::new();
    let mut mixed = Vec::new();
    let mut response = Vec::new();
    let mut camera_draws = [0usize; 2];
    let mut streams = SLOTS.map(|slot| Stream::new(&shared, slot));
    let initial_audio = shared.audio_frames.load(Ordering::Relaxed);
    let initial_drops = shared.audio_dropped.load(Ordering::Relaxed);
    let start = Instant::now();
    let mut next_meter = start;
    loop {
        for stream in &mut streams {
            stream.poll(&shared)?;
        }
        if Instant::now() >= next_meter {
            // Read just the diagnostics under the snapshot lock. Avoid cloning the
            // complete project or counting repeated polls as new meter samples.
            let state = handle.snapshot.lock().unwrap();
            ensure!(!handle.closed.load(Ordering::Acquire), "Engine stopped: {:?}", state.error);
            if state.audio_frames != last_audio {
                last_audio = state.audio_frames;
                response.push(state.motion_response);
                raw.push(state.microphone_peak);
                if let Some(peak) = state.mixer_peaks.get("microphone") {
                    mixed.push(*peak);
                }
                for (count, mask) in camera_draws.iter_mut().zip(state.video_draw_slot_masks) {
                    *count += usize::from(mask & 1 != 0);
                }
            }
            next_meter = Instant::now() + Duration::from_millis(20);
        }
        if start.elapsed() >= duration {
            break;
        }
        sleep(Duration::from_millis(2));
    }
    let seconds = start.elapsed().as_secs_f64();
    let audio = shared.audio_frames.load(Ordering::Relaxed) - initial_audio;
    let dropped = shared.audio_dropped.load(Ordering::Relaxed) - initial_drops;
    let after = handle.snapshot();
    let diag = shared.audio_diagnostics();
    if record {
        let reply = handle.request(RoomCommand::Record {enabled:false})?;
        ensure!(reply["ok"]==true, "Stop recording failed: {}", reply["error"]);
        let deadline = Instant::now()+Duration::from_secs(30);
        loop {
            let progress=shared.recorder.snapshot();
            if progress.phase=="saved" { break }
            ensure!(progress.busy() && Instant::now()<deadline,"Take failed: {:?}",progress.error);
            sleep(Duration::from_millis(15));
        }
    }
    let landscape = shared.frame(3).context("No landscape picture")?;
    let portrait = shared.frame(4).context("No portrait picture")?;
    ensure!((landscape.width, landscape.height) == (1920, 1080)
        && (portrait.width, portrait.height) == (1080, 1920), "Expected dual HD output");
    ensure!(streams.iter().all(|s| s.unique > 1) && audio > 0 && after.microphone_ready,
        "Missing live input or Program frames during measurement");
    let report = json!({
        "targetFps":30, "warmupSeconds":WARMUP.as_secs(), "seconds":seconds,
        "camera":streams[0].summary(seconds), "cameraDrawSamples":camera_draws,
        "landscape":streams[1].summary(seconds), "portrait":streams[2].summary(seconds),
        "microphone":{"device":"system default","frames":audio,"droppedFrames":dropped,
            "overlapFrames":diag.overlap_frames-first_diag.overlap_frames,
            "queueFullFrames":diag.full_frames-first_diag.full_frames,
            "contendedFrames":diag.contended_frames-first_diag.contended_frames,
            "motionResponse":levels(&response),"rawPeak":levels(&raw),"mixerPeak":levels(&mixed)},
        "skippedRenderDeadlines":after.skipped_render_deadlines - before.skipped_render_deadlines,
        "refusedFrames":after.refused_frames - before.refused_frames,
        "renderCpuP99MsAtEnd":after.cpu_p99_ms,
        "recording":record, "streaming":false
    });
    Ok((report, [landscape, portrait]))
}

fn levels(values: &[f32]) -> Value {
    json!({"samples":values.len(), "min":values.iter().copied().reduce(f32::min),
        "max":values.iter().copied().reduce(f32::max),
        "changes":values.windows(2).filter(|v| v[0] != v[1]).count()})
}

// Count completed publications separately from the strictly increasing frame
// timestamps observed in each slot. Never count a repeated read as a picture.
#[derive(Default)]
struct Stream {
    slot: usize,
    initial: u64,
    last: u64,
    unique: u64,
    size: (usize, usize),
    pts: f64,
    gaps: usize,
    max_gap_ms: f64,
    nonincreasing: u64,
    observed: Option<Instant>,
    observed_gaps: usize,
    max_observed_gap_ms: f64,
}

impl Stream {
    fn new(shared: &Shared, slot: usize) -> Self {
        let frame = shared.frames[slot].lock().unwrap();
        let initial = shared.counts[slot].load(Ordering::Relaxed);
        Self { slot, initial, last: initial, pts: frame.as_ref().map_or(0., |f| f.at), ..Default::default() }
    }

    fn poll(&mut self, shared: &Shared) -> Result<()> {
        let counter = &shared.counts[self.slot];
        if counter.load(Ordering::Relaxed) == self.last {
            return Ok(());
        }
        let frame = shared.frames[self.slot].lock().unwrap();
        let frame = frame.as_ref().context("Video slot lost its picture")?;
        self.size = (frame.width, frame.height);
        self.observe(counter.load(Ordering::Relaxed), frame.at);
        Ok(())
    }

    fn observe(&mut self, count: u64, pts: f64) {
        self.last = count;
        if pts <= self.pts {
            self.nonincreasing += 1;
            return;
        }
        if self.unique > 0 {
            let ms = (pts - self.pts) * 1000.;
            self.max_gap_ms = self.max_gap_ms.max(ms);
            self.gaps += usize::from(ms > 50.);
        }
        // PTS measures the render clock. A busy GPU can still delay delivery.
        // Report polling jitter separately from gaps on that clock.
        if let Some(last) = self.observed.replace(Instant::now()) {
            let ms = last.elapsed().as_secs_f64() * 1000.;
            self.max_observed_gap_ms = self.max_observed_gap_ms.max(ms);
            self.observed_gaps += usize::from(ms > 50.);
        }
        self.pts = pts;
        self.unique += 1;
    }

    fn summary(&self, seconds: f64) -> Value {
        let published = self.last - self.initial;
        json!({"width":self.size.0,"height":self.size.1,"published":published,
            "unique":self.unique, "fps":self.unique as f64 / seconds,
            "unobserved":published - self.unique - self.nonincreasing,
            "nonIncreasingPts":self.nonincreasing, "ptsGapsOver50Ms":self.gaps,
            "maxPtsGapMs":self.max_gap_ms, "observedGapsOver50Ms":self.observed_gaps,
            "maxObservedGapMs":self.max_observed_gap_ms})
    }
}

#[test]
fn repeated_or_skipped_publications_do_not_inflate_fps() {
    let mut stream = Stream::default();
    for (count, pts) in [(1, 1.), (2, 1.), (3, 0.9), (5, 1.08), (6, 1.11)] {
        stream.observe(count, pts);
    }
    let result = stream.summary(1.);
    assert_eq!(result["unique"], 3);
    assert_eq!(result["nonIncreasingPts"], 2);
    assert_eq!(result["unobserved"], 1);
    assert_eq!(result["ptsGapsOver50Ms"], 1);
}
