//! Measure the media supplied to playback, independently of device latency.
//! Each camera changes both luma and PCM level at the same half-second mark.
use super::*;
use anyhow::{ensure, Context};
use render::Target;
use std::process::Command;

#[test]
fn closing_timeline_tab_with_an_empty_fallback_restores_program() -> Result<()> {
    let mut n = Session::default();
    n.add_tab(false);
    Arc::make_mut(&mut n.edit).titles.push(serde_json::from_value(serde_json::json!({
        "id": "title", "text": "Test", "start": 0, "duration": 90
    }))?);
    n.toggle_play();
    assert!(n.playing && n.private());
    n.close_tab(false);
    assert_eq!(n.edit.duration(), 0);
    assert!(!n.private() && !n.playing);
    Ok(())
}

#[test]
fn closing_timeline_returns_review_to_program_and_stops_the_private_clock() -> Result<()> {
    use crate::workspace::{PanelId, WorkspaceCommand};
    let root = tempfile::tempdir()?;
    let (handle, commands, _) = crate::engine::initial_room(root.path())?;
    let mut snapshot = handle.snapshot();
    snapshot.project.workspace.apply(WorkspaceCommand::Visibility {
        panel: PanelId::Timeline,
        visible: false,
    })?;
    let mut n = Session::default();
    n.root = root.path().to_owned();
    n.visible = true;
    Arc::make_mut(&mut n.edit).titles.push(serde_json::from_value(serde_json::json!({
        "id": "title", "text": "Test", "start": 0, "duration": 90
    }))?);
    n.seek(23);
    n.review(Some(n.edit.clone()));
    n.shuttle(-1);
    assert!(n.private() && n.playing && n.shuttle_clock.is_some());
    n.tick(handle, &snapshot);
    assert!(!n.private() && !n.playing && n.shuttle_clock.is_none());
    assert!(n.reviewed().is_none());
    assert_eq!(n.position, 23);
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn live_show_excludes_private_playback_even_on_an_unrelated_edit() -> Result<()> {
    let root = tempfile::tempdir()?;
    let (handle, commands, _) = crate::engine::initial_room(root.path())?;
    let mut snapshot = handle.snapshot();
    let mut n = Session::default();
    n.root = root.path().to_owned();
    Arc::make_mut(&mut n.edit).titles.push(serde_json::from_value(serde_json::json!({
        "id": "title", "text": "Other edit", "start": 0, "duration": 90
    }))?);
    n.seek(23);
    n.toggle_play();
    assert!(n.private() && n.playing);
    snapshot.program_kind = "show".into();
    snapshot.program_playing = true;
    n.tick(handle.clone(), &snapshot);
    assert!(!n.private() && !n.playing);
    assert!(!n.program_follow);
    n.monitor(true);
    n.toggle_play();
    n.shuttle(-1);
    n.shuttle(1);
    assert!(n.private() && !n.playing && n.shuttle_clock.is_none());
    assert_eq!(n.status, SHOW_PLAYING_HINT);
    assert_eq!(n.position, 23);
    n.monitor(false);
    snapshot.program_playing = false;
    n.tick(handle, &snapshot);
    assert!(!n.playing);
    n.toggle_play();
    assert!(n.private() && n.playing);
    assert!(commands.try_recv().is_err(), "Private controls changed Program");
    Ok(())
}

#[test]
fn auxiliary_scrubbing_and_playback_keep_program_and_merge_only_visible_timeline_views() -> Result<()> {
    use crate::workspace::{MonitorRoute, MonitorTarget, PanelId, WorkspaceCommand};
    let root = tempfile::tempdir()?;
    let (handle, commands, _) = crate::engine::initial_room(root.path())?;
    let mut snapshot = handle.snapshot();
    snapshot.project.canvas.view = CanvasView::Landscape;
    let mut session = Session::default();
    session.root = root.path().to_owned();
    session.player.cache_root = root.path().join("Editorial/Cache");
    let add = |snapshot: &mut Snapshot, panel, view| -> Result<()> {
        let ws = &mut snapshot.project.workspace;
        ws.apply(WorkspaceCommand::PlaceCenter { panel, index: None })?;
        ws.apply(WorkspaceCommand::RouteMonitor {
            panel,
            route: MonitorRoute { target: MonitorTarget::Timeline, view },
        })
    };
    add(&mut snapshot, PanelId::Monitor2, CanvasView::Vertical)?;
    session.tick(handle.clone(), &snapshot);
    assert!(!session.private());
    assert_eq!(session.view, CanvasView::Vertical);
    // Explicitly switching the main viewer to Timeline combines both views.
    session.monitor(true);
    session.tick(handle.clone(), &snapshot);
    assert_eq!(session.view, CanvasView::Both);
    session.monitor(false);
    session.tick(handle.clone(), &snapshot);
    assert_eq!(session.view, CanvasView::Vertical);
    add(&mut snapshot, PanelId::Monitor3, CanvasView::Landscape)?;
    session.tick(handle.clone(), &snapshot);
    assert_eq!(session.view, CanvasView::Both);
    snapshot.project.workspace.apply(WorkspaceCommand::Visibility {
        panel: PanelId::Monitor2,
        visible: false,
    })?;
    session.tick(handle.clone(), &snapshot);
    assert_eq!(session.view, CanvasView::Landscape);
    Arc::make_mut(&mut session.edit).titles.push(serde_json::from_value(serde_json::json!({
        "id": "cue", "text": "Monitor", "start": 0, "duration": 90
    }))?);
    session.scrub(22);
    assert_eq!(session.position, 22);
    assert!(!session.private());
    session.seek(35);
    session.toggle_play();
    assert!(session.playing && !session.private());
    session.monitor(true);
    assert!(session.playing && session.private());
    session.monitor(false);
    assert!(session.playing && !session.private());
    session.toggle_play();
    assert!(!session.playing && !session.private());
    assert!(commands.try_recv().is_err(), "Monitoring sent an output command");
    Ok(())
}

#[test]
fn live_switch_stops_review_source_and_unmonitored_playback() -> Result<()> {
    let mut session = Session::default();
    let edit = Arc::make_mut(&mut session.edit);
    edit.assets.insert("input".into(), Asset {
        id: "input".into(), name: "Input.mp4".into(), hash: "1".repeat(64),
        video: true, audio: true, width: 1920, height: 1080, frames: 120,
        ..Default::default()
    });
    edit.clips.push(producer_production_contract::editorial::Clip {
        id: "cut".into(), asset: "input".into(), lane: 1, duration: 60,
        ..Default::default()
    });
    session.seek(23);
    session.toggle_play();
    assert!(session.playing && session.private());
    session.monitor(false);
    assert!(!session.playing && !session.private());

    session.aux_timeline = Some(CanvasView::Landscape);
    session.monitor(true);
    session.review(Some(session.edit.clone()));
    session.toggle_play();
    assert!(session.playing && session.reviewed().is_some());
    session.monitor(false);
    assert!(!session.private() && !session.playing && session.reviewed().is_none());
    assert_eq!(session.position, 23);

    session.audition("input");
    assert!(session.source_preview());
    session.toggle_play();
    assert!(session.playing);
    session.monitor(false);
    assert!(!session.private() && !session.playing && !session.source_preview());
    assert_eq!(session.position, 23);
    Ok(())
}

fn decode(edit: &Edit, paths: &Paths, start: u64, target: Target<'_>) -> Result<Vec<u8>> {
    let out = render::command(edit, paths, start, edit.duration() - start, target)?.output()?;
    ensure!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(out.stdout)
}

#[test]
#[ignore = "requires packaged ffmpeg via LIVE_TEST_FFMPEG and 2 GiB free"]
fn proxy_picture_and_source_audio_agree_at_cuts_and_after_seeks() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut edit = Edit::default();
    let mut originals = Paths::new();
    let mut proxies = Paths::new();
    let mut high = Paths::new();
    let mut ops = vec![];
    for (name, rate, before, after, level, start, source_in) in [
        ("a", "24000/1001", "0x404040", "white", 0.125, 0, 7),
        ("b", "30000/1001", "0x808080", "black", -0.125, 13, 11),
    ] {
        // A wide strip qualifies for real proxy generation without a large
        // fixture. Lossless stereo PCM lets us assert the precise cut sample.
        let path = temp.path().join(format!("{name}.mov"));
        let channel = format!(r"if(lt(n\,24000)\,{level}\,{})", level * 2.);
        let status = Command::new(ffmpeg())
            .args(["-nostdin", "-v", "error", "-f", "lavfi", "-i"])
            .arg(format!(
                "color={before}:s=3072x512:r={rate},drawbox=color={after}:t=fill:enable='gte(t,0.5)'"
            ))
            .args(["-f", "lavfi", "-i"])
            .arg(format!("aevalsrc={channel}|{channel}:s=48000"))
            .args([
                "-t", "1.2", "-c:v", "libx264", "-preset", "ultrafast", "-threads", "2",
                "-c:a", "pcm_s16le",
            ])
            .arg(&path)
            .status()?;
        ensure!(status.success(), "Could not generate camera {name}");
        let asset = storage::probe(&ffmpeg(), &path, edit.fps)?;
        let id = asset.id.clone();
        let cache = temp.path().join(format!("{}-{}", asset.hash, edit.fps));
        std::fs::create_dir(&cache)?;
        let proxy = std::cell::OnceCell::new();
        let hd = std::cell::OnceCell::new();
        analysis::proxy(
            &ffmpeg(),
            &path,
            &cache,
            &asset,
            edit.fps,
            &|| true,
            |data| match data {
                analysis::Analysis::Proxy(file) => {
                    let _ = proxy.set(file);
                }
                analysis::Analysis::ProxyHd(file) => {
                    let _ = hd.set(file);
                }
                _ => {}
            },
        );
        proxies.insert(id.clone(), proxy.into_inner().context("No proxy")?);
        high.insert(id.clone(), hd.into_inner().context("No HD proxy")?);
        originals.insert(id.clone(), path);
        edit.assets.insert(id.clone(), asset);
        ops.push(Op::Insert {
            id: name.into(),
            asset: id.clone(),
            lane: 1,
            start,
            source_in,
            duration: 13,
        });
        if name == "a" {
            ops.push(Op::Insert {
                id: "return".into(),
                asset: id,
                lane: 1,
                start: 29,
                source_in: 15,
                duration: 4,
            });
        }
    }
    let edit = edit
        .apply(edit.revision, &ops)
        .map_err(anyhow::Error::msg)?;
    // Include a seek into each clip, the exact edit point, and the gap.
    for start in [0, 7, 13, 16, 26] {
        let sound = decode(&edit, &originals, start, Target::Audio)?;
        let frames = (edit.duration() - start) as usize;
        let samples = 48_000 / edit.fps as usize;
        assert_eq!(sound.len(), frames * samples * 4);
        for (portrait, full) in [(false, false), (true, false), (false, true), (true, true)] {
            let video = if full {
                decode(&edit, &high, start, Target::FullPicture(portrait))?
            } else {
                decode(&edit, &proxies, start, Target::Picture(portrait))?
            };
            let (w, h) = render::size(portrait, full);
            let stride = w * h * 3 / 2;
            assert_eq!(video.len(), frames * stride);
            for i in 0..frames {
                let frame = start + i as u64;
                let (y, pcm): (u8, i16) = match frame {
                    0..=7 => (71, 4096),
                    8..=12 => (235, 8192),
                    13..=16 => (126, -4096),
                    17..=25 => (16, -8192),
                    26..=28 => (16, 0),
                    _ => (235, 8192),
                };
                let pixel = video[i * stride + w * h / 2 + w / 2];
                assert!(
                    pixel.abs_diff(y) <= 3,
                    "seek {start}, frame {frame}: luma {pixel}, expected {y}"
                );
                let bytes = &sound[i * samples * 4..(i + 1) * samples * 4];
                for (s, word) in bytes.chunks_exact(2).enumerate() {
                    let value = i16::from_le_bytes([word[0], word[1]]);
                    assert!(
                        value.abs_diff(pcm) <= 1,
                        "seek {start}, frame {frame}, sample {}: got {value}, expected {pcm}",
                        s / 2
                    );
                }
            }
        }
    }
    Ok(())
}

