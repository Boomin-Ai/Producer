//! Optional private rehearsal studio. The files carry no studio data, streams,
//! contacts or account settings. Generation refuses to replace prior work.
use super::*;
use producer_production_contract::editorial::Word;
use std::process::Command;

/// Redistributable substitute for the local six-camera-file test. Generate
/// fresh media from FFmpeg sources. Keep the mixed-rate cuts, trims, audio
/// handles and transition duration fixed so a regression is easy to replay.
#[test]
#[ignore = "requires a NEW PRODUCER_MONITOR_FIXTURE directory and LIVE_TEST_FFMPEG"]
fn generate_six_shot_fixture() -> Result<()> {
    use producer_production_contract::editorial::{Clip, Crop, Grade, Transition};
    let root = PathBuf::from(std::env::var_os("PRODUCER_MONITOR_FIXTURE").unwrap());
    anyhow::ensure!(root.is_absolute());
    std::fs::create_dir(&root)?;
    let media = root.join("Media");
    std::fs::create_dir(&media)?;
    let mut edit = Edit {
        name: "Six shots".into(),
        fps: 30,
        ..Default::default()
    };
    let mut paths = Paths::new();
    let mut start = 0;
    for (i, (source_in, duration)) in [(45, 60), (60, 75), (60, 75), (30, 75), (105, 90), (30, 75)]
        .into_iter()
        .enumerate()
    {
        let id = format!("shot-{}", i + 1);
        // Use camera-style 48 kHz big-endian PCM so the sample-for-sample
        // cache check is independent of lossy codec preroll and rounding.
        let file = media.join(format!("{id}.mov"));
        let pattern = format!(
            "testsrc2=s=640x360:r=24000/1001,hue=h={},scale=3840:2160:flags=neighbor,format=yuv420p",
            i * 55
        );
        let tone = format!("sine=f={}:r=48000,volume=0.25", 330 + i * 110);
        let seconds = (source_in + duration + 30) as f64 / 30.;
        let status = Command::new(ffmpeg())
            .args([
                "-nostdin", "-v", "error", "-n", "-f", "lavfi", "-i", &pattern, "-f", "lavfi",
                "-i", &tone,
            ])
            .args([
                "-t",
                &seconds.to_string(),
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-threads",
                "2",
                "-g",
                "48",
                "-c:a",
                "pcm_s16be",
                "-ac",
                "2",
            ])
            .arg(&file)
            .status()?;
        anyhow::ensure!(status.success(), "Cannot generate test media for {id}");
        let asset = storage::probe(&ffmpeg(), &file, edit.fps)?;
        anyhow::ensure!(asset.audio && asset.video && asset.width == 3840 && asset.height == 2160);
        edit.clips.push(Clip {
            id,
            asset: asset.id.clone(),
            start,
            source_in,
            duration,
            lane: 1,
            fade_in: 3,
            fade_out: 3,
            gain_db: [0., 0., -1.4, 0., 0., -37.2][i],
            portrait: Some(Crop {
                x: 0.15 + i as f64 * 0.05,
                y: 0.,
                w: 0.4,
                h: 1.,
            }),
            grade: Grade {
                contrast: 0.05,
                warmth: 0.02,
                ..Default::default()
            },
            transition: (i == 5).then(|| Transition {
                kind: "dissolve".into(),
                frames: 15,
                ..Default::default()
            }),
            video_out: if i == 5 { 9 } else { 0 },
            ..Default::default()
        });
        start += duration;
        paths.insert(asset.id.clone(), file);
        edit.assets.insert(asset.id.clone(), asset);
    }
    edit.validate().map_err(anyhow::Error::msg)?;
    assert_eq!(edit.duration(), 450);
    storage::save(&root, &edit, &paths)
}

