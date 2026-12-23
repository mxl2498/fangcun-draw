//! Synthetic bold: a glyph outline made heavier by moving every contour
//! outward, the nodes keeping their number and kind.

use kurbo::{BezPath, PathEl, Point, Vec2};

/// `path` with each side of its strokes moved outward by `dx` / 2
/// across and `dy` / 2 up and down: each point (control points too) goes
/// along the bisector of the outward normals of the edges meeting there.
/// The result is one outline, not the glyph laid over a shifted copy of
/// itself, which forked sharp tips and stroke ends in two (#5326). The
/// outward side is told by the outline's overall winding.
pub fn embolden(path: &BezPath, dx: f64, dy: f64) -> BezPath {
    let els = path.elements();
    // The contours: element ranges from each MoveTo.
    let mut starts: Vec<usize> = els
        .iter()
        .enumerate()
        .filter(|(_, e)| matches!(e, PathEl::MoveTo(_)))
        .map(|(i, _)| i)
        .collect();
    if starts.first() != Some(&0) {
        starts.insert(0, 0);
    }
    let points_of = |range: &[PathEl]| -> Vec<Point> {
        let mut v = Vec::new();
        for e in range {
            match *e {
                PathEl::MoveTo(p) | PathEl::LineTo(p) => v.push(p),
                PathEl::QuadTo(a, p) => v.extend([a, p]),
                PathEl::CurveTo(a, b, p) => v.extend([a, b, p]),
                PathEl::ClosePath => {}
            }
        }
        // The closing point repeats the first.
        if v.len() > 1 && (v[0] - v[v.len() - 1]).hypot() < 1e-12 {
            v.pop();
        }
        v
    };
    let ranges: Vec<&[PathEl]> = starts
        .iter()
        .enumerate()
        .map(|(k, &s)| &els[s..starts.get(k + 1).copied().unwrap_or(els.len())])
        .collect();
    // Overall winding (shoelace area of the control polygons).
    let area: f64 = ranges
        .iter()
        .map(|r| {
            let p = points_of(r);
            (0..p.len())
                .map(|i| {
                    let (a, b) = (p[i], p[(i + 1) % p.len()]);
                    a.x * b.y - b.x * a.y
                })
                .sum::<f64>()
        })
        .sum();
    let sign = if area < 0.0 { -1.0 } else { 1.0 };
    let mut out = BezPath::new();
    for r in ranges {
        let pts = points_of(r);
        let n = pts.len();
        if n < 3 {
            out.extend(r.iter().copied());
            continue;
        }
        let shift: Vec<Vec2> = (0..n)
            .map(|i| {
                let p = pts[i];
                // The nearest distinct points before and after.
                let prev = (1..n).map(|k| pts[(i + n - k) % n]).find(|q| (*q - p).hypot() > 1e-9);
                let next = (1..n).map(|k| pts[(i + k) % n]).find(|q| (*q - p).hypot() > 1e-9);
                let (Some(prev), Some(next)) = (prev, next) else {
                    return Vec2::ZERO;
                };
                let a = (p - prev).normalize();
                let b = (next - p).normalize();
                let na = Vec2::new(a.y, -a.x) * sign;
                let nb = Vec2::new(b.y, -b.x) * sign;
                // Miter: the corner moves so both edges move by one unit,
                // at most four units at a very sharp tip.
                let m = na + nb;
                let len2 = m.hypot2();
                let v = if len2 < 1e-9 {
                    na
                } else {
                    m * (2.0 / len2).min(4.0 / len2.sqrt())
                };
                Vec2::new(v.x * dx * 0.5, v.y * dy * 0.5)
            })
            .collect();
        let mut i = 0;
        let take = |i: &mut usize| {
            let p = pts[*i % n] + shift[*i % n];
            *i += 1;
            p
        };
        for e in r {
            match e {
                PathEl::MoveTo(_) => out.move_to(take(&mut i)),
                PathEl::LineTo(_) => out.line_to(take(&mut i)),
                PathEl::QuadTo(..) => {
                    let a = take(&mut i);
                    out.quad_to(a, take(&mut i));
                }
                PathEl::CurveTo(..) => {
                    let a = take(&mut i);
                    let b = take(&mut i);
                    out.curve_to(a, b, take(&mut i));
                }
                PathEl::ClosePath => out.close_path(),
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use kurbo::Shape as _;

    #[test]
    fn a_square_grows_on_every_side_and_keeps_its_nodes() {
        for flip in [false, true] {
            let mut p = BezPath::new();
            let mut pts = vec![(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];
            if flip {
                pts.reverse();
            }
            p.move_to(pts[0]);
            for q in &pts[1..] {
                p.line_to(*q);
            }
            p.close_path();
            let b = embolden(&p, 2.0, 1.0);
            assert_eq!(b.elements().len(), p.elements().len());
            let r = b.bounding_box();
            assert!((r.x0 + 1.0).abs() < 1e-9 && (r.x1 - 11.0).abs() < 1e-9, "{r:?}");
            assert!((r.y0 + 0.5).abs() < 1e-9 && (r.y1 - 10.5).abs() < 1e-9, "{r:?}");
        }
    }

    /// A ring: the hole shrinks while the outside grows.
    #[test]
    fn a_hole_gets_smaller() {
        let mut p = BezPath::new();
        for (a, b, ccw) in [(0.0, 20.0, true), (5.0, 15.0, false)] {
            let pts = if ccw {
                vec![(a, a), (b, a), (b, b), (a, b)]
            } else {
                vec![(a, a), (a, b), (b, b), (b, a)]
            };
            p.move_to(pts[0]);
            for q in &pts[1..] {
                p.line_to(*q);
            }
            p.close_path();
        }
        let b = embolden(&p, 2.0, 2.0);
        let els = b.elements();
        let hole: Vec<Point> = els[5..]
            .iter()
            .filter_map(|e| match e {
                PathEl::MoveTo(p) | PathEl::LineTo(p) => Some(*p),
                _ => None,
            })
            .collect();
        assert!(hole.iter().all(|q| q.x >= 6.0 - 1e-9 && q.x <= 14.0 + 1e-9), "{hole:?}");
    }
}
