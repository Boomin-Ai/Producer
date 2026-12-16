//! Shared monotone cubic interpolation for the inspector and FFmpeg LUTs.
//! Each filter builds a table once. There is no per-pixel expression evaluation.
use producer_production_contract::editorial::Curves;

pub(crate) struct Segment {
    start: f64,
    end: f64,
    a: f64,
    b: f64,
    c: f64,
    d: f64,
}

pub(crate) fn spline(points: &[[f64; 2]]) -> Vec<Segment> {
    let slope = |i: usize| (points[i + 1][1] - points[i][1]) / (points[i + 1][0] - points[i][0]);
    let tangent = |i: usize| {
        if i == 0 {
            return slope(0);
        }
        if i + 1 == points.len() {
            return slope(i - 1);
        }
        let (left, right) = (slope(i - 1), slope(i));
        if left * right <= 0. {
            0.
        } else {
            2. * left * right / (left + right)
        }
    };
    points
        .windows(2)
        .enumerate()
        .map(|(i, p)| {
            let [[start, d], [end, y]] = [p[0], p[1]];
            let c = (end - start) * tangent(i);
            let m = (end - start) * tangent(i + 1);
            Segment {
                start,
                end,
                a: c + m - 2. * (y - d),
                b: 3. * (y - d) - 2. * c - m,
                c,
                d,
            }
        })
        .collect()
}

pub(crate) fn sample(segments: &[Segment], x: f64) -> f64 {
    let Some(p) = segments.iter().find(|p| x <= p.end) else {
        return x;
    };
    let t = (x - p.start) / (p.end - p.start);
    ((p.a * t + p.b) * t + p.c) * t + p.d
}

fn expression(points: &[[f64; 2]]) -> Option<String> {
    if points.iter().all(|[x, y]| x == y) {
        return None;
    }
    let mut result = String::new();
    for p in spline(points).into_iter().rev() {
        let Segment {
            start,
            end,
            a,
            b,
            c,
            d,
        } = p;
        let polynomial=format!("(st(1,(ld(0)-{start:.12})/{:.12});((({a:.12})*ld(1)+({b:.12}))*ld(1)+({c:.12}))*ld(1)+{d:.12})",end-start);
        result = if result.is_empty() {
            polynomial
        } else {
            format!("if(lt(ld(0),{end:.12}),{polynomial},{result})")
        };
    }
    Some(format!(
        "'st(0,(clipval-minval)/(maxval-minval));round(minval+(maxval-minval)*({result}))'"
    ))
}

pub(super) fn filters(curves: &Curves) -> String {
    let mut result = String::new();
    if let Some(expr) = expression(&curves.luma) {
        result += &format!(",lutyuv=y={expr}");
    }
    let channels = [
        ("r", &curves.red),
        ("g", &curves.green),
        ("b", &curves.blue),
    ]
    .into_iter()
    .filter_map(|(name, points)| expression(points).map(|e| format!("{name}={e}")))
    .collect::<Vec<_>>();
    if !channels.is_empty() {
        result += &format!(",lutrgb={}", channels.join(":"));
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn knots_are_exact_and_intervals_do_not_overshoot() {
        let points = [[0., 0.1], [0.13, 0.3], [0.5, 0.3], [0.72, 0.97], [1., 0.84]];
        let segments = spline(&points);
        for pair in points.windows(2) {
            let [[x, y], [u, v]] = [pair[0], pair[1]];
            assert!((sample(&segments, x) - y).abs() < 1e-10);
            for i in 0..=100 {
                let q = sample(&segments, x + (u - x) * i as f64 / 100.);
                assert!((y.min(v) - 1e-9..=y.max(v) + 1e-9).contains(&q));
            }
        }
    }
}
