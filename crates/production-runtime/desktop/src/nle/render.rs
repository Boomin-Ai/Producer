//! Compile an immutable edit range to the same media graph for motion, stills,
//! and delivery. Use frame offsets throughout and convert once at the boundary.
use super::*;
use anyhow::{ensure, Context};
use producer_production_contract::editorial::{Clip, Grade, Transition};
use std::process::{Command, Stdio};
mod artwork;
mod creative;
pub(super) mod motion;
mod styled;
mod transition;

pub(super) enum Target<'a> {
    Picture(bool),
    FullPicture(bool),
    PreviewCache(bool, &'a Path),
    Held(bool, &'a Paths),
    Grading(bool, &'a Paths, &'a grade_frame::Frame),
    Audio,
    FloatMix,
    Movie(bool, &'a Path),
}
pub(super) fn size(portrait: bool, full: bool) -> (usize, usize) {
    let (w, h) = if full { (1920, 1080) } else { (960, 540) };
    if portrait {
        (h, w)
    } else {
        (w, h)
    }
}
pub(super) fn grade(g: &Grade) -> String {
    grade_at(g, &[], 0)
}
fn grade_at(
    g: &Grade,
    keys: &[producer_production_contract::editorial::Keyframe],
    source: u64,
) -> String {
    let mut s = String::new();
    if g.exposure != 0. {
        s += &format!(",exposure=exposure={:.6}", g.exposure);
    }
    if keys
        .iter()
        .any(|k| matches!(k.property.as_str(), "contrast" | "saturation"))
    {
        let frame = format!("n+{source}");
        let contrast = creative::curve(keys, "contrast", g.contrast, &frame);
        let saturation = creative::curve(keys, "saturation", g.saturation, &frame);
        s += &format!(",eq=contrast='1+({contrast})':saturation='1+({saturation})':eval=frame");
    } else if g.contrast != 0. || g.saturation != 0. {
        s += &format!(
            ",eq=contrast={:.6}:saturation={:.6}",
            1. + g.contrast,
            1. + g.saturation
        );
    }
    let mut values = Vec::new();
    for (range, colors) in [("s", g.shadows), ("m", g.midtones), ("h", g.highlights)] {
        for (i, ch) in ["r", "g", "b"].iter().enumerate() {
            let val =
                (colors[i] + [g.warmth * 0.24, -g.tint * 0.24, -g.warmth * 0.24][i]).clamp(-1., 1.);
            if val != 0. {
                values.push(format!("{ch}{range}={val:.6}"));
            }
        }
    }
    if !values.is_empty() {
        s += &format!(",colorbalance={}", values.join(":"));
    }
    s += &curves::filters(&g.curves);
    s
}
// Picture may start before the actual edit. The audio cut, source key
// times, user document and selection are unaffected by this projection.
pub(super) fn picture_clip(c: &Clip) -> std::borrow::Cow<'_, Clip> {
    let start = c.picture_start();
    if start == c.start {
        return std::borrow::Cow::Borrowed(c);
    }
    let mut projected = c.clone();
    projected.start = start;
    projected.source_in = c.picture_source(start);
    projected.duration += c.start - start;
    std::borrow::Cow::Owned(projected)
}

pub(super) fn placement(c: &Clip, start: u64, fps: u32) -> String {
    creative::placement(c, start, fps)
}

pub(super) fn picture(
    clip: &Clip,
    portrait: bool,
    w: usize,
    h: usize,
    fps: u32,
    local: u64,
    offset: u64,
    length: u64,
    source: u64,
    stage: Option<&grade_frame::Frame>,
    still_index: Option<usize>,
    program: bool,
) -> String {
    let rect = if portrait {
        clip.portrait.unwrap_or(clip.crop)
    } else {
        clip.crop
    };
    let mut filters = if stage.is_some_and(grade_frame::Frame::ready) {
        format!("setpts=PTS-STARTPTS+{local},setsar=1")
    } else {
        let framing = if clip.transform.fit {
            "decrease:force_divisible_by=2:flags=bicubic".to_owned()
        } else {
            format!("increase:flags=bicubic,crop={w}:{h}")
        };
        let clock = picture_clock(fps, program);
        format!("{clock},trim=start_pts={source}:end_pts={stop},setpts=PTS-STARTPTS+{local},crop=w='max(2,trunc(iw*{:.9}/2)*2)':h='max(2,trunc(ih*{:.9}/2)*2)':x=iw*{:.9}:y=ih*{:.9},scale={w}:{h}:force_original_aspect_ratio={framing},setsar=1",rect.w,rect.h,rect.x,rect.y,stop=source+length)
    };
    if stage.is_some_and(|f| !f.ready()) {
        filters += ",showinfo=checksum=0,split=2[ungraded][direct];[direct]null";
    }
    let grade = grade_at(&clip.grade, &clip.transform.keys, clip.source_in + local);
    let effects = creative::effects(&clip.transform.effects, None);
    // Some color filters, notably eq, accept only opaque pixel formats.
    // Carry the image matte separately until just before motion and fades.
    let matte = still_index.filter(|_| !grade.is_empty() || !effects.is_empty());
    if let Some(i) = matte {
        filters += &format!(",format=yuva420p,split=2[color{i}][matte{i}];[matte{i}]alphaextract[alpha{i}];[color{i}]format=yuv420p");
    }
    filters += &grade;
    if !effects.is_empty() {
        filters.push(',');
        filters += &effects;
    }
    if let Some(i) = matte {
        filters += &format!(",format=yuv420p[graded{i}];[graded{i}][alpha{i}]alphamerge");
    }
    filters += ",format=yuva420p";
    filters += &creative::transform(clip, local);
    let sec = |f: u64| f as f64 / fps as f64;
    if let Some(t) = clip.transition.as_ref().filter(|t| local < t.frames) {
        filters += &transition::reveal(t, local, fps);
    }
    if clip.video_in > local {
        filters += &format!(",fade=t=in:alpha=1:st=0:d={:.9}", sec(clip.video_in));
    }
    if clip.video_out > 0 {
        filters += &format!(
            ",fade=t=out:alpha=1:st={:.9}:d={:.9}",
            sec(clip.duration - clip.video_out),
            sec(clip.video_out)
        );
    }
    filters += &creative::scale(clip, local);
    filters += &format!(",setpts=PTS-STARTPTS+{offset}");
    filters
}
// Keep 48 kHz gain automation phase-locked across continuous playback,
// frame seeks and short scrub windows, including 24 and 60 fps.
pub(super) fn gain_step(fps: u32) -> u64 {
    let fps = u64::from(fps.max(1));
    if 48_000 % fps != 0 {
        return 64;
    }
    (1..=64).rev().find(|n| (48_000 / fps) % n == 0).unwrap()
}

fn sound(clip: &Clip, fps: u32, local: u64, offset: u64, length: u64) -> String {
    let at = |f: u64| f as f64 / fps as f64;
    // afade evaluates the sample PTS. Decimal seconds can truncate one
    // sample early when seeking into a fade, so use the 48 kHz timebase.
    let local_samples = (local * 48_000 + u64::from(fps)/2) / u64::from(fps);
    let mut chain=format!("aresample=48000,aformat=sample_fmts=fltp:channel_layouts=stereo,atrim=start={:.9}:duration={:.9},asetpts=PTS-STARTPTS+{local_samples}",at(clip.source_in+local),at(length));
    if clip.transform.keys.iter().any(|k| k.property == "gainDb") {
        let frame = format!("t*{fps}+{}", clip.source_in);
        let envelope = creative::curve(&clip.transform.keys, "gainDb", clip.gain_db, &frame);
        // Bound gain steps to 1.33 ms, without padding or moving a cut.
        let step = gain_step(fps);
        chain +=
            &format!(",asetnsamples=n={step}:p=0,volume=volume='pow(10,({envelope})/20)':eval=frame");
    } else {
        chain += &format!(",volume={:.5}dB", clip.gain_db);
    }
    let pan = clip.transform.pan;
    if pan != 0. {
        chain += &format!(
            ",pan=stereo|c0={:.8}*c0|c1={:.8}*c1",
            1. - pan.max(0.),
            1. + pan.min(0.)
        );
    }
    use producer_production_contract::editorial::FadeCurve;
    let curve = |shape| match shape {
        FadeCurve::Linear => "",
        FadeCurve::Smooth => ":curve=hsin",
        FadeCurve::Power => ":curve=qsin",
    };
    if clip.fade_in > local {
        chain += &format!(",afade=t=in:st=0:d={:.9}", at(clip.fade_in));
        chain += curve(clip.transform.fade_in_curve);
    }
    if clip.fade_out > 0 {
        chain += &format!(
            ",afade=t=out:st={:.9}:d={:.9}",
            at(clip.duration - clip.fade_out),
            at(clip.fade_out)
        );
        chain += curve(clip.transform.fade_out_curve);
    }
    let samples = (offset * 48000 + u64::from(fps) / 2) / u64::from(fps);
    chain += &format!(",asetpts=PTS-STARTPTS,adelay={samples}S:all=1");
    chain
}
pub(super) fn tail(e: &Edit, c: &Clip) -> u64 {
    e.outgoing_transition(c).map_or(0, Transition::after)
}
pub(super) fn audio_tail(e: &Edit, c: &Clip) -> u64 {
    e.outgoing_transition(c)
        .filter(|t| t.audio_crossfade)
        .map_or(0, Transition::after)
}

// Stay alive until the reader finishes opening its private graph files.
// User-written text never becomes an FFmpeg expression or command argument.
pub(super) struct Graph {
    pub cmd: Command,
    failure: Option<compositor::Failure>,
    _scratch: Option<tempfile::TempDir>,
}
impl Graph {
    pub(super) fn private(cmd: Command) -> Self {
        Self {
            cmd,
            failure: None,
            _scratch: None,
        }
    }
}
impl std::ops::Deref for Graph {
    type Target = Command;
    fn deref(&self) -> &Command {
        &self.cmd
    }
}
impl std::ops::DerefMut for Graph {
    fn deref_mut(&mut self) -> &mut Command {
        &mut self.cmd
    }
}

fn lines(text: &str, limit: usize) -> String {
    let mut out = String::new();
    for (i, line) in text.lines().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let mut count = 0;
        for word in line.split_whitespace() {
            let n = word.chars().count();
            if count != 0 {
                if count + 1 + n > limit {
                    out.push('\n');
                    count = 0;
                } else {
                    out.push(' ');
                    count += 1;
                }
            }
            out.push_str(word);
            count += n;
        }
    }
    out
}