#[test]
#[ignore = "requires a new PRODUCER_REHEARSAL_DIR and LIVE_TEST_FFMPEG"]
fn create_private_edit_rehearsal() -> Result<()> {
    let root =
        PathBuf::from(std::env::var_os("PRODUCER_REHEARSAL_DIR").expect("choose a new directory"));
    anyhow::ensure!(root.is_absolute());
    std::fs::create_dir(&root)?;
    let mut room = crate::model::RoomProject::demo();
    room.room = "editorial-rehearsal".into();
    room.production.title = "Edit desk rehearsal".into();
    room.canvas.view = CanvasView::Both;
    room.workspace
        .apply_studio(crate::workspace::WorkspaceCommand::EditDesk { enabled: true })?;
    std::fs::write(root.join("room.json"), serde_json::to_vec_pretty(&room)?)?;
    let media = root.join("Media");
    std::fs::create_dir(&media)?;
    let mut edit = Edit {
        name: "First cut".into(),
        ..Default::default()
    };
    let mut paths = Paths::new();
    for (i, (name, hue)) in [("Orbit", 196), ("Solstice", 15)].into_iter().enumerate() {
        let file = media.join(format!("{name}.mp4"));
        let input=format!("color=black:s=640x360:r=30,format=yuv444p,geq=lum='18+160*exp(-pow((hypot(X-W*(0.5+0.10*sin(T)),Y-H*0.50)-95-18*sin(T+atan2(Y-H/2,X-W/2)*3))/38,2))*(0.67+0.33*sin(0.14*X+0.11*Y+3*T))':cb='128+48*sin(0.006*X-0.01*Y+T*0.7)':cr='128+39*cos(0.006*X+0.014*Y+T*0.52)',hue=h={hue},scale=1280:720,format=yuv420p");
        let ok = Command::new(ffmpeg())
            .args([
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                &input,
                "-f",
                "lavfi",
                "-i",
                &format!(
                    "sine=f={}:r=48000,volume=0.05",
                    if i == 0 { 220 } else { 330 }
                ),
                "-t",
                "6",
                "-c:v",
                "libx264",
                "-threads",
                "3",
                "-preset",
                "veryfast",
                "-c:a",
                "aac",
                "-ac",
                "2",
                "-n",
            ])
            .arg(&file)
            .status()?;
        anyhow::ensure!(ok.success(), "Could not generate motion fixture");
        let mut asset = storage::probe(&ffmpeg(), &file, edit.fps)?;
        // Deliberately synthetic transcript for a repeatable word-based cut.
        if i == 0 {
            asset.words.push(Word {
                text: "Welcome".into(),
                start: 15,
                end: 31,
            });
        }
        paths.insert(asset.id.clone(), file);
        edit.assets.insert(asset.id.clone(), asset);
    }
    storage::save(&root, &edit, &paths)?;
    Ok(())
}

/// Optional repeatable benchmark. Record decoder-to-surface latency, not
/// physical display timing. Only read the two local test video files.
#[test]
#[ignore = "requires PRODUCER_REHEARSAL_DIR, PRODUCER_PROOF_DIR and LIVE_TEST_FFMPEG"]
fn verify_private_edit_delivery() -> Result<()> {
    use producer_production_contract::editorial::{Crop, Grade, Title, Transition};
    let root = PathBuf::from(std::env::var_os("PRODUCER_REHEARSAL_DIR").unwrap());
    let out = PathBuf::from(std::env::var_os("PRODUCER_PROOF_DIR").unwrap());
    std::fs::create_dir(&out)?;
    let mut edit = Edit {
        name: "Orbits".into(),
        ..Default::default()
    };
    let mut paths = Paths::new();
    let mut assets = vec![];
    for name in ["Orbit", "Solstice"] {
        let file = root.join(format!("Media/{name}.mp4"));
        let a = storage::probe(&ffmpeg(), &file, edit.fps)?;
        assets.push(a.id.clone());
        paths.insert(a.id.clone(), file);
        edit.assets.insert(a.id.clone(), a);
    }
    let mut ops = vec![];
    for (j, (id, lane_len, src)) in [("orbit", 72, 15), ("solstice", 72, 24), ("reprise", 36, 96)]
        .into_iter()
        .enumerate()
    {
        ops.push(Op::Insert {
            id: id.into(),
            lane: 1,
            start: 72 * j as u64,
            asset: assets[j % 2].clone(),
            source_in: src,
            duration: lane_len,
        });
        ops.push(Op::Fades {
            id: id.into(),
            fade_in: 6,
            fade_out: 6,
            video_in: 0,
            video_out: 0,
        });
        if j > 0 {
            ops.push(Op::Transition {
                id: id.into(),
                value: Some(Transition {
                    kind: if j == 1 { "dissolve" } else { "wipe" }.into(),
                    frames: 12,
                    ..Default::default()
                }),
            });
        }
    }
    ops.push(Op::Grade {
        id: "solstice".into(),
        value: Grade {
            exposure: 0.25,
            saturation: 0.25,
            ..Default::default()
        },
    });
    ops.push(Op::Crop {
        id: "orbit".into(),
        portrait: true,
        value: Crop {
            x: 0.23,
            y: 0.,
            w: 0.48,
            h: 1.,
        },
    });
    for (i, label) in ["O R B I T", "S O L S T I C E", "O R B I T"]
        .into_iter()
        .enumerate()
    {
        ops.push(Op::Title {
            value: Title {
                id: format!("label-{i}"),
                text: label.into(),
                start: 72 * i as u64,
                duration: if i == 2 { 36 } else { 72 },
                size: 0.042,
                y: 0.5,
                kind: "title".into(),
                background: false,
                ..Default::default()
            },
        });
    }
    let proposed = crate::assistant::timeline::Snapshot {
        edit: Arc::new(edit),
        playhead: 0,
        selected: None,
    };
    let transaction = serde_json::json!({"expected":0,"operations":ops});
    let review = proposed.submit(&transaction.to_string())?.timeline.unwrap();
    let edit = review.draft;
    assert_eq!(edit.duration(), 180);
    let package_dir = out.join("Orbits.produceredit");
    package::collect(&edit, &paths, &package_dir)?;
    let (reopened, media) = package::load(&package_dir)?;
    assert_eq!(&reopened, edit.as_ref());
    let mut player = playback::Player::default();
    let surfaces = [NativeSurface::new(), NativeSurface::new()];
    let paths = Arc::new(media);
    let mut latency = vec![];
    for _ in 0..2 {
        let mut times = vec![];
        for pos in [0, 60, 72, 80, 134, 142, 144, 149, 160, 179] {
            let before = surfaces.each_ref().map(|s| s.latest().map(|f| f.id));
            let now = Instant::now();
            player.start(
                edit.clone(),
                paths.clone(),
                pos,
                false,
                CanvasView::Both,
                surfaces.clone(),
            );
            while surfaces
                .iter()
                .enumerate()
                .any(|(i, s)| s.latest().map(|f| f.id) == before[i])
            {
                if let Some((_, _, Some(error))) = player.poll() {
                    anyhow::bail!("{error}");
                }
                anyhow::ensure!(
                    now.elapsed() < Duration::from_secs(5),
                    "Timed out waiting for frame {pos}"
                );
                thread::sleep(Duration::from_micros(500));
            }
            times.push(now.elapsed().as_micros());
        }
        latency.push(times);
    }
    player.stop();
    eprintln!("Cold then warm, both private surfaces (µs): {latency:?}");
    std::fs::write(
        out.join("seek-microseconds.json"),
        serde_json::to_vec(&latency)?,
    )?;
    let files = render::pair(&edit, &paths, &out.join("Videos"), || true)?;
    for (i, f) in files.iter().enumerate() {
        let info = storage::probe(&ffmpeg(), f, 30)?;
        assert_eq!(
            (info.width, info.height),
            if i == 0 { (1920, 1080) } else { (1080, 1920) }
        );
        assert!(info.audio && info.frames.abs_diff(180) <= 1);
    }
    Ok(())
}