// Read the existing timeline and its proxies. Put every new derivative in a
// disposable directory. Run the device clock on silence after comparing PCM.
#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires a loaded 4K studio with short camera edits, preview proxies and audio hardware"]
fn private_monitor_benchmark() -> Result<()> {
    monitor_fixture(true)
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "offline regression on a short local studio with camera proxies"]
fn private_monitor_benchmark_offline() -> Result<()> {
    monitor_fixture(false)
}

#[cfg(target_os = "macos")]
fn monitor_fixture(device: bool) -> Result<()> {
    use std::io::{Seek, SeekFrom, Write};
    let studio =
        PathBuf::from(std::env::var_os("PRODUCER_MONITOR_FIXTURE").context("choose a studio")?);
    let (edit, original) = storage::load(&studio)?.context("No saved edit")?;
    ensure!(edit.duration() > 0 && edit.duration() <= 60 * u64::from(edit.fps));
    let temp = tempfile::tempdir()?;
    let mut player = playback::Player::default();
    let quality = std::env::var("PRODUCER_MONITOR_QUALITY").unwrap_or_else(|_| "Auto".into());
    ensure!(player.select_quality(&quality), "Unknown preview quality");
    let build = std::env::var("PRODUCER_MONITOR_BUILD_CACHE").as_deref() == Ok("1");
    let view = match std::env::var("PRODUCER_MONITOR_VIEW").as_deref() {
        Ok("landscape") => CanvasView::Landscape,
        Ok("portrait") => CanvasView::Vertical,
        _ => CanvasView::Both,
    };
    let full = quality == "1080p";
    let mut total_bytes = 0;
    let mut sounds = Paths::new();
    for clip in &edit.clips {
        if sounds.contains_key(&clip.asset) {
            continue;
        }
        let asset = &edit.assets[&clip.asset];
        let key = format!("{}-{}", asset.hash, edit.fps);
        let existing = studio.join("Editorial/Cache").join(key);
        let dir = tempfile::tempdir_in(temp.path())?.keep();
        if quality != "Original" {
            use analysis::proxy_cache::{self, HD_FILE, INTRA_FILE};
            let preview = if build {
                let original = &original[&clip.asset];
                if full {
                    proxy_cache::obtain_hd(&ffmpeg(), original, &dir, asset, edit.fps, &|| true)
                } else {
                    proxy_cache::obtain(&ffmpeg(), original, &dir, asset, edit.fps, &|| true)
                }
                .context("Could not prepare disposable preview")?
            } else if full {
                existing.join(HD_FILE)
            } else if existing.join(INTRA_FILE).is_file() {
                existing.join(INTRA_FILE)
            } else {
                existing.join("preview-v1.mp4")
            };
            ensure!(preview.is_file(), "Choose PRODUCER_MONITOR_BUILD_CACHE=1");
            total_bytes += preview.metadata()?.len();
            if full {
                player.proxies_hd.insert(asset.id.clone(), preview);
            } else {
                player.proxies.insert(asset.id.clone(), preview);
            }
        }
        let sound = analysis::proxy_cache::monitor(
            &ffmpeg(),
            &original[&clip.asset],
            &dir,
            asset,
            edit.fps,
            &|| true,
        )
        .context("No monitor audio")?;
        sounds.insert(asset.id.clone(), sound);
    }
    eprintln!(
        "Quality {quality}, view {view:?}, cache {} MiB",
        total_bytes / 1_048_576
    );
    let mut seeks = vec![0, edit.duration() / 3, edit.duration() * 3 / 4];
    seeks.sort();
    seeks.dedup();
    for start in seeks {
        let audio = decode(&edit, &original, start, Target::Audio)?;
        let cached = decode(&edit, &sounds, start, Target::Audio)?;
        ensure!(audio.len() == cached.len());
        let differences = audio
            .chunks_exact(2)
            .zip(cached.chunks_exact(2))
            .filter(|(a, b)| {
                i16::from_le_bytes([a[0], a[1]]).abs_diff(i16::from_le_bytes([b[0], b[1]])) > 1
            })
            .count();
        eprintln!(
            "Seek {start}: {differences} samples differ by > 1 of {}",
            audio.len() / 2
        );
        if differences != 0 {
            let (index, delta) = audio
                .chunks_exact(2)
                .zip(cached.chunks_exact(2))
                .map(|(a, b)| {
                    i16::from_le_bytes([a[0], a[1]]).abs_diff(i16::from_le_bytes([b[0], b[1]]))
                })
                .enumerate()
                .max_by_key(|(_, delta)| *delta)
                .unwrap();
            anyhow::bail!("After seek {start} the largest PCM delta was {delta} at stereo sample {}, channel {}", index/2, index%2);
        }
        let meter = listen::Meter::default();
        let mut envelope = listen::Envelope::default();
        for (i, chunk) in cached.chunks(480 * 4).enumerate() {
            envelope.submit(chunk);
            envelope.played((i as u64 + 1) * 480, &meter);
        }
        let (_, peaks) = meter.read();
        eprintln!(
            "Private mix peaks L {:.2} dBFS R {:.2} dBFS",
            peaks[0], peaks[1]
        );
    }
    for file in sounds.values() {
        let mut f = std::fs::OpenOptions::new().write(true).open(file)?;
        let bytes = f.metadata()?.len();
        f.seek(SeekFrom::Start(44))?;
        f.write_all(&vec![0; (bytes - 44) as usize])?;
    }
    player.monitor_audio = sounds;
    let surfaces = [NativeSurface::new(), NativeSurface::new()];
    let mut edit = edit;
    if !device {
        for clip in &mut edit.clips {
            clip.muted = true;
        }
    }
    let edit = Arc::new(edit);
    let paths = Arc::new(original);
    if std::env::var("PRODUCER_MONITOR_PREPARE_HD").as_deref() == Ok("1") {
        ensure!(quality == "1080p", "Choose 1080p for HD rendering");
        player.bench_hd(temp.path(), (edit.clone(), paths.clone()), view)?;
    }
    let mut measure = |label: &str, positions: Vec<u64>| -> Result<()> {
        let mut times = vec![];
        for at in positions {
            let ids = surfaces.each_ref().map(|s| s.latest().map(|f| f.id));
            let start = Instant::now();
            player.skim(&edit, at, view, &surfaces, &paths);
            while surfaces
                .iter()
                .enumerate()
                .filter(|(i, _)| match view {
                    CanvasView::Both => true,
                    CanvasView::Vertical => *i == 1,
                    CanvasView::Landscape => *i == 0,
                })
                .any(|(i, s)| s.latest().map(|f| f.id) == ids[i])
            {
                ensure!(start.elapsed() < Duration::from_secs(5), "skim timed out");
                thread::sleep(Duration::from_millis(1));
            }
            times.push(start.elapsed().as_millis());
        }
        times.sort();
        let p = |pct| times[(times.len() * pct + 99) / 100 - 1];
        eprintln!("Skim {label}: p50 {} ms, p95 {} ms, worst {} ms, cached {} surfaces, {} prefetched frames",
            p(50usize), p(95), p(100), player.stats.cache_hits.load(Ordering::Relaxed),
            player.stats.prefetch_hits.load(Ordering::Relaxed));
        Ok(())
    };
    measure(
        "random",
        (0..24).map(|i| (i * 47 + 1) % edit.duration()).collect(),
    )?;
    let through = edit.duration().min(32);
    measure("forward", (0..through).collect())?;
    measure("reverse", (0..through).rev().collect())?;
    measure("warm", (0..24).map(|i| i % through.min(3)).collect())?;
    let repeats = std::env::var("PRODUCER_MONITOR_REPEATS")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(1)
        .clamp(1, 5);
    for _ in 0..repeats {
        let start = Instant::now();
        player.start(edit.clone(), paths.clone(), 0, true, view, surfaces.clone());
        let mut playing = None;
        let mut worst = 0;
        loop {
            if let Some((frame, end, err)) = player.poll() {
                if let Some(e) = err {
                    anyhow::bail!("{e}");
                }
                if let Some(f) = frame {
                    let elapsed = playing
                        .get_or_insert_with(Instant::now)
                        .elapsed()
                        .as_millis();
                    worst =
                        worst.max(elapsed.abs_diff(u128::from(f) * 1000 / u128::from(edit.fps)));
                }
                if end {
                    break;
                }
            }
            ensure!(start.elapsed() < Duration::from_secs(90));
            thread::sleep(Duration::from_millis(1));
        }
        player.stop();
        let shown = player.stats.presented.load(Ordering::Relaxed);
        let skipped = player.stats.skipped.load(Ordering::Relaxed);
        ensure!(shown + skipped == edit.duration(), "Missing edge frames");
        eprintln!("{shown} frames submitted to primary preview surface");
        let strict = std::env::var("PRODUCER_MONITOR_STRICT").as_deref() == Ok("1");
        let mut missed = false;
        for i in 0..2 {
            if !matches!(view, CanvasView::Both) && matches!(view, CanvasView::Vertical) != (i == 1)
            {
                continue;
            }
            let submitted = player.stats.view_frames[i].load(Ordering::Relaxed);
            let edges = player.stats.view_edges[i].load(Ordering::Relaxed);
            eprintln!(
                "Surface {i} submitted {submitted} of {} frames, first and last {}",
                edit.duration(),
                edges == 3
            );
            ensure!(edges == 3, "Dropped a first or last picture");
            missed |= submitted != edit.duration();
        }
        let startup = player.stats.startup_ms.load(Ordering::Relaxed);
        let elapsed = playing.context("no picture")?.elapsed();
        eprintln!("Playback startup {startup} ms, {skipped} skipped, {elapsed:?} for {} frames, max picture vs elapsed clock {worst} ms", edit.duration());
        if strict {
            ensure!(!missed, "Missed pictures in strict mode");
            ensure!(startup < 150, "Playback startup missed the 150 ms budget");
            ensure!(
                worst <= 1000u128.div_ceil(u128::from(edit.fps)),
                "Picture fell behind the clock by more than one frame"
            );
        }
    }
    Ok(())
}

