//! Decode the actual graph through Producer's media helper. In particular,
//! a seek at an incoming cut must show the same frame as continuous playback.
use super::*;
use producer_production_contract::editorial::{Crop, Op, Transition};

fn fixture(dir: &Path, generators: [&str; 2]) -> Result<(Edit, Paths)> {
    fixture_with_audio(dir, generators, ["sine=f=660:r=48000"; 2], false)
}

fn fixture_with_audio(
    dir: &Path,
    generators: [&str; 2],
    audio: [&str; 2],
    pcm: bool,
) -> Result<(Edit, Paths)> {
    let mut edit = Edit::default();
    let mut paths = Paths::new();
    for (i, color) in ["red", "blue"].into_iter().enumerate() {
        let file = dir.join(format!("{color}.{}", if pcm { "mov" } else { "mp4" }));
        let status = Command::new(ffmpeg())
            .args(["-nostdin", "-v", "error", "-f", "lavfi", "-i"])
            .arg(generators[i])
            .args([
                "-f",
                "lavfi",
                "-i",
                audio[i],
                "-t",
                "2",
                "-c:v",
                "libx264",
                "-c:a",
                if pcm { "pcm_s16le" } else { "aac" },
                "-ac",
                "2",
            ])
            .arg(&file)
            .status()?;
        ensure!(status.success(), "Could not create synthetic edit media");
        let asset = storage::probe(&ffmpeg(), &file, 30)?;
        let id = asset.id.clone();
        edit.assets.insert(id.clone(), asset);
        paths.insert(id.clone(), file);
        edit = edit
            .apply(
                edit.revision,
                &[Op::Insert {
                    id: color.into(),
                    asset: id,
                    lane: 1,
                    start: i as u64 * 15,
                    source_in: 6,
                    duration: 15,
                }],
            )
            .map_err(anyhow::Error::msg)?;
    }
    Ok((edit, paths))
}

fn decode(
    edit: &Edit,
    paths: &Paths,
    start: u64,
    length: u64,
    target: Target<'_>,
) -> Result<Vec<u8>> {
    let output = command(edit, paths, start, length, target)?.output()?;
    ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(output.stdout)
}

#[cfg(windows)]
#[test]
#[ignore = "requires packaged ffmpeg via LIVE_TEST_FFMPEG"]
fn mixed_camera_ranges_match_after_a_cut_and_seek() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (edit, paths) = fixture(
        dir.path(),
        [
            "testsrc2=s=320x180:r=30,scale=out_range=pc,format=yuvj420p",
            "testsrc2=s=320x180:r=30,scale=out_range=tv,format=yuv420p",
        ],
    )?;
    for portrait in [false, true] {
        let full = decode(&edit, &paths, 0, 18, Target::Picture(portrait))?;
        let seek = decode(&edit, &paths, 15, 3, Target::Picture(portrait))?;
        let (w, h) = size(portrait, false);
        let stride = w * h * 3 / 2;
        ensure!(full.len() == 18 * stride && seek.len() == 3 * stride);
        ensure!(full[15 * stride..] == seek, "Camera range changed on seek");
    }
    Ok(())
}