#[test]
fn shuttle_stops_on_bounds_and_changes_direction_without_touching_output() {
    use producer_production_contract::editorial::Title;
    let mut n = Session::default();
    n.apply(vec![Op::Title {
        value: Title {
            id: "card".into(),
            text: "Title".into(),
            duration: 180,
            ..Title::default()
        },
    }]);
    n.shuttle(-1);
    let (clock, _, rate) = n.shuttle_clock.unwrap();
    assert_eq!((n.position, rate), (180, -1));
    n.advance_shuttle(clock + Duration::from_secs(1));
    assert_eq!(n.position, 150);
    n.shuttle(-1);
    let (clock, _, rate) = n.shuttle_clock.unwrap();
    assert_eq!(rate, -2);
    n.advance_shuttle(clock + Duration::from_secs(3));
    assert_eq!(n.position, 0);
    assert!(!n.playing);
    n.shuttle(1);
    assert!(n.playing && n.shuttle_clock.is_none());
    n.shuttle(1);
    let (clock, _, rate) = n.shuttle_clock.unwrap();
    assert_eq!(rate, 2);
    n.advance_shuttle(clock + Duration::from_secs(1));
    assert_eq!(n.position, 60);
    n.shuttle(0);
    assert!(!n.playing && n.private() && n.intent.is_none());
}

