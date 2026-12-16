//! Private motion only. A contiguous row of opaque cuts doesn't need a
//! timeline-sized black frame and one overlay per camera for every frame.
//! Concatenate adjacent picture streams, keeping canonical composites local
//! to their transition/fade groups. Original and layered timelines keep
//! render::command's unrestricted graph.
use super::*;
use producer_production_contract::editorial::Clip;
use std::process::Command;

// Only sound-only controls may vary. Future animation fields and all
// non-opaque or transformed pixels default to the full compositor.
pub(super) fn plain_transform(c: &Clip) -> bool {
    let mut plain = producer_production_contract::editorial::Transform::default();
    plain.pan = c.transform.pan;
    if c.transform.keys.iter().any(|k| k.property != "gainDb") {
        return false;
    }
    plain.keys.clone_from(&c.transform.keys);
    c.transform == plain
}

fn runs<'a>(edit: &'a Edit, start: u64, intra: &Intra) -> Option<Vec<Vec<&'a Clip>>> {
    if intra.is_empty() || edit.titles.iter().any(|t| t.end() > start) {
        return None;
    }
    let mut visible = edit
        .clips
        .iter()
        .filter(|c| edit.visible(c))
        .collect::<Vec<_>>();
    if visible.is_empty() || visible.len() > 48 {
        return None;
    }
    visible.sort_unstable_by_key(|c| c.start);
    if visible.first()?.start > start
        || visible.last()?.end() != edit.duration()
        || visible
            .windows(2)
            .any(|pair| pair[0].lane != pair[1].lane || pair[0].end() != pair[1].start)
    {
        return None;
    }
    let mut groups = Vec::<Vec<&Clip>>::new();
    for c in visible {
        if c.end() + render::tail(edit, c) <= start {
            continue;
        }
        if !plain_transform(c)
            || !intra.contains(&c.asset)
            || c.transition
                .as_ref()
                .is_some_and(|t| !matches!(t.kind.as_str(), "dissolve" | "wipe" | "dip"))
        {
            return None;
        }
        if groups.is_empty() || c.transition.is_none() {
            groups.push(Vec::new());
        }
        groups.last_mut()?.push(c);
    }
    (!groups.is_empty()).then_some(groups)
}