#[test]
#[ignore = "requires packaged ffmpeg via LIVE_TEST_FFMPEG"]
fn seek_matches_continuous_playback_through_grade_fade_and_transition() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (base, paths) = fixture(
        dir.path(),
        ["color=red:s=320x180:r=30", "color=blue:s=320x180:r=30"],
    )?;
    let (w, h) = size(false, false);
    let bytes_per_frame = w * h * 3 / 2;
    for kind in ["dissolve", "wipe", "dip"] {
        let edit = base
            .apply(
                base.revision,
                &[
                    Op::Transition {
                        id: "blue".into(),
                        value: Some(Transition {
                            kind: kind.into(),
                            frames: 8,
                            ..Default::default()
                        }),
                    },
                    Op::Grade {
                        id: "blue".into(),
                        value: Grade {
                            exposure: -0.5,
                            saturation: 0.1,
                            shadows: [0.12, 0.03, -0.04],
                            ..Grade::default()
                        },
                    },
                    Op::Crop {
                        id: "red".into(),
                        value: Crop {
                            x: 0.05,
                            y: 0.05,
                            w: 0.9,
                            h: 0.9,
                        },
                        portrait: true,
                    },
                    Op::Fades {
                        id: "red".into(),
                        fade_in: 1,
                        fade_out: 2,
                        video_in: 6,
                        video_out: 0,
                    },
                ],
            )
            .map_err(anyhow::Error::msg)?;
        let motion = decode(&edit, &paths, 0, 30, Target::Picture(false))?;
        assert_eq!(motion.len(), 30 * bytes_per_frame);
        let picture = |i: usize| &motion[i * bytes_per_frame..(i + 1) * bytes_per_frame];
        // The first dissolve frame is outgoing red. A few frames after
        // the transition, the incoming blue must fill the screen.
        assert!(picture(0)[30] < picture(3)[30] && picture(3)[30] < picture(10)[30]);
        assert_ne!(picture(25)[30], picture(0)[30]);
        assert_ne!(picture(25)[30], picture(10)[30]);
        for i in [0, 3, 14, 15, 18, 22, 23, 29] {
            let seek = decode(&edit, &paths, i, 1, Target::Picture(false))?;
            assert!(seek == picture(i as usize), "{kind} diverged on frame {i}");
        }
        if kind == "dissolve" {
            let sound = decode(&edit, &paths, 0, 30, Target::Audio)?;
            assert_eq!(sound.len(), 48_000 * 4);
            assert!(sound.iter().any(|b| *b > 1));
            let pair = pair(&edit, &paths, &dir.path().join("out"), || true)?;
            for (index, path) in pair.iter().enumerate() {
                let output = storage::probe(&ffmpeg(), path, 30)?;
                assert_eq!(
                    (output.width as usize, output.height as usize),
                    size(index == 1, true)
                );
                assert_eq!(output.frames, 30);
                assert!(output.audio);
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires packaged ffmpeg via LIVE_TEST_FFMPEG"]
fn mixed_rate_seeks_keep_source_phase_and_audio_at_a_cut() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (edit, paths) = fixture(
        dir.path(),
        ["testsrc2=s=320x180:r=24", "testsrc2=s=320x180:r=30000/1001"],
    )?;
    let (w, h) = size(true, false);
    let bytes = w * h * 3 / 2;
    let samples = (48_000 / 30) * 2 * 2;
    let motion = decode(&edit, &paths, 0, 30, Target::Picture(true))?;
    let sound = decode(&edit, &paths, 0, 30, Target::Audio)?;
    assert_eq!(motion.len(), 30 * bytes);
    assert_eq!(sound.len(), 30 * samples);
    for i in [1, 2, 4, 7, 10, 14, 15, 16, 22, 28, 29] {
        let still = decode(&edit, &paths, i as u64, 1, Target::Picture(true))?;
        assert!(
            still == motion[i * bytes..(i + 1) * bytes],
            "Seek diverged on frame {i}"
        );
        let audio = decode(&edit, &paths, i as u64, 1, Target::Audio)?;
        let reference = &sound[i * samples..(i + 1) * samples];
        assert_eq!(audio.len(), samples);
        // AAC decoding with shorter preroll may differ in the lowest PCM bits.
        let pcm = |s: &[u8]| i16::from_le_bytes([s[0], s[1]]);
        assert!(
            audio
                .chunks_exact(2)
                .zip(reference.chunks_exact(2))
                .all(|(a, b)| pcm(a).abs_diff(pcm(b)) <= 4),
            "Audio diverged on frame {i}"
        );
    }
    Ok(())
}

#[test]
#[ignore = "requires packaged ffmpeg via LIVE_TEST_FFMPEG"]
fn held_original_matches_grade_on_release_including_dissolve_and_text() -> Result<()> {
    use producer_production_contract::editorial::Title;
    let temp = tempfile::tempdir()?;
    let (mut edit, mut paths) = fixture(
        temp.path(),
        [
            "testsrc2=s=640x360:r=24000/1001",
            "testsrc2=s=720x480:r=30000/1001",
        ],
    )?;
    if let Some(camera) = std::env::var_os("PRODUCER_TEST_CAMERA") {
        let path = PathBuf::from(camera);
        let asset = storage::probe(&ffmpeg(), &path, edit.fps)?;
        edit.clips[1].asset = asset.id.clone();
        edit.clips[1].source_in = asset.frames / 2;
        paths.insert(asset.id.clone(), path);
        edit.assets.insert(asset.id.clone(), asset);
    }
    edit.clips[1].transition = Some(Transition {
        kind: "dissolve".into(),
        frames: 6,
        ..Default::default()
    });
    edit.clips[1].portrait = Some(Crop {
        x: 0.1,
        y: 0.05,
        w: 0.7,
        h: 0.8,
    });
    edit.clips[1].grade = Grade {
        exposure: 0.42,
        contrast: 0.12,
        saturation: 0.3,
        shadows: [0.05, -0.1, 0.0],
        warmth: 0.1,
        ..Default::default()
    };
    edit.titles.push(Title {
        id: "label".into(),
        start: 15,
        duration: 12,
        text: "Title".into(),
        ..Default::default()
    });
    edit.validate().map_err(anyhow::Error::msg)?;
    let mut renderer = interactive::Renderer::default();
    for at in [18, 25] {
        let held = renderer.prepare(&edit, &paths, at, &|| true);
        assert_eq!(held.len(), if at == 18 { 2 } else { 1 });
        assert_eq!(renderer.prepare(&edit, &paths, at, &|| true), held);
        for portrait in [false, true] {
            let during = decode(&edit, &paths, at, 1, Target::Held(portrait, &held))?;
            let original = decode(&edit, &paths, at, 1, Target::FullPicture(portrait))?;
            assert_eq!(during.len(), 1920 * 1080 * 3 / 2);
            assert_eq!(original.len(), during.len());
            assert_eq!(
                during.iter().zip(&original).filter(|(a, b)| a != b).count(),
                0,
                "different pixels at {at}, portrait={portrait}"
            );
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires packaged ffmpeg via LIVE_TEST_FFMPEG"]
fn grade_drag_reuses_exact_pixels_only_for_matching_geometry_and_filters() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let (mut edit, mut paths) = fixture(
        temp.path(),
        [
            "testsrc2=s=640x360:r=24000/1001",
            "testsrc2=s=720x480:r=30000/1001",
        ],
    )?;
    if let Some(camera) = std::env::var_os("PRODUCER_TEST_CAMERA") {
        let path = PathBuf::from(camera);
        let asset = storage::probe(&ffmpeg(), &path, edit.fps)?;
        edit.clips[0].asset = asset.id.clone();
        edit.clips[0].source_in = asset.frames / 2;
        paths.insert(asset.id.clone(), path);
        edit.assets.insert(asset.id.clone(), asset);
    }
    edit.clips[0].video_in = 9;
    let at = 6;
    let mut renderer = interactive::Renderer::default();
    let held = renderer.prepare(&edit, &paths, at, &|| true);
    assert_eq!(held.len(), 1);
    for portrait in [false, true] {
        let mut cache = grade_frame::Cache::default();
        for (exposure, contrast, warmth) in [
            (0.42, 0., 0.),
            (0., 0.26, 0.1),
            (0., 0., 0.12),
            (0.45, -0.3, 0.25),
        ] {
            edit.clips[0].grade = Grade {
                exposure,
                contrast,
                warmth,
                ..Default::default()
            };
            let frame = cache.prepare(&held, &edit, portrait).unwrap();
            assert!(!frame.ready());
            let log = tempfile::tempfile()?;
            let mut cmd = command(
                &edit,
                &paths,
                at,
                1,
                Target::Grading(portrait, &held, frame),
            )?;
            let output = cmd.stderr(log.try_clone()?).output()?;
            ensure!(output.status.success(), "Cannot capture input to grade");
            frame.finish(log).context("Incomplete grade frame")?;
            let direct = decode(&edit, &paths, at, 1, Target::Held(portrait, &held))?;
            assert!(output.stdout == direct, "Capture changed the image");
            let g = &mut edit.clips[0].grade;
            g.exposure *= -0.5;
            g.contrast *= -0.6;
            g.warmth *= -0.7;
            let frame = cache.prepare(&held, &edit, portrait).unwrap();
            assert!(frame.ready());
            let warm = decode(
                &edit,
                &paths,
                at,
                1,
                Target::Grading(portrait, &held, frame),
            )?;
            let final_frame = decode(&edit, &paths, at, 1, Target::Held(portrait, &held))?;
            assert!(
                warm == final_frame,
                "Warm grade differed at {exposure} {contrast} {warmth}, portrait={portrait}"
            );
        }
        edit.clips[0].crop.w = 0.75;
        assert!(!cache.prepare(&held, &edit, portrait).unwrap().ready());
        edit.clips[0].crop = Default::default();
    }
    Ok(())
}

#[test]
#[ignore = "requires packaged ffmpeg via LIVE_TEST_FFMPEG"]
fn stacked_video_follows_upper_lane_boundaries_and_visibility_on_scrub() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let (mut edit, paths) = fixture(
        temp.path(),
        ["color=red:s=320x180:r=30", "color=blue:s=320x180:r=30"],
    )?;
    edit.clips[0].duration = 30;
    edit.clips[1].start = 7;
    edit.clips[1].lane = 2;
    edit.validate().map_err(anyhow::Error::msg)?;
    let mut renderer = interactive::Renderer::default();
    for portrait in [false, true] {
        let (w, h) = size(portrait, false);
        let count = w * h * 3 / 2;
        let motion = decode(&edit, &paths, 0, 30, Target::Picture(portrait))?;
        for at in [7, 22, 21, 6] {
            let during = decode(&edit, &paths, at, 1, Target::Picture(portrait))?;
            let upper = (7..22).contains(&at);
            let start = at as usize * count;
            assert!(during == &motion[start..start + count]);
            assert_eq!(during[0] < 60, upper);
            let held = renderer.prepare(&edit, &paths, at, &|| true);
            assert_eq!(held.contains_key("blue"), upper);
        }
        edit.lanes.entry(2).or_default().hidden = true;
        let hidden = decode(&edit, &paths, 7, 1, Target::Picture(portrait))?;
        assert!(hidden[0] > 60);
        assert!(!renderer
            .prepare(&edit, &paths, 7, &|| true)
            .contains_key("blue"));
        edit.lanes.clear();
    }
    Ok(())
}

#[test]
#[ignore = "requires packaged ffmpeg via LIVE_TEST_FFMPEG"]
fn motion_effect_stack_adjustment_and_typography_match_on_seek() -> Result<()> {
    use producer_production_contract::editorial::{put_key, Effect, Title};
    let dir = tempfile::tempdir()?;
    let (mut edit, mut paths) = fixture(
        dir.path(),
        ["testsrc2=s=480x270:r=30", "color=blue:s=480x270:r=30"],
    )?;
    if let Some(camera) = std::env::var_os("PRODUCER_TEST_CAMERA") {
        let path = PathBuf::from(camera);
        let asset = storage::probe(&ffmpeg(), &path, edit.fps)?;
        edit.clips[0].asset = asset.id.clone();
        edit.clips[0].source_in = asset.frames / 2;
        paths.insert(asset.id.clone(), path);
        edit.assets.insert(asset.id.clone(), asset);
    }
    let source = edit.clips[0].source_in;
    let m = &mut edit.clips[0].transform;
    m.effects = Effect::KINDS
        .iter()
        .take(8)
        .map(|kind| Effect::preset(kind).unwrap())
        .collect();
    m.flip_x = true;
    m.flip_y = true;
    for (property, from, to) in [
        ("x", 0.4, 0.7),
        ("y", 0.4, 0.6),
        ("rotation", 0., 18.),
        ("scale", 0.6, 0.85),
        ("opacity", 0.2, 0.75),
    ] {
        put_key(&mut m.keys, property, source, from);
        put_key(&mut m.keys, property, source + 12, to);
    }
    m.keys[0].easing = "ease".into();
    let mut adjustment = Title {
        id: "look".into(),
        text: "Filter".into(),
        kind: "adjustment".into(),
        start: 2,
        duration: 8,
        ..Default::default()
    };
    adjustment.style.effects = Effect::KINDS
        .iter()
        .take(8)
        .map(|kind| Effect::preset(kind).unwrap())
        .collect();
    let mut t = Title {
        id: "lower".into(),
        text: "Guest name\nLocation".into(),
        kind: "title".into(),
        start: 3,
        duration: 11,
        ..Default::default()
    };
    t.style.font = "serif".into();
    t.style.stroke = true;
    t.style.shadow = true;
    t.style.uppercase = true;
    t.style.align = "left".into();
    for (name, from, to) in [
        ("x", 0.03, 0.12),
        ("size", 0.04, 0.06),
        ("opacity", 0.25, 1.),
    ] {
        put_key(&mut t.style.keys, name, 0, from);
        put_key(&mut t.style.keys, name, 10, to);
    }
    edit.titles = vec![adjustment, t];
    edit.validate().map_err(anyhow::Error::msg)?;
    for portrait in [false, true] {
        let (w, h) = size(portrait, false);
        let stride = w * h * 3 / 2;
        let motion = decode(&edit, &paths, 0, 15, Target::Picture(portrait))?;
        assert_eq!(motion.len(), 15 * stride);
        for i in [0, 3, 8, 13] {
            let still = decode(&edit, &paths, i, 1, Target::Picture(portrait))?;
            let offset = i as usize * stride;
            assert!(
                still.as_slice() == &motion[offset..offset + stride],
                "Mismatch at {i} portrait={portrait}"
            );
        }
        let mut original = edit.clone();
        original.clips[0].transform = Default::default();
        original.titles.clear();
        assert_ne!(
            decode(&original, &paths, 8, 1, Target::Picture(portrait))?
                == motion[8 * stride..9 * stride],
            true
        );
    }
    Ok(())
}

#[test]
#[ignore = "requires packaged ffmpeg via LIVE_TEST_FFMPEG"]
fn hard_pan_only_affects_the_selected_channel() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (mut edit, paths) = fixture(
        dir.path(),
        ["color=red:s=320x180:r=30", "color=blue:s=320x180:r=30"],
    )?;
    edit.clips[0].transform.pan = 1.;
    edit.clips[1].transform.pan = -1.;
    let bytes = decode(&edit, &paths, 0, 30, Target::Audio)?;
    for (i, frames) in bytes.chunks_exact(24_000 * 4).enumerate() {
        let mut peaks = [0u16; 2];
        for frame in frames.chunks_exact(4) {
            for (ch, value) in frame.chunks_exact(2).enumerate() {
                peaks[ch] = peaks[ch].max(i16::from_le_bytes([value[0], value[1]]).unsigned_abs());
            }
        }
        assert_eq!(peaks[i], 0);
        assert!(peaks[1 - i] > 100);
    }
    Ok(())
}

#[test]
#[ignore = "requires packaged ffmpeg via LIVE_TEST_FFMPEG"]
fn rich_text_motion_is_literal_timed_and_colorized_at_any_frame_rate() -> Result<()> {
    use producer_production_contract::editorial::{put_key, Title, WordStyle};
    for fps in [24, 120] {
        let mut edit = Edit {
            fps,
            ..Default::default()
        };
        let mut t = Title {
            id: "words".into(),
            text: r"Hello {\p1}%".into(),
            kind: "title".into(),
            start: 2,
            duration: 4,
            size: 0.075,
            background: false,
            x: 0.5,
            y: 0.5,
            ..Default::default()
        };
        t.style.words.push(WordStyle {
            index: 0,
            color: Some("#FF0000".into()),
            italic: Some(true),
            underline: true,
            ..Default::default()
        });
        put_key(&mut t.style.keys, "x", 0, 0.25);
        put_key(&mut t.style.keys, "x", 3, 0.75);
        edit.titles.push(t);
        edit.validate().map_err(anyhow::Error::msg)?;
        let (w, h) = size(false, false);
        let stride = w * h * 3 / 2;
        let output = decode(&edit, &Paths::new(), 0, 8, Target::Picture(false))?;
        assert_eq!(output.len(), 8 * stride);
        for (i, frame) in output.chunks_exact(stride).enumerate() {
            assert_eq!(
                frame[w * h * 5 / 4..].iter().any(|v| *v > 160),
                (2..6).contains(&i),
                "Red word frame {i} at {fps}"
            );
            if (2..6).contains(&i) {
                let seek = decode(&edit, &Paths::new(), i as u64, 1, Target::Picture(false))?;
                assert!(seek == frame, "Styled text diverged at {i} at {fps}");
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires packaged ffmpeg via LIVE_TEST_FFMPEG"]
fn keyed_grade_fitted_portrait_and_gain_are_synced_on_seek() -> Result<()> {
    use producer_production_contract::editorial::put_key;
    let temp = tempfile::tempdir()?;
    let (mut edit, paths) = fixture(
        temp.path(),
        ["testsrc2=s=640x360:r=30", "color=blue:s=320x180:r=30"],
    )?;
    let c = &mut edit.clips[0];
    c.transform.fit = true;
    for (property, from, to) in [
        ("width", 0.6, 1.),
        ("height", 0.9, 0.7),
        ("contrast", 0., 0.2),
        ("saturation", -0.5, 0.6),
        ("gainDb", -36., 0.),
    ] {
        put_key(&mut c.transform.keys, property, c.source_in, from);
        put_key(&mut c.transform.keys, property, c.source_in + 12, to);
    }
    edit.validate().map_err(anyhow::Error::msg)?;
    let (w, h) = size(true, false);
    let stride = w * h * 3 / 2;
    let video = decode(&edit, &paths, 0, 15, Target::Picture(true))?;
    let audio = decode(&edit, &paths, 0, 15, Target::Audio)?;
    assert_eq!(audio.len(), 15 * 1600 * 4);
    let peak = |slice: &[u8]| {
        slice
            .chunks_exact(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs())
            .max()
            .unwrap()
    };
    assert!(peak(&audio[12 * 1600 * 4..]) > peak(&audio[..1600 * 4]) * 10);
    for i in [0, 6, 12] {
        let still = decode(&edit, &paths, i, 1, Target::Picture(true))?;
        let offset = i as usize * stride;
        assert!(
            still == video[offset..offset + stride],
            "Fitted frame mismatch {i}"
        );
        assert!(
            still[..w * h / 4].iter().all(|v| *v <= 17),
            "Fit should preserve top margin"
        );
    }
    Ok(())
}

#[test]
#[ignore = "requires packaged ffmpeg via LIVE_TEST_FFMPEG"]
fn directional_wipes_and_eased_dissolve_match_seek() -> Result<()> {
    use producer_production_contract::editorial::{TransitionCurve, WipeDirection};
    let dir = tempfile::tempdir()?;
    let (mut e, paths) = fixture(
        dir.path(),
        ["color=red:s=320x180:r=30", "color=blue:s=320x180:r=30"],
    )?;
    let (w, h) = size(false, false);
    let stride = w * h * 3 / 2;
    for (kind, direction) in [
        ("wipe", WipeDirection::Left),
        ("wipe", WipeDirection::Up),
        ("wipe", WipeDirection::Down),
        ("dissolve", WipeDirection::Right),
    ] {
        e.clips[1].transition = Some(Transition {
            kind: kind.into(),
            frames: 8,
            direction,
            curve: TransitionCurve::Ease,
            ..Default::default()
        });
        e.validate().map_err(anyhow::Error::msg)?;
        let full = decode(&e, &paths, 15, 10, Target::Picture(false))?;
        let still = decode(&e, &paths, 19, 1, Target::Picture(false))?;
        assert!(
            still == full[4 * stride..5 * stride],
            "Mismatch for {kind} {direction:?}"
        );
        let top_left = still[w * 8 + 8];
        let bottom_right = still[w * (h - 8) + w - 8];
        match direction {
            WipeDirection::Left | WipeDirection::Up => assert!(top_left > bottom_right),
            WipeDirection::Down => assert!(top_left < bottom_right),
            WipeDirection::Right => assert_eq!(top_left, bottom_right),
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires packaged ffmpeg via LIVE_TEST_FFMPEG"]
fn still_images_are_literal_portable_and_frame_accurate() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let fps = 30;
    let stride = 960 * 540 * 3 / 2;
    for (codec, ext) in [("png", "PNG"), ("mjpeg", "JpEg")] {
        let make = |input: &str| -> Result<Vec<u8>> {
            let output = Command::new(ffmpeg())
                .args(["-nostdin", "-v", "error", "-f", "lavfi", "-i"])
                .arg(input)
                .args([
                    "-frames:v",
                    "1",
                    "-c:v",
                    codec,
                    "-f",
                    "image2pipe",
                    "pipe:1",
                ])
                .output()?;
            ensure!(output.status.success(), "Failed to generate still");
            Ok(output.stdout)
        };
        let path = dir.path().join(format!("shot-%03d.{ext}"));
        let transparent = codec == "png";
        let generator = if transparent {
            "color=red@0.0:s=320x180,format=rgba,drawbox=x=100:y=20:w=120:h=120:t=fill:c=lime@1:replace=1"
        } else {
            "color=red:s=320x180"
        };
        std::fs::write(&path, make(generator)?)?;
        std::fs::write(
            dir.path().join(format!("shot-001.{ext}")),
            make("color=black:s=320x180")?,
        )?;
        let asset = storage::probe(&ffmpeg(), &path, fps)?;
        assert_eq!((asset.width, asset.height, asset.frames), (320, 180, 150));
        assert!(asset.video && !asset.audio);
        let id = asset.id.clone();
        let collected = dir.path().join(&asset.hash);
        std::fs::copy(&path, &collected)?;
        let restored = storage::probe(&ffmpeg(), &collected, fps)?;
        assert_eq!(restored.id, id);
        assert_eq!(restored.frames, asset.frames);
        let mut edit = Edit::default();
        edit.assets.insert(id.clone(), asset);
        let mut edit = edit
            .apply(
                edit.revision,
                &[Op::Insert {
                    id: "photo".into(),
                    asset: id.clone(),
                    lane: 1,
                    start: 3,
                    source_in: 143,
                    duration: 7,
                }],
            )
            .map_err(anyhow::Error::msg)?;
        edit.clips[0].grade.contrast = 0.1;
        let paths = Paths::from([(id.clone(), path)]);
        let movie = decode(&edit, &paths, 0, 10, Target::Picture(false))?;
        assert_eq!(movie.len(), 10 * stride);
        assert!(movie[0] < 32);
        assert_eq!(movie[3 * stride] < 32, transparent);
        assert!(movie[3 * stride + 270 * 960 + 480] > 60);
        for (n, frame) in movie.chunks_exact(stride).enumerate().skip(3) {
            ensure!(
                frame == &movie[3 * stride..4 * stride],
                "Unexpected image at frame {n}"
            );
        }
        let collected_paths = Paths::from([(id, collected)]);
        for n in [3, 6, 9] {
            let seek = decode(&edit, &collected_paths, n, 1, Target::Picture(false))?;
            ensure!(
                seek == &movie[3 * stride..4 * stride],
                "Still seek differs at {n}"
            );
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires packaged ffmpeg via LIVE_TEST_FFMPEG"]
fn transitioned_picture_seeks_preserve_audio_cut_and_source_time() -> Result<()> {
    use producer_production_contract::editorial::{
        TransitionAlignment::*, TransitionCurve::*, WipeDirection::*,
    };
    let dir = tempfile::tempdir()?;
    let (mut e, paths) = fixture(
        dir.path(),
        ["color=red:s=320x180:r=30", "testsrc2=s=320x180:r=30"],
    )?;
    let stride = 960 * 540 * 3 / 2;
    let audio = decode(&e, &paths, 5, 24, Target::Audio)?;
    let plain = decode(&e, &paths, 5, 24, Target::Picture(false))?;
    for (kind, alignment, direction, curve) in [
        ("slide", Center, Left, Ease),
        ("zoom", End, Right, Linear),
        ("flash", Center, Right, Ease),
        ("blur", Start, Right, Linear),
        ("dip", End, Right, Ease),
        ("wipe", Center, Down, Linear),
        ("dissolve", End, Right, Linear),
    ] {
        let t = Transition {
            kind: kind.into(),
            frames: 6,
            alignment,
            direction,
            curve,
            ..Default::default()
        };
        let range = t.range(e.clips[1].start);
        e.clips[1].transition = Some(t);
        e.validate().map_err(anyhow::Error::msg)?;
        let movie = decode(&e, &paths, 5, 24, Target::Picture(false))?;
        ensure!(movie.len() == plain.len(), "{kind} changed length");
        let from = (range.start as usize - 5) * stride;
        let to = (range.end as usize - 5) * stride;
        ensure!(
            movie[..from] == plain[..from] && movie[to..] == plain[to..],
            "{kind} changed frames outside the transition"
        );
        ensure!(movie[from..to] != plain[from..to], "{kind} had no effect");
        let seek = decode(&e, &paths, range.start + 3, 1, Target::Picture(false))?;
        ensure!(
            seek == movie[from + 3 * stride..from + 4 * stride],
            "{kind} changed on seek"
        );
        ensure!(
            decode(&e, &paths, 5, 24, Target::Audio)? == audio,
            "{kind} changed sound at the cut"
        );
    }
    Ok(())
}

#[test]
#[ignore = "requires packaged ffmpeg via LIVE_TEST_FFMPEG"]
fn new_creative_presets_are_visible_and_seekable() -> Result<()> {
    use producer_production_contract::editorial::Effect;
    let dir = tempfile::tempdir()?;
    let (mut e, paths) = fixture(
        dir.path(),
        ["testsrc2=s=320x180:r=30", "color=red:s=320x180:r=30"],
    )?;
    let plain = decode(&e, &paths, 3, 1, Target::Picture(false))?;
    for name in ["Lift", "Punch", "Noir", "Fade", "Teal", "Dream"] {
        e.clips[0].transform.effects = vec![Effect::preset(name).unwrap()];
        e.validate().map_err(anyhow::Error::msg)?;
        ensure!(
            decode(&e, &paths, 3, 1, Target::Picture(false))? != plain,
            "{name} was inert"
        );
    }
    Ok(())
}

#[test]
#[ignore = "requires packaged ffmpeg via LIVE_TEST_FFMPEG"]
fn linked_audio_crossfade_keeps_sample_offsets_on_seeks_and_restores_manual_fades() -> Result<()> {
    use producer_production_contract::editorial::TransitionAlignment::*;
    let dir = tempfile::tempdir()?;
    let (mut e, paths) = fixture_with_audio(
        dir.path(),
        ["color=red:s=320x180:r=30", "color=blue:s=320x180:r=30"],
        ["sine=f=439:r=48000", "sine=f=587:r=48000"],
        true,
    )?;
    // Pan each source hard to one side so we can verify both sample clocks
    // against the media, including previously trimmed-away audio.
    e.clips[0].transform.pan = -1.;
    e.clips[1].transform.pan = 1.;
    let sample = |pcm: &[u8], i: usize, channel: usize| {
        let byte = 4 * i + 2 * channel;
        i16::from_le_bytes([pcm[byte], pcm[byte + 1]]) as f64
    };
    let mut references = vec![];
    for c in &e.clips {
        let mut single = e.clone();
        single.clips = vec![Clip {
            start: 0,
            source_in: 0,
            duration: 45,
            ..c.clone()
        }];
        references.push(decode(&single, &paths, 0, 45, Target::Audio)?);
    }
    e.clips[0].fade_out = 3;
    e.clips[1].fade_in = 3;
    let manual = decode(&e, &paths, 0, 30, Target::Audio)?;
    const SAMPLES: usize = 48000 / 30;
    for alignment in [Start, Center, End] {
        let t = Transition {
            kind: "dissolve".into(),
            frames: 6,
            alignment,
            audio_crossfade: true,
            ..Default::default()
        };
        let range = t.range(e.clips[1].start);
        e.clips[1].transition = Some(t);
        e.validate().map_err(anyhow::Error::msg)?;
        for (start, count) in [(0, 30), (range.start + 3, 2)] {
            let mix = decode(&e, &paths, start, count, Target::Audio)?;
            assert_eq!(mix.len(), count as usize * SAMPLES * 4);
            let mut peak_error = 0f64;
            for i in 0..count as usize * SAMPLES {
                let timeline = start as usize * SAMPLES + i;
                let progress = ((timeline as f64 - range.start as f64 * SAMPLES as f64)
                    / (6 * SAMPLES) as f64)
                    .clamp(0., 1.);
                for (channel, gain) in [1. - progress, progress].into_iter().enumerate() {
                    let expected = if gain == 0. {
                        0.
                    } else {
                        let clip = &e.clips[channel];
                        let source = timeline + clip.source_in as usize * SAMPLES
                            - clip.start as usize * SAMPLES;
                        sample(&references[channel], source, channel) * gain
                    };
                    peak_error = peak_error.max((sample(&mix, i, channel) - expected).abs());
                }
            }
            ensure!(
                peak_error <= 3.,
                "{alignment:?} seek {start}, sample error {peak_error}"
            );
        }
        e.clips[1].transition.as_mut().unwrap().audio_crossfade = false;
        assert_eq!(decode(&e, &paths, 0, 30, Target::Audio)?, manual);
    }
    Ok(())
}

#[test]
#[ignore = "requires packaged ffmpeg via LIVE_TEST_FFMPEG"]
fn clip_and_title_animation_matches_exact_seek_and_output() -> Result<()> {
    use producer_production_contract::editorial::{Animation, Motion, Title, WordStyle};
    let temp = tempfile::tempdir()?;
    let (mut edit, paths) = fixture(
        temp.path(),
        ["testsrc2=s=320x180:r=30", "color=blue:s=320x180:r=30"],
    )?;
    let motion = |kind: &str, frames| {
        Some(Motion {
            kind: kind.into(),
            frames,
        })
    };
    let mut t = Title {
        id: "graphic".into(),
        kind: "title".into(),
        text: "Road trip".into(),
        x: 0.5,
        y: 0.5,
        size: 0.12,
        start: 16,
        duration: 13,
        ..Default::default()
    };
    t.style.animation = Animation {
        enter: motion("left", 4),
        exit: motion("flip", 4),
        repeat: motion("swing", 8),
    };
    t.style.words.push(WordStyle {
        index: 1,
        color: Some("#FFAA33".into()),
        ..Default::default()
    });
    edit.titles.push(t);
    edit.clips[1].transform.animation = Animation {
        enter: motion("pop", 5),
        exit: motion("spin", 5),
        repeat: motion("float", 10),
    };
    edit.validate().map_err(anyhow::Error::msg)?;
    for portrait in [false, true] {
        let (w, h) = size(portrait, false);
        let stride = w * h * 3 / 2;
        let video = decode(&edit, &paths, 15, 15, Target::Picture(portrait))?;
        assert_eq!(video.len(), 15 * stride);
        let picture = |frame: usize| &video[frame * stride..(frame + 1) * stride];
        assert!(picture(0)[..w * h].iter().all(|&v| v < 22));
        assert!(picture(14)[..w * h].iter().all(|&v| v < 22));
        assert!(
            picture(7)[..w * h].iter().any(|&v| v > 120),
            "missing animated text"
        );
        for i in [0, 3, 7, 12, 14] {
            let seek = decode(&edit, &paths, 15 + i as u64, 1, Target::Picture(portrait))?;
            assert!(
                seek.as_slice() == picture(i),
                "motion mismatch on frame {i} portrait={portrait}"
            );
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires packaged ffmpeg via LIVE_TEST_FFMPEG"]
fn every_motion_preset_runs_in_the_packaged_graph() -> Result<()> {
    use producer_production_contract::editorial::{Animation, Motion, Title};
    let temp = tempfile::tempdir()?;
    let (mut edit, paths) = fixture(
        temp.path(),
        ["testsrc2=s=320x180:r=30", "color=blue:s=320x180:r=30"],
    )?;
    edit.clips.truncate(1);
    edit.titles.push(Title {
        id: "words".into(),
        kind: "title".into(),
        text: "Road Trip".into(),
        duration: 15,
        x: 0.5,
        y: 0.5,
        size: 0.12,
        ..Default::default()
    });
    let motion = |kind: &str, frames| {
        Some(Motion {
            kind: kind.into(),
            frames,
        })
    };
    for (i, pair) in Animation::EDGES.chunks_exact(2).enumerate() {
        let animation = Animation {
            enter: motion(pair[0], 6),
            exit: motion(pair[1], 6),
            repeat: motion(Animation::LOOPS[i % Animation::LOOPS.len()], 8),
        };
        edit.titles[0].style.animation = animation.clone();
        edit.clips[0].transform.animation = animation;
        edit.validate().map_err(anyhow::Error::msg)?;
        let target = i % 2 == 0;
        let video = decode(&edit, &paths, 0, 15, Target::Picture(target))?;
        let (w, h) = size(target, false);
        let stride = w * h * 3 / 2;
        assert_eq!(video.len(), 15 * stride);
        for frame in [3usize, 11] {
            let seek = decode(&edit, &paths, frame as u64, 1, Target::Picture(target))?;
            assert!(
                seek == video[frame * stride..(frame + 1) * stride],
                "seek mismatch at {frame} in {pair:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn timed_curves_isolate_frames_and_match_paused_preview() -> Result<()> {
    let dir=tempfile::tempdir()?;
    let (mut doc,paths)=fixture(dir.path(),["testsrc2=size=320x180:rate=30","color=gray:s=320x180:r=30"])?;
    let mut adjustment=producer_production_contract::editorial::Title {id:"look".into(),kind:"adjustment".into(),text:"Look".into(),start:2,duration:5,..Default::default()};
    let curve=vec![[0.,0.],[0.25,0.12],[0.75,0.88],[1.,1.]];
    let original=decode(&doc,&paths,0,9,Target::Picture(false))?;
    doc.clips[0].grade.curves.luma=curve.clone();
    let plain=decode(&doc,&paths,0,9,Target::Picture(false))?;
    assert!(original!=plain,"luma curve had no effect");
    adjustment.style.grade.curves.red=curve.clone();
    adjustment.style.grade.curves.blue=curve;
    adjustment.style.grade.curves.green=vec![[0.,0.1],[1.,0.75]];
    adjustment.style.grade.exposure=0.4;
    adjustment.style.grade.saturation=-0.2;
    adjustment.style.opacity=0.64;
    doc.titles.push(adjustment);
    doc.validate().map_err(anyhow::Error::msg)?;
    let frames=decode(&doc,&paths,0,9,Target::Picture(false))?;
    let stride=plain.len()/9;
    assert_eq!(frames.len(),plain.len());
    for i in 0..9 {
        let range=i*stride..(i+1)*stride;
        assert_eq!(frames[range.clone()]!=plain[range.clone()],(2..7).contains(&i),"wrong strength or boundary at {i}");
        let paused=decode(&doc,&paths,i as u64,1,Target::Picture(false))?;
        assert!(paused==frames[range],"seek disagrees at {i}");
    }
    doc.titles[0].style.bypass=true;
    assert!(plain==decode(&doc,&paths,0,9,Target::Picture(false))?);
    doc.titles[0].style.grade.curves.red=vec![[0.,0.],[0.8,0.2],[0.6,0.3],[1.,1.]];
    assert!(doc.validate().is_err());
    Ok(())
}

#[test]
#[ignore = "Private timeline copy, packaged helper and local media"]
fn compare_private_curve_drag_pause_and_output() -> Result<()> {
    use producer_production_contract::editorial::Title;
    let root=std::path::PathBuf::from(std::env::var_os("PRODUCER_MONITOR_FIXTURE").context("Select a copy")?);
    let (mut edit,paths,_)=storage::load_project(&root)?.context("Missing timeline")?;
    let shots=edit.clips.iter().filter(|c|edit.visible(c)).map(|c|c.start+c.duration/2).collect::<Vec<_>>();
    ensure!(shots.len()>=2,"Need a multi-shot edit");
    let mut look=Title {id:"private-curve-layer".into(),kind:"adjustment".into(),
        text:"Adjustment".into(),start:0,duration:edit.duration(),..Default::default()};
    look.style.grade.curves.luma=vec![[0.,0.],[0.25,0.18],[0.75,0.82],[1.,1.]];
    look.style.grade.curves.red=vec![[0.,0.02],[0.4,0.44],[1.,1.]];
    look.style.opacity=0.7;
    for c in &mut edit.clips {
        if c.lane>0 && edit.assets[&c.asset].video{
            c.grade.curves.blue=vec![[0.,0.03],[0.6,0.58],[1.,1.]];
        }
    }
    edit.titles.push(look);
    edit.validate().map_err(anyhow::Error::msg)?;
    let mut renderer=interactive::Renderer::default();
    for &at in &shots {
        let held=renderer.prepare(&edit,&paths,at,&||true);
        ensure!(!held.is_empty(),"No original for {at}");
        for portrait in [false,true] {
            let during=decode(&edit,&paths,at,1,Target::Held(portrait,&held))?;
            let paused=decode(&edit,&paths,at,1,Target::FullPicture(portrait))?;
            ensure!(during.len()==1920*1080*3/2 && during==paused,"Frame mismatch at {at}, portrait {portrait}");
        }
    }
    let dir=tempfile::tempdir()?;
    let path=dir.path().join("curve-test.mp4");
    decode(&edit,&paths,shots[0],12,Target::Movie(false,&path))?;
    ensure!(path.metadata()?.len()>1024,"No output");
    eprintln!("{} shot positions matched on both canvases, export {} bytes",shots.len(),path.metadata()?.len());
    Ok(())
}
