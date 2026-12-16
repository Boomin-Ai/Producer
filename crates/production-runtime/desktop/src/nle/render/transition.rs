//! Each filter samples the progress of this edit frame, even if a decoder
//! was started halfway through the transition for scrubbing or preview.
use producer_production_contract::editorial::{Transition, TransitionCurve, WipeDirection};

pub(super) fn progress(t: &Transition, frame: &str) -> String {
    let amount = format!("clip(({frame})/{},0,1)", t.frames);
    match t.curve {
        TransitionCurve::Ease => format!("({amount}*{amount}*(3-2*{amount}))"),
        TransitionCurve::Linear => amount,
    }
}

pub(super) fn reveal(t: &Transition, local: u64, fps: u32) -> String {
    if t.kind == "slide" {
        // Position is evaluated by overlay in the destination clock.
        return String::new();
    }
    // Keep the expensive per-pixel math off the rest of a long clip.
    let enabled = format!(":enable='lt(n+{local},{})'", t.frames);
    let mut filters = String::new();
    if t.kind == "blur" {
        // FFmpeg blend numbers its paired frames from one. At zero the
        // incoming is blurred, at the end even fine lettering stays sharp.
        let p = progress(t, &format!("N-1+{local}"));
        filters += &format!(",split=2[sharp][soft];[soft]gblur=sigma=10:planes=7:enable='lt(n+{local},{})'[blurred];[sharp][blurred]blend=all_expr='B+(A-B)*{p}'{enabled}",t.frames);
    }
    if t.curve == TransitionCurve::Linear && t.kind != "wipe" {
        let channel = match t.kind.as_str() {
            "dip" => "color=black",
            "flash" => "color=white",
            _ => "alpha=1",
        };
        return format!(
            "{filters},fade=t=in:{channel}:st=0:d={:.9}",
            t.frames as f64 / fps as f64
        );
    }
    let p = progress(t, &format!("N+{local}"));
    if matches!(t.kind.as_str(), "dip" | "flash") {
        let y = if t.kind == "dip" { 16 } else { 235 };
        return format!(",geq=lum='{y}+(lum(X,Y)-{y})*{p}':cb='128+(cb(X,Y)-128)*{p}':cr='128+(cr(X,Y)-128)*{p}':a='alpha(X,Y)':interpolation=nearest{enabled}");
    }
    let alpha = if t.kind == "wipe" {
        let axis = match t.direction {
            WipeDirection::Right => "X/W",
            WipeDirection::Left => "(W-X-1)/W",
            WipeDirection::Up => "(H-Y-1)/H",
            WipeDirection::Down => "Y/H",
        };
        format!("if(lt({axis},{p}),alpha(X,Y),0)")
    } else {
        format!("alpha(X,Y)*{p}")
    };
    format!(
        "{filters},geq=lum='lum(X,Y)':cb='cb(X,Y)':cr='cr(X,Y)':a='{alpha}':interpolation=nearest{enabled}"
    )
}