impl Session {
    /// Only for private, opt-in UI proofs. Decode thumbnails/peaks in disposable
    /// scratch space without attaching a studio, save queue or adapter workers.
    pub(crate) fn load_monitor_fixture(&mut self, root: &Path) -> Result<()> {
        ensure!(root.is_absolute(), "Choose a private studio folder");
        let (edit, paths, meta) = storage::load_project(root)?.context("Missing saved edit")?;
        ensure!(ffmpeg().is_file(), "Choose the packaged LIVE_TEST_FFMPEG");
        let mut fixture = Session::default();
        fixture.read_only = true;
        fixture.edit = Arc::new(edit);
        fixture.paths = Arc::new(paths);
        fixture.set_project(meta);
        fixture.timeline = true;
        fixture.visible = true;
        fixture.index_media();
        for (id, asset) in &fixture.edit.assets {
            let Some(source) = fixture.paths.get(id).filter(|p| p.is_file()) else {
                continue;
            };
            let dir = tempfile::tempdir()?;
            let tiles = std::cell::RefCell::new(Thumbs::new());
            let peaks = std::cell::Cell::new(None);
            let emit = |event| match event {
                analysis::Analysis::Thumbnail(frame, jpeg) => {
                    tiles.borrow_mut().insert(frame, jpeg.into());
                }
                analysis::Analysis::Peaks(data) => peaks.set(Some(Arc::new(data))),
                _ => (),
            };
            let fps = fixture.edit.fps;
            let cover = analysis::cover(&ffmpeg(), source, dir.path(), asset, fps, &|| true, emit);
            analysis::analyze(
                &ffmpeg(),
                source,
                dir.path(),
                asset,
                fps,
                cover,
                &|| true,
                emit,
            );
            let tiles = tiles.into_inner();
            if asset.video {
                ensure!(!tiles.is_empty(), "Missing fixture thumbnail");
                fixture.thumbs.insert(id.clone(), tiles);
            }
            if let Some(data) = peaks.into_inner() {
                fixture.peaks.insert(id.clone(), data);
            }
        }
        *self = fixture;
        Ok(())
    }
}

