//! Libass shapes an entire line once so individual word emphasis preserves
//! kerning. Only validated style attributes become override tags. The text
//! and the subtitle script stay in the helper's private scratch directory.
use super::*;
use producer_production_contract::editorial::Title;
use std::io::Write;
#[path = "styled_plate.rs"]
mod plate;

fn bgr(color: &str) -> Result<String> {
    let hex = color.strip_prefix('#').unwrap_or_default();
    ensure!(
        hex.len() == 6 && hex.bytes().all(|v| v.is_ascii_hexdigit()),
        "Invalid title color"
    );
    Ok(format!("{}{}{}", &hex[4..], &hex[2..4], &hex[..2]))
}

fn runs(t: &Title) -> Result<String> {
    let mut result = String::new();
    let mut index = 0;
    for (line_no, line) in t.text.lines().enumerate() {
        if line_no > 0 {
            result.push_str(r"\N");
        }
        for (column, word) in line.split_whitespace().enumerate() {
            if column > 0 {
                result.push(' ');
            }
            let attrs = t.style.words.iter().find(|w| w.index == index);
            let bold = attrs
                .and_then(|a| a.bold)
                .unwrap_or(matches!(t.style.font.as_str(), "bold" | "mono"));
            let italic = attrs
                .and_then(|a| a.italic)
                .unwrap_or(t.style.font == "italic");
            let underline = attrs.is_some_and(|a| a.underline);
            let color = bgr(attrs.and_then(|a| a.color.as_deref()).unwrap_or(&t.color))?;
            result += &format!(
                r"{{\1c&H{color}&\b{}\i{}\u{}}}",
                u8::from(bold),
                u8::from(italic),
                u8::from(underline)
            );
            // Full-width punctuation blocks ASS control sequences inside
            // display words, including braces and hard/soft break escapes.
            let text = word
                .replace('\\', "＼")
                .replace('{', "｛")
                .replace('}', "｝");
            if t.style.uppercase {
                result += &text.to_uppercase();
            } else {
                result += &text;
            }
            index += 1;
        }
    }
    Ok(result)
}

// Give each edit frame exactly two ASS centiseconds. Put switches halfway
// between frames so edits up to 120 fps are unambiguous even after a seek.
fn stamp(frame: u64) -> String {
    let cs = (2 * frame).saturating_sub(1);
    format!(
        "{}:{:02}:{:02}.{:02}",
        cs / 360000,
        (cs / 6000) % 60,
        (cs / 100) % 60,
        cs % 100
    )
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct Pose {
    x: i64,
    y: i64,
    size: usize,
    alpha: u8,
    width: i32,
    height: i32,
    angle: i32,
}
impl Pose {
    fn at(t: &Title, motion: &super::motion::Plan, local: u64, w: usize, h: usize) -> Self {
        let opacity = t.sample("opacity", local) * (1. + motion.opacity.value(local)).clamp(0., 1.);
        Self {
            x: ((t.sample("x", local) + motion.x.value(local)) * w as f64).round() as i64,
            y: ((t.sample("y", local) + motion.y.value(local)) * h as f64).round() as i64,
            size: (t.sample("size", local) * h as f64 * 1.12).round().max(8.) as usize,
            alpha: ((1. - opacity) * 255.).round() as u8,
            width: ((1. + motion.width.value(local)) * 10000.).round().max(1.) as i32,
            height: ((1. + motion.height.value(local)) * 10000.).round().max(1.) as i32,
            // libass measures positive rotation counterclockwise.
            angle: (-motion.angle.value(local) * 100.).round() as i32,
        }
    }
}

pub(super) fn filter(
    t: &Title,
    dir: &Path,
    idx: usize,
    w: usize,
    h: usize,
    start: u64,
    frames: u64,
    fps: u32,
) -> Result<String> {
    let file = format!("words{idx}.ass");
    let mut out = std::io::BufWriter::new(std::fs::File::create(dir.join(&file))?);
    let font = match t.style.font.as_str() {
        "serif" => "Times New Roman",
        "mono" => "Courier New",
        _ => "Arial",
    };
    let box_color = if t.background {
        bgr(&t.style.background_color)?
    } else {
        "000000".into()
    };
    let border = if t.background { 3 } else { 1 };
    let outline = if t.background {
        h / 85
    } else if t.style.stroke {
        (h / 480).max(1)
    } else {
        0
    };
    let shadow = if t.style.shadow { (h / 360).max(1) } else { 0 };
    let align = match t.style.align.as_str() {
        "left" => 4,
        "right" => 6,
        _ => 5,
    };
    writeln!(out,"[Script Info]\nScriptType: v4.00+\nPlayResX: {w}\nPlayResY: {h}\nScaledBorderAndShadow: yes\nWrapStyle: 0\n[V4+ Styles]")?;
    writeln!(out,"Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding")?;
    writeln!(out,"Style: Default,{font},32,&H00FFFFFF,&H00FFFFFF,&H00{box_color},&H80000000,0,0,0,0,100,100,0,0,{border},{outline},{shadow},{align},0,0,0,1")?;
    writeln!(
        out,
        "[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text"
    )?;
    let text = runs(t)?;
    let mut first = t.start.saturating_sub(start);
    let end = (t.end() - start).min(frames);
    let a = &t.style.animation;
    let plan = super::motion::Plan::new(a, t.duration);
    let (enter, exit) = a.edge_frames(t.duration);
    let steady_from = t
        .style
        .keys
        .iter()
        .map(|k| k.at)
        .max()
        .unwrap_or(0)
        .max(enter);
    let steady_until = t.duration - exit;
    // Long titles usually move only at the ends. Emit a single event for
    // the steady interval rather than sampling every intervening frame.
    let next = |frame: u64| {
        let local = start + frame - t.start;
        if a.repeat.is_none() && (steady_from..steady_until).contains(&local) {
            (t.start + steady_until - start).min(end)
        } else {
            frame + 1
        }
    };
    while first < end {
        let pose = Pose::at(t, &plan, start + first - t.start, w, h);
        let mut after = next(first);
        while after < end && Pose::at(t, &plan, start + after - t.start, w, h) == pose {
            after = next(after);
        }
        let Pose {
            x,
            y,
            size,
            alpha,
            width,
            height,
            angle,
        } = pose;
        let zoom_x = width as f64 / 100.;
        let zoom_y = height as f64 / 100.;
        let rotation = angle as f64 / 100.;
        let box_alpha = if t.background {
            ((alpha as f32) * 0.72 + 255. * 0.28).round() as u8
        } else {
            alpha
        };
        plate::write(&mut out, t, pose, w, h, first, after)?;
        writeln!(
            out,
            r"Dialogue: 1,{},{},Default,,0,0,0,,{{\pos({x},{y})\fs{size}\fscx{zoom_x}\fscy{zoom_y}\frz{rotation}\alpha&H{alpha:02X}&\3a&H{box_alpha:02X}&}}{text}",
            stamp(first),
            stamp(after)
        )?;
        first = after;
    }
    out.flush()?;
    Ok(format!(
        "settb=1/50,setpts=N,ass=filename={file},settb=1/{fps},setpts=N"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn style_tokens_cannot_open_markup() {
        let title = Title {
            text: r"Hi {\p1}\N styled".into(),
            ..Default::default()
        };
        let run = runs(&title).unwrap();
        assert!(!run.contains(r"\p1"));
        assert!(!run.contains(r"\N"));
        assert_eq!(bgr("#1234AB").unwrap(), "AB3412");
        assert!(bgr("#bad").is_err());
    }
}
