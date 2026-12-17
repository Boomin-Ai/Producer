//! Generate a bounded, allow-listed filter graph. Model and user strings are
//! never pasted into expressions (display text is read from a private file).
use super::*;
use producer_production_contract::editorial::{Effect, Keyframe, TextStyle};

/// A sum of clamped intervals avoids unbounded nested expressions. The frame
/// argument MUST be the source frame on clips and local frame on titles.
/// Keep in lockstep with editorial::Transform::sample.
pub(super) fn curve(keys: &[Keyframe], property: &str, fallback: f64, frame: &str) -> String {
    let mut keys = keys
        .iter()
        .filter(|k| k.property == property)
        .collect::<Vec<_>>();
    keys.sort_by_key(|k| k.at);
    let Some(first) = keys.first() else {
        return format!("{fallback:.9}");
    };
    let mut result = format!("{:.9}", first.value);
    for pair in keys.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let t = format!("clip((({frame})-{})/{},0,1)", a.at, b.at - a.at);
        let interpolation = match a.easing.as_str() {
            "hold" => format!("gte({frame},{})", b.at),
            "ease" => format!("({t}*{t}*(3-2*{t}))"),
            _ => match a.bezier() {
                Some((y1, y2)) => format!(
                    "((({:.12}*{t}+({:.12}))*{t}+{:.12})*{t})",
                    1. - 3. * y2 + 3. * y1,
                    3. * y2 - 6. * y1,
                    3. * y1
                ),
                None => t,
            },
        };
        result += &format!("+({:.9})*{interpolation}", b.value - a.value);
    }
    format!("({result})")
}

pub(super) fn effects(stack: &[Effect], range: Option<(u64, u64)>) -> String {
    let mut filters = Vec::new();
    for effect in stack.iter().filter(|e| !e.bypass && e.amount > 0.) {
        let v = effect.amount;
        let mut f = match effect.kind.as_str() {
            "mono" => format!("hue=s={:.6}", 1. - v),
            "warm" | "cool" => {
                // Stay in YUV. A disabled RGB filter would still convert
                // the entire range, altering frames outside this layer.
                let tone = v * if effect.kind == "warm" { 12. } else { -12. };
                format!("lutyuv=u='clipval-({tone:.6})':v='clipval+({tone:.6})'")
            }
            "vivid" => format!(
                "eq=saturation={:.6}:contrast={:.6}",
                1. + v * 0.65,
                1. + v * 0.16
            ),
            "punch" => format!(
                "eq=contrast={:.6}:saturation={:.6}",
                1. + 0.42 * v,
                1. + 0.18 * v
            ),
            "fade" => format!(
                "eq=contrast={:.6}:brightness={:.6}:saturation={:.6}",
                1. - v * 0.30,
                v * 0.09,
                1. - v * 0.24
            ),
            "lift" => format!("eq=gamma={:.6}:gamma_weight=0.65", 1. + v * 0.8),
            "noir" => format!(
                "eq=saturation={:.6}:contrast={:.6}:brightness={:.6}",
                1. - v,
                1. + 0.45 * v,
                -0.035 * v
            ),
            "teal" => format!(
                "lutyuv=u='clipval+({:.6})':v='clipval-({:.6})'",
                v * 10.,
                v * 18.
            ),
            "dream" => format!("gblur=sigma={:.6}:steps=2", v * 3.),
            "blur" => format!("gblur=sigma={:.6}", v * 12.),
            "sharpen" => format!("unsharp=luma_amount={:.6}", v * 1.5),
            "vignette" => format!("vignette=angle={:.6}:dither=0", v * 1.1),
            _ => continue,
        };
        if let Some((first, last)) = range {
            f += &format!(":enable='between(n,{first},{last})'");
        }
        filters.push(f);
    }
    filters.join(",")
}