#[test]
#[ignore = "requires LIVE_TEST_FFMPEG, optionally PRODUCER_TEST_CAMERA"]
fn both_surfaces_follow_drag_before_commit() -> Result<()> {
    use producer_production_contract::editorial::Grade;
    let tmp = tempfile::tempdir()?;
    let camera = std::env::var_os("PRODUCER_TEST_CAMERA");
    let source = if let Some(path) = &camera {
        PathBuf::from(path)
    } else {
        let path = tmp.path().join("bars.mp4");
        let status = Command::new(ffmpeg())
            .args([
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=640x360:r=30",
                "-t",
                "2",
                "-c:v",
                "libx264",
                "-n",
            ])
            .arg(&path)
            .status()?;
        anyhow::ensure!(status.success());
        path
    };
    let mut n = Session::default();
    let a = storage::probe(&ffmpeg(), &source, n.edit.fps)?;
    let id = a.id.clone();
    let length = a.frames;
    Arc::make_mut(&mut n.edit)
        .assets
        .insert(id.clone(), a.clone());
    Arc::make_mut(&mut n.paths).insert(id.clone(), source.clone());
    n.apply(vec![Op::Insert {
        id: "shot".into(),
        asset: id.clone(),
        lane: 1,
        start: 0,
        source_in: 0,
        duration: length,
    }]);
    anyhow::ensure!(n.edit.clips.len() == 1);
    let grade = |v| Op::Grade {
        id: "shot".into(),
        value: Grade {
            exposure: v,
            ..Default::default()
        },
    };
    n.position = length / 2;
    let original = n.edit.clone();
    let serial = |s: &Session| s.surfaces.each_ref().map(|p| p.latest().map(|f| f.id));
    for pass in 0..=usize::from(camera.is_some()) {
        if pass == 1 {
            let cache = tmp.path().join("proxy");
            std::fs::create_dir(&cache)?;
            let start = Instant::now();
            let proxy = std::cell::OnceCell::new();
            analysis::proxy(
                &ffmpeg(),
                &source,
                &cache,
                &a,
                n.edit.fps,
                &|| true,
                |data| {
                    if let analysis::Analysis::Proxy(path) = data {
                        let _ = proxy.set(path);
                    }
                },
            );
            let path = proxy
                .into_inner()
                .ok_or_else(|| anyhow::anyhow!("No test proxy"))?;
            eprintln!(
                "Proxy {} bytes, {:?}",
                path.metadata()?.len(),
                start.elapsed()
            );
            n.player.proxies.insert(id.clone(), path);
        }
        let mut times = Vec::new();
        for v in 0..16 {
            let old = serial(&n);
            let start = Instant::now();
            n.preview(Some(grade(v as f64 / 16.)));
            while serial(&n)
                .iter()
                .enumerate()
                .any(|(i, f)| f.is_none() || *f == old[i])
            {
                anyhow::ensure!(
                    start.elapsed() < Duration::from_secs(6),
                    "no intermediate frame"
                );
                thread::sleep(Duration::from_micros(250));
            }
            times.push(start.elapsed().as_micros());
            assert!(Arc::ptr_eq(&original, &n.edit));
        }
        eprintln!("Dual monitor drag, pass {pass}, microseconds {times:?}");
        for v in 0..60 {
            n.preview(Some(grade(v as f64 / 60.)));
        }
        n.preview(None);
        let final_ids = serial(&n);
        thread::sleep(Duration::from_millis(120));
        assert_eq!(final_ids, serial(&n));
        assert!(n.inspector_preview().is_none() && n.dirty && n.intent.is_none());
        assert_eq!(n.paths[&id], source);
        if camera.is_some() {
            let v = if pass == 0 {
                &source
            } else {
                &n.player.proxies[&id]
            };
            let mut video = Paths::new();
            video.insert(id.clone(), v.clone());
            let start = Instant::now();
            let count = length.min(90);
            thread::scope(|scope| {
                let mut workers = vec![];
                for portrait in [false, true] {
                    let mut cmd = render::command(
                        &n.edit,
                        &video,
                        length / 3,
                        count,
                        render::Target::Picture(portrait),
                    )?;
                    workers.push(
                        scope.spawn(move || cmd.cmd.stdout(std::process::Stdio::null()).status()),
                    );
                }
                for worker in workers {
                    anyhow::ensure!(worker.join().unwrap()?.success())
                }
                Ok::<(), anyhow::Error>(())
            })?;
            eprintln!(
                "Dual-monitor decode pass {pass}: {count} frames each in {:?}",
                start.elapsed()
            );
        }
    }
    Ok(())
}

/// Run the actual project graph on local, operator-selected footage. No
/// studio launch, adapter calls, assistant requests or changes to the edit.
#[test]
#[ignore = "requires a local PRODUCER_MEDIA_PROJECT and a new PRODUCER_MEDIA_EXPORT folder"]
fn local_project_dual_delivery() -> Result<()> {
    let root = PathBuf::from(std::env::var_os("PRODUCER_MEDIA_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("PRODUCER_MEDIA_EXPORT").unwrap());
    anyhow::ensure!(root.is_absolute() && out.is_absolute() && !out.exists());
    let (edit, paths) = storage::load(&root)?.ok_or_else(|| anyhow::anyhow!("No local edit"))?;
    let files = render::pair(&edit, &paths, &out, || true)?;
    for (i, file) in files.iter().enumerate() {
        let asset = storage::probe(&ffmpeg(), file, edit.fps)?;
        assert_eq!(
            (asset.width, asset.height),
            if i == 0 { (1920, 1080) } else { (1080, 1920) }
        );
        assert!(asset.frames.abs_diff(edit.duration()) <= 1);
        eprintln!("{}×{} · {} frames", asset.width, asset.height, asset.frames);
    }
    Ok(())
}