// Program fragments are independent short GOPs. Older takes were remuxed
// relative to the first AAC packet, so their first picture could be at PTS 1.
// Decode from the keyframe even for a one-frame seek. Otherwise STARTPTS
// would move on every seek. Keep the normal preroll for imported media.
pub(super) fn program_fragment(file: &Path) -> bool {
    file.parent().is_some_and(|dir| {
        dir.ends_with("Editorial/Live")
            || dir
                .parent()
                .is_some_and(|p| p.ends_with("Editorial/Live/Chunks"))
    }) && file.extension().is_some_and(|ext| ext == "mp4")
        && file
            .file_stem()
            .and_then(|s| s.to_str())
            .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok())
}

pub(super) fn picture_clock(fps: u32, program: bool) -> String {
    if program {
        // Cap rounding compensation at a single frame, inside the source
        // trim. Never extend a layer past its cut or bridge a recording gap.
        format!("setpts=PTS-STARTPTS,fps={fps}:eof_action=pass,tpad=stop_mode=clone:stop=1")
    } else {
        format!("fps={fps}")
    }
}

pub(super) fn input(cmd: &mut Command, file: &Path, source: u64, fps: u32, length: u64) -> bool {
    cmd.args(["-protocol_whitelist", "file,pipe", "-threads", "2"]);
    if storage::still_input(cmd, file, fps) {
        return true;
    }
    let seconds = |v: u64| format!("{:.9}", v as f64 / fps as f64);
    let padding = if program_fragment(file) {
        source
    } else {
        source.min(u64::from(fps).div_ceil(8))
    };
    cmd.args([
        "-ss",
        &seconds(source - padding),
        "-t",
        &seconds(length + 2 + padding),
        "-i",
    ])
    .arg(file);
    false
}