#[test]
#[ignore = "private PRODUCER_MONITOR_FIXTURE, PRODUCER_CAPTURE_MEDIA=1 and LIVE_TEST_FFMPEG"]
fn private_asset_cover_pass() -> Result<()> {
    ensure!(std::env::var("PRODUCER_CAPTURE_MEDIA").as_deref() == Ok("1"));
    let root =
        PathBuf::from(std::env::var_os("PRODUCER_MONITOR_FIXTURE").context("Choose a fixture")?);
    let (edit, paths) = storage::load(&root)?.context("No local edit")?;
    let scratch = tempfile::tempdir()?;
    let mut cold = BTreeMap::new();
    for warm in [false, true] {
        let decoder = if warm {
            scratch.path().join("absent-ffmpeg")
        } else {
            ffmpeg()
        };
        let start = Instant::now();
        for (index, (id, asset)) in edit.assets.iter().filter(|(_, a)| a.video).enumerate() {
            let cache = scratch.path().join(index.to_string());
            std::fs::create_dir_all(&cache)?;
            let jpeg = std::cell::Cell::new(None);
            ensure!(analysis::cover(
                &decoder,
                &paths[id],
                &cache,
                asset,
                edit.fps,
                &|| true,
                |event| {
                    if let analysis::Analysis::Thumbnail(0, data) = event {
                        assert!(jpeg.replace(Some(data)).is_none());
                    }
                }
            ));
            let bytes = jpeg.into_inner().context("Missing cover")?;
            if warm {
                ensure!(cold[id] == bytes);
            } else {
                image::load_from_memory(&bytes)?;
                cold.insert(id.clone(), bytes);
            }
        }
        ensure!(!cold.is_empty());
        eprintln!(
            "{} covers, warm={warm}, {:.2?}",
            cold.len(),
            start.elapsed()
        );
    }
    Ok(())
}

