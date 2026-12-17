//! One curve editor for clips and timed layers. Always derive the gesture
//! from the saved points, even after a provisional frame redraws the panel.
use super::*;
use crate::nle::curves::{sample, spline};
use std::cell::RefCell;

const CHANNELS: [(&str, u32); 4] = [
    ("Luma", 0xe1e6ec),
    ("Red", 0xff787b),
    ("Green", 0x71e4ae),
    ("Blue", 0x76abff),
];
const PAD: f32 = 6.;
const IDENTITY: [[f64; 2]; 2] = [[0., 0.], [1., 1.]];

fn channel(grade: &mut Grade, i: usize) -> &mut Vec<[f64; 2]> {
    let c = &mut grade.curves;
    match i {
        1 => &mut c.red,
        2 => &mut c.green,
        3 => &mut c.blue,
        _ => &mut c.luma,
    }
}

fn line(points: &[[f64; 2]], ink: u32) -> rune::Pixels {
    type Cached = (Vec<[f64; 2]>, u32, rune::Pixels);
    thread_local! {static LINE_PIXELS: RefCell<Option<Cached>> = const { RefCell::new(None) };}
    LINE_PIXELS.with(|cache| {
        if let Some((p, c, image)) = &*cache.borrow() {
            if p == points && *c == ink {
                return image.clone();
            }
        }
        const N: usize = 512;
        let pieces = spline(points);
        let mut bytes = vec![0u8; N * N * 4];
        let mut last = 0.;
        for x in 0..N {
            let y = (1. - sample(&pieces, x as f64 / (N - 1) as f64)) * (N - 1) as f64;
            if x == 0 {
                last = y;
            }
            let (lo, hi) = (y.min(last), y.max(last));
            for j in (lo as usize).saturating_sub(3)..(hi as usize + 4).min(N) {
                let d = (j as f64 - hi).max(lo - j as f64);
                let a = ((2.2 - d).clamp(0., 1.) * 255.) as u8;
                let idx = (j * N + x) * 4;
                bytes[idx..idx + 4].copy_from_slice(&[
                    (ink >> 16) as u8,
                    (ink >> 8) as u8,
                    ink as u8,
                    a,
                ]);
            }
            last = y;
        }
        let p = rune::Pixels::new();
        p.set(N as _, N as _, bytes);
        *cache.borrow_mut() = Some((points.to_vec(), ink, p.clone()));
        p
    })
}

fn move_point(points: &mut Vec<[f64; 2]>, d: &rune::Drag) -> bool {
    let size = f64::from((d.w - 2. * PAD).max(1.));
    let x = f64::from(d.start_x - PAD) / size;
    let y = 1. - f64::from(d.start_y - PAD) / size;
    if points.is_empty() {
        points.extend(IDENTITY);
    }
    let dist = |p: &[f64; 2]| (p[0] - x).hypot(p[1] - y);
    let nearest = points
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| dist(a).total_cmp(&dist(b)))
        .unwrap()
        .0;
    let index = if dist(&points[nearest]) * size <= 10. {
        if reset_click(d) {
            if nearest == 0 || nearest + 1 == points.len() {
                points[nearest][1] = points[nearest][0];
            } else {
                points.remove(nearest);
            }
            return true;
        }
        nearest
    } else {
        let i = points.partition_point(|p| p[0] < x);
        if i == 0
            || i == points.len()
            || points.len() == 16
            || points[i][0] - points[i - 1][0] < 2. / 1024.
        {
            return false;
        }
        points.insert(i, [x, y]);
        i
    };
    if index > 0 && index + 1 < points.len() {
        let lower = points[index - 1][0] + 1. / 1024.;
        let upper = points[index + 1][0] - 1. / 1024.;
        points[index][0] =
            (points[index][0] + f64::from(d.dx) / size).clamp(lower, upper.max(lower));
    }
    points[index][1] = (points[index][1] - f64::from(d.dy) / size).clamp(0., 1.);
    true
}