pub(super) fn transform(clip: &Clip, local: u64) -> String {
    let m = &clip.transform;
    let plan = super::motion::Plan::new(&m.animation, clip.duration);
    let mut filters = String::new();
    if m.flip_x {
        filters += ",hflip";
    }
    if m.flip_y {
        filters += ",vflip";
    }
    let source = clip.source_in + local;
    let animated = |property: &str| m.keys.iter().any(|k| k.property == property);
    let n = format!("n+{source}");
    // Preserve the alpha channel through rotation, scaling and fades.
    if m.rotation != 0. || animated("rotation") || plan.angle.active() {
        let mut angle = curve(&m.keys, "rotation", m.rotation, &n);
        if plan.angle.active() {
            let relative = plan.angle.expression(&format!("n+{local}"));
            angle = format!("({angle}+{relative})");
        }
        filters += &format!(",rotate=angle='{angle}*PI/180':fillcolor=black@0");
    }
    if animated("opacity") || plan.opacity.active() {
        let mut amount = curve(&m.keys, "opacity", m.opacity, &format!("N+{source}"));
        if plan.opacity.active() {
            let relative = plan.opacity.expression(&format!("N+{local}"));
            amount = format!("({amount}*clip(1+{relative},0,1))");
        }
        filters += &format!(
            ",geq=lum='lum(X,Y)':cb='cb(X,Y)':cr='cr(X,Y)':a='alpha(X,Y)*{amount}':interpolation=nearest"
        );
        // Gate expensive per-pixel alpha sampling to the two ramps. FFmpeg
        // counts disabled frames in N, so a seek into the exit keeps phase.
        let blink = m.animation.repeat.as_ref().is_some_and(|r| r.kind == "blink");
        if !animated("opacity") && m.opacity == 1. && !blink {
            let (enter, exit) = m.animation.edge_frames(clip.duration);
            let out = clip.duration - exit;
            filters += &format!(":enable='lt(n+{local},{enter})+gte(n+{local},{out})'");
        }
    } else if m.opacity != 1. {
        filters += &format!(",lut=a='val*{:.9}'", m.opacity);
    }
    filters
}

// Keep resizing last. A dynamic input size breaks frame-local sampling in
// the packaged geq filter (animated opacity and wipe).
pub(super) fn scale(clip: &Clip, local: u64) -> String {
    let m = &clip.transform;
    let plan = super::motion::Plan::new(&m.animation, clip.duration);
    let zoom = clip
        .transition
        .as_ref()
        .filter(|t| t.kind == "zoom" && local < t.frames);
    if !plan.resizes()
        && zoom.is_none()
        && m.scale == 1.
        && m.width == 1.
        && m.height == 1.
        && !m
            .keys
            .iter()
            .any(|k| matches!(k.property.as_str(), "scale" | "width" | "height"))
    {
        return String::new();
    }
    let n = format!("n+{}", clip.source_in + local);
    let mut scale = curve(&m.keys, "scale", m.scale, &n);
    if let Some(t) = zoom {
        let p = super::transition::progress(t, &format!("n+{local}"));
        scale = format!("({scale}*(1+0.35*(1-{p})))");
    }
    let mut width = curve(&m.keys, "width", m.width, &n);
    let mut height = curve(&m.keys, "height", m.height, &n);
    if plan.resizes() {
        let at = format!("n+{local}");
        width = format!("({width}*(1+{}))", plan.width.expression(&at));
        height = format!("({height}*(1+{}))", plan.height.expression(&at));
    }
    format!(",scale=w='max(2,round(iw*min(3,{scale}*{width})/2)*2)':h='max(2,round(ih*min(3,{scale}*{height})/2)*2)':eval=frame:flags=bicubic,setsar=1")
}