pub(super) fn command(
    e: &Edit,
    paths: &Paths,
    start: u64,
    frames: u64,
    target: Target<'_>,
) -> Result<Graph> {
    let mut cmd = Command::new(ffmpeg());
    cmd.args([
        "-nostdin",
        "-v",
        "error",
        "-copyts",
        "-start_at_zero",
        "-filter_complex_threads",
        if matches!(target, Target::FullPicture(_) | Target::PreviewCache(..)) {
            "4"
        } else {
            "2"
        },
    ]);
    let video = !matches!(target, Target::Audio | Target::FloatMix);
    let audio = matches!(target, Target::Audio | Target::FloatMix | Target::Movie(..));
    let portrait = matches!(
        target,
        Target::Picture(true)
            | Target::FullPicture(true)
            | Target::PreviewCache(true, _)
            | Target::Held(true, _)
            | Target::Grading(true, _, _)
            | Target::Movie(true, _)
    );
    let (w, h) = size(portrait, !matches!(target, Target::Picture(_)));
    let fps = e.fps;
    let seconds = |v: u64| format!("{:.9}", v as f64 / fps as f64);
    let duration = seconds(frames);
    let mut graph = vec![];
    let mut sources = vec![];
    let mut base = "base".to_owned();
    if video {
        graph.push(format!("color=black:s={w}x{h}:r={fps}:d={duration}[base]"));
    }
    if audio {
        graph.push(format!(
            "anullsrc=sample_rate=48000:channel_layout=stereo:d={duration}[silent]"
        ));
        sources.push("[silent]".to_owned());
    }
    let mut clips = e
        .clips
        .iter()
        .filter(|c| c.picture_start() < start + frames && c.end() + tail(e, c) > start)
        .collect::<Vec<_>>();
    clips.sort_by_key(|c| (c.lane, c.start));
    let mut failure = None;
    let mut index = 0;
    for original in clips {
        let has_video = video && e.visible(original);
        let audio_clip = if audio {
            e.linked_audio(original)
        } else {
            std::borrow::Cow::Borrowed(original)
        };
        let picture_clip = if has_video {
            picture_clip(original)
        } else {
            std::borrow::Cow::Borrowed(audio_clip.as_ref())
        };
        let c = picture_clip.as_ref();
        let at = c.start.max(start);
        let local = at - c.start;
        let offset = at - start;
        let picture_length = (original.end() + tail(e, original))
            .min(start + frames)
            .saturating_sub(at);
        let audio_at = audio_clip.start.max(start);
        let audio_length = audio_clip
            .end()
            .min(start + frames)
            .saturating_sub(audio_at);
        let has_audio = audio && audio_length > 0 && e.audible(original);
        if !has_video && !has_audio {
            continue;
        }
        let held = match target {
            Target::Held(_, map) | Target::Grading(_, map, _) if frames == 1 => map.get(&c.id),
            _ => None,
        };
        let stage = match target {
            Target::Grading(_, _, f) if held.is_some() => Some(f),
            _ => None,
        };
        let file = held
            .or_else(|| paths.get(&c.asset))
            .context("Missing source · reimport media")?;
        ensure!(
            file.is_absolute() && file.symlink_metadata().is_ok_and(|m| m.is_file()),
            "Offline · {}",
            e.assets[&c.asset].name
        );
        // Keep source PTS through frame-rate conversion. Seek a few frames
        // early so fps can choose the previous sample at a fractional cut.
        let source = if held.is_some() {
            0
        } else {
            c.source_in + local
        };
        let still = if let Some(f) = stage.filter(|f| f.ready()) {
            f.input(&mut cmd, fps);
            false
        } else {
            input(&mut cmd, file, source, fps, picture_length)
        };
        if has_video {
            let chain = picture(
                c,
                portrait,
                w,
                h,
                fps,
                local,
                offset,
                picture_length,
                if still { 0 } else { source },
                stage,
                still.then_some(index),
                program_fragment(file),
            );
            // A still has one source sample at time zero. Repeat just that
            // sample for the requested slice. Local motion and grade clocks
            // still advance, including when seeking into a trimmed image.
            let repeat = if still {
                format!("trim=end_frame=1,pad=w='max(2,iw)':h='max(2,ih)',tpad=stop_mode=clone:stop={picture_length},")
            } else {
                String::new()
            };
            graph.push(format!("[{index}:V:0]{repeat}{chain}[v{index}]"));
            // Trim and shifted PTS already delimit the overlay. An additional
            // frame-number enable expression makes later clips disappear.
            let placement = placement(c, start, fps);
            graph.push(format!(
                "[{base}][v{index}]overlay=eof_action=pass:repeatlast=0{placement}[b{index}]"
            ));
            base = format!("b{index}");
        }
        if has_audio {
            let chain = sound(
                audio_clip.as_ref(),
                fps,
                audio_at - audio_clip.start,
                audio_at - start,
                audio_length,
            );
            graph.push(format!("[{index}:a:0]{chain}[a{index}]"));
            sources.push(format!("[a{index}]"));
        }
        index += 1;
    }
    if audio {
        graph.push(format!(
            "{}amix=inputs={}:duration=first:dropout_transition=0:normalize=0[mix]",
            sources.join(""),
            sources.len()
        ));
    }
    let mut scratch = None;
    if video {
        // Timed adjustment layers affect the picture, leaving text legible.
        for (idx, t) in
            e.titles.iter().enumerate().filter(|(_, t)| {
                t.kind == "adjustment" && t.start < start + frames && t.end() > start
            })
        {
            let first = t.start.saturating_sub(start);
            let last = (t.end() - start).min(frames) - 1;
            let style = &t.style;
            if style.bypass || style.opacity == 0. {
                continue;
            }
            let mut chain = grade(&style.grade);
            let effects = creative::effects(&style.effects, None);
            if !effects.is_empty() {
                chain.push(',');
                chain.push_str(&effects);
            }
            if chain.is_empty() {
                continue;
            }
            // Preserve PTS on the processed branch. Even a disabled RGB filter
            // converts the whole stream, so rejoin only the trimmed range.
            let alpha = (style.opacity * 255.).round() as u8;
            graph.push(format!("[{base}]split[clean{idx}][layer{idx}];[layer{idx}]trim=start_frame={first}:end_frame={}{},format=yuv420p,format=yuva420p,lut=a={alpha}[look{idx}];[clean{idx}][look{idx}]overlay=eof_action=pass:repeatlast=0[adjust{idx}]", last + 1, chain));
            base = format!("adjust{idx}");
        }
        failure = compositor::attach(e,paths,start,frames,w as u32,h as u32,&mut cmd,&mut graph,&mut index,&mut base)?;
        let interactive = matches!(target, Target::Picture(_) | Target::FullPicture(_) | Target::Held(..) | Target::Grading(..));
        let scenes = super::motion::prepare(e, portrait, start, frames, interactive)?;
        for (idx, t) in
            e.titles.iter().enumerate().filter(|(_, t)| {
                t.kind != "adjustment" && !compositor::composition(t) && t.start < start + frames && t.end() > start
            })
        {
            if scratch.is_none() {
                scratch = Some(tempfile::tempdir()?);
            }
            let dir = scratch.as_ref().unwrap().path();
            let view = t.projected(portrait);
            let t = view.as_ref();
            if let Some(tiles) = scenes.get(&idx) {
                let first = t.start.saturating_sub(start);
                let local = start.saturating_sub(t.start);
                let count = (t.end().min(start + frames) - t.start) - local;
                let local = local + t.style.motion.as_ref().filter(|m| m.design == "web")
                    .map_or(0, |m| m.offset as u64);
                cmd.args([
                    "-protocol_whitelist",
                    "file",
                    "-threads",
                    "1",
                    "-f",
                    "image2",
                    "-framerate",
                    &fps.to_string(),
                    "-start_number",
                    &local.to_string(),
                    "-start_number_range",
                    "1",
                    "-i",
                ])
                .arg(tiles.join("%06d.png"));
                let (mut sw, mut sh, mut placement, mut alpha) = (w, h, String::new(), String::new());
                if t.style.motion.as_ref().is_some_and(|m| m.design == "web") {
                    let (x, y, cw, ch) = super::motion::web_bounds(tiles, portrait)
                        .ok_or_else(|| anyhow::anyhow!("Invalid web layer bounds"))?;
                    let (fw, fh) = size(portrait, true);
                    let sx = w as f64 / fw as f64 * t.size * 10.;
                    let sy = h as f64 / fh as f64 * t.size * 10.;
                    sw = (cw as f64 * sx * 0.5).round().max(1.) as usize * 2;
                    sh = (ch as f64 * sy * 0.5).round().max(1.) as usize * 2;
                    let left = (t.x * w as f64 + (x as f64 - fw as f64 * 0.5) * sx).round();
                    let top = (t.y * h as f64 + (y as f64 - fh as f64 * 0.5) * sy).round();
                    placement = format!("x={left}:y={top}:");
                    if t.style.opacity < 1. {
                        alpha = format!(",format=rgba,colorchannelmixer=aa={}", t.style.opacity);
                    }
                }
                graph.push(format!(
                    "[{index}:v]trim=end_frame={count},scale={sw}:{sh}:flags=lanczos{alpha},format=yuva420p,settb=1/{fps},setpts=N+{first}[canvas{idx}];[{base}][canvas{idx}]overlay={placement}eof_action=pass:repeatlast=0[title{idx}]"
                ));
                index += 1;
                base = format!("title{idx}");
                continue;
            }
            artwork::Canvas {
                cmd: &mut cmd,
                graph: &mut graph,
                base: &mut base,
                input: &mut index,
                dir,
                size: (w, h),
                start,
                frames,
                fps,
            }
            .draw(idx, t)?;
            let filter = if t.style.words.is_empty()
                && t.style.animation.is_empty()
                && t.style.plate.is_none()
            {
                let text = creative::title_filter(t, dir, idx, w, h, start)?;
                let first = t.start.saturating_sub(start);
                let last = (t.end() - start).min(frames) - 1;
                format!("{text}:enable='between(n,{first},{last})'")
            } else {
                styled::filter(t, dir, idx, w, h, start, frames, fps)?
            };
            graph.push(format!("[{base}]{filter}[title{idx}]"));
            base = format!("title{idx}");
        }
    }
    let compiled = graph.join(";");
    if compiled.len() > 24_000 || scratch.is_some() {
        if scratch.is_none() {
            scratch = Some(tempfile::tempdir()?);
        }
        let dir = scratch.as_ref().unwrap().path();
        std::fs::write(dir.join("graph.txt"), compiled)?;
        cmd.current_dir(dir)
            .args(["-filter_complex_script", "graph.txt"]);
    } else {
        cmd.arg("-filter_complex").arg(compiled);
    }
    if let Target::Grading(_, _, f) = target {
        if !f.ready() {
            cmd.args(["-hide_banner", "-nostats", "-v", "info"]);
            f.capture(&mut cmd);
        }
    }
    if video {
        cmd.arg("-map").arg(format!("[{base}]"));
    }
    if audio {
        cmd.args(["-map", "[mix]"]);
    }
    cmd.args(["-t", &duration, "-threads", "2"]);
    match target {
        Target::Picture(_) | Target::FullPicture(_) | Target::Held(..) | Target::Grading(..) => {
            cmd.args(["-an", "-f", "rawvideo", "-pix_fmt", "nv12", "pipe:1"]);
        }
        Target::FloatMix => {
            cmd.args(["-vn", "-ac", "2", "-ar", "48000", "-f", "f32le", "pipe:1"]);
        }
        Target::Audio => {
            cmd.args(["-vn", "-ac", "2", "-ar", "48000", "-f", "s16le", "pipe:1"]);
        }
        Target::PreviewCache(_, file) => {
            ensure!(
                file.is_absolute(),
                "Use an absolute path for the private preview cache"
            );
            cmd.args([
                "-an", "-c:v", "libx264", "-preset", "veryfast", "-tune", "fastdecode",
                "-g", "1", "-bf", "0", "-crf", "16", "-pix_fmt", "yuv420p",
                "-maxrate", "76M", "-bufsize", "8M",
                "-threads", "3",
                "-f", "mp4", "-n",
            ])
            .arg(file);
        }
        Target::Movie(_, file) => {
            cmd.args([
                "-c:v",
                "libx264",
                "-preset",
                "veryfast",
                "-crf",
                "17",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-b:a",
                "192k",
                "-ar",
                "48000",
                "-movflags",
                "+faststart",
                "-n",
            ])
            .arg(file);
        }
    }
    Ok(Graph {
        cmd,
        failure,
        _scratch: scratch,
    })
}

