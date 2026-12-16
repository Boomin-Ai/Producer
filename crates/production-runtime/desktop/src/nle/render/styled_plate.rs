//! Geometry and text are layers in one libass event stream. The sole
//! authorable drawing inputs are validated colors and normalized bounds.
//! No user text or paths are interpreted as vector commands.
use super::{bgr, stamp, Pose, Result, Title, Write};

pub(super) fn write(
    out: &mut impl Write,
    t: &Title,
    pose: Pose,
    w: usize,
    h: usize,
    first: u64,
    after: u64,
) -> Result<()> {
    let Some(plate) = &t.style.plate else {
        return Ok(());
    };
    if plate.graph.is_some() || pose.alpha == 255 || plate.opacity == 0. {
        return Ok(());
    }
    let width = (w as f64 * plate.width).round().max(2.) as usize;
    let height = (h as f64 * plate.height).round().max(2.) as usize;
    let band = (w as f64 * 0.006).round().clamp(1., width as f64 * 0.5) as usize;
    let x = pose.x;
    let y = pose.y;
    let left = plate.left(0., &t.style.align) * w as f64;
    let sx = pose.width as f64 / 100.;
    let sy = pose.height as f64 / 100.;
    let angle = pose.angle as f64 / 100.;
    let top = y as f64 - height as f64 * sy / 200.;
    let alpha = (255. - f64::from(255 - pose.alpha) * plate.opacity).round() as u8;
    // Position the parts edge-to-edge. Overlapping two half-transparent
    // fills would cause the accent to darken during fades.
    for (offset, length, ink) in [(0, band, &plate.accent), (band, width - band, &plate.fill)] {
        let color = bgr(ink)?;
        let side = x as f64 + (left + offset as f64) * sx / 100.;
        writeln!(
            out,
            r"Dialogue: 0,{},{},Default,,0,0,0,,{{\an7\pos({side:.3},{top:.3})\org({x},{y})\fscx{sx}\fscy{sy}\frz{angle}\bord0\shad0\1c&H{color}&\alpha&H{alpha:02X}&\p1}}m 0 0 l {length} 0 {length} {height} 0 {height}",
            stamp(first),
            stamp(after)
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::super::{command, execute, ffmpeg, size, Edit, Paths, Target};
    use super::{Result, Title};
    use anyhow::ensure;
    use std::process::Command;

    #[test]
    #[ignore = "requires packaged ffmpeg via LIVE_TEST_FFMPEG"]
    fn lower_third_tracks_both_views_animation_seeks_and_export() -> Result<()> {
        let mut t = Title {
            id: "guest".into(),
            text: "Name".into(),
            start: 2,
            duration: 12,
            ..Default::default()
        };
        crate::nle::set_overlays::lower_third(&mut t);
        t.style.portrait.as_mut().unwrap().y = 0.35;
        t.style.animation.enter.as_mut().unwrap().frames = 3;
        t.style.animation.exit.as_mut().unwrap().frames = 3;
        let plate = t.style.plate.as_mut().unwrap();
        plate.fill = "#A8A8A8".into();
        plate.opacity = 1.;
        plate.accent = "#FFFFFF".into();
        t.color = "#000000".into();
        let mut e = Edit::default();
        e.titles.push(t);
        e.validate().map_err(anyhow::Error::msg)?;
        let temp = tempfile::tempdir()?;
        for portrait in [false, true] {
            let decode = |at, frames, full| -> Result<Vec<u8>> {
                let mode = if full {
                    Target::FullPicture(portrait)
                } else {
                    Target::Picture(portrait)
                };
                let video = command(&e, &Paths::new(), at, frames, mode)?.output()?;
                ensure!(
                    video.status.success(),
                    "{}",
                    String::from_utf8_lossy(&video.stderr)
                );
                Ok(video.stdout)
            };
            let (w, h) = size(portrait, false);
            let stride = w * h * 3 / 2;
            let sequence = decode(0, 15, false)?;
            assert_eq!(sequence.len(), 15 * stride);
            let frame = |n: usize| &sequence[n * stride..(n + 1) * stride];
            for n in [0, 1, 2, 13, 14] {
                assert!(
                    frame(n)[..w * h].iter().all(|p| *p < 30),
                    "unexpected ink at {n}"
                );
            }
            let view = e.titles[0].projected(portrait);
            let plate = view.style.plate.as_ref().unwrap();
            let left = plate.left(view.x, &view.style.align);
            let at = |x: f64, y: f64| {
                (y * h as f64).round() as usize * w + (x * w as f64).round() as usize
            };
            let ink = frame(6);
            let accent = ink[at(left + 0.0025, view.y)];
            let fill = ink[at(0.5, view.y)];
            ensure!(
                accent > 205 && (125..190).contains(&fill),
                "Missing stripe/band in portrait={portrait}: {accent}/{fill}"
            );
            ensure!(
                ink[at(0.5, view.y - 0.08)] < 30 && ink[at(0.5, view.y + 0.08)] < 30,
                "Outside plate"
            );
            let row = at(0., view.y);
            assert!(
                ink[row + (view.x * w as f64) as usize..row + w / 2]
                    .iter()
                    .any(|p| *p < 38),
                "No editable text over plate"
            );
            // The entry is both a quarter-screen translation and a fade.
            // Only the shaded band is on screen, not the white stripe.
            let entering = frame(4)[at(0.01, view.y)];
            let right = at(left + plate.width - 0.10, view.y);
            ensure!(entering > 65 && entering < fill && ink[at(0.01, view.y)] < 30
                && frame(4)[right] < 30 && ink[right] == fill,
                "missing entry translation/fade portrait={portrait}, entering={entering}, fill={fill}");
            assert!(frame(12)[at(0.5, view.y)] < fill, "exit fade missing");
            for n in [4usize, 6, 12] {
                ensure!(
                    frame(n) == decode(n as u64, 1, false)?,
                    "seek mismatch frame {n} portrait={portrait}"
                );
            }

            let out = temp.path().join(format!("plate-{portrait}.mp4"));
            execute(
                command(&e, &Paths::new(), 0, 15, Target::Movie(portrait, &out))?,
                &|| true,
            )?;
            let movie = Command::new(ffmpeg())
                .args(["-nostdin", "-v", "error", "-i"])
                .arg(&out)
                .args([
                    "-vf",
                    r"select=eq(n\,6)",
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
                movie.status.success(),
                "{}",
                String::from_utf8_lossy(&movie.stderr)
            );
            let preview = decode(6, 1, true)?;
            let (w, h) = size(portrait, true);
            assert_eq!(preview.len(), w * h * 3 / 2);
            assert_eq!(preview.len(), movie.stdout.len());
            let mae: usize = preview[..w * h]
                .iter()
                .zip(&movie.stdout)
                .map(|(a, b)| a.abs_diff(*b) as usize)
                .sum();
            ensure!(
                mae < w * h,
                "preview and delivery differ, portrait={portrait}"
            );
            assert!(preview[(view.y * h as f64).round() as usize * w + w / 2] > 125);
        }
        Ok(())
    }
}