pub(super) fn placement(clip: &Clip, start: u64, fps: u32) -> String {
    let m = &clip.transform;
    let plan = super::motion::Plan::new(&m.animation, clip.duration);
    let travel = clip
        .transition
        .as_ref()
        .filter(|t| matches!(t.kind.as_str(), "slide" | "zoom") && start < clip.start + t.frames);
    if !plan.moves()
        && travel.is_none()
        && !m.fit
        && m.width == 1.
        && m.height == 1.
        && m.x == 0.5
        && m.y == 0.5
        && m.scale == 1.
        && !m.keys.iter().any(|k| {
            matches!(
                k.property.as_str(),
                "x" | "y" | "scale" | "width" | "height"
            )
        })
    {
        return String::new();
    }
    // overlay's timebase belongs to the complete output range.
    let frame = format!("round(t*{fps})+{}+{start}-{}", clip.source_in, clip.start);
    let x = curve(&m.keys, "x", m.x, &frame);
    let y = curve(&m.keys, "y", m.y, &frame);
    let mut x = format!("main_w*{x}-overlay_w/2");
    let mut y = format!("main_h*{y}-overlay_h/2");
    let at = format!("round(t*{fps})+{start}-{}", clip.start);
    if plan.x.active() {
        x += &format!("+main_w*{}", plan.x.expression(&at));
    }
    if plan.y.active() {
        y += &format!("+main_h*{}", plan.y.expression(&at));
    }
    if let Some(t) = travel.filter(|t| t.kind == "slide") {
        use producer_production_contract::editorial::WipeDirection;
        let p = super::transition::progress(t, &format!("round(t*{fps})+{start}-{}", clip.start));
        match t.direction {
            WipeDirection::Right => x = format!("-overlay_w+({p})*(overlay_w+{x})"),
            WipeDirection::Left => x = format!("main_w+({p})*({x}-main_w)"),
            WipeDirection::Down => y = format!("-overlay_h+({p})*(overlay_h+{y})"),
            WipeDirection::Up => y = format!("main_h+({p})*({y}-main_h)"),
        }
    }
    format!(":x='{x}':y='{y}'")
}

fn font(style: &TextStyle) -> &'static str {
    match (cfg!(target_os = "macos"), style.font.as_str()) {
        (true, "serif") => "fontfile=/System/Library/Fonts/Supplemental/Times New Roman.ttf",
        (true, "mono") => "fontfile=/System/Library/Fonts/Supplemental/Courier New Bold.ttf",
        (true, "italic") => "fontfile=/System/Library/Fonts/Supplemental/Arial Italic.ttf",
        (true, "sans") => "fontfile=/System/Library/Fonts/Supplemental/Arial.ttf",
        (true, _) => "fontfile=/System/Library/Fonts/Supplemental/Arial Bold.ttf",
        (false, "serif") => "font=Serif",
        (false, "mono") => "font=Monospace",
        (false, "italic") => "font=Sans Italic",
        (false, "bold") => "font=Sans Bold",
        _ => "font=Sans",
    }
}

pub(super) fn title_filter(
    t: &producer_production_contract::editorial::Title,
    dir: &Path,
    idx: usize,
    w: usize,
    h: usize,
    start: u64,
) -> Result<String> {
    let fname = format!("title{idx}.txt");
    let pixel_size = (h as f64 * t.size).round().max(8.) as usize;
    let style = &t.style;
    let content = if style.uppercase {
        t.text.to_uppercase()
    } else {
        t.text.clone()
    };
    let text = lines(&content, ((w as f64 * 1.45) / pixel_size as f64) as usize);
    std::fs::write(dir.join(&fname), text)?;
    let color = t.color.trim_start_matches('#');
    let background = style.background_color.trim_start_matches('#');
    ensure!(
        [color, background]
            .iter()
            .all(|s| s.len() == 6 && s.bytes().all(|b| b.is_ascii_hexdigit())),
        "Invalid title color"
    );
    let bg = u8::from(t.background);
    let pad = (pixel_size / 3).max(2);
    let frame = format!("n+{start}-{}", t.start);
    let x = curve(&style.keys, "x", t.x, &frame);
    let y = curve(&style.keys, "y", t.y, &frame);
    let alpha = curve(&style.keys, "opacity", style.opacity, &frame);
    let size = curve(&style.keys, "size", t.size, &frame);
    let anchor = match style.align.as_str() {
        "left" => "0",
        "right" => "tw",
        _ => "tw/2",
    };
    let outline = if style.stroke {
        (pixel_size / 30).max(1)
    } else {
        0
    };
    let shadow = if style.shadow {
        (pixel_size / 24).max(1)
    } else {
        0
    };
    let font = font(style);
    let spacing = (pixel_size as f64 * style.line_spacing).round() as usize;
    Ok(format!("drawtext={font}:line_spacing={spacing}:textfile={fname}:expansion=none:fontsize='max(8,round({h}*{size}))':fontcolor=0x{color}:alpha='{alpha}':box={bg}:boxcolor=0x{background}@0.72:boxborderw={pad}:borderw={outline}:shadowx={shadow}:shadowy={shadow}:shadowcolor=black@0.72:fix_bounds=1:x='w*{x}-{anchor}':y='h*{y}-th/2'"))
}
