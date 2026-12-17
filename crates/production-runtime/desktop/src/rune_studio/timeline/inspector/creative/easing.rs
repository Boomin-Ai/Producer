//! A cubic with fixed time handles is single-valued and cheap to evaluate
//! during both playback and FFmpeg export. Only the ordinate is draggable.
use super::*;
use std::cell::RefCell;

fn line(key: &Keyframe) -> rune::Pixels {
    thread_local! {
        static LINE: RefCell<Option<(String, rune::Pixels)>> = const { RefCell::new(None) };
    }
    LINE.with(|cache| {
        if let Some((ease, image)) = &*cache.borrow() {
            if ease == &key.easing {
                return image.clone();
            }
        }
        const W: usize = 384;
        const H: usize = 192;
        let mut bytes = vec![0u8; W * H * 4];
        let mut prev = (H - 1) as f64;
        for x in 0..W {
            let t = x as f64 / (W - 1) as f64;
            let y = (1. - key.interpolate(t)) * (H - 1) as f64;
            let (a, b) = (y.min(prev), y.max(prev));
            for j in (a as usize).saturating_sub(2)..(b as usize + 3).min(H) {
                let edge = (j as f64 - b).max(a - j as f64);
                let i = 4 * (j * W + x);
                bytes[i..i + 4].copy_from_slice(&[
                    113,
                    228,
                    190,
                    (255. * (1.7 - edge).clamp(0., 1.)) as u8,
                ]);
            }
            prev = y;
        }
        let image = rune::Pixels::new();
        image.set(W as _, H as _, bytes);
        *cache.borrow_mut() = Some((key.easing.clone(), image.clone()));
        image
    })
}

fn handles(k: &Keyframe) -> [f64; 2] {
    if let Some((a, b)) = k.bezier() {
        [a, b]
    } else if k.easing == "ease" {
        [0., 1.]
    } else if k.easing == "hold" {
        [0., 0.]
    } else {
        [1. / 3., 2. / 3.]
    }
}

fn segment(keys: &[Keyframe], property: &str, at: u64, timing: Timing) -> Option<(usize, usize)> {
    let mut visible = keys
        .iter()
        .enumerate()
        .filter(|(_, k)| {
            k.property == property
                && (timing.source..timing.source + timing.duration).contains(&k.at)
        })
        .map(|(i, _)| i)
        .collect::<Vec<_>>();
    visible.sort_unstable_by_key(|i| keys[*i].at);
    let next = visible
        .partition_point(|i| keys[*i].at <= at)
        .max(1)
        .min(visible.len().saturating_sub(1));
    (next > 0).then(|| (visible[next - 1], visible[next]))
}

pub(super) fn panel(
    s: &Studio,
    mut target: Target,
    property: &'static str,
    at: u64,
    timing: Timing,
    width: f32,
) -> El {
    let Some((i, j)) = segment(target.keys(), property, at, timing) else {
        return el();
    };
    let k = target.keys()[i].clone();
    let from = k.at - timing.source;
    let to = target.keys()[j].at - timing.source;
    let w = (width - 40.).clamp(90., 280.);
    let h = w * 0.5;
    let pad = 7.;
    let revision = s.nle.edit.revision;
    let mut graph = el()
        .key(format!("bezier-{property}"))
        .size(w + 2. * pad, h + 2. * pad)
        .role("group")
        .label(format!("{property} easing between frames {from} and {to}"))
        .fill(color(PANEL))
        .radius(5.)
        .cursor(Cursor::ResizeRow)
        .help("Drag the left or right handle up or down · Double-click for linear");
    for i in 0..=3 {
        let t = i as f32 / 3.;
        graph = graph
            .child(
                el().absolute(pad + t * w, pad)
                    .size(1., h)
                    .fill(color(theme::SEAM)),
            )
            .child(
                el().absolute(pad, pad + t * h)
                    .size(w, 1.)
                    .fill(color(theme::SEAM)),
            );
    }
    graph = graph.child(
        el().absolute(pad, pad)
            .size(w, h)
            .pixels_fit(&line(&k), SurfaceFit::Fit),
    );
    let ordinates = handles(&k);
    for (index, y) in ordinates.into_iter().enumerate() {
        graph = graph.child(
            el().absolute(
                pad + (index + 1) as f32 * w / 3. - 5.,
                pad + h * (1. - y as f32) - 5.,
            )
            .size(10., 10.)
            .radius(5.)
            .fill(color(WHITE))
            .border(2., color(theme::TRANSPORT_BORDER)),
        );
    }
    let base = target.clone();
    let graph = graph.on_drag(move |s: &mut Studio, d, _| {
        let mut next = base.clone();
        let mut values = ordinates;
        let index = usize::from(d.start_x > d.w / 2.);
        values[index] = ((pad + h - d.y) / h).clamp(0., 1.) as f64;
        let [a, b] = values.map(|v| (v * 999.).round() as u16);
        next.keys()[i].easing = if reset_click(d) {
            "linear".to_owned()
        } else {
            format!("bezier-{a:03}-{b:03}")
        };
        adjust(s, d, revision, next.op());
    });
    let mut modes = row().w_full().gap(3.).flex_wrap();
    for (value, label) in [
        ("linear", "Linear"),
        ("bezier-000-333", "Ease in"),
        ("bezier-666-999", "Ease out"),
        ("ease", "S-curve"),
        ("hold", "Hold"),
    ] {
        let mut next = target.clone();
        next.keys()[i].easing = value.into();
        modes = modes.child(chip(
            &format!("bezier-{property}-{value}"),
            label,
            k.easing == value,
            commit(next),
        ));
    }
    col()
        .w_full()
        .gap(4.)
        .child(title(format!("Easing · {from}f → {to}f"), 11., 500., GRAY))
        .child(graph)
        .child(modes)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn segment_uses_current_interval_and_skips_other_properties() {
        let time = Timing {
            source: 8,
            duration: 15,
            start: 100,
        };
        let mut keys = vec![];
        for t in [7, 10, 14, 22, 24] {
            put_key(&mut keys, "x", t, 0.5);
        }
        put_key(&mut keys, "y", 12, 0.3);
        assert_eq!(segment(&keys, "x", 9, time), Some((1, 3)));
        assert_eq!(segment(&keys, "x", 14, time), Some((3, 4)));
        assert_eq!(segment(&keys, "x", 22, time), Some((3, 4)));
        assert_eq!(segment(&keys, "y", 22, time), None);
    }
}