pub(super) fn execute(mut cmd: Graph, active: &impl Fn() -> bool) -> Result<()> {
    let log = tempfile::tempfile()?;
    let mut child = cmd
        .stdout(Stdio::null())
        .stderr(Stdio::from(log.try_clone()?))
        .spawn()?;
    loop {
        if !active() {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!("Edit changed · render canceled");
        }
        if let Some(exit) = child.try_wait()? {
            if let Some(message) = cmd.failure.as_ref().and_then(|f| f.lock().ok()?.take()) { anyhow::bail!("Motion render failed · {message}"); }
            if !exit.success() {
                use std::io::{Read, Seek};
                let mut log = log;
                log.rewind()?;
                let mut s = String::new();
                let _ = log.take(600).read_to_string(&mut s);
                anyhow::bail!("Timeline render failed · {}", s.trim());
            }
            return Ok(());
        }
        thread::sleep(Duration::from_millis(30));
    }
}
pub(super) fn pair(
    e: &Edit,
    paths: &Paths,
    dest: &Path,
    active: impl Fn() -> bool,
) -> Result<[PathBuf; 2]> {
    e.validate().map_err(anyhow::Error::msg)?;
    ensure!(e.duration() > 0, "Empty timeline");
    let stage = tempfile::tempdir_in(dest.parent().context("Choose an export folder")?)?;
    let names = ["Landscape.mp4", "Portrait.mp4"];
    for (index, name) in names.iter().enumerate() {
        let path = stage.path().join(name);
        execute(
            command(e, paths, 0, e.duration(), Target::Movie(index == 1, &path))?,
            &active,
        )?;
        ensure!(path.metadata()?.len() > 0, "Empty export");
    }
    ensure!(!dest.exists(), "Export folder already exists");
    std::fs::rename(stage.path(), dest)?;
    Ok(names.map(|n| dest.join(n)))
}