pub(super) fn panel(s: &Studio, subject: Subject<'_>, width: f32) -> El {
    let live = matches!(subject, Subject::Live(_));
    let index = if live {
        s.source_tools.curve_channel
    } else {
        s.nle.ui.curve_channel
    };
    let mut header = tabs();
    for (i, (name, _)) in CHANNELS.iter().enumerate() {
        let caption = if width < 206. { ["Y", "R", "G", "B"][i] } else { name };
        header = header.child(tab(&format!("curve-{name}"), caption, index == i, move |s| {
            if live {
                s.source_tools.curve_channel = i;
            } else {
                s.nle.ui.curve_channel = i;
            }
        }).label(*name).help(*name));
    }
    let mut grade = subject.grade().clone();
    let current = channel(&mut grade, index);
    let points = if current.is_empty() {
        &IDENTITY[..]
    } else {
        current.as_slice()
    };
    let side = (width - 26.).clamp(112., 320.);
    let size = side - 2. * PAD;
    let (name, ink) = CHANNELS[index];
    let ink = if theme::light() { [0x232f41, 0xb92637, 0x087342, 0x185dba][index] } else { ink };
    let revision = s.nle.edit.revision;
    let mut plot = el()
        .key("tone-curve")
        .role("group")
        .label(format!("{name} curve"))
        .size(side, side)
        .radius(5.)
        .fill(color(theme::ROW))
        .cursor(Cursor::Grab)
        .help("Click to add · Drag to shape · Double-click a point to remove");
    for j in 0..=4 {
        let at = PAD + size * j as f32 / 4.;
        plot = plot
            .child(el().absolute(PAD, at).size(size, 1.).fill(color(theme::SEAM)))
            .child(el().absolute(at, PAD).size(1., size).fill(color(theme::SEAM)));
    }
    plot = plot.child(
        el().absolute(PAD, PAD)
            .size(size, size)
            .pixels_fit(&line(points, ink), SurfaceFit::Fit),
    );
    for [x, y] in points {
        plot = plot.child(
            el().absolute(
                PAD + *x as f32 * size - 4.,
                PAD + (1. - *y as f32) * size - 4.,
            )
            .size(8., 8.)
            .radius(4.)
            .fill(color(ink))
            .center()
            .child(el().size(4., 4.).radius(2.).fill(color(theme::ROW))),
        );
    }
    let base = subject.operation();
    plot = plot.on_drag(move |s: &mut Studio, d, _| {
        let mut grade = match &base {
            GradeTarget::Live(hit) => Some(source_tools::grade_origin(s, hit)),
            GradeTarget::Timeline(Op::Grade { id, .. }) => s
                .nle
                .edit
                .clips
                .iter()
                .find(|c| c.id == *id)
                .map(|c| c.grade.clone()),
            GradeTarget::Timeline(Op::Title { value }) => s
                .nle
                .edit
                .titles
                .iter()
                .find(|t| t.id == value.id)
                .map(|t| t.style.grade.clone()),
            _ => None,
        }
        .unwrap_or_default();
        let points = channel(&mut grade, index);
        if move_point(points, d) || d.cancelled() {
            if points == &IDENTITY {
                points.clear();
            }
            base.write(s, Some(d), revision, grade);
        }
    });
    let mut controls = row().w_full().items_center().gap(3.).flex_wrap();
    for (key, label, knots) in [
        (
            "curve-s",
            "S-curve",
            vec![[0., 0.], [0.25, 0.18], [0.75, 0.82], [1., 1.]],
        ),
        ("curve-clear", "Reset", vec![]),
        ("curves-clear", "Reset all", vec![]),
    ] {
        let mut next = grade.clone();
        if key == "curves-clear" {
            next.curves = Default::default();
        } else {
            *channel(&mut next, index) = knots;
        }
        let unchanged = next == grade;
        let target = subject.operation();
        controls = controls.child(
            chip(key, label, false, move |s| {
                target.write(s, None, revision, next.clone())
            })
            .disabled(unchanged),
        );
    }
    col()
        .w_full()
        .items_center()
        .gap(5.)
        .child(header)
        .child(plot)
        .child(controls)
        .child(title("Double-click a point to remove it", 10., 450., GRAY))
}