pub(super) fn command(
    edit: &Edit,
    paths: &Paths,
    start: u64,
    intra: &Intra,
    portrait: bool,
    full: bool,
) -> Option<render::Graph> {
    let groups = runs(edit, start, intra)?;
    let fps = edit.fps;
    let frames = edit.duration().checked_sub(start)?;
    let (w, h) = render::size(portrait, full);
    let seconds = |v: u64| format!("{:.9}", v as f64 / fps as f64);
    let mut cmd = Command::new(ffmpeg());
    cmd.args([
        "-nostdin",
        "-v",
        "error",
        "-copyts",
        "-start_at_zero",
        "-filter_complex_threads",
        if full { "4" } else { "2" },
    ]);
    let mut graph = Vec::new();
    let mut index = 0;
    let mut labels = String::new();
    for (g, group) in groups.iter().enumerate() {
        let first = group.first()?;
        let begin = start.max(first.start);
        let duration = group.last()?.end() - begin;
        let overlay = group.len() > 1
            || first.video_in != 0
            || first.video_out != 0
            || first.transition.is_some();
        let mut base = format!("black{g}");
        if overlay {
            graph.push(format!(
                "color=black:s={w}x{h}:r={fps}:d={}[{base}]",
                seconds(duration)
            ));
        }
        for &clip in group {
            let file = paths.get(&clip.asset)?;
            if !file.is_absolute()
                || !file.symlink_metadata().ok()?.is_file()
                || storage::still_codec(file).is_some()
            {
                return None;
            }
            let end = clip.end() + render::tail(edit, clip);
            let clip = render::picture_clip(clip);
            let at = begin.max(clip.start);
            let local = at - clip.start;
            let from = clip.source_in + local;
            let len = end - at;
            // The source is a Producer-generated all-I file on the exact
            // sequence timebase. No original-file preroll or frame guessing.
            cmd.args([
                "-protocol_whitelist",
                "file,pipe",
                "-threads",
                "2",
                "-ss",
                &seconds(from),
                "-t",
                &seconds(len + 3),
                "-i",
            ])
            .arg(file);
            let chain = render::picture(
                &clip,
                portrait,
                w,
                h,
                fps,
                local,
                at - begin,
                len,
                from,
                None,
                None,
                false,
            );
            graph.push(format!("[{index}:V:0]{chain}[v{index}]"));
            if overlay {
                let placement = render::placement(&clip, begin, fps);
                graph.push(format!(
                    "[{base}][v{index}]overlay=eof_action=pass:repeatlast=0{placement}[o{index}]"
                ));
                base = format!("o{index}");
            } else {
                base = format!("v{index}");
            }
            index += 1;
        }
        // End padding is a guard for a short final camera sample. Never
        // let one damaged derivative move the start of a subsequent shot.
        graph.push(format!(
            "[{base}]format=yuv420p,tpad=stop_mode=clone:stop=1,trim=end_frame={duration}[cut{g}]"
        ));
        labels += &format!("[cut{g}]");
    }
    // concat usually emits a microsecond timebase. Restore the exact frame
    // index after joining streams to avoid rounding drift at every cut.
    graph.push(format!(
        "{labels}concat=n={}:v=1:a=0,settb=1/{fps},setpts=N,format=nv12[out]",
        groups.len()
    ));
    let filters = graph.join(";");
    if filters.len() > 24_000 {
        return None;
    }
    cmd.arg("-filter_complex").arg(filters).args([
        "-map",
        "[out]",
        "-an",
        "-sn",
        "-dn",
        "-frames:v",
        &frames.to_string(),
        "-threads",
        "2",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "nv12",
        "pipe:1",
    ]);
    Some(render::Graph::private(cmd))
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::{ensure, Context};
    use producer_production_contract::editorial::{Crop, Grade, Transition, TransitionAlignment};

    fn sequence() -> (Edit, Intra) {
        let mut edit = Edit::default();
        let asset = String::from("clip");
        edit.assets.insert(
            asset.clone(),
            Asset {
                id: asset.clone(),
                video: true,
                frames: 45,
                width: 640,
                height: 360,
                ..Default::default()
            },
        );
        for i in 0..3 {
            edit.clips.push(Clip {
                id: format!("cut{i}"),
                asset: asset.clone(),
                lane: 1,
                start: i * 4,
                duration: 4,
                source_in: i * 9 + 3,
                portrait: Some(Crop {
                    x: 0.25,
                    w: 0.45,
                    ..Default::default()
                }),
                grade: Grade {
                    contrast: 0.05,
                    saturation: 0.08,
                    warmth: 0.025,
                    shadows: [0.12, -0.046, -0.072],
                    ..Default::default()
                },
                ..Default::default()
            });
        }
        edit.clips[0].transform.pan = 0.2;
        producer_production_contract::editorial::put_key(
            &mut edit.clips[0].transform.keys,
            "gainDb",
            4,
            -6.,
        );
        edit.clips[2].transition = Some(Transition {
            kind: "dissolve".into(),
            frames: 3,
            ..Default::default()
        });
        (edit, Intra::from([asset]))
    }

    #[test]
    fn reject_gap_overlap_matte_unverified_source_and_stacked_video() {
        let (mut edit, intra) = sequence();
        assert_eq!(runs(&edit, 0, &intra).unwrap().len(), 2);
        assert!(runs(&edit, 0, &Intra::new()).is_none());
        edit.clips[1].start += 1;
        assert!(runs(&edit, 0, &intra).is_none());
        edit.clips[1].start -= 2;
        assert!(runs(&edit, 0, &intra).is_none());
        edit.clips[1].start += 1;
        edit.clips[1].transform.opacity = 0.9;
        assert!(runs(&edit, 0, &intra).is_none());
        edit.clips[1].transform.opacity = 1.;
        producer_production_contract::editorial::put_key(
            &mut edit.clips[0].transform.keys,
            "opacity",
            4,
            0.2,
        );
        assert!(runs(&edit, 0, &intra).is_none());
        edit.clips[0].transform.keys.clear();
        edit.clips[0].lane = 2;
        assert!(runs(&edit, 0, &intra).is_none());
    }

    #[test]
    #[ignore = "requires packaged ffmpeg via LIVE_TEST_FFMPEG"]
    fn private_motion_equals_compositor_on_every_pixel_including_transitions() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let file = temp.path().join(analysis::proxy_cache::INTRA_FILE);
        let status = Command::new(ffmpeg())
            .args([
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=640x360:rate=30:duration=1.5",
                "-c:v",
                "mpeg4",
                "-g",
                "1",
                "-bf",
                "0",
                "-q:v",
                "7",
                "-threads",
                "2",
            ])
            .arg(&file)
            .status()?;
        ensure!(status.success(), "Could not create proxy fixture");
        let (mut edit, intra) = sequence();
        let paths = Paths::from([("clip".to_owned(), file)]);
        use TransitionAlignment::*;
        for (align, start, portrait, full) in [
            (Start, 0, false, true),
            (Start, 2, true, false),
            (Center, 0, true, false),
            (Center, 7, true, true),
            (End, 5, false, false),
            (End, 8, true, false),
            (Start, 10, false, false),
        ] {
            edit.clips[2].transition.as_mut().unwrap().alignment = align;
            let frames = edit.duration() - start;
            let decoded = |mut graph: render::Graph| -> Result<Vec<u8>> {
                let result = graph.output()?;
                ensure!(
                    result.status.success(),
                    "{}",
                    String::from_utf8_lossy(&result.stderr)
                );
                let (w, h) = render::size(portrait, full);
                ensure!(
                    result.stdout.len() == w * h * 3 / 2 * frames as usize,
                    "wrong frame count, {align:?} seek {start} got {} bytes",
                    result.stdout.len()
                );
                Ok(result.stdout)
            };
            let direct = decoded(
                command(&edit, &paths, start, &intra, portrait, full).context("Not eligible")?,
            )?;
            let canonical = decoded(render::command(
                &edit,
                &paths,
                start,
                frames,
                if full {
                    Target::FullPicture(portrait)
                } else {
                    Target::Picture(portrait)
                },
            )?)?;
            if let Some(i) = direct.iter().zip(&canonical).position(|(a, b)| a != b) {
                anyhow::bail!("pixel mismatch at byte {i}, {align:?}, seek {start}, portrait {portrait}, HD {full}: {} vs {}",direct[i],canonical[i]);
            }
        }
        Ok(())
    }
}