#[cfg(test)]
#[path = "render_tests.rs"]
mod regression;

#[test]
#[ignore = "requires packaged ffmpeg via LIVE_TEST_FFMPEG"]
fn title_is_literal_bounded_and_visible_in_both_orientations() -> Result<()> {
    use producer_production_contract::editorial::Title;
    let mut e = Edit::default();
    e.titles.push(Title {
        id: "literal".into(),
        start: 1,
        duration: 2,
        text: "What's next? [100%]: %{n}, ;\\ ".into(),
        ..Default::default()
    });
    e.validate().map_err(anyhow::Error::msg)?;
    for portrait in [true, false] {
        let out = command(&e, &Paths::new(), 0, 4, Target::Picture(portrait))?.output()?;
        ensure!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let (w, h) = size(portrait, false);
        let stride = w * h * 3 / 2;
        assert_eq!(out.stdout.len(), stride * 4);
        for (i, f) in out.stdout.chunks_exact(stride).enumerate() {
            assert_eq!(f[..w * h].iter().any(|p| *p > 180), i == 1 || i == 2);
        }
        let seek = command(&e, &Paths::new(), 2, 1, Target::Picture(portrait))?.output()?;
        assert_eq!(
            seek.stdout.as_slice() == &out.stdout[2 * stride..3 * stride],
            true
        );
    }
    Ok(())
}
