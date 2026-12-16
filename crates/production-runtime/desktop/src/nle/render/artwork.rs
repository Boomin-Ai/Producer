//! Place a graph texture immediately below its editable typography. The child
//! process only receives our scratch file. No paths or formulas from the edit
//! become filter syntax. A range starting mid-title samples its original time.
use super::*;
use producer_production_contract::editorial::Title;

pub(super) struct Canvas<'a> {
    pub cmd: &'a mut Command,
    pub graph: &'a mut Vec<String>,
    pub base: &'a mut String,
    pub input: &'a mut usize,
    pub dir: &'a Path,
    pub size: (usize, usize),
    pub start: u64,
    pub frames: u64,
    pub fps: u32,
}

impl Canvas<'_> {
    fn source(&mut self, label: &str, rgba: &image::RgbaImage) -> Result<usize> {
        let (pw, ph) = rgba.dimensions();
        let path = self.dir.join(format!("{label}.rgba"));
        std::fs::write(&path, rgba.as_raw())?;
        let fps = self.fps;
        self.cmd
            .args([
                "-protocol_whitelist",
                "file",
                "-threads",
                "1",
                "-f",
                "rawvideo",
                "-pixel_format",
                "rgba",
                "-video_size",
                &format!("{pw}x{ph}"),
                "-framerate",
                &fps.to_string(),
                "-i",
            ])
            .arg(path);
        let input = *self.input;
        *self.input += 1;
        Ok(input)
    }

    pub fn draw(&mut self, idx: usize, t: &Title) -> Result<()> {
        let Some(plate) = t
            .style
            .plate
            .as_ref()
            .filter(|p| p.graph.is_some() && p.opacity > 0.)
        else {
            return Ok(());
        };
        let (w, h) = self.size;
        let pw = ((w as f64 * plate.width * 0.5).round() as u32).max(1) * 2;
        let ph = ((h as f64 * plate.height * 0.5).round() as u32).max(1) * 2;
        let rgba = crate::render_graph::overlay::raster(plate, pw, ph)?;
        let fps = self.fps;
        let input = self.source(&format!("art{idx}"), &rgba)?;
        let first = t.start.saturating_sub(self.start);
        let local = self.start.saturating_sub(t.start);
        let count = (t.end() - self.start).min(self.frames) - first;
        let plan = motion::Plan::new(&t.style.animation, t.duration);
        let mut fx = format!(
            "[{input}:v]loop=loop=-1:size=1:start=0,trim=end_frame={count},settb=1/{fps},setpts=N"
        );
        if let Some(dial) = crate::render_graph::overlay::dial(plate, ph)? {
            let point = self.source(&format!("dial{idx}"), &dial.point)?;
            let angle = if plate.graph.as_ref().unwrap().still {
                "-PI/4".to_owned()
            } else {
                format!(
                    "(-PI/4+2*PI*(round(t*{fps})+{local})/({fps}*{}))",
                    dial.seconds
                )
            };
            // The dial is relative to the texture. Rotate or scale the whole
            // group only after placing the point at the requested local time.
            self.graph.push(format!("{fx}[face{idx}]"));
            fx=format!("[face{idx}][{point}:v]overlay=format=rgb:repeatlast=1:x='W-min(W,H)*0.61+min(W,H)*{}*cos({angle})-w/2':y='H*(0.5+{}*sin({angle}))-h/2',format=rgba",dial.radius,dial.radius);
        }
        // Compute alpha once per frame on the fixed RGBA source. Evaluating
        // opacity per pixel would repeat the entire keyframe curve millions
        // of times, and resizing must not reset the animation clock.
        if t.style.keys.iter().any(|k| k.property == "opacity") || plan.opacity.active() {
            let at = format!("round(T*{fps})+{local}");
            let opacity = creative::curve(&t.style.keys, "opacity", t.style.opacity, &at);
            let fade = plan.opacity.expression(&at);
            let alpha = format!("{}*{opacity}*clip(1+{fade},0,1)", plate.opacity);
            std::fs::write(
                self.dir.join(format!("alpha{idx}.txt")),
                format!("0 [expr] colorchannelmixer@art{idx} aa '{alpha}';"),
            )?;
            fx += &format!(",sendcmd=f=alpha{idx}.txt,colorchannelmixer@art{idx}=aa=1");
        } else if plate.opacity * t.style.opacity < 1. {
            fx += &format!(",colorchannelmixer=aa={}", plate.opacity * t.style.opacity);
        }
        fx += ",format=yuva444p";
        let frame = format!("n+{local}");
        let global = format!("round(t*{fps})+{local}-{first}");
        let radians = |at: &str| format!("({}*PI/180)", plan.angle.expression(at));
        let scaled = |at: &str| format!("(1+{})", plan.width.expression(at));
        if plan.resizes() {
            fx+=&format!(",scale=w='max(2,round(iw*{}/2)*2)':h='max(2,round(ih*(1+{})/2)*2)':eval=frame:flags=bicubic,setsar=1",scaled(&frame),plan.height.expression(&frame));
        }
        if plan.angle.active() {
            fx += &format!(
                ",rotate=a='{}':ow='ceil(hypot(iw,ih)/2)*2':oh=ow:fillcolor=black@0",
                radians(&frame)
            );
        }
        fx += &format!(",settb=1/{fps},setpts=N+{first}[art{idx}]");
        self.graph.push(fx);

        // Rotation and scaling share the text anchor, even for a left- or
        // right-aligned plate with a large inset.
        let axis = |key, base, delta: String| {
            format!(
                "({}+{delta})",
                creative::curve(&t.style.keys, key, base, &global)
            )
        };
        let x = axis("x", t.x, plan.x.expression(&global));
        let y = axis("y", t.y, plan.y.expression(&global));
        let offset = plate.left(0., &t.style.align) * w as f64 + pw as f64 * 0.5;
        let r = radians(&global);
        let dx = format!("({offset}*{})", scaled(&global));
        self.graph.push(format!("[{}][art{idx}]overlay=x='main_w*{x}+{dx}*cos({r})-overlay_w/2':y='main_h*{y}+{dx}*sin({r})-overlay_h/2':eof_action=pass:repeatlast=0[design{idx}]",self.base));
        *self.base = format!("design{idx}");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(name: &str, text: &str) -> Title {
        let mut t = Title {
            id: "test-art".into(),
            start: 2,
            duration: 22,
            ..Default::default()
        };
        crate::nle::set_overlays::artwork(&mut t, name);
        t.text = text.into();

        t
    }

    #[test]
    #[ignore = "requires the bundled ffmpeg via LIVE_TEST_FFMPEG"]
    fn artwork_motion_seek_export() -> Result<()> {
        let mut e = Edit::default();
        e.titles.push(sample("Aerie", "Alpine Pass"));
        e.validate().map_err(anyhow::Error::msg)?;
        let temp = tempfile::tempdir()?;
        for portrait in [false, true] {
            let decode = |at, frames, full| -> Result<Vec<u8>> {
                let mode = if full {
                    Target::FullPicture(portrait)
                } else {
                    Target::Picture(portrait)
                };
                let output = command(&e, &Paths::new(), at, frames, mode)?.output()?;
                ensure!(
                    output.status.success(),
                    "{}",
                    String::from_utf8_lossy(&output.stderr)
                );
                Ok(output.stdout)
            };
            let (w, h) = size(portrait, false);
            let stride = w * h * 3 / 2;
            let sequence = decode(0, 26, false)?;
            ensure!(sequence.len() == 26 * stride);
            let frame = |n: usize| &sequence[n * stride..(n + 1) * stride];
            let ink = |n| frame(n)[..w * h].iter().filter(|&&v| v > 28).count();
            for n in [0, 1, 24, 25] {
                ensure!(ink(n) == 0, "ink outside range {n}")
            }
            ensure!(ink(13) > w * h / 30, "missing artwork");
            for n in [9usize, 13, 21] {
                ensure!(
                    frame(n) == decode(n as u64, 1, false)?,
                    "seek diverged at {n} portrait={portrait}"
                );
                ensure!(ink(n) > 0 && ink(n) <= ink(13), "bad fade at {n}");
            }
            let out = temp.path().join(format!("art-{portrait}.mp4"));
            execute(
                command(&e, &Paths::new(), 0, 26, Target::Movie(portrait, &out))?,
                &|| true,
            )?;
            let movie = Command::new(ffmpeg())
                .args(["-nostdin", "-v", "error", "-i"])
                .arg(&out)
                .args([
                    "-vf",
                    r"select=eq(n\,13)",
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
            let preview = decode(13, 1, true)?;
            ensure!(movie.status.success() && movie.stdout.len() == preview.len());
            let (w, h) = size(portrait, true);
            let band = (h * 70 / 100 * w)..(h * 90 / 100 * w);
            let err = preview[band.clone()]
                .iter()
                .zip(&movie.stdout[band.clone()])
                .map(|(x, y)| x.abs_diff(*y) as usize)
                .sum::<usize>();
            ensure!(err < 3 * band.len(), "encoded artwork diverged");
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires the bundled ffmpeg via LIVE_TEST_FFMPEG"]
    fn artwork_rotation_and_scale_seek() -> Result<()> {
        for kind in ["spin", "pop", "flip", "swing", "squash"] {
            let mut e = Edit::default();
            let mut t = sample("Orbit", "Mission control");
            t.style.animation.enter.as_mut().unwrap().kind = kind.into();
            t.x = 0.4;
            t.y = 0.5;
            e.titles.push(t);
            e.validate().map_err(anyhow::Error::msg)?;
            let decode = |at, n| -> Result<Vec<u8>> {
                let o = command(&e, &Paths::new(), at, n, Target::Picture(false))?.output()?;
                ensure!(
                    o.status.success(),
                    "{}: {}",
                    kind,
                    String::from_utf8_lossy(&o.stderr)
                );
                Ok(o.stdout)
            };
            let seq = decode(0, 15)?;
            let (w, h) = size(false, false);
            let stride = w * h * 3 / 2;
            ensure!(seq.len() == 15 * stride, "{kind}: incorrect frame count");
            for n in [6usize, 9, 13] {
                let seek = decode(n as u64, 1)?;
                let frame = &seq[n * stride..(n + 1) * stride];
                ensure!(
                    frame == seek,
                    "{kind} mismatch at {n}, {} samples differ, brightest {} vs {}",
                    frame.iter().zip(&seek).filter(|(x, y)| x != y).count(),
                    frame.iter().max().unwrap(),
                    seek.iter().max().unwrap()
                );
            }
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires the bundled ffmpeg via LIVE_TEST_FFMPEG"]
    fn artwork_independent_dial_uses_local_time_and_can_freeze() -> Result<()> {
        let mut e = Edit::default();
        let mut orbit = sample("Orbit", "Mission control");
        orbit.duration = 90;
        let mut chapter = sample("Chapter", "On the road");
        chapter.duration = 90;
        e.titles = vec![chapter, orbit];
        let frame = |e: &Edit, n| -> Result<Vec<u8>> {
            let o = command(e, &Paths::new(), n, 1, Target::Picture(false))?.output()?;
            ensure!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
            Ok(o.stdout)
        };
        let a = frame(&e, 17)?;
        let b = frame(&e, 52)?;
        let changed = a.iter().zip(&b).filter(|(x, y)| x != y).count();
        ensure!(
            (12..1500).contains(&changed),
            "expected just the moving point, got {changed} samples"
        );
        e.titles[1]
            .style
            .plate
            .as_mut()
            .unwrap()
            .graph
            .as_mut()
            .unwrap()
            .still = true;
        ensure!(frame(&e, 17)? == frame(&e, 52)?, "dial did not freeze");
        Ok(())
    }

    /// Composite a detached copy on the normal movie path. Camera proxy
    /// files are picture-only. Never change or autosave the loaded session.
    #[test]
    #[ignore = "requires the detached six-shot fixture and a fresh private output directory"]
    fn artwork_six_shot_reel() -> Result<()> {
        let root = std::env::var("PRODUCER_MONITOR_FIXTURE")?;
        let dir = std::env::var("PRODUCER_ART_REEL")?;
        let dir = Path::new(&dir);
        ensure!(dir.is_absolute() && dir.symlink_metadata()?.is_dir());
        let (mut edit, paths) =
            crate::nle::storage::load(Path::new(&root))?.context("missing fixture")?;
        ensure!(edit.clips.len() == 6 && edit.titles.is_empty());
        let designs = [
            ("Chapter", "ON THE ROAD"),
            ("Orbit", "Riding shotgun"),
            ("Meridian", "Behind the wheel"),
            ("Beacon", "PIT STOP"),
            ("Aerie", "Open road"),
            ("Chapter", "LAST LIGHT"),
        ];
        for (index, (c, (name, text))) in edit.clips.iter_mut().zip(designs).enumerate() {
            c.muted = true;
            let mut t = sample(name, text);
            t.id = format!("overlay-{index}");
            t.start = c.start;
            t.duration = c.duration;
            edit.titles.push(t);
        }
        edit.validate().map_err(anyhow::Error::msg)?;
        for portrait in [false, true] {
            let file = dir.join(if portrait {
                "On the road - portrait.mp4"
            } else {
                "On the road - landscape.mp4"
            });
            let output = command(
                &edit,
                &paths,
                0,
                edit.duration(),
                Target::Movie(portrait, &file),
            )?
            .output()?;
            ensure!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            let probe = Command::new(ffmpeg())
                .args(["-nostdin", "-v", "error", "-i"])
                .arg(&file)
                .args([
                    "-an",
                    "-vf",
                    "scale=32:18",
                    "-pix_fmt",
                    "gray",
                    "-f",
                    "rawvideo",
                    "pipe:1",
                ])
                .output()?;
            ensure!(
                probe.status.success() && probe.stdout.len() == edit.duration() as usize * 32 * 18,
                "missing frames"
            );
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires a detached road edit, bundled ffmpeg and output directory"]
    fn artwork_on_road() -> Result<()> {
        let path = std::env::var("PRODUCER_MONITOR_FIXTURE")?;
        let dir = std::env::var("PRODUCER_INSPECTOR_TEST_PNG_DIR")?;
        let (edit, paths) =
            crate::nle::storage::load(Path::new(&path))?.context("missing fixture")?;
        for (name, text, index) in [
            ("Aerie", "Alpine Pass", 3),
            ("Meridian", "On the road", 2),
            ("Orbit", "Mission control", 1),
            ("Beacon", "FIELD CAM", 0),
            ("Chapter", "ON THE ROAD", 4),
        ] {
            let mut e = edit.clone();
            let at = e.clips[index].start + e.clips[index].duration / 2;
            let mut t = sample(name, text);
            t.start = at.saturating_sub(13);
            e.titles = vec![t];
            e.validate().map_err(anyhow::Error::msg)?;
            for portrait in [false, true] {
                let out = Path::new(&dir).join(format!("graph-{name}-{portrait}.png"));
                let (w, h) = size(portrait, true);
                let frame = command(&e, &paths, at, 1, Target::FullPicture(portrait))?.output()?;
                ensure!(
                    frame.status.success() && frame.stdout.len() == w * h * 3 / 2,
                    "{}",
                    String::from_utf8_lossy(&frame.stderr)
                );
                let mut save = Command::new(ffmpeg())
                    .args([
                        "-nostdin",
                        "-v",
                        "error",
                        "-y",
                        "-f",
                        "rawvideo",
                        "-pix_fmt",
                        "nv12",
                        "-video_size",
                        &format!("{w}x{h}"),
                        "-i",
                        "pipe:0",
                        "-frames:v",
                        "1",
                        "-vf",
                        "scale=iw/2:ih/2",
                    ])
                    .arg(out)
                    .stdin(Stdio::piped())
                    .spawn()?;
                std::io::Write::write_all(&mut save.stdin.take().unwrap(), &frame.stdout)?;
                ensure!(save.wait()?.success());
            }
        }
        Ok(())
    }
}