// The camera benchmark requires 4K video proxies. Motion projects also use
// smaller media and audio-only music, with two independently staged pictures.
#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires a detached PRODUCER_MOTION_PROOF, bundled worker, FFmpeg and audio device"]
fn motion_dual_monitor_transport() -> Result<()> {
    motion_transport(true)
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires a detached PRODUCER_MOTION_PROOF, bundled worker and FFmpeg"]
fn motion_dual_monitor_offline() -> Result<()> {
    motion_transport(false)
}

#[cfg(target_os = "macos")]
fn motion_transport(device: bool) -> Result<()> {
    let studio = PathBuf::from(
        std::env::var_os("PRODUCER_MOTION_PROOF").context("Choose a detached Motion studio")?,
    );
    let (mut edit, paths) = storage::load(&studio)?.context("No saved edit")?;
    let frames = edit.duration();
    ensure!(frames > 0 && frames <= 60 * u64::from(edit.fps));
    ensure!(edit.titles.iter().any(|t| t.style.motion.is_some()));
    let mut player = playback::Player::default();
    ensure!(player.select_quality("540p"));
    let tmp = tempfile::tempdir()?;
    if device {
        // Only replace the monitor inputs. Keep real video, audio scheduling,
        // mixing, device callbacks and the complete Motion composition.
        let silent = tmp.path().join("silence.wav");
        let duration = frames.div_ceil(u64::from(edit.fps)) + 1;
        let status = Command::new(ffmpeg())
            .args(["-v", "error", "-nostdin", "-f", "lavfi", "-i", "anullsrc=r=48000:cl=stereo", "-t"])
            .arg(duration.to_string())
            .arg(&silent)
            .status()?;
        ensure!(status.success());
        for id in paths.keys() {
            player.monitor_audio.insert(id.clone(), silent.clone());
        }
    } else {
        // Exercise the actual mix without opening a device. Then use the
        // silent transport clock to render both views end to end.
        let pcm = decode(&edit, &paths, 0, Target::Audio)?;
        let samples = frames * 48_000 / u64::from(edit.fps);
        ensure!((pcm.len() as u64 / 4).abs_diff(samples) <= 1, "Wrong mix duration");
        ensure!(pcm.iter().any(|b| *b != 0), "Expected a non-silent fixture");
        for clip in &mut edit.clips {
            clip.muted = true;
        }
    }
    let surfaces = [NativeSurface::new(), NativeSurface::new()];
    let started = Instant::now();
    player.start(Arc::new(edit), Arc::new(paths), 0, true, CanvasView::Both, surfaces);
    let result = (|| -> Result<()> {
        loop {
            if let Some((_, end, err)) = player.poll() {
                if let Some(message) = err {
                    anyhow::bail!("{message}");
                }
                if end {
                    break;
                }
            }
            ensure!(started.elapsed() < Duration::from_secs(200), "Transport stalled");
            thread::sleep(Duration::from_millis(2));
        }
        ensure!(player.stats.audio_clock.load(Ordering::Relaxed) == device, "Wrong transport clock");
        eprintln!("Motion startup {} ms, total {:?}", player.stats.startup_ms.load(Ordering::Relaxed), started.elapsed());
        for i in 0..2 {
            let submitted = player.stats.view_frames[i].load(Ordering::Relaxed);
            eprintln!("View {i} submitted {submitted}/{frames}");
            ensure!(player.stats.view_edges[i].load(Ordering::Relaxed) == 3, "Lost first or last picture on view {i}");
        }
        Ok(())
    })();
    player.stop();
    result
}
