//! Shaping: weld, trim, intersect, simplify, front-minus-back, back-minus-
//! front and boundary. Implemented on flattened polygons with i_overlay
//! (0.02 mm tolerance); the curves of the sources are then put back into
//! the result ([`recover_curves`]), so a result keeps the Bezier segments
//! of the objects it came from, with new nodes only where their outlines
//! cross.

use crate::geometry::{BezPath, PathEl, Point, Vec2};
use i_overlay::core::fill_rule::FillRule as IFill;
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::float::single::SingleFloatOverlay;
use kurbo::{ParamCurve as _, ParamCurveArclen as _};

const TOL: f64 = 0.02;

/// Vertices of a result closer than this (mm) are one node.
const SAME_POINT: f64 = 1e-7;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Weld,
    Intersect,
    /// Subject minus clip.
    Trim,
    /// Symmetric difference.
    Exclude,
}

/// Flatten a path into closed contours (one per subpath).
pub fn contours(path: &BezPath) -> Vec<Vec<[f64; 2]>> {
    contours_within(path, TOL)
}

/// Flatten a path into closed contours like [`contours`], straight
/// pieces staying within `tol` mm of the curves.
fn contours_within(path: &BezPath, tol: f64) -> Vec<Vec<[f64; 2]>> {
    let mut out: Vec<Vec<[f64; 2]>> = Vec::new();
    let mut cur: Vec<[f64; 2]> = Vec::new();
    kurbo::flatten(path.elements().iter().copied(), tol, &mut |el| match el {
        PathEl::MoveTo(p) => {
            if cur.len() >= 3 {
                out.push(std::mem::take(&mut cur));
            } else {
                cur.clear();
            }
            cur.push([p.x, p.y]);
        }
        PathEl::LineTo(p) => cur.push([p.x, p.y]),
        PathEl::ClosePath => {}
        _ => {}
    });
    if cur.len() >= 3 {
        out.push(cur);
    }
    out
}

/// Rings of more than [`DENSE_RING`] points thinned to the points that
/// matter within `tol`: a curve of tens of thousands of nodes (a traced
/// picture, a drawn line kept node for node) put as many tiny pieces
/// into an offset, each overlapping hundreds of others, and a contour of
/// it took seconds to minutes a step and gigabytes of memory, freezing
/// the computer (D#5257).
fn thin_dense_rings(rings: Vec<Vec<[f64; 2]>>, tol: f64) -> Vec<Vec<[f64; 2]>> {
    rings
        .into_iter()
        .map(|ring| {
            if ring.len() <= DENSE_RING {
                return ring;
            }
            let mut pts: Vec<Point> = ring.iter().map(|p| Point::new(p[0], p[1])).collect();
            pts.push(pts[0]);
            let mut few = crate::geometry::simplify(&pts, tol);
            few.pop();
            if few.len() < 3 {
                return ring;
            }
            few.iter().map(|p| [p.x, p.y]).collect()
        })
        .collect()
}

/// The points a ring may have before an offset thins it.
const DENSE_RING: usize = 256;

/// Build a path from shapes (outer contour + holes each).
fn from_shapes(shapes: Vec<Vec<Vec<[f64; 2]>>>) -> BezPath {
    let mut path = BezPath::new();
    for shape in shapes {
        for contour in shape {
            let mut first = true;
            for p in contour {
                let pt = Point::new(p[0], p[1]);
                if first {
                    path.move_to(pt);
                    first = false;
                } else {
                    path.line_to(pt);
                }
            }
            path.close_path();
        }
    }
    path
}

/// How the overlapping contours of an input fill. Also an object's own
/// fill rule ([`crate::document::Shape::fill_rule`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum FillRule {
    /// A place inside an odd number of contours is filled (how curves
    /// fill): overlapping contours make holes.
    #[default]
    EvenOdd,
    /// A place the contours wind round is filled (how text fills):
    /// overlapping contours turning the same way stay filled.
    NonZero,
}

impl FillRule {
    /// The default rule (for skipping it when saving).
    pub fn is_even_odd(&self) -> bool {
        *self == FillRule::EvenOdd
    }
}

/// Combine `subject` and `clip` (both in the same coordinate space), each
/// read with the even-odd rule.
pub fn overlay(subject: &BezPath, clip: &BezPath, op: Op) -> BezPath {
    overlay_with(subject, clip, op, FillRule::EvenOdd)
}

/// Combine `subject` and `clip` like [`overlay`], each read with `fill`:
/// with [`FillRule::NonZero`] outlines meant for the nonzero rule (text,
/// glyphs drawn as overlapping strokes, traced logos) need no clean-up
/// first. The result covers the same area under the even-odd rule.
pub fn overlay_with(subject: &BezPath, clip: &BezPath, op: Op, fill: FillRule) -> BezPath {
    let subj = contours(subject);
    let clp = contours(clip);
    let rule = match op {
        Op::Weld => OverlayRule::Union,
        Op::Intersect => OverlayRule::Intersect,
        Op::Trim => OverlayRule::Difference,
        Op::Exclude => OverlayRule::Xor,
    };
    let fill = match fill {
        FillRule::EvenOdd => IFill::EvenOdd,
        FillRule::NonZero => IFill::NonZero,
    };
    let result = subj.overlay(&clp, rule, fill);
    recover_curves(&from_shapes(result), &[subject, clip])
}

/// The area all of `parts` cover together, each read with its own rule,
/// with their curves where it follows them: one overlay for them all.
/// Welding them one by one into a growing area went over that area
/// again for each, so a group of a thousand objects took seconds (and a
/// contour round it, a step or a hundred, as long again; D#5257).
pub fn weld_all(parts: &[(BezPath, FillRule)]) -> BezPath {
    let mut all = BezPath::new();
    for (p, rule) in parts {
        all.extend(oriented_area(p, *rule).elements().iter().copied());
    }
    let union = oriented_area(&all, FillRule::NonZero);
    let sources: Vec<&BezPath> = parts.iter().map(|(p, _)| p).collect();
    recover_curves(&union, &sources)
}

/// Which parts of an open path [`cut_open`] keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keep {
    /// Outside every region (Trim, Weld).
    Outside,
    /// Inside every region (Intersect).
    Inside,
}

/// An open path cut where it crosses the outlines of the closed
/// `regions` (all in one space), keeping its pieces outside every region
/// or inside every one. Each piece keeps the path's own lines and curves
/// (a curve cut is a part of the same curve), and pieces that meet stay
/// one subpath. The result is open (#828).
pub fn cut_open(path: &BezPath, regions: &[BezPath], keep: Keep) -> BezPath {
    use kurbo::{Line, PathSeg, Shape as _};
    // The regions' outlines as straight edges, flattened finely.
    let mut edges: Vec<Line> = Vec::new();
    for r in regions {
        let mut start: Option<Point> = None;
        let mut last: Option<Point> = None;
        kurbo::flatten(
            r.elements().iter().copied(),
            TOL / 4.0,
            &mut |el| match el {
                PathEl::MoveTo(p) => {
                    if let (Some(a), Some(b)) = (last, start) {
                        edges.push(Line::new(a, b));
                    }
                    start = Some(p);
                    last = Some(p);
                }
                PathEl::LineTo(p) => {
                    if let Some(a) = last {
                        edges.push(Line::new(a, p));
                    }
                    last = Some(p);
                }
                PathEl::ClosePath => {
                    if let (Some(a), Some(b)) = (last, start) {
                        edges.push(Line::new(a, b));
                    }
                    last = start;
                }
                _ => {}
            },
        );
        // Regions count as closed, closed or not.
        if let (Some(a), Some(b)) = (last, start) {
            if a != b {
                edges.push(Line::new(a, b));
            }
        }
    }
    let kept = |p: Point| match keep {
        Keep::Outside => regions.iter().all(|r| r.winding(p) == 0),
        Keep::Inside => regions.iter().all(|r| r.winding(p) != 0),
    };
    let mut out = BezPath::new();
    // Whether the last piece pushed ends where the next one starts.
    let mut open_end: Option<Point> = None;
    let push = |out: &mut BezPath, open_end: &mut Option<Point>, seg: PathSeg| {
        let a = seg.start();
        if open_end.is_none_or(|e| (e - a).hypot() > 1e-9) {
            out.move_to(a);
        }
        match seg {
            PathSeg::Line(l) => out.line_to(l.p1),
            PathSeg::Quad(q) => out.quad_to(q.p1, q.p2),
            PathSeg::Cubic(c) => out.curve_to(c.p1, c.p2, c.p3),
        }
        *open_end = Some(seg.end());
    };
    for seg in path.segments() {
        let mut ts: Vec<f64> = edges
            .iter()
            .flat_map(|e| seg.intersect_line(*e))
            .map(|i| i.segment_t)
            .filter(|t| *t > 1e-9 && *t < 1.0 - 1e-9)
            .collect();
        ts.push(0.0);
        ts.push(1.0);
        ts.sort_by(|a, b| a.total_cmp(b));
        ts.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
        for w in ts.windows(2) {
            let piece = seg.subsegment(w[0]..w[1]);
            if kept(piece.eval(0.5)) {
                push(&mut out, &mut open_end, piece);
            } else {
                open_end = None;
            }
        }
    }
    out
}

/// The open subpaths of `path` flattened into polylines of two points or
/// more (closed subpaths are left out).
fn open_polylines(path: &BezPath) -> Vec<Vec<[f64; 2]>> {
    let mut out: Vec<Vec<[f64; 2]>> = Vec::new();
    let mut cur: Vec<[f64; 2]> = Vec::new();
    let mut flush = |cur: &mut Vec<[f64; 2]>, closed: bool| {
        if !closed && cur.len() >= 2 {
            out.push(std::mem::take(cur));
        } else {
            cur.clear();
        }
    };
    kurbo::flatten(path.elements().iter().copied(), TOL, &mut |el| match el {
        PathEl::MoveTo(p) => {
            flush(&mut cur, false);
            cur.push([p.x, p.y]);
        }
        PathEl::LineTo(p) => {
            if cur.last() != Some(&[p.x, p.y]) {
                cur.push([p.x, p.y]);
            }
        }
        PathEl::ClosePath => flush(&mut cur, true),
        _ => {}
    });
    flush(&mut cur, false);
    out
}

/// The closed `region` split along the open `cutters` (all in one
/// space), each separate piece (its outline with its holes) a path of its
/// own, the curves of the region and of the cutters kept (#1005). Only a
/// stretch of a cutter that runs from one edge of the region to another
/// splits it: a cutter that ends inside or only touches it leaves it
/// whole, so then there is one piece. Nothing of the region is lost: the
/// pieces' areas add up to its own.
pub fn slice_open(region: &BezPath, cutters: &[BezPath]) -> Vec<BezPath> {
    use i_overlay::float::slice::FloatSlice;
    use kurbo::{Line, ParamCurve as _, PathSeg, Shape as _};
    let lines: Vec<Vec<[f64; 2]>> = cutters.iter().flat_map(open_polylines).collect();
    let edges: Vec<(usize, usize, Line)> = lines
        .iter()
        .enumerate()
        .flat_map(|(k, l)| {
            l.windows(2)
                .enumerate()
                .map(move |(i, w)| (k, i, Line::new((w[0][0], w[0][1]), (w[1][0], w[1][1]))))
        })
        .collect();
    // Where the cutters cross the outline: put in both the region's
    // flattening and the cutter's as the same vertex, a point on the
    // region's own curve, so the pieces on either side of a cut meet
    // exactly (the crossing of two flattenings lies up to the tolerance
    // off the curve, and each piece would put it back elsewhere).
    let mut on_cutter: Vec<(usize, usize, f64, Point)> = Vec::new();
    let mut shape: Vec<Vec<[f64; 2]>> = Vec::new();
    for (mut segs, closed) in subpath_segments(region) {
        // A region counts as closed, closed or not.
        if let (false, Some(first), Some(last)) = (closed, segs.first(), segs.last()) {
            let (a, b) = (last.end(), first.start());
            if (a - b).hypot() > 1e-9 {
                segs.push(PathSeg::Line(Line::new(a, b)));
            }
        }
        let mut contour: Vec<[f64; 2]> = Vec::new();
        for seg in &segs {
            let mut ts: Vec<f64> = vec![0.0, 1.0];
            for (k, i, e) in &edges {
                for hit in seg.intersect_line(*e) {
                    if (0.0..=1.0).contains(&hit.line_t) {
                        let t = hit.segment_t.clamp(0.0, 1.0);
                        ts.push(t);
                        on_cutter.push((*k, *i, hit.line_t, seg.eval(t)));
                    }
                }
            }
            ts.sort_by(f64::total_cmp);
            ts.dedup_by(|a, b| (*a - *b).abs() < 1e-12);
            for w in ts.windows(2) {
                let piece = seg.subsegment(w[0]..w[1]);
                let start = seg.eval(w[0]);
                if contour.last() != Some(&[start.x, start.y]) {
                    contour.push([start.x, start.y]);
                }
                kurbo::flatten(piece.path_elements(TOL), TOL, &mut |el| {
                    if let PathEl::LineTo(p) = el {
                        contour.push([p.x, p.y]);
                    }
                });
                // The flattening ends at the subsegment's end, a hair off
                // the exact crossing: use the crossing itself.
                let end = seg.eval(w[1]);
                if let Some(last) = contour.last_mut() {
                    *last = [end.x, end.y];
                }
            }
        }
        if contour.len() >= 2 && contour.first() == contour.last() {
            contour.pop();
        }
        if contour.len() >= 3 {
            shape.push(contour);
        }
    }
    if shape.is_empty() {
        return Vec::new();
    }
    let mut sources: Vec<&BezPath> = vec![region];
    sources.extend(cutters);
    let shapes = if lines.is_empty() {
        shape.overlay(
            &Vec::<Vec<[f64; 2]>>::new(),
            OverlayRule::Subject,
            IFill::EvenOdd,
        )
    } else {
        // The crossings put into the cutters too, in order along them.
        on_cutter.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)).then(a.2.total_cmp(&b.2)));
        let lines: Vec<Vec<[f64; 2]>> = lines
            .iter()
            .enumerate()
            .map(|(k, l)| {
                let mut out: Vec<[f64; 2]> = Vec::with_capacity(l.len());
                for (i, p) in l.iter().enumerate() {
                    out.push(*p);
                    for (_, _, _, q) in on_cutter.iter().filter(|c| c.0 == k && c.1 == i) {
                        if out.last() != Some(&[q.x, q.y]) {
                            out.push([q.x, q.y]);
                        }
                    }
                }
                out
            })
            .collect();
        shape.slice_by(&lines, IFill::EvenOdd)
    };
    shapes
        .into_iter()
        .map(|s| recover_curves(&from_shapes(vec![s]), &sources))
        .filter(|p| !p.elements().is_empty())
        .collect()
}

/// Combine `subject` and `clip` as [`overlay`] does, each separate piece
/// of the result (its outline with its holes) a path of its own.
pub fn overlay_parts(subject: &BezPath, clip: &BezPath, op: Op) -> Vec<BezPath> {
    let subj = contours(subject);
    let clp = contours(clip);
    let rule = match op {
        Op::Weld => OverlayRule::Union,
        Op::Intersect => OverlayRule::Intersect,
        Op::Trim => OverlayRule::Difference,
        Op::Exclude => OverlayRule::Xor,
    };
    subj.overlay(&clp, rule, IFill::EvenOdd)
        .into_iter()
        .map(|shape| recover_curves(&from_shapes(vec![shape]), &[subject, clip]))
        .filter(|p| !p.elements().is_empty())
        .collect()
}

/// How near a vertex of a polygon result must lie to a source outline to
/// count as lying on it, mm: where two flattened outlines cross, the
/// crossing of the two chords lies up to [`TOL`] off either curve.
const ON_SOURCE: f64 = 1.5 * TOL;

/// How far a stretch of a source may stray from an edge of the result, mm,
/// and still be the curve that edge flattens: the flattening's error, and
/// a little for the overlay's rounding.
const FOLLOW: f64 = 1.25 * TOL;

/// A place on a source outline: the subpath, and its segment index plus
/// the parameter within the segment, one number that runs on across the
/// segment ends (a closed subpath's wraps back to 0).
#[derive(Clone, Copy, Debug)]
struct Place {
    sub: usize,
    u: f64,
}

/// A subpath of a source, ready for lookups.
struct SourceSub {
    segs: Vec<kurbo::PathSeg>,
    closed: bool,
    /// Each segment's box, grown by [`ON_SOURCE`].
    boxes: Vec<kurbo::Rect>,
}

impl SourceSub {
    fn len(&self) -> f64 {
        self.segs.len() as f64
    }

    /// The place of `p` on segment `i` of this subpath, added to `out`
    /// when it lies on it (two places coincide where it lies on a
    /// segment end; the second is dropped).
    fn place_on(&self, sub: usize, i: usize, p: Point, out: &mut Vec<Place>) {
        use kurbo::ParamCurveNearest as _;
        let (Some(seg), Some(bx)) = (self.segs.get(i), self.boxes.get(i)) else {
            return;
        };
        if !bx.contains(p) {
            return;
        }
        let near = seg.nearest(p, 1e-9);
        if near.distance_sq > ON_SOURCE * ON_SOURCE {
            return;
        }
        let n = self.len();
        let mut u = i as f64 + near.t.clamp(0.0, 1.0);
        // On a segment end: that end exactly, so no sliver of the
        // segment is left over.
        if (u - u.round()).abs() < 1e-6 {
            u = u.round();
        }
        if self.closed && u >= n - 1e-9 {
            u = 0.0;
        }
        if out
            .iter()
            .any(|q| q.sub == sub && self.delta(q.u, u).abs() < 1e-6)
        {
            return;
        }
        out.push(Place { sub, u });
    }

    /// From `a` to `b` along the subpath: the signed parameter distance,
    /// the shorter way round for a closed one.
    fn delta(&self, a: f64, b: f64) -> f64 {
        let d = b - a;
        if self.closed {
            let n = self.len();
            let d = d.rem_euclid(n);
            if d > n / 2.0 {
                d - n
            } else {
                d
            }
        } else {
            d
        }
    }

    /// The point `du` along from `u`.
    fn at(&self, u: f64, du: f64) -> Point {
        use kurbo::ParamCurve as _;
        let n = self.len();
        let mut v = u + du;
        if self.closed {
            v = v.rem_euclid(n);
        }
        let v = v.clamp(0.0, n);
        let i = (v.floor() as usize).min(self.segs.len() - 1);
        self.segs[i].eval(v - i as f64)
    }

    /// The pieces of the subpath from `u` on by `du` (back for a
    /// negative `du`), appended to `out`, which stands at the start.
    fn pieces(&self, u: f64, du: f64, out: &mut BezPath) {
        use kurbo::{ParamCurve as _, PathSeg};
        let n = self.len();
        let count = self.segs.len();
        let mut left = du.abs();
        let mut cur = if self.closed { u.rem_euclid(n) } else { u };
        let mut guard = 0;
        while left > 1e-9 && guard < count + 2 {
            guard += 1;
            if du < 0.0 && self.closed && cur <= 1e-12 {
                cur = n;
            }
            let (i, t0, t1, step) = if du > 0.0 {
                let i = (cur.floor() as usize).min(count - 1);
                let t0 = cur - i as f64;
                let t1 = (t0 + left).min(1.0);
                (i, t0, t1, t1 - t0)
            } else {
                let i = (cur.ceil() as usize).max(1).min(count) - 1;
                let t1 = cur - i as f64;
                let t0 = (t1 - left).max(0.0);
                (i, t0, t1, t1 - t0)
            };
            if step <= 1e-12 {
                break;
            }
            let mut piece = self.segs[i].subsegment(t0..t1);
            if du < 0.0 {
                piece = piece.reverse();
            }
            match piece {
                PathSeg::Line(l) => out.line_to(l.p1),
                PathSeg::Quad(q) => out.quad_to(q.p1, q.p2),
                PathSeg::Cubic(c) => out.curve_to(c.p1, c.p2, c.p3),
            }
            left -= step;
            cur = if du > 0.0 {
                i as f64 + t1
            } else {
                i as f64 + t0
            };
            if self.closed {
                cur = cur.rem_euclid(n);
            } else if (du > 0.0 && cur >= n - 1e-12) || (du < 0.0 && cur <= 1e-12) {
                break;
            }
        }
    }
}

/// Where the outlines through a vertex at `p` with `places` on them
/// really cross: a source's own node there (exact already), else the
/// crossing nearest `p` of two of the segments, found by Newton steps
/// from the places. `None` when nothing settles within reach of `p`
/// (one outline alone, or two running along each other).
fn exact_crossing(subs: &[SourceSub], places: &[Place], p: Point) -> Option<Point> {
    use kurbo::{ParamCurveDeriv as _, PathSeg};
    let reach = 2.0 * ON_SOURCE;
    // A node of an outline the vertex lies on, where outlines meet at it.
    let mut node: Option<Point> = None;
    let mut inner: Vec<(PathSeg, f64)> = Vec::new();
    for q in places {
        let Some(sub) = subs.get(q.sub) else {
            continue;
        };
        let Some(last) = sub.segs.len().checked_sub(1) else {
            continue;
        };
        if (q.u - q.u.round()).abs() <= 1e-6 {
            let at = sub.at(q.u, 0.0);
            if (at - p).hypot() <= reach && node.is_none_or(|n| (at - p).hypot() < (n - p).hypot())
            {
                node = Some(at);
            }
            continue;
        }
        let i = (q.u.floor() as usize).min(last);
        if let Some(seg) = sub.segs.get(i) {
            inner.push((*seg, q.u - i as f64));
        }
    }
    let mut best: Option<Point> = None;
    // The nearest of them where the outlines cross at an angle.
    let mut crossing: Option<Point> = None;
    for (n, (a, s0)) in inner.iter().enumerate() {
        for (b, t0) in inner.iter().skip(n + 1) {
            let (a, b) = (a.to_cubic(), b.to_cubic());
            let (da, db) = (a.deriv(), b.deriv());
            let (mut s, mut t) = (*s0, *t0);
            for _ in 0..20 {
                let f = a.eval(s) - b.eval(t);
                if f.hypot() < 1e-10 {
                    let q = a.eval(s);
                    let d = (q - p).hypot();
                    if d <= reach && best.is_none_or(|b| d < (b - p).hypot()) {
                        best = Some(q);
                    }
                    // Outlines that run along each other meet everywhere
                    // there: no crossing to prefer to a node.
                    let (ta, tb) = (da.eval(s).to_vec2(), db.eval(t).to_vec2());
                    let sin = ta.cross(tb).abs() / (ta.hypot() * tb.hypot()).max(1e-300);
                    if sin > 1e-3 && d <= reach && crossing.is_none_or(|b| d < (b - p).hypot()) {
                        crossing = Some(q);
                    }
                    break;
                }
                // Solve [a'(s), -b'(t)] (ds, dt) = -f.
                let (ja, jb) = (da.eval(s).to_vec2(), -db.eval(t).to_vec2());
                let det = ja.cross(jb);
                if det.abs() < 1e-12 {
                    break;
                }
                s = (s - f.cross(jb) / det).clamp(0.0, 1.0);
                t = (t - ja.cross(f) / det).clamp(0.0, 1.0);
            }
        }
    }
    // The node, unless the curves cross nearer to the vertex: a vertex
    // beside a node, where another outline crosses the next segment a
    // little way along it, lies on that crossing, not on the node (#1483).
    match node {
        Some(n) if crossing.is_some_and(|c| (c - p).hypot() < (n - p).hypot()) => crossing,
        Some(n) => Some(n),
        None => best,
    }
}

/// A stretch of the result lying along one source subpath: where it
/// started on it, how far it has come, and which way.
struct Run {
    sub: usize,
    u_start: f64,
    du: f64,
}

/// A grid over the sources' segments, so the segments near a point are
/// found without a look at every one (a block shadow welds thousands).
struct SegmentGrid {
    x0: f64,
    y0: f64,
    cell: f64,
    nx: usize,
    ny: usize,
    /// Per cell: the (subpath, segment) pairs whose boxes cover it.
    cells: Vec<Vec<(usize, usize)>>,
}

impl SegmentGrid {
    fn new(subs: &[SourceSub]) -> Self {
        let mut bounds: Option<kurbo::Rect> = None;
        let mut count = 0usize;
        for sub in subs {
            for bx in &sub.boxes {
                bounds = Some(bounds.map_or(*bx, |b| b.union(*bx)));
                count += 1;
            }
        }
        let bounds = bounds.unwrap_or(kurbo::Rect::ZERO);
        // About one segment per cell, within reason.
        let side = ((count as f64).sqrt().ceil() as usize).clamp(1, 512);
        let cell = (bounds.width().max(bounds.height()) / side as f64).max(1e-6);
        let nx = ((bounds.width() / cell).ceil() as usize).max(1);
        let ny = ((bounds.height() / cell).ceil() as usize).max(1);
        let mut grid = SegmentGrid {
            x0: bounds.x0,
            y0: bounds.y0,
            cell,
            nx,
            ny,
            cells: vec![Vec::new(); nx * ny],
        };
        for (k, sub) in subs.iter().enumerate() {
            for (i, bx) in sub.boxes.iter().enumerate() {
                let (cx0, cy0) = grid.cell_of(Point::new(bx.x0, bx.y0));
                let (cx1, cy1) = grid.cell_of(Point::new(bx.x1, bx.y1));
                for cy in cy0..=cy1 {
                    for cx in cx0..=cx1 {
                        grid.cells[cy * nx + cx].push((k, i));
                    }
                }
            }
        }
        grid
    }

    fn cell_of(&self, p: Point) -> (usize, usize) {
        let cx = ((p.x - self.x0) / self.cell).floor().max(0.0) as usize;
        let cy = ((p.y - self.y0) / self.cell).floor().max(0.0) as usize;
        (cx.min(self.nx - 1), cy.min(self.ny - 1))
    }

    /// The segments whose boxes may hold `p`.
    fn near(&self, p: Point) -> &[(usize, usize)] {
        if p.x < self.x0 || p.y < self.y0 {
            return &[];
        }
        let (cx, cy) = self.cell_of(p);
        if (p.x - self.x0) / self.cell >= self.nx as f64
            || (p.y - self.y0) / self.cell >= self.ny as f64
        {
            return &[];
        }
        &self.cells[cy * self.nx + cx]
    }
}

/// `path` with the curves of `sources` put back along it, as a combine
/// does: the flattening of `path` where it follows a source outline
/// becomes that stretch of the source, whole. A path made by several
/// combines in turn (the Shape Builder's parts, cut by every object and
/// then merged) keeps a node wherever an earlier one cut a curve, even
/// where the cut is gone; laid back onto the objects it came from, each
/// stretch along one of them is one piece again (#3587).
pub fn onto_sources(path: &BezPath, sources: &[&BezPath]) -> BezPath {
    let polygon = from_shapes(vec![contours(path)]);
    if polygon.elements().is_empty() {
        return path.clone();
    }
    recover_curves(&polygon, sources)
}

/// `result`, a polygon path made from the flattened `sources`, with the
/// sources' curves put back: a vertex lying on a source outline is placed
/// on it, and a stretch of consecutive vertices along one source subpath
/// becomes that stretch of the subpath itself, segments, handles and all,
/// instead of its flattening. Vertices on no source (none, as a rule) and
/// edges that do not follow a source (a chord across an arc, a source
/// edge the result leaves early) stay straight lines, so the result is
/// never worse than the polygon.
fn recover_curves(result: &BezPath, sources: &[&BezPath]) -> BezPath {
    let curved = |p: &BezPath| {
        p.elements()
            .iter()
            .any(|e| matches!(e, PathEl::QuadTo(..) | PathEl::CurveTo(..)))
    };
    // Nothing to put back when the sources are polygons themselves.
    if curved(result) || !sources.iter().any(|p| curved(p)) {
        return result.clone();
    }
    let subs: Vec<SourceSub> = sources
        .iter()
        .flat_map(|p| subpath_segments(p))
        .filter(|(segs, _)| !segs.is_empty())
        .map(|(segs, closed)| {
            use kurbo::Shape as _;
            let boxes = segs
                .iter()
                .map(|s| s.bounding_box().inflate(ON_SOURCE, ON_SOURCE))
                .collect();
            SourceSub {
                segs,
                closed,
                boxes,
            }
        })
        .collect();
    if subs.is_empty() {
        return result.clone();
    }
    let grid = SegmentGrid::new(&subs);
    // The contours of the result.
    let mut contours: Vec<Vec<Point>> = Vec::new();
    for el in result.elements() {
        match *el {
            PathEl::MoveTo(p) => contours.push(vec![p]),
            PathEl::LineTo(p) => {
                if let Some(c) = contours.last_mut() {
                    c.push(p);
                }
            }
            _ => {}
        }
    }
    let mut out = BezPath::new();
    for mut pts in contours {
        if pts.len() > 1 && (pts[pts.len() - 1] - pts[0]).hypot() < 1e-9 {
            pts.pop();
        }
        if pts.len() < 3 {
            continue;
        }
        let n = pts.len();
        let mut places: Vec<Vec<Place>> = pts
            .iter()
            .map(|p| {
                let mut v = Vec::new();
                for (k, i) in grid.near(*p) {
                    subs[*k].place_on(*k, *i, *p, &mut v);
                }
                v
            })
            .collect();
        // A vertex where two outlines cross is the crossing of their
        // flattenings, up to TOL off the curves: put it on the crossing of
        // the curves themselves, so the areas on either side of an outline
        // meet there exactly and leave no gap between them (#1065).
        for k in 0..n {
            if let Some(q) = exact_crossing(&subs, &places[k], pts[k]) {
                pts[k] = q;
                let mut v = Vec::new();
                for (s, i) in grid.near(q) {
                    subs[*s].place_on(*s, *i, q, &mut v);
                }
                // On the crossing, the vertex lies exactly on each outline:
                // a place on one a little way off it (the node it is near,
                // #1483) would pull the result away from it again.
                let off = |pl: &Place| (subs[pl.sub].at(pl.u, 0.0) - q).hypot();
                let exact: Vec<usize> = v
                    .iter()
                    .filter(|pl| off(pl) < 1e-7)
                    .map(|pl| pl.sub)
                    .collect();
                v.retain(|pl| off(pl) < 1e-7 || !exact.contains(&pl.sub));
                places[k] = v;
            }
        }
        // Where outlines cross at a shallow angle, several vertices of the
        // flattening lie near the crossing and all land on it: keep one, or
        // the contour gets lines of no length there (repeated nodes).
        let mut k = 1;
        while k < pts.len() {
            if (pts[k] - pts[k - 1]).hypot() < SAME_POINT {
                pts.remove(k);
                let gone = places.remove(k);
                if places[k - 1].len() < gone.len() {
                    places[k - 1] = gone;
                }
            } else {
                k += 1;
            }
        }
        while pts.len() > 1 && (pts[pts.len() - 1] - pts[0]).hypot() < SAME_POINT {
            pts.pop();
            places.pop();
        }
        if pts.len() < 3 {
            continue;
        }
        let n = pts.len();
        // The contour starts where a run would end anyway (a crossing, a
        // vertex on no source, or a source's own node), so a stretch of
        // one source is not cut in two at an arbitrary vertex.
        let boundary =
            |pl: &Vec<Place>| pl.len() != 1 || pl.iter().any(|q| (q.u - q.u.round()).abs() < 1e-6);
        if let Some(first) = (0..n).find(|k| boundary(&places[*k])) {
            pts.rotate_left(first);
            places.rotate_left(first);
        }
        out.move_to(pts[0]);
        // The run ending at the vertex before the one in hand; `None` when
        // that vertex was reached by a straight line.
        let mut run: Option<Run> = None;
        for k in 1..=n {
            let prev = pts[k - 1];
            let p = pts[k % n];
            let here = &places[k % n];
            let before = &places[(k - 1) % n];
            // The step from `prev` to `p` along a source: `(place of prev,
            // the parameter distance)`, when the source follows the edge.
            let follows = |sub_k: usize, ua: f64, ub: f64| -> Option<f64> {
                let sub = &subs[sub_k];
                let du = sub.delta(ua, ub);
                if du.abs() < 1e-9 {
                    return None;
                }
                // The flattening put each edge within TOL of the curve; a
                // chord across more of it lies farther from it. The nodes
                // the stretch passes are checked too: round a corner, a
                // stretch can come back within a hair of the chord at the
                // points sampled, as across the narrow gap between two
                // stems of condensed text (#1483).
                let chord = kurbo::Line::new(prev, p);
                let off = |q: Point| {
                    use kurbo::ParamCurveNearest as _;
                    chord.nearest(q, 1e-9).distance_sq > FOLLOW * FOLLOW
                };
                if [0.25, 0.5, 0.75].iter().any(|f| off(sub.at(ua, du * f))) {
                    return None;
                }
                let (lo, hi) = if du > 0.0 {
                    (ua, ua + du)
                } else {
                    (ua + du, ua)
                };
                let mut node = lo.floor() + 1.0;
                while node < hi - 1e-6 {
                    if off(sub.at(node, 0.0)) {
                        return None;
                    }
                    node += 1.0;
                }
                Some(du)
            };
            // Extend the run in hand?
            let mut extended = false;
            if let Some(r) = run.as_mut() {
                let u_last = r.u_start + r.du;
                let same = here
                    .iter()
                    .filter(|c| c.sub == r.sub)
                    .find_map(|c| follows(r.sub, u_last, c.u));
                if let Some(du) = same {
                    if (du > 0.0) == (r.du > 0.0) {
                        r.du += du;
                        extended = true;
                    }
                }
            }
            if extended {
                continue;
            }
            // Not along the run: the run ends at `prev`, drawn as it is.
            if let Some(r) = run.take() {
                subs[r.sub].pieces(r.u_start, r.du, &mut out);
            }
            // A new run from `prev` to `p` along a source both lie on?
            let start = before.iter().find_map(|a| {
                here.iter()
                    .filter(|b| b.sub == a.sub)
                    .find_map(|b| follows(a.sub, a.u, b.u).map(|du| (a.sub, a.u, du)))
            });
            match start {
                Some((sub, u_start, du)) => run = Some(Run { sub, u_start, du }),
                None => out.line_to(p),
            }
        }
        if let Some(r) = run.take() {
            subs[r.sub].pieces(r.u_start, r.du, &mut out);
        }
        // The close does the last straight edge back to the start.
        if let Some(PathEl::LineTo(q)) = out.elements().last() {
            if (*q - pts[0]).hypot() < 1e-9 {
                out.pop();
            }
        }
        out.close_path();
    }
    out
}

/// What [`enclosed_area`] finds around a point.
#[derive(Debug, Clone, PartialEq)]
pub enum Enclosed {
    /// The area the outlines enclose, with the holes the outlines inside
    /// it make, its sides the outlines' own curves.
    Area(BezPath),
    /// The point lies in an area the outlines leave open to the outside.
    Open,
    /// The point lies on an outline.
    OnOutline,
}

/// The widest gap, mm, between the end of an open outline and another
/// outline (or its own start) that [`enclosed_area`] closes: the hairline
/// gaps files carry from rounding (a few ten thousandths of a millimetre,
/// #899), not a gap anyone drew.
// At least the flattening's own error: an end that lies exactly on a
// curve (Virtual Segment Delete leaves its ends there) may sit up to
// TOL outside the curve's flattened chords, and must still close the
// area (#2076).
const GAP: f64 = 2.0 * TOL;

/// How far a bridge runs on past the outline it meets, and back behind
/// the end it starts from, as a share of the outlines' extent. The overlay
/// library cuts the faces on an integer grid of about a thousand
/// millionth of the extent per unit, twice that at the coarsest. An end
/// that stops within a unit of
/// an outline, as the pieces an opaque fill cuts away do (they come back
/// rounded to another grid, #1281), may land on either side of it once
/// rounded, so a bridge that merely runs on from the end can miss the
/// outline: one that runs this far through the end from behind crosses
/// it by hundreds of units whichever way the end rounds, and stays far
/// too short to see.
const CROSS: f64 = 1e-6;

/// The short lines that close the gaps of at most [`GAP`] between the ends
/// of the open `lines` (`open[i]`: line `i` is open) and the lines
/// themselves, each running through the end, from a little behind it to
/// the nearest point of the outline it nearly meets and on beyond it, so
/// that it crosses it. An end already on an outline gets a short line
/// across it through the end, so the crossing holds on the grid the faces
/// are cut on.
fn gap_bridges(lines: &[Vec<[f64; 2]>], open: &[bool]) -> Vec<Vec<[f64; 2]>> {
    // A grid over the segments, each in the cells its box (widened by the
    // gap) covers, so an end finds its neighbours without a look at all.
    let mut segs: Vec<(usize, usize)> = Vec::new();
    let mut bounds: Option<kurbo::Rect> = None;
    for (i, l) in lines.iter().enumerate() {
        for (k, w) in l.windows(2).enumerate() {
            let bx = kurbo::Rect::from_points((w[0][0], w[0][1]), (w[1][0], w[1][1]));
            bounds = Some(bounds.map_or(bx, |b| b.union(bx)));
            segs.push((i, k));
        }
    }
    let Some(bounds) = bounds else {
        return Vec::new();
    };
    if !open.iter().any(|o| *o) {
        return Vec::new();
    }
    let side = ((segs.len() as f64).sqrt().ceil() as usize).clamp(1, 512);
    let cell = (bounds.width().max(bounds.height()) / side as f64).max(4.0 * GAP);
    let nx = ((bounds.width() / cell).floor() as usize + 1).max(1);
    let ny = ((bounds.height() / cell).floor() as usize + 1).max(1);
    let cell_of = |x: f64, y: f64| {
        let cx = (((x - bounds.x0) / cell).floor().max(0.0) as usize).min(nx - 1);
        let cy = (((y - bounds.y0) / cell).floor().max(0.0) as usize).min(ny - 1);
        (cx, cy)
    };
    let mut cells: Vec<Vec<usize>> = vec![Vec::new(); nx * ny];
    for (n, (i, k)) in segs.iter().enumerate() {
        let (a, b) = (lines[*i][*k], lines[*i][*k + 1]);
        let (cx0, cy0) = cell_of(a[0].min(b[0]) - GAP, a[1].min(b[1]) - GAP);
        let (cx1, cy1) = cell_of(a[0].max(b[0]) + GAP, a[1].max(b[1]) + GAP);
        for cy in cy0..=cy1 {
            for cx in cx0..=cx1 {
                cells[cy * nx + cx].push(n);
            }
        }
    }
    let cross = (bounds.width().max(bounds.height()) * CROSS).max(f64::MIN_POSITIVE);
    let mut out = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        if !open[i] || l.len() < 2 {
            continue;
        }
        // The two ends, each with the segment it ends (that one is no
        // neighbour of it).
        for (end, own) in [(l[0], 0), (l[l.len() - 1], l.len() - 2)] {
            let p = Point::new(end[0], end[1]);
            let (cx, cy) = cell_of(end[0], end[1]);
            let mut best: Option<(f64, Point, kurbo::Line)> = None;
            for n in &cells[cy * nx + cx] {
                let (j, k) = segs[*n];
                if j == i && k == own {
                    continue;
                }
                let seg = kurbo::Line::new(
                    Point::new(lines[j][k][0], lines[j][k][1]),
                    Point::new(lines[j][k + 1][0], lines[j][k + 1][1]),
                );
                use kurbo::ParamCurveNearest as _;
                let nearest = seg.nearest(p, 1e-9);
                let d = nearest.distance_sq.sqrt();
                if d < GAP && best.as_ref().is_none_or(|(b, _, _)| d < *b) {
                    best = Some((d, seg.eval(nearest.t), seg));
                }
            }
            let Some((d, q, seg)) = best else {
                continue;
            };
            // Toward the outline; straight across it when the end is on
            // it already.
            let u = if d > 1e-9 {
                (q - p) / d
            } else {
                let along = seg.p1 - seg.p0;
                if along.hypot() < 1e-12 {
                    continue;
                }
                kurbo::Vec2::new(-along.y, along.x).normalize()
            };
            // Past the outline by half the gap, and never by less than
            // the grid allows; through the end from as far behind it.
            let over = (d * 0.5).max(cross);
            let (back, past) = (p - u * cross, q + u * over);
            out.push(vec![[back.x, back.y], end, [past.x, past.y]]);
        }
    }
    out
}

/// The area around `p` that the outlines `paths` (page coordinates; open
/// and closed subpaths alike, a subpath crossing itself enclosing the
/// areas between its crossings) close off: the outlines, flattened, cut
/// a box around them all into faces, the face holding `p` is the area,
/// and the outlines' curves are put back into its sides
/// ([`recover_curves`]), so the area meets them exactly and has nodes
/// only where they cross.
pub fn enclosed_area(paths: &[BezPath], p: Point) -> Enclosed {
    enclosed_area_within(paths, paths, p)
}

/// [`enclosed_area`] among what shows of a drawing: `parts` bottom to
/// top, each outline with whether its fill hides what lies beneath it.
/// An outline (or the part of it) under an opaque fill is no wall, so an
/// area is cut only by the lines that show; outlines under an object
/// without a fill all count (#1281).
pub fn enclosed_visible_area(parts: &[(BezPath, bool)], p: Point) -> Enclosed {
    let walls = visible_walls(parts);
    let sources: Vec<BezPath> = parts.iter().map(|(path, _)| path.clone()).collect();
    enclosed_area_within(&walls, &sources, p)
}

/// The outlines of `parts` (bottom to top, each with whether its fill
/// hides what lies beneath) as far as they show: each opaque fill cuts
/// away the lines below it inside its area, its own outline stays.
pub fn visible_walls(parts: &[(BezPath, bool)]) -> Vec<BezPath> {
    use i_overlay::float::clip::FloatClip as _;
    use i_overlay::string::clip::ClipRule;
    let bbox = |pts: &[[f64; 2]]| {
        pts.iter()
            .map(|q| kurbo::Rect::from_points((q[0], q[1]), (q[0], q[1])))
            .reduce(|a, b| a.union(b))
    };
    let mut walls: Vec<(Vec<[f64; 2]>, kurbo::Rect)> = Vec::new();
    for (path, covers) in parts {
        if *covers {
            let area: Vec<Vec<[f64; 2]>> = contours(path)
                .into_iter()
                .filter(|c| c.iter().all(|q| q[0].is_finite() && q[1].is_finite()))
                .collect();
            if let Some(ab) = area
                .iter()
                .filter_map(|c| bbox(c))
                .reduce(|a, b| a.union(b))
            {
                // Only the lines that reach into the fill's box are cut.
                let mut kept = Vec::with_capacity(walls.len());
                for (line, lb) in walls.drain(..) {
                    if !lb.overlaps(ab) {
                        kept.push((line, lb));
                        continue;
                    }
                    let rule = ClipRule {
                        invert: true,
                        boundary_included: true,
                    };
                    for piece in line.clip_by(&area, IFill::EvenOdd, rule) {
                        if piece.len() >= 2 {
                            if let Some(b) = bbox(&piece) {
                                kept.push((piece, b));
                            }
                        }
                    }
                }
                walls = kept;
            }
        }
        for (pts, _) in polylines(path, TOL) {
            let line: Vec<[f64; 2]> = pts.iter().map(|q| [q.x, q.y]).collect();
            if line.iter().all(|q| q[0].is_finite() && q[1].is_finite()) {
                if let Some(b) = bbox(&line) {
                    walls.push((line, b));
                }
            }
        }
    }
    walls
        .into_iter()
        .map(|(line, _)| {
            let mut path = BezPath::new();
            for (i, q) in line.iter().enumerate() {
                if i == 0 {
                    path.move_to((q[0], q[1]));
                } else {
                    path.line_to((q[0], q[1]));
                }
            }
            path
        })
        .collect()
}

/// [`enclosed_area`] with the walls `paths` and the curves the area's
/// sides are fitted back onto taken from `sources`.
fn enclosed_area_within(paths: &[BezPath], sources: &[BezPath], p: Point) -> Enclosed {
    use i_overlay::float::slice::FloatSlice as _;
    use kurbo::Shape as _;
    let mut lines: Vec<Vec<[f64; 2]>> = Vec::new();
    let mut open_ends: Vec<bool> = Vec::new();
    for (pts, closed) in paths.iter().flat_map(|path| polylines(path, TOL)) {
        let l: Vec<[f64; 2]> = pts.iter().map(|q| [q.x, q.y]).collect();
        if l.iter().all(|q| q[0].is_finite() && q[1].is_finite()) {
            lines.push(l);
            open_ends.push(!closed);
        }
    }
    let bridges = gap_bridges(&lines, &open_ends);
    lines.extend(bridges);
    let Some(bounds) = lines
        .iter()
        .flatten()
        .map(|q| kurbo::Rect::from_points((q[0], q[1]), (q[0], q[1])))
        .reduce(|a, b| a.union(b))
    else {
        return Enclosed::Open;
    };
    // A margin all round: the faces reaching it are open.
    let margin = 2.0;
    let domain = bounds.inflate(margin, margin);
    if !domain.contains(p) {
        return Enclosed::Open;
    }
    let frame = vec![
        [domain.x0, domain.y0],
        [domain.x1, domain.y0],
        [domain.x1, domain.y1],
        [domain.x0, domain.y1],
    ];
    let faces = frame.slice_by(&lines, IFill::NonZero);
    for face in faces {
        let area = from_shapes(vec![face.clone()]);
        if !area.contains(p) {
            continue;
        }
        let open = face.iter().flatten().any(|q| {
            (q[0] - domain.x0).abs() < margin / 2.0
                || (q[0] - domain.x1).abs() < margin / 2.0
                || (q[1] - domain.y0).abs() < margin / 2.0
                || (q[1] - domain.y1).abs() < margin / 2.0
        });
        if open {
            return Enclosed::Open;
        }
        let sources: Vec<&BezPath> = sources.iter().collect();
        return Enclosed::Area(recover_curves(&area, &sources));
    }
    Enclosed::OnOutline
}

/// Every area the visible outlines of `parts` (as for
/// [`enclosed_visible_area`]) close off, each with its sides fitted back
/// onto the outlines' curves: the faces the outlines cut a box around
/// them into, but those reaching the box's edge (#4200). At most `max`.
pub fn all_enclosed_visible_areas(parts: &[(BezPath, bool)], max: usize) -> Vec<BezPath> {
    use i_overlay::float::slice::FloatSlice as _;
    let walls = visible_walls(parts);
    let sources: Vec<BezPath> = parts.iter().map(|(path, _)| path.clone()).collect();
    let mut lines: Vec<Vec<[f64; 2]>> = Vec::new();
    let mut open_ends: Vec<bool> = Vec::new();
    for (pts, closed) in walls.iter().flat_map(|path| polylines(path, TOL)) {
        let l: Vec<[f64; 2]> = pts.iter().map(|q| [q.x, q.y]).collect();
        if l.iter().all(|q| q[0].is_finite() && q[1].is_finite()) {
            lines.push(l);
            open_ends.push(!closed);
        }
    }
    let bridges = gap_bridges(&lines, &open_ends);
    lines.extend(bridges);
    let Some(bounds) = lines
        .iter()
        .flatten()
        .map(|q| kurbo::Rect::from_points((q[0], q[1]), (q[0], q[1])))
        .reduce(|a, b| a.union(b))
    else {
        return Vec::new();
    };
    let margin = 2.0;
    let domain = bounds.inflate(margin, margin);
    let frame = vec![
        [domain.x0, domain.y0],
        [domain.x1, domain.y0],
        [domain.x1, domain.y1],
        [domain.x0, domain.y1],
    ];
    let sources: Vec<&BezPath> = sources.iter().collect();
    let mut out = Vec::new();
    for face in frame.slice_by(&lines, IFill::NonZero) {
        let open = face.iter().flatten().any(|q| {
            (q[0] - domain.x0).abs() < margin / 2.0
                || (q[0] - domain.x1).abs() < margin / 2.0
                || (q[1] - domain.y0).abs() < margin / 2.0
                || (q[1] - domain.y1).abs() < margin / 2.0
        });
        if open {
            continue;
        }
        let area = from_shapes(vec![face]);
        // Slivers left where lines run side by side are no areas.
        if filled_area(&area, FillRule::NonZero) < TOL * TOL * 4.0 {
            continue;
        }
        out.push(recover_curves(&area, &sources));
        if out.len() >= max {
            break;
        }
    }
    out
}

/// How a live Combine joins the objects of a group (see
/// [`combine_areas`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CombineMode {
    /// Everything any object covers.
    #[default]
    Weld,
    /// The bottom object with the others cut out of it.
    BackMinusFront,
    /// Only where all the objects overlap.
    Intersect,
    /// Where an odd number of objects overlap: overlaps of two cut out.
    Exclude,
    /// The top object with the others cut out of it (#4266).
    FrontMinusBack,
}

impl CombineMode {
    pub const ALL: [CombineMode; 5] = [
        CombineMode::Weld,
        CombineMode::BackMinusFront,
        CombineMode::FrontMinusBack,
        CombineMode::Intersect,
        CombineMode::Exclude,
    ];
}

/// The `areas` (bottom first, each read with the even-odd rule) combined
/// as `mode` says, as one clean outline.
pub fn combine_areas(areas: &[BezPath], mode: CombineMode) -> BezPath {
    let empty = BezPath::new();
    let mut it = areas.iter().filter(|a| !a.elements().is_empty());
    if mode == CombineMode::FrontMinusBack {
        // The top area less everything beneath it.
        let live: Vec<&BezPath> = it.collect();
        let Some((top, below)) = live.split_last() else {
            return BezPath::new();
        };
        let start = overlay(top, &empty, Op::Weld);
        return below
            .iter()
            .fold(start, |acc, a| overlay(&acc, a, Op::Trim));
    }
    let Some(first) = it.next() else {
        return BezPath::new();
    };
    let start = overlay(first, &empty, Op::Weld);
    it.fold(start, |acc, a| {
        let op = match mode {
            CombineMode::Weld => Op::Weld,
            CombineMode::BackMinusFront | CombineMode::FrontMinusBack => Op::Trim,
            CombineMode::Intersect => Op::Intersect,
            CombineMode::Exclude => Op::Exclude,
        };
        overlay(&acc, a, op)
    })
}

/// Pieces smaller than this (square units) are dropped as slivers.
const PIECE_MIN_AREA: f64 = 1e-4;

/// The pieces the `areas` (bottom first, each read with the even-odd
/// rule) cut each other into, each one connected piece of the plane
/// with the index of the top area that covers it: where a top area lies
/// over lower ones, the edges of the lower ones still cut it into
/// pieces. Break into Pieces makes an object of each.
pub fn divide_pieces(areas: &[BezPath]) -> Vec<(BezPath, usize)> {
    use kurbo::Shape as _;
    let empty = BezPath::new();
    let mut faces: Vec<(BezPath, usize)> = Vec::new();
    for (i, a) in areas.iter().enumerate() {
        let a = overlay(a, &empty, Op::Weld);
        if a.elements().is_empty() {
            continue;
        }
        let ab = a.bounding_box();
        let mut next = Vec::with_capacity(faces.len() * 2 + 1);
        let mut rest = a.clone();
        for (f, k) in faces {
            if f.bounding_box().intersect(ab).area() <= 0.0 {
                next.push((f, k));
                continue;
            }
            let inside = overlay(&f, &a, Op::Intersect);
            let outside = overlay(&f, &a, Op::Trim);
            rest = overlay(&rest, &f, Op::Trim);
            if !inside.elements().is_empty() {
                next.push((inside, i));
            }
            if !outside.elements().is_empty() {
                next.push((outside, k));
            }
        }
        if !rest.elements().is_empty() {
            next.push((rest, i));
        }
        faces = next;
    }
    faces
        .into_iter()
        .flat_map(|(f, k)| {
            overlay_parts(&f, &empty, Op::Weld)
                .into_iter()
                .map(move |p| (p, k))
        })
        .filter(|(p, _)| filled_area(p, FillRule::EvenOdd) > PIECE_MIN_AREA)
        .collect()
}

/// What shows of each of the `areas` (bottom first, even-odd): each with
/// the areas above it cut out; an area covered entirely is empty.
pub fn visible_parts(areas: &[BezPath]) -> Vec<BezPath> {
    use kurbo::Shape as _;
    let empty = BezPath::new();
    let mut out = Vec::with_capacity(areas.len());
    for (i, a) in areas.iter().enumerate() {
        let mut part = overlay(a, &empty, Op::Weld);
        for above in &areas[i + 1..] {
            if part.elements().is_empty() {
                break;
            }
            if part.bounding_box().intersect(above.bounding_box()).area() <= 0.0 {
                continue;
            }
            part = overlay(&part, above, Op::Trim);
        }
        if filled_area(&part, FillRule::EvenOdd) <= PIECE_MIN_AREA {
            part = BezPath::new();
        }
        out.push(part);
    }
    out
}

/// How an offset outline turns its corners.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Join {
    /// Sharp, the sides run on until they meet (very sharp corners, under
    /// about 9 degrees, are cut off).
    #[default]
    Miter,
    Round,
    /// Cut off straight.
    Bevel,
}

/// The smallest corner a mitred join keeps sharp, radians.
const MITER_MIN: f64 = 0.15;

/// Offset a closed path outward (positive) or inward (negative) by `d` mm,
/// with round corners. Used by Contour and outline-to-object.
pub fn offset(path: &BezPath, d: f64) -> BezPath {
    offset_with(path, d, Join::Round)
}

/// Offset a closed path outward (positive) or inward (negative) by `d` mm,
/// the corners turned as `join` says.
pub fn offset_with(path: &BezPath, d: f64, join: Join) -> BezPath {
    offset_filled(path, d, join, FillRule::EvenOdd)
}

/// Offset a closed path like [`offset_with`], its area read with `fill`:
/// text and other outlines filled with the nonzero rule have contours
/// that overlap (the strokes of a letter in many variable fonts), whose
/// overlaps the even-odd rule would take for holes, each given a contour
/// of its own (#2156).
pub fn offset_filled(path: &BezPath, d: f64, join: Join, fill: FillRule) -> BezPath {
    if !d.is_finite() {
        return BezPath::new();
    }
    let poly = offset_polygon_with(path, d, join, fill);
    fit_polygon_curves_with_sides(&poly, fit_tolerance(d), &moved_sides(path, d))
}

/// One of a run of contour steps `spacing` mm apart: `path` offset like
/// [`offset_filled`], kept within a tenth of the spacing of the true
/// offset. With the fixed tolerances (a fiftieth of a millimetre to
/// flatten, a twentieth to fit) a small ellipse with steps a twentieth
/// of a millimetre apart had each step off by up to the spacing itself,
/// each a little differently, so the steps wavered, bunched up and
/// showed bands (#5351).
pub fn offset_step(path: &BezPath, d: f64, spacing: f64, join: Join, fill: FillRule) -> BezPath {
    if !(d.is_finite() && spacing.is_finite()) {
        return BezPath::new();
    }
    // Never finer than a hundred-thousandth of the outline's size: far
    // under what shows, and the outline's pieces stay few enough to
    // offset quickly.
    let size = {
        let b = kurbo::Shape::bounding_box(path);
        b.width().max(b.height())
    };
    let floor = (size / 100_000.0).max(STEP_TOL_MIN);
    let tol = fit_tolerance(d).min(spacing.abs() / 10.0).max(floor);
    let poly = offset_polygon_within(path, d, join, fill, (tol / 2.0).min(TOL));
    fit_polygon_curves_with_sides(&poly, tol, &moved_sides(path, d))
}

/// The straight sides of `path` with how far out its offset puts them
/// (`d`), for [`fit_polygon_curves_with_sides`].
fn moved_sides(path: &BezPath, d: f64) -> MovedSides {
    let lines: Vec<kurbo::Line> = path
        .segments()
        .filter_map(|s| match s {
            kurbo::PathSeg::Line(l) if l.length() > 1e-9 => Some(l),
            _ => None,
        })
        .collect();
    let d = d.abs();
    // A grid of cells about twice the offset across (never so fine that
    // a long side covers too many), each listing the sides whose moved
    // copies may pass through it: text holds hundreds of sides, and
    // looking through them all for every piece of every step made a
    // contour on it half as slow again.
    let b = kurbo::Shape::bounding_box(path);
    let reach = d + FIT_TOL;
    let cell = (2.0 * reach).max(b.width().max(b.height()) / 256.0).max(1e-3);
    if !(cell.is_finite() && b.x0.is_finite() && b.y0.is_finite() && b.x1.is_finite() && b.y1.is_finite())
    {
        return MovedSides::none();
    }
    let mut grid: std::collections::HashMap<(i64, i64), Vec<u32>> = std::collections::HashMap::new();
    for (k, l) in lines.iter().enumerate() {
        let r = kurbo::Rect::from_points(l.p0, l.p1).inflate(reach, reach);
        let (x0, x1) = ((r.x0 / cell).floor() as i64, (r.x1 / cell).floor() as i64);
        let (y0, y1) = ((r.y0 / cell).floor() as i64, (r.y1 / cell).floor() as i64);
        for x in x0..=x1 {
            for y in y0..=y1 {
                grid.entry((x, y)).or_default().push(k as u32);
            }
        }
    }
    MovedSides { lines, d, cell, grid }
}

/// The straight sides of an outline and the distance its offset moved
/// them: a piece of the offset along one of them, at that distance, is a
/// side of the offset too, which stays a line.
struct MovedSides {
    lines: Vec<kurbo::Line>,
    d: f64,
    /// The sides near each cell of a grid `cell` across.
    cell: f64,
    grid: std::collections::HashMap<(i64, i64), Vec<u32>>,
}

impl MovedSides {
    /// No sides.
    fn none() -> Self {
        MovedSides { lines: Vec::new(), d: 0.0, cell: 1.0, grid: Default::default() }
    }

    /// Whether the piece from `a` to `b` runs along one of the sides,
    /// `d` from it and within its length, give or take `tol`.
    fn along(&self, a: Point, b: Point, tol: f64) -> bool {
        let ab = b - a;
        let lab = ab.hypot();
        if lab < 1e-12 {
            return false;
        }
        let mid = a.midpoint(b);
        let key = ((mid.x / self.cell).floor() as i64, (mid.y / self.cell).floor() as i64);
        let Some(near) = self.grid.get(&key) else {
            return false;
        };
        near.iter().any(|k| {
            let l = &self.lines[*k as usize];
            let v = l.p1 - l.p0;
            let lv = v.hypot();
            // Parallel, either way round.
            if (v.cross(ab) / (lv * lab)).abs() > 0.01 {
                return false;
            }
            let off = (mid - l.p0).cross(v) / lv;
            let t = (mid - l.p0).dot(v) / (lv * lv);
            (off.abs() - self.d).abs() <= tol && t > -0.01 && t < 1.01
        })
    }
}

/// The finest tolerance a contour step is fitted with, mm.
const STEP_TOL_MIN: f64 = 5e-4;

/// The area `path` fills read with `fill`, as straight-sided contours
/// with the outer ones turning one way and the holes the other (no
/// contour crossing another): several such areas put in one path fill
/// their union under the nonzero rule.
pub fn oriented_area(path: &BezPath, fill: FillRule) -> BezPath {
    use i_overlay::float::simplify::SimplifyShape;
    let clean = contours(path).simplify_shape(match fill {
        FillRule::EvenOdd => IFill::EvenOdd,
        FillRule::NonZero => IFill::NonZero,
    });
    from_shapes(clean)
}

/// Offset Path: `path` (its area read with `fill`) moved out by `d` mm
/// (in when negative), its corners turned as `join` says, then smoothed
/// by `smooth` mm: grown and shrunk back by that much with round corners,
/// which rounds every hollow (where two parts meet) and leaves the rest
/// as it was. With both zero, the area as one clean outline. The result
/// fills alike with either rule.
pub fn offset_smooth(path: &BezPath, d: f64, smooth: f64, join: Join, fill: FillRule) -> BezPath {
    if !(d.is_finite() && smooth.is_finite()) {
        return path.clone();
    }
    let d = d.clamp(-MAX_OFFSET, MAX_OFFSET);
    let smooth = smooth.clamp(0.0, MAX_OFFSET);
    let mut poly = if d.abs() > 1e-9 {
        offset_polygon_with(path, d, join, fill)
    } else {
        oriented_area(path, fill)
    };
    if smooth > 1e-9 && !poly.elements().is_empty() {
        poly = offset_polygon_with(&poly, smooth, Join::Round, FillRule::NonZero);
        // The round joins of the grown outline come as many tiny pieces,
        // which made shrinking it back most of the cost of a merge; thinned
        // to a hundredth of a millimetre first, it shrinks back eight times
        // as fast with the same outline (#4347).
        poly = thin_polygon(&poly, THIN_TOL);
        poly = offset_polygon_with(&poly, -smooth, Join::Round, FillRule::NonZero);
    }
    let tol = fit_tolerance(d.abs().max(smooth));
    fit_polygon_curves(&poly, tol)
}

/// The largest Offset Path distance or smoothing, mm.
pub const MAX_OFFSET: f64 = 1000.0;

/// How far, mm, [`thin_polygon`] may move an outline: a fifth of what
/// the curves fitted after it may stray ([`FIT_TOL`]).
const THIN_TOL: f64 = 0.01;

/// `poly`, a path of straight pieces, without the points that lie within
/// `tol` of the line through the points kept around them, ring by ring.
fn thin_polygon(poly: &BezPath, tol: f64) -> BezPath {
    let mut out = BezPath::new();
    for ring in polygons(poly) {
        let kept = simplify_points(&ring, tol);
        if kept.len() < 3 {
            continue;
        }
        out.move_to(kept[0]);
        for p in &kept[1..] {
            out.line_to(*p);
        }
        out.close_path();
    }
    out
}

/// The area `path` fills read with `fill`, in square units of its
/// coordinates: holes taken out, overlaps counted once. The curves are
/// flattened finely for the size of the path, so a circle's area comes
/// within a hundred-thousandth of pi r squared (#2599).
pub fn filled_area(path: &BezPath, fill: FillRule) -> f64 {
    use crate::geometry::Shape as _;
    use i_overlay::float::simplify::SimplifyShape;
    let b = path.bounding_box();
    let size = b.width().hypot(b.height());
    if !size.is_finite() || size <= 0.0 {
        return 0.0;
    }
    let tol = (size * 1e-6).max(1e-9);
    let mut rings: Vec<Vec<[f64; 2]>> = Vec::new();
    let mut cur: Vec<[f64; 2]> = Vec::new();
    kurbo::flatten(path.elements().iter().copied(), tol, &mut |el| match el {
        PathEl::MoveTo(p) => {
            if cur.len() >= 3 {
                rings.push(std::mem::take(&mut cur));
            } else {
                cur.clear();
            }
            cur.push([p.x, p.y]);
        }
        PathEl::LineTo(p) => cur.push([p.x, p.y]),
        _ => {}
    });
    if cur.len() >= 3 {
        rings.push(cur);
    }
    let clean = rings.simplify_shape(match fill {
        FillRule::EvenOdd => IFill::EvenOdd,
        FillRule::NonZero => IFill::NonZero,
    });
    // Outer contours turn one way and holes the other once simplified.
    clean
        .iter()
        .flatten()
        .map(|r| ring_area(r))
        .sum::<f64>()
        .abs()
}

/// The closed band `d` mm (taken as positive) to each side of an open
/// path's subpaths, with straight-cut ends, its corners `join`ed: the
/// contour of an open curve, which runs round both sides of it and is
/// closed across its ends, as the reference program draws it (#2577).
/// Empty for a path with nothing to stroke.
pub fn open_offset_band(path: &BezPath, d: f64, join: Join) -> BezPath {
    use i_overlay::mesh::float::stroke::offset::StrokeOffset;
    use i_overlay::mesh::float::style::{LineCap, LineJoin, StrokeStyle};
    let d = d.abs();
    if !d.is_finite() || d < 1e-9 {
        return BezPath::new();
    }
    let tol = (d / 50.0).clamp(1e-4, 0.02);
    // A line of very many nodes thinned first, as a closed outline is
    // before its offset (D#5257).
    let lines: Vec<Vec<[f64; 2]>> = polylines(path, tol)
        .into_iter()
        .map(|(pts, _)| {
            let pts = if pts.len() > DENSE_RING { crate::geometry::simplify(&pts, tol) } else { pts };
            pts.iter().map(|p| [p.x, p.y]).collect()
        })
        .collect();
    if lines.is_empty() {
        return BezPath::new();
    }
    let style = StrokeStyle::new(2.0 * d)
        .line_join(match join {
            Join::Miter => LineJoin::Miter(MITER_MIN),
            Join::Round => LineJoin::Round(0.05),
            Join::Bevel => LineJoin::Bevel,
        })
        .start_cap(LineCap::Butt)
        .end_cap(LineCap::Butt);
    fit_polygon_curves(&from_shapes(lines.stroke(style, false)), fit_tolerance(d))
}

/// How far the curves fitted to an offset by `d` mm may stray from it:
/// [`FIT_TOL`], and no more than a tenth of the offset. A round corner
/// of a small offset is an arc of that radius, and with the fixed
/// tolerance an arc of a tenth of a millimetre or two was within reach of
/// one or two straight lines, so a narrow round contour came out with its
/// corners cut off straight, each a little differently (#2176).
fn fit_tolerance(d: f64) -> f64 {
    FIT_TOL.min(d.abs() / 10.0).max(1e-6)
}

/// The area `path` (read with `fill`) covers as it slides along `v`: the
/// area itself, its copy moved by `v` and every place between, as a path
/// read with the even-odd rule. Each contour is swept along its runs of
/// edges facing `v`, and only within itself: a block shadow (#2156)
/// joined the end of one
/// letter to the start of the next. The curves of the outline and of its
/// moved copy are kept.
pub fn sweep(path: &BezPath, v: Vec2, fill: FillRule) -> BezPath {
    use i_overlay::float::simplify::SimplifyShape;
    if !(v.x.is_finite() && v.y.is_finite()) {
        return BezPath::new();
    }
    let rule = match fill {
        FillRule::EvenOdd => IFill::EvenOdd,
        FillRule::NonZero => IFill::NonZero,
    };
    // Clean contours: no crossings, outer contours turning one way and
    // holes the other, so the area winds once round every place in it and
    // never the other way.
    let clean = contours(path).simplify_shape(rule);
    let Some(first) = clean.first().and_then(|s| s.first()) else {
        return BezPath::new();
    };
    let turn = ring_area(first).signum();
    if v.hypot() < 1e-9 || turn == 0.0 {
        return recover_curves(&from_shapes(clean), &[path]);
    }
    let moved = |p: &[f64; 2]| [p[0] + v.x, p[1] + v.y];
    let mut all: Vec<Vec<[f64; 2]>> = Vec::new();
    for ring in clean.iter().flatten() {
        all.push(ring.clone());
        all.push(ring.iter().map(moved).collect());
        // A place between the area and its copy is in the band an edge
        // sweeps: the last edge the line back along `v` from it crosses
        // faces `v`, so the edges facing away from `v` add nothing. The
        // area lies on the left of an edge of a contour turning the
        // positive way, on its right otherwise. An edge along `v` (to a
        // millionth of a radian) sweeps no area: its band would only be
        // a line lying on others, which the overlay took minutes over
        // when many such edges lay end to end along a slanted side.
        let n = ring.len();
        let facing = |i: usize| {
            let (a, b) = (ring[i], ring[(i + 1) % n]);
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let across = turn * (dy * v.x - dx * v.y);
            across > ALONG_V * dx.hypot(dy) * v.hypot()
        };
        let faces: Vec<bool> = (0..n).map(facing).collect();
        // The edges facing `v` one after another sweep one band: their
        // run goes one way across `v` all along, so the run and its copy
        // bound a simple polygon. One band a run, not one a edge: with a
        // long offset the bands of single edges all cross one another,
        // and the overlay took minutes on a line of text.
        let Some(start) = (0..n).find(|&i| faces[i] && !faces[(i + n - 1) % n]) else {
            // Every edge or none faces `v` (only a degenerate contour).
            for i in (0..n).filter(|&i| faces[i]) {
                let (a, b) = (ring[i], ring[(i + 1) % n]);
                all.push(wound(vec![a, b, moved(&b), moved(&a)], turn));
            }
            continue;
        };
        let mut k = 0;
        while k < n {
            let i = (start + k) % n;
            if !faces[i] {
                k += 1;
                continue;
            }
            let mut run = vec![ring[i]];
            while k < n && faces[(start + k) % n] {
                run.push(ring[(start + k + 1) % n]);
                k += 1;
            }
            let mut band = run.clone();
            band.extend(run.iter().rev().map(moved));
            all.push(wound(band, turn));
        }
    }
    let empty: Vec<Vec<[f64; 2]>> = Vec::new();
    // Every piece winds the same way, so the places any of them covers
    // are those the nonzero rule fills.
    let union = all.overlay(&empty, OverlayRule::Subject, IFill::NonZero);
    let copy = crate::geometry::Affine::translate(v) * path.clone();
    recover_curves(&from_shapes(union), &[path, &copy])
}

/// Offset a closed path like [`offset`], round corners, but keep the
/// straight pieces the overlay library gives instead of fitting curves
/// to them: every point of the result is the offset's own, so the region
/// it bounds can be read as a polygon without losing the outside of its
/// curves (shape nesting needs a region that covers the grown outline).
pub fn offset_polygon(path: &BezPath, d: f64) -> BezPath {
    offset_polygon_with(path, d, Join::Round, FillRule::EvenOdd)
}

fn offset_polygon_with(path: &BezPath, d: f64, join: Join, fill: FillRule) -> BezPath {
    offset_polygon_within(path, d, join, fill, TOL)
}

/// [`offset_polygon_with`], `path` flattened within `tol` mm.
fn offset_polygon_within(path: &BezPath, d: f64, join: Join, fill: FillRule, tol: f64) -> BezPath {
    use i_overlay::float::simplify::SimplifyShape;
    use i_overlay::mesh::float::outline::offset::OutlineOffset;
    use i_overlay::mesh::float::style::{LineJoin, OutlineStyle};
    if !d.is_finite() {
        return BezPath::new();
    }
    let subj = thin_dense_rings(contours_within(path, tol), tol / 2.0);
    // Simplify guarantees orientation (outer CCW, holes CW) and no self-intersections.
    let mut clean = subj.simplify_shape(match fill {
        FillRule::EvenOdd => IFill::EvenOdd,
        FillRule::NonZero => IFill::NonZero,
    });
    let join_of = |join: Join| match join {
        Join::Miter => LineJoin::Miter(MITER_MIN),
        Join::Round => LineJoin::Round(0.05),
        Join::Bevel => LineJoin::Bevel,
    };
    // An outline of very many short pieces, offset far: each piece's
    // band overlaps those of all the pieces within the distance, and the
    // overlay's work grows with the square of their number (half a
    // minute and gigabytes for one step of a 40,000-node curve, which
    // froze the computer, D#5257). Offset it in growing stages instead:
    // a short first stage reaches only a few neighbours and fills the
    // fine notches, the outline it gives thins to far fewer points, and
    // so on. Round and mitred sides offset in stages land where one
    // offset puts them; the stages' round corners are drawn with as few
    // pieces as keep within a quarter of the tolerance. Bevelled corners
    // would be cut differently, so a bevelled offset only takes the first
    // short stages, where the difference stays under the tolerance.
    let points = |sh: &Vec<Vec<Vec<[f64; 2]>>>| sh.iter().flatten().map(|c| c.len()).sum::<usize>();
    let mut left = d.abs();
    if points(&clean) > HEAVY_OUTLINE {
        let sign = d.signum();
        let mut stage = tol.max(left / 256.0);
        let stage_max = if join == Join::Bevel { 2.0 * tol } else { f64::INFINITY };
        while left > stage * 1.5 && stage <= stage_max && points(&clean) > HEAVY_OUTLINE {
            let stage_join = match join {
                Join::Miter => LineJoin::Miter(MITER_MIN),
                _ => LineJoin::Round((2.0 * tol / stage).sqrt().clamp(0.05, 1.0)),
            };
            let grown = clean.outline(&OutlineStyle::new(sign * stage).line_join(stage_join));
            let rings: Vec<Vec<[f64; 2]>> = grown.into_iter().flatten().collect();
            clean = thin_dense_rings(rings, tol / 4.0).simplify_shape(IFill::NonZero);
            left -= stage;
            stage *= 2.0;
        }
    }
    let style = OutlineStyle::new(d.signum() * left).line_join(join_of(join));
    from_shapes(clean.outline(&style))
}

/// The points of an outline over which an offset goes in stages.
const HEAVY_OUTLINE: usize = 4000;

/// How far the curves an offset is fitted with may stray from it, mm:
/// well under what shows or prints.
const FIT_TOL: f64 = 0.05;

/// A piece this many times as long as the one next to it is a straight
/// side, not part of a curve.
const STRAIGHT_RATIO: f64 = 4.0;

/// How sharply a polygon must turn at a point, in degrees, for the point
/// to be a corner [`fit_polygon_curves`] keeps.
const CORNER_DEG: f64 = 35.0;

/// A straight side is tangent to the curve it meets when the polygon
/// turns no more at the join than this many times its turn at the
/// curve's next point: the first piece of a curve leaving a side along
/// it turns by half a step, the pieces after it by a whole one.
const TANGENT_TURN_RATIO: f64 = 1.5;

/// A path of straight pieces (an offset, as the overlay library gives it)
/// as curves: each contour split at its corners, and every smooth stretch
/// between them fitted with as few curves as keep within `accuracy` mm
/// (#821). A contour of fewer than four points stays as it is.
pub fn fit_polygon_curves(path: &BezPath, accuracy: f64) -> BezPath {
    fit_polygon_curves_with_sides(path, accuracy, &MovedSides::none())
}

/// [`fit_polygon_curves`] for an offset of an outline whose straight
/// sides are `sides`: the pieces of the offset along them stay lines with
/// their ends where they are. A short side between round parts (the
/// straight stretches of a rounded letter such as C or O in a collegiate
/// font) is not many times longer than the pieces round it, and was
/// thinned and fitted into the curves, bending every step of a contour
/// where the letter runs straight, the more so the farther out (#5534).
fn fit_polygon_curves_with_sides(path: &BezPath, accuracy: f64, sides: &MovedSides) -> BezPath {
    let mut out = BezPath::new();
    for mut pts in polygons(path) {
        while pts.len() > 1 && (pts[0] - pts[pts.len() - 1]).hypot() < 1e-9 {
            pts.pop();
        }
        // The ends of the pieces along a side of the outline.
        let mut side_end = vec![false; pts.len()];
        if !sides.lines.is_empty() && pts.len() > 2 {
            let n = pts.len();
            for j in 0..n {
                let (a, b) = (pts[j], pts[(j + 1) % n]);
                if (b - a).hypot() > 2.0 * accuracy && sides.along(a, b, accuracy) {
                    side_end[j] = true;
                    side_end[(j + 1) % n] = true;
                }
            }
        }
        // The points that matter within the tolerance: the overlay's
        // tiny joins between pieces would read as corners and sides.
        if pts.len() > 4 {
            let (few, kept) = simplify_ring_keeping(&pts, &side_end, accuracy * 0.5);
            if few.len() >= 3 {
                pts = few;
                side_end = kept;
            }
        }
        let n = pts.len();
        if n < 4 {
            if let Some((first, rest)) = pts.split_first() {
                out.move_to(*first);
                rest.iter().for_each(|p| out.line_to(*p));
                out.close_path();
            }
            continue;
        }
        let limit = CORNER_DEG.to_radians();
        // How sharply the polygon turns at point `i`, radians.
        let turn = |i: usize| {
            let a = pts[i] - pts[(i + n - 1) % n];
            let b = pts[(i + 1) % n] - pts[i];
            let (la, lb) = (a.hypot(), b.hypot());
            if la < 1e-12 || lb < 1e-12 {
                return std::f64::consts::PI;
            }
            (a.dot(b) / (la * lb)).clamp(-1.0, 1.0).acos()
        };
        let corner = |i: usize| {
            let a = pts[i] - pts[(i + n - 1) % n];
            let b = pts[(i + 1) % n] - pts[i];
            let (la, lb) = (a.hypot(), b.hypot());
            // Where a long straight side meets short pieces (a curve), the
            // side stays a line.
            let side = la > STRAIGHT_RATIO * lb || lb > STRAIGHT_RATIO * la;
            la < 1e-12 || lb < 1e-12 || side || turn(i) > limit || side_end[i]
        };
        // A corner the polygon hardly turns at, kept only because a
        // straight side meets a curve there, and turning no more than
        // the curve turns at its next point: the side is tangent to the
        // curve, which leaves the side along it, as a round contour
        // corner follows the side it rounds off (#1542). Where the join
        // turns more than the curve does after it, the side meets the
        // curve at an angle (a gentle corner of a warped outline), and
        // the curve keeps its own direction.
        let tangent_into =
            |i: usize| turn(i) <= limit && turn(i) <= TANGENT_TURN_RATIO * turn((i + 1) % n);
        let tangent_out_of =
            |i: usize| turn(i) <= limit && turn(i) <= TANGENT_TURN_RATIO * turn((i + n - 1) % n);
        let corners: Vec<usize> = (0..n).filter(|i| corner(*i)).collect();
        if corners.is_empty() {
            let fitted = fit_run(&pts, true, accuracy, (None, None));
            out.extend(
                fitted
                    .elements()
                    .iter()
                    .copied()
                    .filter(|e| !matches!(e, PathEl::ClosePath)),
            );
            out.close_path();
            continue;
        }
        // From corner to corner, all the way round.
        let start = corners[0];
        out.move_to(pts[start]);
        for (k, &c) in corners.iter().enumerate() {
            let next = corners[(k + 1) % corners.len()];
            let mut run = vec![pts[c]];
            let mut i = (c + 1) % n;
            loop {
                run.push(pts[i]);
                if i == next {
                    break;
                }
                i = (i + 1) % n;
            }
            if run.len() <= 2 {
                out.line_to(run[run.len() - 1]);
                continue;
            }
            // The curve starts along the side before it and ends along
            // the side after it, where those sides are straight.
            let start_along = tangent_into(c).then(|| pts[c] - pts[(c + n - 1) % n]);
            let end_along = tangent_out_of(next).then(|| pts[(next + 1) % n] - pts[next]);
            let fitted = fit_run(&run, false, accuracy, (start_along, end_along));
            out.extend(
                fitted
                    .elements()
                    .iter()
                    .copied()
                    .filter(|e| !matches!(e, PathEl::MoveTo(_))),
            );
        }
        out.close_path();
    }
    out
}

/// A closed ring of points thinned to those that matter within `tol`,
/// the points marked in `keep` kept where they are, each stretch between
/// them thinned on its own; with the marks of the points left.
fn simplify_ring_keeping(pts: &[Point], keep: &[bool], tol: f64) -> (Vec<Point>, Vec<bool>) {
    let n = pts.len();
    let Some(first) = keep.iter().position(|k| *k) else {
        let mut ring = pts.to_vec();
        ring.push(pts[0]);
        let mut few = crate::geometry::simplify(&ring, tol);
        few.pop();
        let marks = vec![false; few.len()];
        return (few, marks);
    };
    let mut out = vec![pts[first]];
    let mut marks = vec![true];
    let mut run = vec![pts[first]];
    for k in 1..=n {
        let i = (first + k) % n;
        run.push(pts[i]);
        if keep[i] {
            let thin = crate::geometry::simplify(&run, tol);
            for (m, p) in thin.iter().enumerate().skip(1) {
                out.push(*p);
                marks.push(m == thin.len() - 1);
            }
            run = vec![pts[i]];
        }
    }
    // The walk ends back at the first point.
    out.pop();
    marks.pop();
    (out, marks)
}

/// The points of each subpath of a path of straight pieces.
fn polygons(path: &BezPath) -> Vec<Vec<Point>> {
    let mut out: Vec<Vec<Point>> = Vec::new();
    for el in path.elements() {
        match *el {
            PathEl::MoveTo(p) => out.push(vec![p]),
            PathEl::LineTo(p) | PathEl::QuadTo(_, p) | PathEl::CurveTo(_, _, p) => {
                if let Some(last) = out.last_mut() {
                    last.push(p);
                }
            }
            PathEl::ClosePath => {}
        }
    }
    out
}

/// A run of points (a whole ring when `closed`) as a smooth curve
/// through them, fitted with as few curves as keep within `accuracy`
/// (kurbo's fitter merges curves, not lines); straight pieces when the
/// fit fails. An open run leaves its first point along `ends.0` and
/// arrives at its last along `ends.1`, where given: the directions of
/// the straight sides it joins, so the curve runs on from the side
/// instead of setting off at an angle to it (#1542).
fn fit_run(
    pts: &[Point],
    closed: bool,
    accuracy: f64,
    ends: (Option<Vec2>, Option<Vec2>),
) -> BezPath {
    use kurbo::simplify::{simplify_bezpath, SimplifyOptions};
    let mut smooth = crate::geometry::smooth_path(pts, closed);
    if !closed {
        aim_ends(&mut smooth, ends);
    }
    let options = SimplifyOptions::default();
    let fitted = simplify_bezpath(smooth.elements().iter().copied(), accuracy, &options);
    let sane = fitted.elements().len() > 1
        && fitted.elements().iter().all(|e| match *e {
            PathEl::MoveTo(p) | PathEl::LineTo(p) => p.is_finite(),
            PathEl::QuadTo(a, p) => a.is_finite() && p.is_finite(),
            PathEl::CurveTo(a, b, p) => a.is_finite() && b.is_finite() && p.is_finite(),
            PathEl::ClosePath => true,
        });
    if sane {
        return fitted;
    }
    let mut line = BezPath::new();
    if let Some((first, rest)) = pts.split_first() {
        line.move_to(*first);
        rest.iter().for_each(|p| line.line_to(*p));
    }
    line
}

/// Turn the first curve of an open smooth path to leave along `ends.0`
/// and its last to arrive along `ends.1`, where given, each handle kept
/// at its length (a third of the piece, as `smooth_path` lays them). A
/// direction too short to point anywhere is left alone.
fn aim_ends(path: &mut BezPath, ends: (Option<Vec2>, Option<Vec2>)) {
    let mut els: Vec<PathEl> = path.elements().to_vec();
    let unit = |v: Vec2| (v.hypot() > 1e-12).then(|| v / v.hypot());
    if let Some(t) = ends.0.and_then(unit) {
        let from = els.first().and_then(|e| match e {
            PathEl::MoveTo(p) => Some(*p),
            _ => None,
        });
        if let (Some(from), Some(PathEl::CurveTo(c1, _, _))) = (from, els.get_mut(1)) {
            let len = (*c1 - from).hypot();
            *c1 = from + t * len;
        }
    }
    if let Some(t) = ends.1.and_then(unit) {
        if let Some(PathEl::CurveTo(_, c2, p)) = els.last_mut() {
            let len = (*p - *c2).hypot();
            *c2 = *p - t * len;
        }
    }
    *path = BezPath::from_vec(els);
}

/// The area swept by a round or square nib of width `width` along a
/// polyline (the Eraser's band). A single point gives a dot.
pub fn stroke_band(points: &[Point], width: f64, square: bool) -> BezPath {
    use crate::geometry::Shape as _;
    use i_overlay::mesh::float::stroke::offset::StrokeOffset;
    use i_overlay::mesh::float::style::{LineCap, LineJoin, StrokeStyle};
    if points.is_empty() || width <= 0.0 {
        return BezPath::new();
    }
    let r = width / 2.0;
    if points.len() == 1 || points.iter().all(|p| (*p - points[0]).hypot() < 1e-9) {
        let c = points[0];
        return if square {
            crate::geometry::Rect::new(c.x - r, c.y - r, c.x + r, c.y + r).to_path(0.01)
        } else {
            crate::geometry::Circle::new(c, r).to_path(0.01)
        };
    }
    let pts: Vec<[f64; 2]> = points.iter().map(|p| [p.x, p.y]).collect();
    let style = if square {
        StrokeStyle::new(width)
            .line_join(LineJoin::Miter(MITER_MIN))
            .start_cap(LineCap::Square)
            .end_cap(LineCap::Square)
    } else {
        StrokeStyle::new(width)
            .line_join(LineJoin::Round(0.05))
            .start_cap(LineCap::Round(0.05))
            .end_cap(LineCap::Round(0.05))
    };
    from_shapes(pts.stroke(style, false))
}

/// The band an eraser nib of `width` sweeps along the pointer's `points`,
/// smoothed so the edge it leaves is smooth and has few nodes (#2831).
/// The points are taken as a hand drew them, shaky by up to `steady` mm
/// (about two screen pixels): the line through them is fitted with few
/// curves within that much, or within a twentieth of the width when it
/// is more, before it is stroked. The round nib's band is the fitted
/// line's stroke as curves (round caps and joins), its own overlaps
/// merged, so what it cuts out of an object keeps the band's arcs instead
/// of a polygon's many short sides; the square nib's band follows the
/// fitted line's flattening. A dot (one point, or all at one place) is
/// the nib itself.
pub fn eraser_band(points: &[Point], width: f64, square: bool, steady: f64) -> BezPath {
    if points.len() < 2 || width <= 0.0 || points.iter().all(|p| (*p - points[0]).hypot() < 1e-9) {
        return stroke_band(points, width, square);
    }
    let tol = steady.max(width / 20.0).max(1e-3);
    let line = smooth_line(points, tol);
    if square {
        let mut flat: Vec<Point> = Vec::new();
        kurbo::flatten(line.elements().iter().copied(), tol / 4.0, &mut |el| {
            if let PathEl::MoveTo(p) | PathEl::LineTo(p) = el {
                flat.push(p);
            }
        });
        return stroke_band(&flat, width, true);
    }
    let style = kurbo::Stroke::new(width)
        .with_caps(kurbo::Cap::Round)
        .with_join(kurbo::Join::Round);
    let raw = kurbo::stroke(
        line.iter(),
        &style,
        &kurbo::StrokeOpts::default(),
        (width / 200.0).max(1e-3),
    );
    let band = overlay_with(&raw, &BezPath::new(), Op::Weld, FillRule::NonZero);
    if band.elements().is_empty() {
        stroke_band(points, width, false)
    } else {
        band
    }
}

/// The pointer's `points` as one open line of few lines and curves, within
/// `tol` of them: the points that lie within `tol` of the line through
/// the ones kept around them are left out first (Ramer-Douglas-Peucker:
/// a shake turns sharply between close points, which a fit would keep as
/// corners), then the rest are fitted with curves where they bend.
fn smooth_line(points: &[Point], tol: f64) -> BezPath {
    let kept = simplify_points(points, tol);
    let mut poly = BezPath::new();
    poly.move_to(kept[0]);
    for p in &kept[1..] {
        poly.line_to(*p);
    }
    if kept.len() < 3 {
        return poly;
    }
    let fitted = crate::fit::fit_path(&poly, tol);
    if fitted.elements().is_empty() {
        poly
    } else {
        fitted
    }
}

/// `points` without those within `tol` of the line through the points
/// kept on either side (Ramer-Douglas-Peucker); the ends always stay.
fn simplify_points(points: &[Point], tol: f64) -> Vec<Point> {
    let n = points.len();
    if n < 3 {
        return points.to_vec();
    }
    let mut keep = vec![false; n];
    keep[0] = true;
    keep[n - 1] = true;
    let mut stack = vec![(0usize, n - 1)];
    while let Some((a, b)) = stack.pop() {
        if b <= a + 1 {
            continue;
        }
        let line = kurbo::Line::new(points[a], points[b]);
        let (mut far, mut at) = (0.0, a);
        for (i, p) in points.iter().enumerate().take(b).skip(a + 1) {
            let d = if line.length() < 1e-12 {
                (*p - points[a]).hypot()
            } else {
                use kurbo::ParamCurveNearest as _;
                line.nearest(*p, 1e-9).distance_sq.sqrt()
            };
            if d > far {
                far = d;
                at = i;
            }
        }
        if far > tol {
            keep[at] = true;
            stack.push((a, at));
            stack.push((at, b));
        }
    }
    points
        .iter()
        .zip(keep)
        .filter_map(|(p, k)| k.then_some(*p))
        .collect()
}

/// Area swept by a calligraphic nib along a path: an ellipse of width
/// `width` along `nib_angle_deg` and `width * stretch` across it. Each
/// flattened segment contributes the parallelogram the nib's support
/// sweeps, each vertex the nib itself; the union of them is the outline
/// (open subpaths get nib-shaped ends). `stretch` 1 is the round pen.
pub fn calligraphic_band(path: &BezPath, width: f64, stretch: f64, nib_angle_deg: f64) -> BezPath {
    calligraphic_band_capped(path, width, stretch, nib_angle_deg, crate::style::LineCap::Round)
}

/// [`calligraphic_band`] with the outline's line caps at the ends of open
/// subpaths: round ones are the nib itself; butt ones end flat where the
/// nib's edge passes the end point, and square ones as far again as the
/// nib reaches along the line. A nib stretched along a line ended in
/// points that ran past it by half the nib's width, whatever the caps
/// (#5427: lines of a file, butt-ended there, came out longer and
/// pointed).
pub fn calligraphic_band_capped(
    path: &BezPath,
    width: f64,
    stretch: f64,
    nib_angle_deg: f64,
    cap: crate::style::LineCap,
) -> BezPath {
    use crate::style::LineCap;
    if width <= 0.0 {
        return BezPath::new();
    }
    let a = width / 2.0;
    let b = a * stretch.clamp(0.01, 1.0);
    let ang = nib_angle_deg.to_radians();
    let e1 = [ang.cos(), ang.sin()];
    let e2 = [-ang.sin(), ang.cos()];
    // Polylines of every subpath, closed ones with the first point
    // repeated: within 0.05 mm, finer on a small path. A ring 10 mm
    // across came out a polygon of two dozen sides when zoomed in
    // (#6057).
    let lines = polylines(path, band_tolerance(path));
    let ellipse = |c: Point| -> Vec<[f64; 2]> {
        (0..48)
            .map(|i| {
                let t = i as f64 / 48.0 * std::f64::consts::TAU;
                let (x, y) = (a * t.cos(), b * t.sin());
                [c.x + x * e1[0] + y * e2[0], c.y + x * e1[1] + y * e2[1]]
            })
            .collect()
    };
    // Half the nib's reach along the unit direction `u`.
    let reach = |u: [f64; 2]| -> f64 {
        let (u1, u2) = (u[0] * e1[0] + u[1] * e1[1], u[0] * e2[0] + u[1] * e2[1]);
        ((a * u1).powi(2) + (b * u2).powi(2)).sqrt()
    };
    let flat = cap != LineCap::Round;
    let mut polys: Vec<Vec<[f64; 2]>> = Vec::new();
    for (line, closed) in &lines {
        let last = line.len().saturating_sub(1);
        for (i, p) in line.iter().enumerate() {
            let end = !*closed && (i == 0 || i == last);
            if !(flat && end) {
                polys.push(ellipse(*p));
            }
            let Some(q) = line.get(i + 1) else {
                continue;
            };
            let d = *q - *p;
            let len = d.hypot();
            if len < 1e-9 {
                continue;
            }
            let n = [-d.y / len, d.x / len];
            // Support half-width of the ellipse along n.
            let (ne1, ne2) = (n[0] * e1[0] + n[1] * e1[1], n[0] * e2[0] + n[1] * e2[1]);
            let h = ((a * ne1).powi(2) + (b * ne2).powi(2)).sqrt();
            if h < 1e-9 {
                continue;
            }
            // The point of the nib that touches its support line: the
            // band's edge runs through it, not through `n * h`. The two
            // differ along the segment for a slanted flat nib (by up to
            // half its width), which set each segment's band off from its
            // neighbours' and the nibs at the joints: a stroke edged with
            // steps and teeth (#2334).
            let o = [
                (a * a * ne1 * e1[0] + b * b * ne2 * e2[0]) / h,
                (a * a * ne1 * e1[1] + b * b * ne2 * e2[1]) / h,
            ];
            // Square caps carry the open ends on by the nib's reach.
            let (mut p, mut q) = (*p, *q);
            if cap == LineCap::Square && !*closed {
                let u = [d.x / len, d.y / len];
                let r = reach(u);
                if i == 0 {
                    p -= Vec2::new(u[0] * r, u[1] * r);
                }
                if i + 1 == last {
                    q += Vec2::new(u[0] * r, u[1] * r);
                }
            }
            polys.push(vec![
                [p.x + o[0], p.y + o[1]],
                [q.x + o[0], q.y + o[1]],
                [q.x - o[0], q.y - o[1]],
                [p.x - o[0], p.y - o[1]],
            ]);
        }
    }
    // Consistent orientation so the non-zero union adds up.
    for poly in polys.iter_mut() {
        let area: f64 = poly
            .iter()
            .zip(poly.iter().cycle().skip(1))
            .map(|(p, q)| p[0] * q[1] - q[0] * p[1])
            .sum();
        if area < 0.0 {
            poly.reverse();
        }
    }
    let empty: Vec<Vec<[f64; 2]>> = Vec::new();
    from_shapes(polys.overlay(&empty, OverlayRule::Subject, IFill::NonZero))
}

/// How closely [`calligraphic_band`] follows `path`: 0.05 mm, or one
/// five-thousandth of the path's size when that is finer (down to
/// 0.0005 mm).
fn band_tolerance(path: &BezPath) -> f64 {
    use kurbo::Shape as _;
    let b = path.bounding_box();
    let size = b.width().max(b.height());
    if !size.is_finite() {
        return 0.05;
    }
    (size / 5000.0).clamp(0.0005, 0.05)
}

/// The polylines of every subpath (flattened to `tol`), closed ones with
/// the first point repeated at the end.
fn polylines(path: &BezPath, tol: f64) -> Vec<(Vec<Point>, bool)> {
    let mut lines: Vec<(Vec<Point>, bool)> = Vec::new();
    let mut cur: Vec<Point> = Vec::new();
    kurbo::flatten(path.elements().iter().copied(), tol, &mut |el| match el {
        PathEl::MoveTo(p) => {
            if cur.len() >= 2 {
                lines.push((std::mem::take(&mut cur), false));
            } else {
                cur.clear();
            }
            cur.push(p);
        }
        PathEl::LineTo(p) => cur.push(p),
        PathEl::ClosePath => {
            if let Some(f) = cur.first().copied() {
                cur.push(f);
            }
            if cur.len() >= 2 {
                lines.push((std::mem::take(&mut cur), true));
            } else {
                cur.clear();
            }
        }
        _ => {}
    });
    if cur.len() >= 2 {
        lines.push((cur, false));
    }
    lines
}

/// Total length of a path's flattened subpaths.
pub fn path_length(path: &BezPath) -> f64 {
    polylines(path, 0.05)
        .iter()
        .map(|(l, _)| l.windows(2).map(|w| (w[1] - w[0]).hypot()).sum::<f64>())
        .sum()
}

/// Where along the path (0 to 1, by length over all subpaths) the point
/// nearest to `p` is, its distance and which side of the path's direction
/// `p` is on (true: left).
pub fn locate_on_path(path: &BezPath, p: Point) -> Option<(f64, f64, bool)> {
    let lines = polylines(path, 0.05);
    let total: f64 = lines
        .iter()
        .map(|(l, _)| l.windows(2).map(|w| (w[1] - w[0]).hypot()).sum::<f64>())
        .sum();
    if total <= 1e-12 {
        return None;
    }
    let mut best: Option<(f64, f64, bool)> = None;
    let mut run = 0.0;
    for (line, _) in &lines {
        for w in line.windows(2) {
            let (a, b) = (w[0], w[1]);
            let d = b - a;
            let len2 = d.x * d.x + d.y * d.y;
            if len2 <= 1e-18 {
                continue;
            }
            let len = len2.sqrt();
            let u = (((p - a).x * d.x + (p - a).y * d.y) / len2).clamp(0.0, 1.0);
            let q = a + d * u;
            let dist = (p - q).hypot();
            if best.map(|(_, bd, _)| dist < bd).unwrap_or(true) {
                let cross = d.x * (p - a).y - d.y * (p - a).x;
                best = Some(((run + u * len) / total, dist, cross >= 0.0));
            }
            run += len;
        }
    }
    best
}

/// The point `t` of the way along the path (0 to 1, by length over all
/// subpaths) and the unit normal to the left of its direction there.
pub fn point_on_path(path: &BezPath, t: f64) -> Option<(Point, [f64; 2])> {
    let lines = polylines(path, 0.05);
    let total: f64 = lines
        .iter()
        .map(|(l, _)| l.windows(2).map(|w| (w[1] - w[0]).hypot()).sum::<f64>())
        .sum();
    if total <= 1e-12 {
        return None;
    }
    let want = t.clamp(0.0, 1.0) * total;
    let mut run = 0.0;
    let mut last = None;
    for (line, _) in &lines {
        for w in line.windows(2) {
            let d = w[1] - w[0];
            let len = d.hypot();
            if len <= 1e-12 {
                continue;
            }
            let n = [-d.y / len, d.x / len];
            if run + len >= want {
                let u = ((want - run) / len).clamp(0.0, 1.0);
                return Some((w[0] + d * u, n));
            }
            run += len;
            last = Some((w[1], n));
        }
    }
    last
}

/// Whether the path is one closed loop: a single subpath that is closed,
/// so its end runs on into its start (an ellipse, a rectangle, a closed
/// curve). A variable outline's reach then eases across the seam and a
/// width node slides round past it (#1322).
pub fn is_single_loop(path: &BezPath) -> bool {
    let els = path.elements();
    let moves = els
        .iter()
        .filter(|e| matches!(e, PathEl::MoveTo(_)))
        .count();
    moves == 1 && matches!(els.last(), Some(PathEl::ClosePath))
}

/// The stretches of the flattened path `lines` (`total` long), from one
/// width node to the next, made only of straight sides: no bend between
/// the nodes but corners, wherever on the sides the nodes stand. On one
/// closed loop (`closed`) the stretch from the last node across the seam
/// to the first counts too, its end past `total`. As lengths along the
/// whole path.
fn straight_spans(
    lines: &[(Vec<Point>, bool)],
    nodes: &[crate::style::WidthNode],
    total: f64,
    closed: bool,
) -> Vec<(f64, f64)> {
    // A turn past this (radians) is a corner, as for the joins.
    const CORNER: f64 = 0.5;
    if nodes.len() < 2 || total <= 1e-12 {
        return Vec::new();
    }
    let near = (total * 0.002).max(0.05);
    // Every bend of the polyline, and whether it is a corner (the ends of
    // an open subpath and the breaks between subpaths count as corners).
    let mut bends: Vec<(f64, bool)> = Vec::new();
    let mut run = 0.0;
    for (line, closed) in lines {
        let pts: Vec<Point> = line
            .iter()
            .copied()
            .fold(Vec::new(), |mut v: Vec<Point>, p| {
                if v.last().is_none_or(|q| (p - *q).hypot() > 1e-12) {
                    v.push(p);
                }
                v
            });
        let lens: Vec<f64> = pts.windows(2).map(|w| (w[1] - w[0]).hypot()).collect();
        let len: f64 = lens.iter().sum();
        let turn = |a: Point, b: Point, c: Point| {
            let (u, v) = (b - a, c - b);
            u.cross(v).atan2(u.dot(v)).abs()
        };
        if *closed && pts.len() >= 3 {
            let n = pts.len();
            let (first, last) = (pts[0], pts[n - 1]);
            // The seam: the last point may repeat the first.
            let before = if (last - first).hypot() <= 1e-9 { pts[n - 2] } else { last };
            let t = turn(before, first, pts[1]);
            bends.push((run, t >= CORNER));
            bends.push((run + len, t >= CORNER));
        } else {
            bends.push((run, true));
            bends.push((run + len, true));
        }
        let mut s = run;
        for k in 1..pts.len().saturating_sub(1) {
            s += lens[k - 1];
            let t = turn(pts[k - 1], pts[k], pts[k + 1]);
            if t > 1e-6 {
                bends.push((s, t >= CORNER));
            }
        }
        run += len;
    }
    let mut at: Vec<f64> = nodes.iter().map(|n| n.at.clamp(0.0, 1.0) * total).collect();
    at.sort_by(|a, b| a.total_cmp(b));
    // Only corners between `a` and `b` (`b` past `total` across the
    // seam): a gentle bend is a curve, where the reach eases. A corner
    // must be among them or at a node: between two nodes partway along
    // one straight side the reach still eases (#492).
    let straight = |a: f64, b: f64| {
        let mut corners = 0;
        b - a > 2.0 * near
            && bends.iter().all(|(x, corner)| {
                let x = if *x < a - near { x + total } else { *x };
                let x = if x > b + near { x - total } else { x };
                if *corner && x >= a - near && x <= b + near {
                    corners += 1;
                }
                *corner || x <= a + near || x >= b - near
            })
            && corners > 0
    };
    let mut spans: Vec<(f64, f64)> = at
        .windows(2)
        .map(|w| (w[0], w[1]))
        .filter(|(a, b)| straight(*a, *b))
        .collect();
    // Corner nodes only were taken before: a node partway along a side,
    // or a side between two nodes running on past a corner, or the side
    // across the seam of a closed shape, still bowed (#5065).
    if let (true, Some(&first), Some(&last)) = (closed, at.first(), at.last()) {
        if straight(last, first + total) {
            spans.push((last, first + total));
        }
    }
    spans
}

/// The area of a variable-width outline: every segment of the flattened
/// path widened by the reach `width_at` gives at its ends (left and right
/// separately), joined with wedges at the corners; butt ends.
pub fn variable_band(path: &BezPath, base: f64, nodes: &[crate::style::WidthNode]) -> BezPath {
    variable_band_within(path, base, nodes, 0.05, crate::style::LineCap::Butt)
}

/// [`variable_band`] with the path flattened to `tol` (mm): finer for a
/// band that is kept as an object and fitted to curves, so the corners
/// at the joins of the short lines stay small (#627). The ends of an
/// open subpath take the outline's `cap`: a round cap is a half circle
/// across the reach there, a square one a box half as deep as it is
/// wide; a variable width kept them square before (#2390).
pub fn variable_band_within(
    path: &BezPath,
    base: f64,
    nodes: &[crate::style::WidthNode],
    tol: f64,
    cap: crate::style::LineCap,
) -> BezPath {
    variable_band_joined(
        path,
        base,
        nodes,
        tol,
        cap,
        crate::style::LineJoin::Round,
        f64::INFINITY,
    )
}

/// [`variable_band_within`] with the outline's corners joined as `join`
/// says: a mitre comes to a sharp point (bevelled where it would reach
/// past `miter_ratio` times the reach), a bevel cuts the corner off, a
/// round join rounds it. Every corner was rounded before, so a variable
/// outline on a sharp corner lost its point (#5065).
pub fn variable_band_joined(
    path: &BezPath,
    base: f64,
    nodes: &[crate::style::WidthNode],
    tol: f64,
    cap: crate::style::LineCap,
    join: crate::style::LineJoin,
    miter_ratio: f64,
) -> BezPath {
    let lines = polylines(path, tol.max(1e-4));
    let total: f64 = lines
        .iter()
        .map(|(l, _)| l.windows(2).map(|w| (w[1] - w[0]).hypot()).sum::<f64>())
        .sum();
    if total <= 1e-12 {
        return BezPath::new();
    }
    // One closed loop has no ends: the reach runs on across its seam
    // (#1322).
    let closed = is_single_loop(path);
    let eased = |s: f64| crate::style::width_around(base, nodes, s / total, closed);
    // A lone node on a loop tapers to the base width half way round: that
    // point counts as a node for the straight sides, else every side
    // between the two bowed (#5065).
    let with_anchor: Vec<crate::style::WidthNode> = nodes
        .iter()
        .copied()
        .chain(crate::style::loop_anchor(base, nodes, closed))
        .collect();
    let straight = straight_spans(&lines, &with_anchor, total, closed);
    // Between two width nodes along straight sides the reach changes
    // evenly, so the band's edges run straight; eased there they bowed in
    // and out (#5065). Elsewhere it eases in and out (#492).
    let reach = |s: f64| {
        let span = straight.iter().find_map(|&(a, b)| {
            [s, s + total]
                .into_iter()
                .find(|t| *t >= a && *t <= b)
                .map(|t| (a, b, t))
        });
        match span {
            Some((a, b, t)) if b - a > 1e-9 => {
                let wrap = |x: f64| if x > total { x - total } else { x };
                let ((la, ra), (lb, rb)) = (eased(wrap(a)), eased(wrap(b)));
                let u = (t - a) / (b - a);
                (la + (lb - la) * u, ra + (rb - ra) * u)
            }
            _ => eased(s),
        }
    };
    // Short pieces so the width can change along long straight segments,
    // split at the nodes so their reach is met exactly.
    let step = (total / 256.0).max(0.05);
    let mut marks: Vec<f64> = with_anchor
        .iter()
        .map(|n| n.at.clamp(0.0, 1.0) * total)
        .collect();
    marks.sort_by(|a, b| a.total_cmp(b));
    // Between neighbouring nodes whose reach differs the width eases in
    // and out: sampled finely there, however short the span, so the band
    // curves smoothly instead of running in a few straight pieces (#492).
    let mut ends = vec![0.0];
    ends.extend(marks.iter().copied());
    ends.push(total);
    let mut eased = Vec::new();
    for w in ends.windows(2) {
        let (a, b) = (w[0], w[1]);
        let ((la, ra), (lb, rb)) = (reach(a), reach(b));
        if b - a <= 1e-9 || (la, ra) == (lb, rb) {
            continue;
        }
        // Enough samples that the straight pieces stay within
        // `EASE_TOL` of the eased edge however far the reach changes: a
        // smoothstep from `0` to `dw` over a span bends at most
        // `6 dw / span^2`, and a piece `h` long strays `h^2 / 8` of that
        // (#776). The monotone cubic through a run of nodes may leave a
        // node at up to three times the span's mean slope, bending at
        // most four times as much (#2547).
        const EASE_TOL: f64 = 0.005;
        let dw = (la - lb).abs().max((ra - rb).abs());
        let steps = ((24.0 * dw / (8.0 * EASE_TOL)).sqrt().ceil() as usize).clamp(48, 512);
        eased.extend((1..steps).map(|i| a + (b - a) * i as f64 / steps as f64));
    }
    marks.extend(eased);
    marks.sort_by(|a, b| a.total_cmp(b));
    // A bend of the flattened path below this (radians) is part of a
    // curve: the normal turns through it smoothly, the pieces on both
    // sides sharing the halfway normal at the bend. Past it, a corner,
    // joined with a round fan on its outer side.
    const SMOOTH_TURN: f64 = 0.5;
    // Fine enough that a fan's chords, and the far edges of pieces whose
    // normal turns, stay within `FAN_TOL` of the arc they stand for,
    // however wide the reach (#776).
    const FAN_TOL: f64 = 0.005;
    let per_turn = |len: f64| 2.0 * (1.0 - (FAN_TOL / len).min(1.0)).acos();
    let turn_between =
        |a: [f64; 2], b: [f64; 2]| (a[0] * b[1] - a[1] * b[0]).atan2(a[0] * b[0] + a[1] * b[1]);
    // The widest reach anywhere, for how finely a turning normal is
    // followed.
    let widest = nodes
        .iter()
        .flat_map(|n| [n.left, n.right])
        .chain([base / 2.0])
        .filter(|r| r.is_finite())
        .fold(0.0, f64::max);
    let mut polys: Vec<Vec<[f64; 2]>> = Vec::new();
    let mut run = 0.0;
    for (line, closed) in &lines {
        let run_start = run;
        // The segments of the polyline (empty ones left out, the next one
        // starting where the last one ended) with their unit normal, to
        // the left.
        let mut segs: Vec<(Point, Point, [f64; 2])> = Vec::new();
        for w in line.windows(2) {
            let a = segs.last().map_or(w[0], |s| s.1);
            let b = w[1];
            let d = b - a;
            let len = d.hypot();
            if len > 1e-12 {
                segs.push((a, b, [-d.y / len, d.x / len]));
            }
        }
        let count = segs.len();
        // The segment after segment `j`, across the bend at its end
        // (round the seam of a closed subpath too).
        let after = |j: usize| -> Option<usize> {
            if j + 1 < count {
                Some(j + 1)
            } else if *closed && count > 1 {
                Some(0)
            } else {
                None
            }
        };
        // The normal at each segment's start and end. Across a slight bend
        // both segments take the halfway normal, computed once, so their
        // pieces meet exactly: `smooth[j]` says the bend at the end of
        // segment `j` is one. A segment's own normal for all its pieces
        // let their far ends zigzag where a reach wider than the curve's
        // radius runs past its centre: a staircase edge and loose slivers
        // (a closed loop with a wide inner reach, a live test of 0.41).
        let mut ends: Vec<([f64; 2], [f64; 2])> = segs.iter().map(|s| (s.2, s.2)).collect();
        let mut smooth = vec![false; count];
        for j in 0..count {
            let Some(k) = after(j) else {
                continue;
            };
            let (Some(a), Some(b)) = (segs.get(j).map(|s| s.2), segs.get(k).map(|s| s.2)) else {
                continue;
            };
            if turn_between(a, b).abs() >= SMOOTH_TURN {
                continue;
            }
            // Each normal weighted by the other segment's length: the
            // normal of the circle through the bend and its neighbours,
            // which points at the curve's centre where the plain halfway
            // normal of two segments of different lengths missed it, and
            // the pieces' far ends near the centre came out ragged.
            let len = |s: Option<&(Point, Point, [f64; 2])>| s.map_or(1.0, |s| (s.1 - s.0).hypot());
            let (la, lb) = (len(segs.get(j)), len(segs.get(k)));
            let m = [a[0] * lb + b[0] * la, a[1] * lb + b[1] * la];
            let ml = m[0].hypot(m[1]);
            if ml <= 1e-12 {
                continue;
            }
            let m = [m[0] / ml, m[1] / ml];
            if let Some(e) = ends.get_mut(j) {
                e.1 = m;
            }
            if let Some(e) = ends.get_mut(k) {
                e.0 = m;
            }
            if let Some(s) = smooth.get_mut(j) {
                *s = true;
            }
        }
        // Resampled points with their length along the whole path and
        // their normal, eased from the segment's start normal to its end
        // normal, and whether a piece joins them to the point before (not
        // across a corner, where a fan joins them). Each point is worked
        // out once and shared by the two pieces either side of it:
        // computed piece by piece, rounding tilted them apart, and the
        // union left cracks between them that showed as spikes and holes
        // (#627).
        let mut pts: Vec<(Point, f64, [f64; 2], bool)> = Vec::new();
        let mut seg_end: Vec<f64> = Vec::with_capacity(count);
        for (j, &(a, b, n)) in segs.iter().enumerate() {
            let (n0, n1) = ends.get(j).copied().unwrap_or((n, n));
            let len = (b - a).hypot();
            let swing = turn_between(n0, n1).abs();
            let by_len = (len / step).ceil();
            let by_turn = (swing / per_turn(widest).max(1e-3)).ceil();
            let k = (by_len.max(by_turn) as usize).clamp(1, 4096);
            let mut cuts: Vec<f64> = (1..k).map(|i| i as f64 / k as f64).collect();
            cuts.extend(
                marks
                    .iter()
                    .filter(|m| **m > run + 1e-9 && **m < run + len - 1e-9)
                    .map(|m| (m - run) / len),
            );
            cuts.sort_by(|x, y| x.total_cmp(y));
            let normal_at = |u: f64| {
                let m = [n0[0] + (n1[0] - n0[0]) * u, n0[1] + (n1[1] - n0[1]) * u];
                let ml = m[0].hypot(m[1]);
                if ml <= 1e-12 {
                    n0
                } else {
                    [m[0] / ml, m[1] / ml]
                }
            };
            // After a slight bend the segment starts at the last point.
            let joined = j > 0 && smooth.get(j - 1).copied().unwrap_or(false);
            if !joined {
                pts.push((a, run, n0, false));
            }
            for u in cuts {
                pts.push((a + (b - a) * u, run + u * len, normal_at(u), true));
            }
            let end = run + len;
            pts.push((b, end, n1, true));
            seg_end.push(end);
            run = end;
        }
        // How far each side may reach from each point: no further than
        // where its normal meets the normal of a point next to it, the
        // curve's centre there. Past it the piece between them crossed
        // over into a bow tie, whose halves wind opposite ways and
        // cancelled other pieces in the union (holes, and a staircase
        // standing out past the far side of a loop); a reach that wide
        // fills the inside of the curve up to its centre instead. Worked
        // out per point, so the pieces either side keep sharing their
        // edge.
        let mut room = vec![[f64::INFINITY; 2]; pts.len()];
        for k in 1..pts.len() {
            let (Some(&(p, _, mp, _)), Some(&(q, _, mq, true))) = (pts.get(k - 1), pts.get(k))
            else {
                continue;
            };
            for (side, sign) in [(0, 1.0), (1, -1.0)] {
                let (dp, dq) = ([mp[0] * sign, mp[1] * sign], [mq[0] * sign, mq[1] * sign]);
                if let Some((t, u)) = rays_meet(p, dp, q, dq) {
                    if let Some(r) = room.get_mut(k - 1) {
                        r[side] = r[side].min(t);
                    }
                    if let Some(r) = room.get_mut(k) {
                        r[side] = r[side].min(u);
                    }
                }
            }
        }
        // Round the seam of a smooth loop the first point and the last are
        // one.
        if *closed && smooth.last().copied().unwrap_or(false) {
            if let (Some(&f), Some(&l)) = (room.first(), room.last()) {
                let both = [f[0].min(l[0]), f[1].min(l[1])];
                if let Some(r) = room.first_mut() {
                    *r = both;
                }
                if let Some(r) = room.last_mut() {
                    *r = both;
                }
            }
        }
        for k in 1..pts.len() {
            let (Some(&(p, s0, m0, _)), Some(&(q, s1, m1, true))) = (pts.get(k - 1), pts.get(k))
            else {
                continue;
            };
            let (Some(rp), Some(rq)) = (room.get(k - 1), room.get(k)) else {
                continue;
            };
            let (l0, r0) = reach(s0);
            let (l1, r1) = reach(s1);
            // Where this piece's own normals meet on a side both reach
            // past: its far edge runs out to that point, so the pieces
            // whose room ends a little short of it leave no slit there.
            let tip = |sign: f64, a: f64, b: f64| {
                let (dp, dq) = ([m0[0] * sign, m0[1] * sign], [m1[0] * sign, m1[1] * sign]);
                rays_meet(p, dp, q, dq)
                    .filter(|(t, u)| a >= *t && b >= *u)
                    .map(|(t, _)| [p.x + dp[0] * t, p.y + dp[1] * t])
            };
            let (left_tip, right_tip) = (tip(1.0, l0, l1), tip(-1.0, r0, r1));
            let (l0, r0, l1, r1) = (l0.min(rp[0]), r0.min(rp[1]), l1.min(rq[0]), r1.min(rq[1]));
            // The ends of the piece on the path are corners too: a join's
            // fan starts there, and a point of it in the middle of an edge
            // left a crack after rounding.
            let mut poly = vec![[p.x + m0[0] * l0, p.y + m0[1] * l0]];
            poly.extend(left_tip);
            poly.extend([
                [q.x + m1[0] * l1, q.y + m1[1] * l1],
                [q.x, q.y],
                [q.x - m1[0] * r1, q.y - m1[1] * r1],
            ]);
            poly.extend(right_tip);
            poly.extend([[p.x - m0[0] * r0, p.y - m0[1] * r0], [p.x, p.y]]);
            // A side of no reach repeats the point on the path.
            poly.dedup();
            if poly.first() == poly.last() {
                poly.pop();
            }
            polys.push(poly);
        }
        // Round joins at the corners (and at a corner on the seam of a
        // closed subpath): a fan from one normal to the next on the
        // outer side of the turn. The inner side is covered by the two
        // pieces themselves; a fan there, as wide as the reach at the
        // corner, stood out past a reach that falls away after the
        // corner and left a notch where it met the band (#776).
        for j in 0..count {
            let Some(k) = after(j) else {
                continue;
            };
            let (Some(&(_, c, a)), Some(&(_, _, b)), Some(&sc)) =
                (segs.get(j), segs.get(k), seg_end.get(j))
            else {
                continue;
            };
            let turn = turn_between(a, b);
            if turn.abs() < SMOOTH_TURN {
                continue;
            }
            let (l, r) = reach(sc);
            let a0 = a[1].atan2(a[0]);
            // A left turn has its outer side on the right.
            let (sign, len) = if turn > 0.0 { (-1.0, r) } else { (1.0, l) };
            if len <= 0.0 {
                continue;
            }
            let from = [c.x + sign * a[0] * len, c.y + sign * a[1] * len];
            let to = [c.x + sign * b[0] * len, c.y + sign * b[1] * len];
            // A mitre's point lies along the halfway normal, 1 / cos of
            // half the turn times the reach away.
            let half = (turn.abs() / 2.0).cos();
            let mid = [a[0] + b[0], a[1] + b[1]];
            let ml = mid[0].hypot(mid[1]);
            match join {
                crate::style::LineJoin::Miter if half > 1e-9 && ml > 1e-12 => {
                    let ratio = 1.0 / half;
                    // Where the reach changes towards the corner the outer
                    // edges run slanted: the point is where the two edges,
                    // run on, meet. Along the halfway normal it stood off
                    // them and each edge bent at the corner (#5065).
                    let side = |s: f64| {
                        // Round the seam of a closed subpath.
                        let span = run - run_start;
                        let s = if *closed && s > run {
                            s - span
                        } else if *closed && s < run_start {
                            s + span
                        } else {
                            s.clamp(run_start, run)
                        };
                        let (l, r) = reach(s);
                        if sign < 0.0 {
                            r
                        } else {
                            l
                        }
                    };
                    let h = (step / 8.0).max(1e-6);
                    let slopes = ((len - side(sc - h)) / h, (side(sc + h) - len) / h);
                    match slanted_mitre(c, a, b, sign, len, slopes, miter_ratio) {
                        Some(Some(tip)) => {
                            polys.push(vec![[c.x, c.y], from, tip, to]);
                            continue;
                        }
                        Some(None) => {
                            polys.push(vec![[c.x, c.y], from, to]);
                            continue;
                        }
                        None => {}
                    }
                    if ratio <= miter_ratio {
                        let k = sign * len * ratio / ml;
                        let tip = [c.x + mid[0] * k, c.y + mid[1] * k];
                        polys.push(vec![[c.x, c.y], from, tip, to]);
                    } else {
                        polys.push(vec![[c.x, c.y], from, to]);
                    }
                    continue;
                }
                crate::style::LineJoin::Miter | crate::style::LineJoin::Bevel => {
                    polys.push(vec![[c.x, c.y], from, to]);
                    continue;
                }
                crate::style::LineJoin::Round => {}
            }
            let per = per_turn(len);
            let steps = ((turn.abs() / per.max(1e-3)).ceil() as usize).clamp(1, 256);
            // The first and last points exactly the corners of the
            // pieces, so no crack opens between them and the fan.
            let mut fan = vec![[c.x, c.y]];
            for j in 0..=steps {
                let (cos, sin) = if j == 0 {
                    (a[0], a[1])
                } else if j == steps {
                    (b[0], b[1])
                } else {
                    let ang = a0 + turn * j as f64 / steps as f64;
                    (ang.cos(), ang.sin())
                };
                fan.push([c.x + sign * cos * len, c.y + sign * sin * len]);
            }
            polys.push(fan);
        }
        // The caps at the two ends of an open subpath, across the reach
        // there, sharing the end edge of the first or last piece.
        if !*closed && cap != crate::style::LineCap::Butt {
            let start = segs.first().map(|&(a, b, _)| {
                let n = ends.first().map_or([0.0, 0.0], |e| e.0);
                (a, n, [a.x - b.x, a.y - b.y], run_start)
            });
            let end = segs.last().map(|&(a, b, _)| {
                let n = ends.last().map_or([0.0, 0.0], |e| e.1);
                (b, n, [b.x - a.x, b.y - a.y], run)
            });
            for (p, n, d, s) in start.into_iter().chain(end) {
                let dl = d[0].hypot(d[1]);
                if dl <= 1e-12 {
                    continue;
                }
                let o = [d[0] / dl, d[1] / dl];
                let (l, r) = reach(s);
                let rad = (l + r) / 2.0;
                if rad <= 1e-9 {
                    continue;
                }
                let edge_l = [p.x + n[0] * l, p.y + n[1] * l];
                let edge_r = [p.x - n[0] * r, p.y - n[1] * r];
                let mut poly = vec![[p.x, p.y], edge_r];
                match cap {
                    crate::style::LineCap::Square => {
                        poly.push([edge_r[0] + o[0] * rad, edge_r[1] + o[1] * rad]);
                        poly.push([edge_l[0] + o[0] * rad, edge_l[1] + o[1] * rad]);
                    }
                    _ => {
                        // From the right edge round the outside to the
                        // left one.
                        let c = [p.x + n[0] * (l - r) / 2.0, p.y + n[1] * (l - r) / 2.0];
                        let steps = ((std::f64::consts::PI / per_turn(rad).max(1e-3)).ceil()
                            as usize)
                            .clamp(4, 512);
                        for k in 1..steps {
                            let t = std::f64::consts::PI * k as f64 / steps as f64;
                            let (cos, sin) = (t.cos(), t.sin());
                            poly.push([
                                c[0] + rad * (-n[0] * cos + o[0] * sin),
                                c[1] + rad * (-n[1] * cos + o[1] * sin),
                            ]);
                        }
                    }
                }
                poly.push(edge_l);
                poly.dedup();
                polys.push(poly);
            }
        }
    }
    for poly in polys.iter_mut() {
        let area: f64 = poly
            .iter()
            .zip(poly.iter().cycle().skip(1))
            .map(|(p, q)| p[0] * q[1] - q[0] * p[1])
            .sum();
        if area < 0.0 {
            poly.reverse();
        }
    }
    polys.retain(|p| {
        p.iter()
            .zip(p.iter().cycle().skip(1))
            .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
            .sum::<f64>()
            .abs()
            > 1e-12
    });
    let empty: Vec<Vec<[f64; 2]>> = Vec::new();
    let mut shapes = polys.overlay(&empty, OverlayRule::Subject, IFill::NonZero);
    // Where a reach wider than a curve's radius runs past its centre and
    // eases off, the pieces can just miss each other and leave a pinhole
    // far smaller than the reach; it is filled, so the band keeps one
    // outer and one inner contour round a loop (a live test of 0.41).
    let pinhole = (0.05 * widest).powi(2);
    for shape in shapes.iter_mut() {
        let mut first = true;
        shape.retain(|c| {
            let keep = first || ring_area(c).abs() >= pinhole;
            first = false;
            keep
        });
    }
    from_shapes(shapes)
}

/// The point of a mitred corner at `c` between the segments of left
/// normals `a` and `b`, on the side `sign` (1 left, -1 right) that the
/// band reaches `len` out to at the corner, its reach changing by
/// `slopes` (per unit of length, before the corner and after it): where
/// the two outer edges, run on past their ends at the corner, meet.
/// `Some(None)` when that lies past `miter_ratio` times the reach (a
/// bevel), `None` when the edges do not meet ahead of their ends.
fn slanted_mitre(
    c: Point,
    a: [f64; 2],
    b: [f64; 2],
    sign: f64,
    len: f64,
    slopes: (f64, f64),
    miter_ratio: f64,
) -> Option<Option<[f64; 2]>> {
    if !(slopes.0.is_finite() && slopes.1.is_finite()) {
        return None;
    }
    // A left normal [-dy, dx] belongs to the direction [ny, -nx].
    let (ta, tb) = ([a[1], -a[0]], [b[1], -b[0]]);
    let from = Point::new(c.x + sign * a[0] * len, c.y + sign * a[1] * len);
    let to = Point::new(c.x + sign * b[0] * len, c.y + sign * b[1] * len);
    let ea = [ta[0] + sign * a[0] * slopes.0, ta[1] + sign * a[1] * slopes.0];
    let eb = [-(tb[0] + sign * b[0] * slopes.1), -(tb[1] + sign * b[1] * slopes.1)];
    let (t, _) = rays_meet(from, ea, to, eb)?;
    let tip = [from.x + ea[0] * t, from.y + ea[1] * t];
    let far = (tip[0] - c.x).hypot(tip[1] - c.y);
    Some((far <= miter_ratio * len).then_some(tip))
}

/// Where the rays from `p` along `dp` and from `q` along `dq` meet: how
/// far along each (both ahead); `None` when they are parallel or meet
/// behind either start.
fn rays_meet(p: Point, dp: [f64; 2], q: Point, dq: [f64; 2]) -> Option<(f64, f64)> {
    let den = dp[0] * dq[1] - dp[1] * dq[0];
    if den.abs() <= 1e-12 {
        return None;
    }
    let (fx, fy) = (q.x - p.x, q.y - p.y);
    let t = (fx * dq[1] - fy * dq[0]) / den;
    let u = (fx * dp[1] - fy * dp[0]) / den;
    (t > 0.0 && u > 0.0).then_some((t, u))
}

/// The signed area of a closed ring of points (positive when it runs
/// counter-clockwise).
/// The sine of the angle under which an edge counts as running along the
/// direction [`sweep`] slides an area in.
const ALONG_V: f64 = 1e-6;

/// `ring` turning the way `turn` (the sign of an area) says.
fn wound(mut ring: Vec<[f64; 2]>, turn: f64) -> Vec<[f64; 2]> {
    if ring_area(&ring) * turn < 0.0 {
        ring.reverse();
    }
    ring
}

fn ring_area(ring: &[[f64; 2]]) -> f64 {
    ring.iter()
        .zip(ring.iter().cycle().skip(1))
        .map(|(p, q)| p[0] * q[1] - q[0] * p[1])
        .sum::<f64>()
        / 2.0
}

/// The filled area that stands for an outline that cannot be drawn as a
/// plain stroke (a calligraphic nib, a variable width, an outline inside
/// or outside the path, or dashes fitted to the corners), for a path in
/// page space and the object's scale (1 when the outline does not scale
/// with the object). `None`: a plain stroke draws it.
pub fn outline_band(path: &BezPath, stroke: &crate::style::Stroke, scale: f64) -> Option<BezPath> {
    outline_band_shared(path, stroke, scale).map(|b| (*b).clone())
}

/// [`outline_band`] as the band kept: a band already worked out is
/// handed over without copying it (#4927: a long brush stroke drawn
/// again copied its kept band at every draw).
pub fn outline_band_shared(
    path: &BezPath,
    stroke: &crate::style::Stroke,
    scale: f64,
) -> Option<std::sync::Arc<BezPath>> {
    // Bands are kept: a page of brush strokes is drawn again on every
    // zoom and scroll, and working one out takes milliseconds (#829).
    let key = band_key(path, stroke, scale);
    if let Some(b) = band_cache().lock().ok().and_then(|c| c.get(&key).cloned()) {
        return b;
    }
    let band = outline_band_uncached(path, stroke, scale)
        .map(|b| std::sync::Arc::new(thin_polygons(&b, BAND_THIN)));
    if let Ok(mut c) = band_cache().lock() {
        let size: usize = band.as_ref().map_or(1, |b| b.elements().len());
        if c.size + size > BAND_CACHE_ELEMENTS {
            c.map.clear();
            c.size = 0;
        }
        c.size += size;
        c.map.insert(key, band.clone());
    }
    band
}

/// How far an outline band's points may move when it is thinned, mm:
/// far below what shows or prints.
const BAND_THIN: f64 = 0.0005;

/// The straight-piece contours of `path` with the points that lie within
/// `tol` of the line through their neighbours left out; curved pieces
/// are kept as they are.
fn thin_polygons(path: &BezPath, tol: f64) -> BezPath {
    if path
        .elements()
        .iter()
        .any(|e| matches!(e, PathEl::QuadTo(..) | PathEl::CurveTo(..)))
    {
        return path.clone();
    }
    let mut out = BezPath::new();
    let mut ring: Vec<Point> = Vec::new();
    let mut closed = false;
    let flush = |ring: &mut Vec<Point>, closed: bool, out: &mut BezPath| {
        if ring.is_empty() {
            return;
        }
        let pts = if ring.len() > 3 {
            let mut r = ring.clone();
            if closed {
                r.push(ring[0]);
            }
            let mut few = crate::geometry::simplify(&r, tol);
            if closed {
                few.pop();
            }
            if few.len() >= 3 || !closed {
                few
            } else {
                ring.clone()
            }
        } else {
            ring.clone()
        };
        if let Some((first, rest)) = pts.split_first() {
            out.move_to(*first);
            rest.iter().for_each(|p| out.line_to(*p));
            if closed {
                out.close_path();
            }
        }
        ring.clear();
    };
    for el in path.elements() {
        match *el {
            PathEl::MoveTo(p) => {
                flush(&mut ring, closed, &mut out);
                closed = false;
                ring.push(p);
            }
            PathEl::LineTo(p) => ring.push(p),
            PathEl::ClosePath => closed = true,
            _ => {}
        }
    }
    flush(&mut ring, closed, &mut out);
    out
}

/// Path elements the outline bands kept may hold, all told, before they
/// are let go (a few tens of megabytes at most).
const BAND_CACHE_ELEMENTS: usize = 500_000;

/// The outline bands worked out, by [`band_key`].
#[derive(Default)]
struct BandCache {
    map: std::collections::HashMap<u64, Option<std::sync::Arc<BezPath>>>,
    size: usize,
}

impl BandCache {
    fn get(&self, key: &u64) -> Option<&Option<std::sync::Arc<BezPath>>> {
        self.map.get(key)
    }
}

fn band_cache() -> &'static std::sync::Mutex<BandCache> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<BandCache>> = std::sync::OnceLock::new();
    CACHE.get_or_init(Default::default)
}

/// Forget every kept outline band (when the last drawing closes, #5513).
pub fn forget_kept_bands() {
    *band_cache().lock().unwrap_or_else(|e| e.into_inner()) = BandCache::default();
}

/// What an outline band depends on: the path, the outline and the scale.
fn band_key(path: &BezPath, stroke: &crate::style::Stroke, scale: f64) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    // The points are mixed into four numbers, a multiply and a rotate a
    // word, the four running side by side, and those go to the hasher
    // (#4927: on a curve of 10,000 elements hashing each number on its own
    // was most of the cost of a band already kept).
    const K: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut lanes = [0x243f_6a88_85a3_08d3u64, 0x1319_8a2e_0370_7344, 0xa409_3822_299f_31d0, 0x082e_fa98_ec4e_6c89];
    let step = |l: u64, v: u64| (l.rotate_left(23) ^ v).wrapping_mul(K);
    for el in path.elements() {
        let (tag, pts): (u64, &[Point]) = match el {
            PathEl::MoveTo(p) => (1, std::slice::from_ref(p)),
            PathEl::LineTo(p) => (2, std::slice::from_ref(p)),
            PathEl::QuadTo(a, b) => (3, &[*a, *b]),
            PathEl::CurveTo(a, b, c) => (4, &[*a, *b, *c]),
            PathEl::ClosePath => (5, &[]),
        };
        lanes[0] = step(lanes[0], tag);
        for p in pts {
            lanes[1] = step(lanes[1], p.x.to_bits());
            lanes[2] = step(lanes[2], p.y.to_bits());
            lanes[3] = step(lanes[3], p.x.to_bits() ^ p.y.to_bits().rotate_left(32));
        }
    }
    let mix = lanes;
    path.elements().len().hash(&mut h);
    mix.hash(&mut h);
    format!("{stroke:?}").hash(&mut h);
    scale.to_bits().hash(&mut h);
    h.finish()
}

/// How finely a variable outline's path is flattened for drawing, mm.
const VARIABLE_BAND_TOL: f64 = 0.005;

/// The most elements a path flattened at [`VARIABLE_BAND_TOL`] has.
const VARIABLE_BAND_FINE_UP_TO: usize = 2_000;

/// [`outline_band`], worked out.
fn outline_band_uncached(
    path: &BezPath,
    stroke: &crate::style::Stroke,
    scale: f64,
) -> Option<BezPath> {
    use crate::style::{OutlinePosition, Stroke};
    if !stroke.widths.is_empty() {
        let nodes: Vec<crate::style::WidthNode> = stroke
            .widths
            .iter()
            .map(|n| crate::style::WidthNode {
                at: n.at,
                left: n.left * scale,
                right: n.right * scale,
            })
            .collect();
        // Flattened finely: at 0.05 mm the edge round a tight curve
        // showed as straight pieces a millimetre or two long when zoomed
        // in (#5065, an ellipse at 2000 %). A path of very many pieces
        // keeps the coarser flattening, which costs a third as many.
        let tol = if path.elements().len() <= VARIABLE_BAND_FINE_UP_TO {
            VARIABLE_BAND_TOL
        } else {
            0.05
        };
        return Some(variable_band_joined(
            path,
            stroke.width * scale,
            &nodes,
            tol,
            stroke.cap,
            stroke.join,
            stroke.miter_ratio(),
        ));
    }
    let hair = stroke.width <= Stroke::HAIRLINE + 1e-9;
    if stroke.stretch < 0.999 && !hair {
        // A dashed outline drawn with a nib: the nib runs along each dash
        // on its own. The band was laid along the whole line, so a
        // dashed seam whose nib was a hair off round (99 %) came out
        // solid (#2463).
        let width = stroke.width * scale;
        let dashes: Vec<f64> = stroke.dash.iter().map(|d| (d * width).max(0.0)).collect();
        let dashed;
        let path = if has_dashes(&dashes) {
            dashed = if stroke.align_dashes {
                aligned_dashes(path, &dashes)
            } else {
                kurbo::dash(path.iter(), 0.0, &dashes).collect::<BezPath>()
            };
            &dashed
        } else {
            path
        };
        return Some(calligraphic_band_capped(
            path,
            stroke.width * scale,
            stroke.stretch,
            stroke.nib_angle,
            stroke.cap,
        ));
    }
    if hair || !stroke.width.is_finite() {
        return None;
    }
    let scaled = Stroke {
        width: stroke.width * scale,
        ..stroke.clone()
    };
    let aligned = stroke.align_dashes && has_dashes(&stroke.dash);
    if stroke.position == OutlinePosition::Center {
        return aligned.then(|| stroke_area(path, &scaled));
    }
    Some(positioned_band(path, &scaled))
}

/// True when a dash pattern has something to draw.
fn has_dashes(dash: &[f64]) -> bool {
    !dash.is_empty() && dash.iter().all(|d| d.is_finite()) && dash.iter().sum::<f64>() > 1e-9
}

/// An outline wholly inside or outside the closed subpaths of `path`
/// (page space, width already scaled): the stroke at twice the width,
/// cut to the fill area (inside) or with the fill area cut away
/// (outside). Open subpaths keep a centred outline. Dash lengths stay
/// those of the outline's own width.
fn positioned_band(path: &BezPath, stroke: &crate::style::Stroke) -> BezPath {
    use crate::style::OutlinePosition;
    let (closed, open) = split_closed(path);
    let mut out = BezPath::new();
    if !closed.elements().is_empty() {
        let doubled = crate::style::Stroke {
            width: stroke.width * 2.0,
            dash: stroke.dash.iter().map(|d| d / 2.0).collect(),
            ..stroke.clone()
        };
        let area = simplify(&stroke_area(&closed, &doubled));
        let fill = simplify_even_odd(&closed);
        let op = match stroke.position {
            OutlinePosition::Inside => Op::Intersect,
            _ => Op::Trim,
        };
        out = overlay(&area, &fill, op);
    }
    if !open.elements().is_empty() {
        let centred = simplify(&stroke_area(&open, stroke));
        out = if out.elements().is_empty() {
            centred
        } else {
            overlay(&out, &centred, Op::Weld)
        };
    }
    out
}

/// Split a path into its closed subpaths (ended with a close command or
/// ending where they start) and its open ones.
pub fn split_closed(path: &BezPath) -> (BezPath, BezPath) {
    let mut closed = BezPath::new();
    let mut open = BezPath::new();
    let mut cur: Vec<PathEl> = Vec::new();
    let mut flush = |cur: &mut Vec<PathEl>| {
        if cur.is_empty() {
            return;
        }
        let start = match cur.first() {
            Some(PathEl::MoveTo(p)) => Some(*p),
            _ => None,
        };
        let end = match cur.last() {
            Some(PathEl::LineTo(p))
            | Some(PathEl::QuadTo(_, p))
            | Some(PathEl::CurveTo(_, _, p)) => Some(*p),
            _ => None,
        };
        let is_closed = cur.iter().any(|e| matches!(e, PathEl::ClosePath))
            || matches!((start, end), (Some(a), Some(b)) if (a - b).hypot() < 1e-6);
        let target = if is_closed { &mut closed } else { &mut open };
        for e in cur.drain(..) {
            target.push(e);
        }
    };
    for el in path.elements() {
        if matches!(el, PathEl::MoveTo(_)) {
            flush(&mut cur);
        }
        cur.push(*el);
    }
    flush(&mut cur);
    (closed, open)
}

/// The area of a path filled with the even-odd rule, as clean contours.
fn simplify_even_odd(path: &BezPath) -> BezPath {
    let subj = contours(path);
    let empty: Vec<Vec<[f64; 2]>> = Vec::new();
    from_shapes(subj.overlay(&empty, OverlayRule::Subject, IFill::EvenOdd))
}

/// The area a plain outline covers along `path` (page space), as a path
/// to fill with the non-zero rule: its width, caps, joins (with its mitre
/// limit) and dashes, fitted to the corners when it aligns them. A
/// hairline covers no area: the result is empty.
pub fn stroke_area(path: &BezPath, stroke: &crate::style::Stroke) -> BezPath {
    use kurbo::{Cap, Join};
    if !stroke.width.is_finite() || stroke.width <= crate::style::Stroke::HAIRLINE + 1e-9 {
        return BezPath::new();
    }
    let cap = match stroke.cap {
        crate::style::LineCap::Butt => Cap::Butt,
        crate::style::LineCap::Round => Cap::Round,
        crate::style::LineCap::Square => Cap::Square,
    };
    let join = match stroke.join {
        crate::style::LineJoin::Miter => Join::Miter,
        crate::style::LineJoin::Round => Join::Round,
        crate::style::LineJoin::Bevel => Join::Bevel,
    };
    let mut style = kurbo::Stroke::new(stroke.width)
        .with_caps(cap)
        .with_join(join)
        .with_miter_limit(stroke.miter_ratio());
    let dashes: Vec<f64> = stroke
        .dash
        .iter()
        .map(|d| (d * stroke.width).max(0.0))
        .collect();
    let tol = (stroke.width / 100.0).max(1e-3);
    if has_dashes(&dashes) {
        if stroke.align_dashes {
            let pieces = aligned_dashes(path, &dashes);
            return kurbo::stroke(pieces.iter(), &style, &kurbo::StrokeOpts::default(), tol);
        }
        style = style.with_dashes(0.0, dashes);
    }
    kurbo::stroke(path.iter(), &style, &kurbo::StrokeOpts::default(), tol)
}

/// An outline whose gradient runs along the line (see
/// [`Stroke::fill_along`](crate::style::Stroke::fill_along)), as short
/// pieces of its area from start to end, each with the gradient's colour
/// and opacity at its middle; the outline is `width` wide (page units).
/// `None` unless the outline has a gradient of its own to run along it.
/// Dashes are left out: the pieces cover the whole line.
pub fn along_slices(
    path: &BezPath,
    stroke: &crate::style::Stroke,
    width: f64,
) -> Option<Vec<(BezPath, crate::color::Color, f32)>> {
    let crate::style::Fill::Fountain(f) = stroke.fill.as_deref()? else {
        return None;
    };
    // A calligraphic or variable outline keeps its own band.
    let band = !stroke.widths.is_empty() || stroke.stretch < 0.999;
    if !stroke.fill_along || band || !(width.is_finite() && width > 0.0) {
        return None;
    }
    // The line as polylines, one per subpath.
    let tol = (width / 50.0).clamp(1e-3, 0.05);
    let mut lines: Vec<Vec<Point>> = Vec::new();
    kurbo::flatten(path.iter(), tol, |el| match el {
        PathEl::MoveTo(p) => lines.push(vec![p]),
        PathEl::LineTo(p) => {
            if let Some(l) = lines.last_mut() {
                l.push(p);
            }
        }
        PathEl::ClosePath => {
            if let Some(l) = lines.last_mut() {
                if let Some(&first) = l.first() {
                    l.push(first);
                }
            }
        }
        _ => {}
    });
    let length = |l: &[Point]| l.windows(2).map(|w| (w[1] - w[0]).hypot()).sum::<f64>();
    let total: f64 = lines.iter().map(|l| length(l)).sum();
    if total.is_nan() || total <= 1e-9 {
        return None;
    }
    let n = ((total / (width * 0.5).max(0.25)).ceil() as usize).clamp(8, 400);
    let step = total / n as f64;
    // Neighbouring pieces overlap a little, so no seam shows between them.
    let overlap = (step * 0.1).min(0.02);
    let blended = f.blended_stops();
    let mut piece_stroke = stroke.clone();
    piece_stroke.width = width;
    piece_stroke.dash.clear();
    piece_stroke.fill = None;
    piece_stroke.fill_along = false;
    let mut out = Vec::new();
    let mut done = 0.0;
    for line in &lines {
        let len = length(line);
        if len <= 1e-9 {
            continue;
        }
        // Cumulative lengths of the polyline's points.
        let mut at = vec![0.0];
        for w in line.windows(2) {
            let last = *at.last().unwrap_or(&0.0);
            at.push(last + (w[1] - w[0]).hypot());
        }
        let point = |d: f64| -> Point {
            let d = d.clamp(0.0, len);
            let i = at.partition_point(|&a| a < d).clamp(1, line.len() - 1);
            let span = at[i] - at[i - 1];
            let u = if span > 1e-12 {
                (d - at[i - 1]) / span
            } else {
                0.0
            };
            line[i - 1].lerp(line[i], u)
        };
        let closed = line.len() > 2 && line.first() == line.last();
        let pieces = (len / step).ceil().max(1.0) as usize;
        let size = len / pieces as f64;
        for k in 0..pieces {
            let a = k as f64 * size;
            let b = ((k + 1) as f64 * size + overlap).min(len);
            let mut piece = BezPath::new();
            piece.move_to(point(a));
            for (i, &d) in at.iter().enumerate() {
                if d > a && d < b {
                    piece.line_to(line[i]);
                }
            }
            piece.line_to(point(b));
            // Only an open line's own ends keep its caps.
            let mut st = piece_stroke.clone();
            if closed || (k > 0 && k + 1 < pieces) {
                st.cap = crate::style::LineCap::Butt;
            }
            let area = stroke_area(&piece, &st);
            if area.elements().is_empty() {
                continue;
            }
            let t = (done + (a + b) / 2.0) / total;
            let stop = f.sample_blended(&blended, t);
            out.push((area, stop.color, stop.opacity));
        }
        done += len;
    }
    Some(out)
}

/// Corners sharper than this (degrees between the tangents) split a path
/// into runs for dash alignment; smooth nodes do not.
const DASH_CORNER_DEG: f64 = 3.0;

/// The dashes of `path` with the pattern `dashes` (on, off, on, ...
/// lengths in mm) fitted to each run between corners: a run of length
/// `L` takes `n = max(1, round(L / P))` repeats of the pattern (sum `P`)
/// stretched by `L / (n P)`, starting and ending with half of the first
/// dash. Halves meeting at a corner or at the start of a closed subpath
/// join into one dash, so every corner and every line end lies inside a
/// dash. The result is the dashes as open subpaths, to be stroked
/// without a pattern.
pub fn aligned_dashes(path: &BezPath, dashes: &[f64]) -> BezPath {
    let mut pattern: Vec<f64> = dashes.iter().map(|d| d.max(0.0)).collect();
    if pattern.len() % 2 == 1 {
        pattern = [pattern.clone(), pattern].concat();
    }
    let period: f64 = pattern.iter().sum();
    let mut out = BezPath::new();
    if pattern.is_empty() || !(period.is_finite() && period > 1e-9) {
        return path.clone();
    }
    for (segs, closed) in subpath_segments(path) {
        let lens: Vec<f64> = segs.iter().map(|s| s.arclen(1e-4)).collect();
        let total: f64 = lens.iter().sum();
        if total <= 1e-9 {
            continue;
        }
        // Run boundaries (arc length) at the corners.
        let mut cuts = vec![0.0];
        let mut acc = 0.0;
        for (i, pair) in segs.windows(2).enumerate() {
            acc += lens[i];
            if is_corner(&pair[0], &pair[1]) {
                cuts.push(acc);
            }
        }
        cuts.push(total);
        // A closed subpath smooth where it starts runs on across the start.
        let wraps = closed && !segs.last().is_some_and(|l| is_corner(l, &segs[0]));
        let mut runs: Vec<(f64, f64)> = cuts.windows(2).map(|w| (w[0], w[1])).collect();
        if wraps && runs.len() > 1 {
            // The last run continues into the first.
            let (a, _) = runs.remove(runs.len() - 1);
            let (_, b) = runs[0];
            runs[0] = (a, total + b);
        }
        let mut intervals: Vec<(f64, f64)> = Vec::new();
        for (r0, r1) in runs {
            let len = r1 - r0;
            if len <= 1e-9 {
                continue;
            }
            let n = (len / period).round().max(1.0);
            let k = len / (n * period);
            let q: Vec<f64> = pattern.iter().map(|d| (d * k).max(1e-3)).collect();
            let p: f64 = q.iter().sum();
            let half = q[0] / 2.0;
            for rep in 0..=(n as usize) {
                let mut off = rep as f64 * p - half;
                for (i, d) in q.iter().enumerate() {
                    if i % 2 == 0 {
                        let a = off.max(0.0);
                        let b = (off + d).min(len);
                        if b > a + 1e-9 {
                            intervals.push((r0 + a, r0 + b));
                        }
                    }
                    off += d;
                }
            }
        }
        // Dashes of a run that crossed the start, measured from the start.
        for iv in intervals.iter_mut() {
            if iv.0 >= total - 1e-9 {
                *iv = (iv.0 - total, iv.1 - total);
            }
        }
        // Join dashes that meet (the halves at a corner).
        intervals.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut merged: Vec<(f64, f64)> = Vec::new();
        for (a, b) in intervals {
            match merged.last_mut() {
                Some(last) if a <= last.1 + 1e-6 => last.1 = last.1.max(b),
                _ => merged.push((a, b)),
            }
        }
        // A closed subpath: the dash ending at the start runs on into the
        // first one.
        if closed && merged.len() > 1 {
            let first = merged[0];
            if let Some(last) = merged.last().copied() {
                if first.0 <= 1e-6 && (last.1 - total).abs() <= 1e-6 {
                    merged.pop();
                    merged[0] = (last.0, total + first.1);
                }
            }
        }
        for (a, b) in merged {
            append_piece(&mut out, &segs, &lens, total, closed, a, b);
        }
    }
    out
}

/// The segments of each subpath of `path` (a close adds the closing
/// line), with whether it is closed. Zero-length segments are left out.
fn subpath_segments(path: &BezPath) -> Vec<(Vec<kurbo::PathSeg>, bool)> {
    use kurbo::{CubicBez, Line, PathSeg, QuadBez};
    let mut out = Vec::new();
    let mut segs: Vec<PathSeg> = Vec::new();
    let mut start = Point::ZERO;
    let mut cur = Point::ZERO;
    let push = |segs: &mut Vec<PathSeg>, s: PathSeg| {
        if s.arclen(1e-6) > 1e-9 {
            segs.push(s);
        }
    };
    for el in path.elements() {
        match *el {
            PathEl::MoveTo(p) => {
                if !segs.is_empty() {
                    out.push((std::mem::take(&mut segs), false));
                }
                start = p;
                cur = p;
            }
            PathEl::LineTo(p) => {
                push(&mut segs, PathSeg::Line(Line::new(cur, p)));
                cur = p;
            }
            PathEl::QuadTo(a, p) => {
                push(&mut segs, PathSeg::Quad(QuadBez::new(cur, a, p)));
                cur = p;
            }
            PathEl::CurveTo(a, b, p) => {
                push(&mut segs, PathSeg::Cubic(CubicBez::new(cur, a, b, p)));
                cur = p;
            }
            PathEl::ClosePath => {
                push(&mut segs, PathSeg::Line(Line::new(cur, start)));
                cur = start;
                if !segs.is_empty() {
                    out.push((std::mem::take(&mut segs), true));
                }
            }
        }
    }
    if !segs.is_empty() {
        out.push((segs, false));
    }
    out
}

/// True when the path turns by more than [`DASH_CORNER_DEG`] where `a`
/// ends and `b` starts.
fn is_corner(a: &kurbo::PathSeg, b: &kurbo::PathSeg) -> bool {
    use kurbo::ParamCurve;
    let ta = a.eval(1.0) - a.eval(1.0 - 1e-3);
    let tb = b.eval(1e-3) - b.eval(0.0);
    let (la, lb) = (ta.hypot(), tb.hypot());
    if la <= 1e-12 || lb <= 1e-12 {
        return true;
    }
    let cos = (ta.dot(tb) / (la * lb)).clamp(-1.0, 1.0);
    cos.acos().to_degrees() > DASH_CORNER_DEG
}

/// Append the part of a subpath between arc lengths `a` and `b` as an open
/// subpath; on a closed subpath `b` may run past the end into the start.
fn append_piece(
    out: &mut BezPath,
    segs: &[kurbo::PathSeg],
    lens: &[f64],
    total: f64,
    closed: bool,
    a: f64,
    b: f64,
) {
    let mut ranges = vec![(a, b.min(total))];
    if closed && b > total + 1e-9 {
        ranges.push((0.0, b - total));
    }
    let mut started = false;
    for (ra, rb) in ranges {
        let mut s0 = 0.0;
        for (seg, len) in segs.iter().zip(lens) {
            let s1 = s0 + len;
            let lo = ra.max(s0);
            let hi = rb.min(s1);
            if hi > lo + 1e-9 && *len > 1e-12 {
                let t0 = seg.inv_arclen(lo - s0, 1e-5);
                let t1 = seg.inv_arclen(hi - s0, 1e-5);
                let piece = seg.subsegment(t0..t1);
                if !started {
                    out.move_to(piece.start());
                    started = true;
                }
                match piece {
                    kurbo::PathSeg::Line(l) => out.line_to(l.p1),
                    kurbo::PathSeg::Quad(q) => out.quad_to(q.p1, q.p2),
                    kurbo::PathSeg::Cubic(c) => out.curve_to(c.p1, c.p2, c.p3),
                }
            }
            s0 = s1;
        }
    }
}

/// Union of one path with itself: removes self-overlaps (Simplify).
pub fn simplify(path: &BezPath) -> BezPath {
    let subj = contours(path);
    let empty: Vec<Vec<[f64; 2]>> = Vec::new();
    let result = subj.overlay(&empty, OverlayRule::Subject, IFill::NonZero);
    recover_curves(&from_shapes(result), &[path])
}

/// The area inside the outer edge of one path read with the nonzero rule:
/// like [`simplify`], but gaps the outline closes round (loops of it that
/// enclose nothing) are filled too. For an outline that has crossed over
/// itself (Roughen, #2229), where such gaps showed as white slivers.
/// Separate bits smaller than `min_area` (specks pinched off where the
/// outline touches itself) are left out.
pub fn outer_cover(path: &BezPath, min_area: f64) -> BezPath {
    let subj = contours(path);
    let empty: Vec<Vec<[f64; 2]>> = Vec::new();
    let result = subj.overlay(&empty, OverlayRule::Subject, IFill::NonZero);
    let area = |c: &[[f64; 2]]| -> f64 {
        let n = c.len();
        (0..n)
            .map(|i| {
                let (a, b) = (c[i], c[(i + 1) % n]);
                a[0] * b[1] - b[0] * a[1]
            })
            .sum::<f64>()
            .abs()
            / 2.0
    };
    let mut outers: Vec<Vec<Vec<[f64; 2]>>> = result
        .into_iter()
        .filter_map(|shape| shape.into_iter().next().map(|outer| vec![outer]))
        .collect();
    // Never everything: the biggest bit stays whatever its size.
    let biggest = outers.iter().map(|s| area(&s[0])).fold(0.0, f64::max);
    outers.retain(|s| {
        let a = area(&s[0]);
        a >= min_area || a >= biggest
    });
    recover_curves(&from_shapes(outers), &[path])
}

/// The area a path covers under the nonzero rule (how text is filled), as
/// a path that covers the same under the even-odd rule (how curves are
/// filled). Only contours whose boxes overlap one turning the same way
/// (strokes of a glyph drawn as separate pieces, as many Chinese fonts do)
/// are joined; the rest are kept as they are, so a long text stays quick
/// and keeps its curves (#800).
pub fn nonzero_as_even_odd(path: &BezPath) -> BezPath {
    use kurbo::Shape as _;
    let mut subs: Vec<BezPath> = Vec::new();
    for el in path.elements() {
        if matches!(el, PathEl::MoveTo(_)) || subs.is_empty() {
            subs.push(BezPath::new());
        }
        if let Some(last) = subs.last_mut() {
            last.push(*el);
        }
    }
    let boxes: Vec<kurbo::Rect> = subs.iter().map(|s| s.bounding_box()).collect();
    let turns: Vec<bool> = subs.iter().map(|s| s.area() > 0.0).collect();
    // A contour that crosses itself (the bold or slanted instances of a
    // variable font, whose glyphs are drawn with overlapping parts) covers
    // its overlap twice: kept as it is, the even-odd rule would leave a
    // hole there (#4543).
    let crossing: Vec<bool> = subs.iter().map(crosses_itself).collect();
    // Union-find over contours whose boxes overlap.
    let mut parent: Vec<usize> = (0..subs.len()).collect();
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    let mut order: Vec<usize> = (0..subs.len()).collect();
    order.sort_by(|a, b| boxes[*a].x0.total_cmp(&boxes[*b].x0));
    let mut same_turn = vec![false; subs.len()];
    let mut active: Vec<usize> = Vec::new();
    for &i in &order {
        active.retain(|&j| boxes[j].x1 > boxes[i].x0);
        for &j in &active {
            let (a, b) = (boxes[i], boxes[j]);
            if a.y0 < b.y1 && b.y0 < a.y1 {
                let (ri, rj) = (root(&mut parent, i), root(&mut parent, j));
                let joined = same_turn[ri] || same_turn[rj] || turns[i] == turns[j];
                parent[ri] = rj;
                same_turn[rj] = joined;
            }
        }
        active.push(i);
    }
    let mut clusters: Vec<Vec<usize>> = vec![Vec::new(); subs.len()];
    for i in 0..subs.len() {
        let r = root(&mut parent, i);
        clusters[r].push(i);
    }
    let mut out = BezPath::new();
    for (r, members) in clusters.iter().enumerate() {
        if members.is_empty() {
            continue;
        }
        let mut piece = BezPath::new();
        for &i in members {
            for el in subs[i].elements() {
                piece.push(*el);
            }
        }
        let piece = if same_turn[r] || members.iter().any(|&i| crossing[i]) {
            simplify(&piece)
        } else {
            piece
        };
        for el in piece.elements() {
            out.push(*el);
        }
    }
    out
}

/// Whether a contour crosses itself: two of its segments (as straight
/// pieces) cross, not only touch. A long contour is not checked piece by
/// piece; it counts as crossing, so it is cleaned up anyway.
fn crosses_itself(contour: &BezPath) -> bool {
    use kurbo::Shape as _;
    let bounds = contour.bounding_box();
    let scale = bounds.width().max(bounds.height());
    if !(scale.is_finite() && scale > 0.0) {
        return false;
    }
    let mut pts: Vec<Point> = Vec::new();
    crate::geometry::flatten(contour, scale * 1e-3, &mut |e| match e {
        PathEl::MoveTo(p) | PathEl::LineTo(p) => pts.push(p),
        _ => {}
    });
    if let (Some(&first), Some(&last)) = (pts.first(), pts.last()) {
        if (first - last).hypot() > 1e-12 {
            pts.push(first);
        }
    }
    pts.dedup_by(|a, b| (*a - *b).hypot() < 1e-12);
    let n = pts.len().saturating_sub(1);
    if n > 3000 {
        return true;
    }
    let cross = |o: Point, a: Point, b: Point| (a - o).cross(b - o);
    let boxes: Vec<kurbo::Rect> = (0..n)
        .map(|i| kurbo::Rect::from_points(pts[i], pts[i + 1]))
        .collect();
    for i in 0..n {
        let (a, b) = (pts[i], pts[i + 1]);
        for j in i + 2..n {
            // The last segment meets the first at the start.
            if i == 0 && j == n - 1 {
                continue;
            }
            let (bi, bj) = (boxes[i], boxes[j]);
            if bi.x1 < bj.x0 || bj.x1 < bi.x0 || bi.y1 < bj.y0 || bj.y1 < bi.y0 {
                continue;
            }
            let (c, d) = (pts[j], pts[j + 1]);
            let (d1, d2) = (cross(a, b, c), cross(a, b, d));
            let (d3, d4) = (cross(c, d, a), cross(c, d, b));
            if d1 * d2 < 0.0 && d3 * d4 < 0.0 {
                return true;
            }
        }
    }
    false
}

/// The subpaths of a curve put together as islands, as the curve looks:
/// each closed part that lies inside an odd number of others is a hole
/// and joins the smallest part around it, so a letter keeps its counter
/// and a shape keeps every hole it shows; parts inside a hole are
/// islands again. Open parts stay on their own. The order of the islands
/// follows their outer parts (#3700). A nest three levels deep (a ring
/// around a disc, letters cut out of a rectangle) keeps its holes: the
/// outer part stood alone, its holes filled (#5933).
pub fn islands_with_holes(parts: Vec<BezPath>) -> Vec<BezPath> {
    use kurbo::Shape as _;
    let closed: Vec<bool> = parts
        .iter()
        .map(|p| p.elements().last() == Some(&PathEl::ClosePath))
        .collect();
    let areas: Vec<f64> = parts.iter().map(|p| p.area().abs()).collect();
    // A point of each part: the middle of its first segment, which lies
    // on it and away from the others when the parts do not touch.
    let probe: Vec<Option<Point>> = parts
        .iter()
        .map(|p| p.segments().next().map(|seg| seg.eval(0.5)))
        .collect();
    let n = parts.len();
    // The parts around each part, the smallest first.
    let around: Vec<Vec<usize>> = (0..n)
        .map(|i| {
            let Some(pt) = probe[i] else {
                return Vec::new();
            };
            let mut outer: Vec<usize> = (0..n)
                .filter(|&j| j != i && closed[j] && areas[j] > areas[i] && parts[j].winding(pt) != 0)
                .collect();
            outer.sort_by(|a, b| areas[*a].partial_cmp(&areas[*b]).unwrap_or(std::cmp::Ordering::Equal));
            outer
        })
        .collect();
    let hole = |i: usize| closed[i] && around[i].len() % 2 == 1;
    let mut owner: Vec<usize> = (0..n).collect();
    for i in 0..n {
        if hole(i) {
            if let Some(&j) = around[i].first() {
                owner[i] = j;
            }
        }
    }
    let mut out = Vec::new();
    for i in 0..n {
        if owner[i] != i {
            continue;
        }
        let mut path = parts[i].clone();
        for (k, part) in parts.iter().enumerate() {
            if k != i && owner[k] == i {
                path.extend(part.elements().iter().copied());
            }
        }
        out.push(path);
    }
    out
}

#[cfg(test)]
mod tests {
    /// Islands with holes: the O of a word keeps its counter, a dot
    /// inside the counter is an island of its own, and a part beside
    /// stays alone (#3700).
    #[test]
    fn islands_keep_their_holes() {
        use super::{BezPath, PathEl};
        let sq = |x0: f64, y0: f64, x1: f64, y1: f64| {
            let mut p = BezPath::new();
            p.move_to((x0, y0));
            p.line_to((x1, y0));
            p.line_to((x1, y1));
            p.line_to((x0, y1));
            p.close_path();
            p
        };
        let parts = vec![
            sq(0.0, 0.0, 10.0, 10.0),
            sq(2.0, 2.0, 8.0, 8.0),
            sq(4.0, 4.0, 6.0, 6.0),
            sq(20.0, 0.0, 30.0, 10.0),
        ];
        let out = super::islands_with_holes(parts);
        assert_eq!(out.len(), 3);
        let subpaths = |p: &BezPath| {
            p.elements()
                .iter()
                .filter(|e| matches!(e, PathEl::MoveTo(_)))
                .count()
        };
        // Three levels: the frame keeps its hole, the dot in the hole is
        // an island of its own (#5933: the frame came out filled).
        assert_eq!(subpaths(&out[0]), 2, "the frame and its hole");
        assert_eq!(subpaths(&out[1]), 1, "the dot inside the hole");
        assert_eq!(subpaths(&out[2]), 1, "the part beside");
        // A word cut out of a rectangle: the rectangle keeps the letters
        // it shows as holes, and the counters inside them are islands, so
        // the pieces look as the curve did (#5933: the rectangle came out
        // without its holes, the letters filled over it).
        let parts = vec![
            sq(0.0, 0.0, 100.0, 40.0),
            sq(10.0, 10.0, 20.0, 30.0),
            sq(13.0, 13.0, 17.0, 17.0),
            sq(30.0, 10.0, 40.0, 30.0),
            sq(50.0, 10.0, 60.0, 30.0),
            sq(53.0, 13.0, 57.0, 27.0),
        ];
        let out = super::islands_with_holes(parts);
        let counts: Vec<usize> = out.iter().map(subpaths).collect();
        assert_eq!(counts, vec![4, 1, 1], "{counts:?}");
        // The word alone: each letter with its counter.
        let parts = vec![
            sq(10.0, 10.0, 20.0, 30.0),
            sq(13.0, 13.0, 17.0, 17.0),
            sq(30.0, 10.0, 40.0, 30.0),
        ];
        let counts: Vec<usize> = super::islands_with_holes(parts).iter().map(subpaths).collect();
        assert_eq!(counts, vec![2, 1]);
    }

    #[test]
    fn a_gradient_along_the_line_colours_it_from_start_to_end() {
        use crate::color::Color;
        use crate::style::{Fill, Fountain, FountainKind, Stroke};
        let mut line = super::BezPath::new();
        line.move_to((0.0, 0.0));
        line.line_to((100.0, 0.0));
        let mut st = Stroke::new(Color::BLACK, 4.0);
        st.fill = Some(Box::new(Fill::Fountain(Fountain::two(
            FountainKind::Linear,
            Color::rgb8(255, 0, 0),
            Color::rgb8(0, 0, 255),
            90.0,
        ))));
        // Off: no pieces, the gradient lies across the drawing as before.
        assert!(super::along_slices(&line, &st, 4.0).is_none());
        st.fill_along = true;
        let pieces = super::along_slices(&line, &st, 4.0).expect("pieces");
        assert!(pieces.len() >= 8);
        let (first, c0, _) = &pieces[0];
        let (last, c1, _) = pieces.last().expect("last");
        use kurbo::Shape as _;
        assert!(first.bounding_box().x0 < 1.0 && last.bounding_box().x1 > 99.0);
        // Red at the start, blue at the end, whatever the gradient's angle.
        let [r0, _, b0] = c0.to_rgb8();
        let [r1, _, b1] = c1.to_rgb8();
        assert!(r0 > 200 && b0 < 50, "{c0:?}");
        assert!(b1 > 200 && r1 < 50, "{c1:?}");
        // The pieces cover the line's width.
        assert!((first.bounding_box().height() - 4.0).abs() < 1e-6);
    }

    /// Two overlapping squares cut into three pieces, the overlap taking
    /// the top one; what shows of each; and the live combine modes.
    #[test]
    fn overlapping_squares_divide_into_pieces_and_combine() {
        use kurbo::Shape as _;
        let sq = |x: f64| kurbo::Rect::new(x, 0.0, x + 10.0, 10.0).to_path(0.01);
        let areas = [sq(0.0), sq(5.0)];
        let pieces = divide_pieces(&areas);
        assert_eq!(pieces.len(), 3, "{pieces:?}");
        let mut by: Vec<(usize, i64)> = pieces
            .iter()
            .map(|(p, k)| (*k, filled_area(p, FillRule::EvenOdd).round() as i64))
            .collect();
        by.sort();
        assert_eq!(by, vec![(0, 50), (1, 50), (1, 50)]);
        let shown = visible_parts(&areas);
        assert_eq!(filled_area(&shown[0], FillRule::EvenOdd).round(), 50.0);
        assert_eq!(filled_area(&shown[1], FillRule::EvenOdd).round(), 100.0);
        let area = |m| filled_area(&combine_areas(&areas, m), FillRule::EvenOdd).round();
        assert_eq!(area(CombineMode::Weld), 150.0);
        assert_eq!(area(CombineMode::BackMinusFront), 50.0);
        assert_eq!(area(CombineMode::Intersect), 50.0);
        assert_eq!(area(CombineMode::Exclude), 100.0);
        // The top square less the bottom one (#4266).
        assert_eq!(area(CombineMode::FrontMinusBack), 50.0);
        let front = combine_areas(&areas, CombineMode::FrontMinusBack).bounding_box();
        assert!((front.x0 - 10.0).abs() < 1e-6 && (front.x1 - 15.0).abs() < 1e-6, "{front:?}");
        let back = combine_areas(&areas, CombineMode::BackMinusFront).bounding_box();
        assert!(back.x0.abs() < 1e-6 && (back.x1 - 5.0).abs() < 1e-6, "{back:?}");
    }


    /// A shaky stroke of the round eraser across a circle (#2831): the
    /// smoothed band leaves straight, smooth edges with few nodes, where
    /// the band of the raw points left a polygon of many short sides that
    /// followed every shake.
    #[test]
    fn the_eraser_band_is_smooth_and_leaves_few_nodes() {
        use kurbo::Shape as _;
        let circle = kurbo::Circle::new((0.0, 0.0), 20.0).to_path(0.01);
        // A hand's line across the middle, shaking by up to 0.15 mm.
        let pts: Vec<Point> = (0..=300)
            .map(|i| {
                let x = -30.0 + i as f64 * 0.2;
                let y = 0.15 * ((i as f64) * 1.7).sin() * ((i as f64) * 0.31).cos();
                Point::new(x, y)
            })
            .collect();
        let old = overlay(&circle, &stroke_band(&pts, 6.0, false), Op::Trim);
        let new = overlay(&circle, &eraser_band(&pts, 6.0, false, 0.2), Op::Trim);
        let nodes = |p: &BezPath| p.elements().len();
        assert!(
            nodes(&new) * 4 < nodes(&old),
            "few nodes: {} against {}",
            nodes(&new),
            nodes(&old)
        );
        assert!(nodes(&new) <= 20, "{} nodes", nodes(&new));
        // Two halves; the cut edges lie near y = 3 and y = -3 without
        // the shake.
        assert_eq!(
            new.elements()
                .iter()
                .filter(|e| matches!(e, PathEl::MoveTo(_)))
                .count(),
            2
        );
        let mut worst = 0.0f64;
        kurbo::flatten(new.elements().iter().copied(), 0.01, &mut |el| {
            if let PathEl::LineTo(p) | PathEl::MoveTo(p) = el {
                if p.x.abs() < 15.0 && p.y.abs() < 5.0 {
                    worst = worst.max((p.y.abs() - 3.0).abs());
                }
            }
        });
        assert!(worst < 0.2, "edge off by {worst}");
        // The area is the circle less the band, as before.
        let a = |p: &BezPath| p.area().abs();
        assert!(
            (a(&new) - a(&old)).abs() < 0.02 * a(&old),
            "{} {}",
            a(&new),
            a(&old)
        );
        // A shaky wave across a rectangle: the edges follow the wave at
        // half the nib's width, not the shake.
        let rect = kurbo::Rect::new(-25.0, -20.0, 25.0, 20.0).to_path(0.01);
        let wave = |x: f64| 4.0 * (x / 6.0).sin();
        let pts: Vec<Point> = (0..=300)
            .map(|i| {
                let x = -30.0 + i as f64 * 0.2;
                Point::new(x, wave(x) + 0.15 * ((i as f64) * 2.3).sin())
            })
            .collect();
        let cut = overlay(&rect, &eraser_band(&pts, 6.0, false, 0.2), Op::Trim);
        assert!(nodes(&cut) <= 40, "{} nodes", nodes(&cut));
        let line: Vec<Point> = (0..=6000)
            .map(|i| {
                let x = -30.0 + i as f64 * 0.01;
                Point::new(x, wave(x))
            })
            .collect();
        let mut worst = 0.0f64;
        kurbo::flatten(cut.elements().iter().copied(), 0.01, &mut |el| {
            if let PathEl::LineTo(p) | PathEl::MoveTo(p) = el {
                if p.x.abs() < 24.0 && p.y.abs() < 19.0 {
                    let d = line
                        .iter()
                        .map(|q| (p - *q).hypot())
                        .fold(f64::INFINITY, f64::min);
                    worst = worst.max((d - 3.0).abs());
                }
            }
        });
        assert!(worst < 0.4, "wave edge off by {worst}");
        // A dot is the nib.
        let dot = eraser_band(&[Point::new(1.0, 1.0)], 4.0, false, 0.2);
        assert!((dot.area().abs() - std::f64::consts::PI * 4.0).abs() < 0.05);
    }

    /// A contour of a circle is a circle made of a few curves, not a
    /// row of short straight pieces (#821), and stays at its distance.
    #[test]
    fn an_offset_circle_is_a_few_curves() {
        use super::{offset_with, Join};
        use crate::geometry::{BezPath, PathEl, Point, Shape as _};
        let circle = kurbo::Circle::new(Point::new(50.0, 50.0), 20.0).to_path(0.001);
        for d in [5.0, -5.0] {
            let q: BezPath = offset_with(&circle, d, Join::Round);
            let pieces = q
                .elements()
                .iter()
                .filter(|e| !matches!(e, PathEl::MoveTo(_) | PathEl::ClosePath))
                .count();
            assert!(pieces <= 8, "{d}: {pieces} pieces");
            assert!(q
                .elements()
                .iter()
                .any(|e| matches!(e, PathEl::CurveTo(..))));
            for t in 0..100 {
                let a = t as f64 / 100.0 * std::f64::consts::TAU;
                let r = 20.0 + d;
                let on = Point::new(50.0 + r * a.cos(), 50.0 + r * a.sin());
                let near = q
                    .segments()
                    .map(|s| {
                        kurbo::ParamCurveNearest::nearest(&s, on, 1e-4)
                            .distance_sq
                            .sqrt()
                    })
                    .fold(f64::INFINITY, f64::min);
                assert!(near < 0.1, "{d}: {near} off at {a}");
            }
        }
    }

    /// The polygon offset keeps its straight pieces: every corner lies on
    /// the grown circle, so the polygon read point by point is the offset.
    #[test]
    fn a_polygon_offset_has_only_straight_pieces_on_the_outline() {
        use super::offset_polygon;
        use crate::geometry::{PathEl, Point, Shape as _};
        let circle = kurbo::Circle::new(Point::new(50.0, 50.0), 20.0).to_path(0.001);
        let q = offset_polygon(&circle, 5.0);
        let mut corners = 0;
        for el in q.elements() {
            match *el {
                PathEl::MoveTo(p) | PathEl::LineTo(p) => {
                    let r = (p - Point::new(50.0, 50.0)).hypot();
                    assert!((r - 25.0).abs() < 0.01, "{r}");
                    corners += 1;
                }
                PathEl::ClosePath => {}
                _ => panic!("a curve in {q:?}"),
            }
        }
        assert!(corners > 32, "{corners}");
        assert!(offset_polygon(&circle, f64::NAN).elements().is_empty());
    }

    /// Sharp corners stay sharp: a mitred square's contour is four
    /// straight sides.
    #[test]
    fn an_offset_square_keeps_its_corners() {
        use super::{offset_with, Join};
        use crate::geometry::{BezPath, PathEl, Point};
        let mut sq = BezPath::new();
        sq.move_to(Point::new(0.0, 0.0));
        sq.line_to(Point::new(10.0, 0.0));
        sq.line_to(Point::new(10.0, 10.0));
        sq.line_to(Point::new(0.0, 10.0));
        sq.close_path();
        let q = offset_with(&sq, 2.0, Join::Miter);
        let lines = q
            .elements()
            .iter()
            .filter(|e| matches!(e, PathEl::LineTo(_)))
            .count();
        let curves = q
            .elements()
            .iter()
            .filter(|e| matches!(e, PathEl::CurveTo(..) | PathEl::QuadTo(..)))
            .count();
        assert_eq!((lines, curves), (4, 0), "{:?}", q.elements());
        // Round corners: the four sides stay straight lines, the corners
        // are curves.
        let q = offset_with(&sq, 2.0, Join::Round);
        let lines = q
            .elements()
            .iter()
            .filter(|e| matches!(e, PathEl::LineTo(_)))
            .count();
        let curves = q
            .elements()
            .iter()
            .filter(|e| matches!(e, PathEl::CurveTo(..) | PathEl::QuadTo(..)))
            .count();
        assert!(
            lines >= 4 && (4..=12).contains(&curves),
            "{:?}",
            q.elements()
        );
    }

    /// A round contour corner runs on from the straight side it rounds
    /// off: each corner curve leaves its side along it and arrives at the
    /// next side along it, and stays at the contour's distance all the
    /// way round. The curves set off at an angle to the sides (14
    /// degrees at 1 mm) and pinched toward the corner, so the rounded
    /// corners of a contoured text looked bent and, small, crossed
    /// each other (#1542).
    #[test]
    fn a_round_offset_corner_runs_on_from_its_sides() {
        use super::{offset_with, Join};
        use crate::geometry::{BezPath, PathEl, Point};
        let mut sq = BezPath::new();
        sq.move_to(Point::new(0.0, 0.0));
        sq.line_to(Point::new(10.0, 0.0));
        sq.line_to(Point::new(10.0, 10.0));
        sq.line_to(Point::new(0.0, 10.0));
        sq.close_path();
        // Off an axis by this share of the handle's length at most: about
        // two degrees.
        let askew = 2f64.to_radians().sin();
        for d in [0.5, 1.0, 3.0] {
            let q = offset_with(&sq, d, Join::Round);
            let mut prev = Point::ZERO;
            let mut corners = 0;
            for el in q.elements() {
                match *el {
                    PathEl::MoveTo(p) | PathEl::LineTo(p) => prev = p,
                    PathEl::CurveTo(c1, c2, p) => {
                        corners += 1;
                        for (name, t) in [("leaves", c1 - prev), ("arrives", p - c2)] {
                            let off = t.x.abs().min(t.y.abs()) / t.hypot().max(1e-12);
                            assert!(off < askew, "{d}: the curve {name} {off} off its side");
                        }
                        prev = p;
                    }
                    _ => {}
                }
            }
            assert_eq!(corners, 4, "{d}: {:?}", q.elements());
            // At the contour's distance from the square everywhere.
            let outside = |p: Point| {
                let dx = (-p.x).max(p.x - 10.0).max(0.0);
                let dy = (-p.y).max(p.y - 10.0).max(0.0);
                dx.hypot(dy)
            };
            for seg in q.segments() {
                for i in 0..=20 {
                    let p = seg.eval(i as f64 / 20.0);
                    assert!(
                        (outside(p) - d).abs() < 0.03,
                        "{d}: {p:?} is {} off",
                        outside(p)
                    );
                }
            }
        }
    }

    /// The round corners of a narrow contour are round (#2176): a square
    /// offset by a tenth of a millimetre or less keeps an arc of that
    /// radius at each corner, at the contour's distance all the way. The
    /// curves were fitted within 0.05 mm whatever the offset, which for
    /// so small an arc is a straight cut or two across the corner.
    #[test]
    fn the_round_corners_of_a_narrow_offset_stay_round() {
        use super::{offset_with, Join};
        use crate::geometry::{BezPath, PathEl, Point};
        let mut sq = BezPath::new();
        sq.move_to(Point::new(0.0, 0.0));
        sq.line_to(Point::new(10.0, 0.0));
        sq.line_to(Point::new(10.0, 10.0));
        sq.line_to(Point::new(0.0, 10.0));
        sq.close_path();
        let outside = |p: Point| {
            let dx = (-p.x).max(p.x - 10.0).max(0.0);
            let dy = (-p.y).max(p.y - 10.0).max(0.0);
            dx.hypot(dy)
        };
        for d in [0.02, 0.05, 0.1, 0.2, 0.35] {
            let q = offset_with(&sq, d, Join::Round);
            let curves = q
                .elements()
                .iter()
                .filter(|e| matches!(e, PathEl::CurveTo(..) | PathEl::QuadTo(..)))
                .count();
            assert!(
                curves >= 4,
                "{d}: a curve at each corner: {:?}",
                q.elements()
            );
            let mut worst = 0.0f64;
            for seg in q.segments() {
                for i in 0..=20 {
                    worst = worst.max((outside(seg.eval(i as f64 / 20.0)) - d).abs());
                }
            }
            assert!(
                worst < 0.04 * d,
                "{d}: {worst} from the contour's distance, {:?}",
                q.elements()
            );
        }
    }

    fn glyph_square(path: &mut crate::geometry::BezPath, x: f64, y: f64, w: f64, clockwise: bool) {
        use crate::geometry::Point;
        let pts = [(x, y), (x + w, y), (x + w, y + w), (x, y + w)];
        path.move_to(Point::new(pts[0].0, pts[0].1));
        if clockwise {
            for p in &pts[1..] {
                path.line_to(Point::new(p.0, p.1));
            }
        } else {
            for p in pts[1..].iter().rev() {
                path.line_to(Point::new(p.0, p.1));
            }
        }
        path.close_path();
    }

    /// Even-odd: inside where the winding number is odd.
    fn even_odd_inside(path: &crate::geometry::BezPath, x: f64, y: f64) -> bool {
        use crate::geometry::Shape as _;
        path.winding(crate::geometry::Point::new(x, y)) % 2 != 0
    }

    #[test]
    /// Two strokes of a glyph that cross, turning the same way, stay
    /// filled where they cross once the text is curves (#800).
    fn overlapping_strokes_stay_filled_as_curves() {
        use super::nonzero_as_even_odd;
        let mut p = crate::geometry::BezPath::new();
        glyph_square(&mut p, 0.0, 0.0, 10.0, true);
        glyph_square(&mut p, 5.0, 5.0, 10.0, true);
        assert!(!even_odd_inside(&p, 7.0, 7.0), "the hole the report shows");
        let q = nonzero_as_even_odd(&p);
        assert!(even_odd_inside(&q, 7.0, 7.0));
        assert!(even_odd_inside(&q, 2.0, 2.0));
        assert!(even_odd_inside(&q, 13.0, 13.0));
        assert!(!even_odd_inside(&q, 13.0, 2.0));
    }

    #[test]
    /// A glyph drawn as one contour that runs over itself (a bold instance
    /// of a variable font), with a counter inside, stays filled where it
    /// runs over itself once the text is curves; the counter stays a hole
    /// (#4543).
    fn a_contour_over_itself_stays_filled_as_curves() {
        use super::nonzero_as_even_odd;
        let mut p = crate::geometry::BezPath::new();
        // A bar, then a hook that comes back across it, turning the same way.
        p.move_to((0.0, 0.0));
        p.line_to((10.0, 0.0));
        p.line_to((10.0, 6.0));
        p.line_to((3.0, 6.0));
        p.line_to((3.0, 3.0));
        p.line_to((7.0, 3.0));
        p.line_to((7.0, 10.0));
        p.line_to((0.0, 10.0));
        p.close_path();
        // A counter apart from the overlap.
        p.move_to((1.0, 7.0));
        p.line_to((1.0, 9.0));
        p.line_to((2.0, 9.0));
        p.line_to((2.0, 7.0));
        p.close_path();
        use kurbo::Shape as _;
        assert_eq!(p.winding(crate::geometry::Point::new(5.0, 4.5)).abs(), 2);
        assert!(!even_odd_inside(&p, 5.0, 4.5), "the hole the report shows");
        let q = nonzero_as_even_odd(&p);
        assert!(even_odd_inside(&q, 5.0, 4.5));
        assert!(even_odd_inside(&q, 8.0, 2.0));
        assert!(even_odd_inside(&q, 5.0, 8.0));
        assert!(!even_odd_inside(&q, 1.5, 8.0), "the counter");
    }

    #[test]
    /// A counter (the hole of an o) and glyphs apart from each other are
    /// kept as they are.
    fn counters_and_separate_glyphs_are_kept() {
        use super::nonzero_as_even_odd;
        let mut p = crate::geometry::BezPath::new();
        glyph_square(&mut p, 0.0, 0.0, 10.0, true);
        glyph_square(&mut p, 3.0, 3.0, 4.0, false);
        glyph_square(&mut p, 20.0, 0.0, 10.0, true);
        let q = nonzero_as_even_odd(&p);
        assert_eq!(q.elements(), p.elements());
        assert!(!even_odd_inside(&q, 5.0, 5.0));
    }

    /// Area Fill finds the exact area (#734): inside a circle, the circle
    /// itself, its four curves and no more nodes; where two squares
    /// overlap, their overlap; outside them, an open area.
    #[test]
    fn enclosed_area_keeps_the_outlines_curves() {
        use super::{enclosed_area, Enclosed};
        use crate::geometry::{BezPath, Point, Rect};
        let circle = crate::geometry::ellipse_path(Rect::new(0.0, 0.0, 40.0, 40.0));
        let Enclosed::Area(area) =
            enclosed_area(std::slice::from_ref(&circle), Point::new(20.0, 20.0))
        else {
            panic!("no area");
        };
        let curves = |p: &BezPath| p.segments().count();
        assert_eq!(curves(&area), curves(&circle), "{area:?}");
        use kurbo::Shape as _;
        assert!((area.area().abs() - circle.area().abs()).abs() < 1e-6);
        // Every point of the area's outline on the circle.
        let mut far: f64 = 0.0;
        kurbo::flatten(area.elements().iter().copied(), 0.01, |el| {
            if let super::PathEl::LineTo(q) | super::PathEl::MoveTo(q) = el {
                far = far.max(((q - Point::new(20.0, 20.0)).hypot() - 20.0).abs());
            }
        });
        assert!(far < 0.02, "{far}");
        // Two squares overlapping: the overlap, exactly.
        let a = crate::geometry::rect_path(Rect::new(0.0, 0.0, 30.0, 30.0), 0.0);
        let b = crate::geometry::rect_path(Rect::new(17.3, 11.1, 50.0, 50.0), 0.0);
        let Enclosed::Area(area) = enclosed_area(&[a.clone(), b.clone()], Point::new(20.0, 20.0))
        else {
            panic!("no overlap");
        };
        let r = area.bounding_box();
        for (got, want) in [(r.x0, 17.3), (r.y0, 11.1), (r.x1, 30.0), (r.y1, 30.0)] {
            assert!((got - want).abs() < 1e-6, "{r:?}");
        }
        assert_eq!(curves(&area), 4, "{area:?}");
        // Outside both, or nowhere near: open.
        assert_eq!(
            enclosed_area(&[a.clone(), b.clone()], Point::new(45.0, 5.0)),
            Enclosed::Open
        );
        assert_eq!(
            enclosed_area(&[a, b], Point::new(500.0, 5.0)),
            Enclosed::Open
        );
        assert_eq!(enclosed_area(&[], Point::new(5.0, 5.0)), Enclosed::Open);
    }

    /// Areas filled side by side meet with no gap (#1065): every side of
    /// each area lies on the outlines themselves, crossings included,
    /// whether the areas around it were filled first (their objects
    /// count as outlines too) or not.
    #[test]
    fn enclosed_areas_meet_exactly_on_the_outlines() {
        use super::{enclosed_area, Enclosed};
        use crate::geometry::{BezPath, Point, Rect};
        use kurbo::ParamCurveNearest as _;
        let rect = crate::geometry::rect_path(Rect::new(0.0, 0.0, 30.0, 40.0), 0.0);
        let circle = crate::geometry::ellipse_path(Rect::new(20.0, 25.0, 50.0, 55.0));
        let mut wave = BezPath::new();
        wave.move_to((-5.0, 10.0));
        wave.curve_to((10.0, -5.0), (30.0, 30.0), (60.0, 20.0));
        wave.line_to((60.0, 45.0));
        wave.curve_to((40.0, 60.0), (10.0, 20.0), (-5.0, 30.0));
        wave.close_path();
        let mut diagonal = BezPath::new();
        diagonal.move_to((-10.0, 50.0));
        diagonal.line_to((70.0, 3.0));
        let sources = vec![rect, circle, wave, diagonal];
        let segs: Vec<kurbo::PathSeg> = sources.iter().flat_map(|p| p.segments()).collect();
        // How far the area's sides stray from the outlines, mm.
        let stray = |area: &BezPath| {
            let mut worst: f64 = 0.0;
            for s in area.segments() {
                for i in 0..=32 {
                    let q = s.eval(i as f64 / 32.0);
                    let d = segs
                        .iter()
                        .map(|g| g.nearest(q, 1e-12).distance_sq)
                        .fold(f64::MAX, f64::min);
                    worst = worst.max(d.sqrt());
                }
            }
            worst
        };
        let clicks = [
            (5.0, 2.0),
            (25.0, 35.0),
            (10.0, 20.0),
            (40.0, 40.0),
            (25.0, 28.0),
            (2.0, 35.0),
            (28.0, 2.0),
            (45.0, 20.0),
        ];
        let mut walls = sources.clone();
        let mut found = 0;
        for c in clicks {
            let at = Point::new(c.0, c.1);
            if let Enclosed::Area(a) = enclosed_area(&sources, at) {
                assert!(stray(&a) < 1e-6, "{c:?} alone: {}", stray(&a));
                found += 1;
            }
            if let Enclosed::Area(a) = enclosed_area(&walls, at) {
                assert!(stray(&a) < 1e-6, "{c:?} after the others: {}", stray(&a));
                walls.push(a);
            }
        }
        assert!(found >= 6, "{found}");
    }

    /// Lines that stop a hair short of the next outline still close the
    /// area (#899): a frame cut in two by a line ending 0.0002 mm from
    /// the frame, as files carry from rounding, gives the half under the
    /// click; a gap anyone could see (0.2 mm) stays open, and so does a
    /// line that merely touches nothing.
    /// #2076: an open line whose ends lie exactly on a large circle (as
    /// Virtual Segment Delete leaves them) closes the area between them,
    /// though the ends sit outside the circle's flattened chords.
    #[test]
    fn an_open_line_ending_on_a_curve_closes_the_area() {
        use crate::geometry::{ellipse_path, Rect};
        let circle = ellipse_path(Rect::new(
            -2679.2041015625,
            -660.82666015625,
            -1884.3549499511719,
            134.02249145507812,
        ));
        let mut line = BezPath::new();
        line.move_to((-2043.4652370224053, -581.4763041392267));
        line.line_to((-1919.4439697265625, -876.7652587890625));
        line.line_to((-2542.3212890625, -870.6586303710938));
        line.line_to((-2479.0868160819336, -608.4672507635786));
        let parts = vec![(circle, false), (line, false)];
        assert!(matches!(
            enclosed_visible_area(&parts, Point::new(-2281.0, -760.0)),
            Enclosed::Area(_)
        ));
    }

    #[test]
    fn enclosed_area_closes_hairline_gaps() {
        use super::{enclosed_area, Enclosed};
        use crate::geometry::{BezPath, Point, Rect};
        use kurbo::Shape as _;
        let frame = crate::geometry::rect_path(Rect::new(0.0, 0.0, 40.0, 20.0), 0.0);
        let divider = |top: f64, bottom: f64| {
            let mut p = BezPath::new();
            p.move_to((20.0, top));
            p.line_to((20.0, bottom));
            p
        };
        let width_at = |gap: f64, at: Point| match enclosed_area(
            &[frame.clone(), divider(0.0002 + gap, 19.9998 - gap)],
            at,
        ) {
            Enclosed::Area(a) => a.bounding_box().width(),
            other => panic!("{other:?}"),
        };
        // Both ends a hair short of the frame: two halves.
        assert!((width_at(0.0, Point::new(10.0, 10.0)) - 20.0).abs() < 1e-3);
        assert!((width_at(0.0, Point::new(30.0, 10.0)) - 20.0).abs() < 1e-3);
        // Ends 0.2 mm short: the halves are one area around the line.
        assert!((width_at(0.2, Point::new(10.0, 10.0)) - 40.0).abs() < 1e-3);
        // A line that crosses nothing never divides the frame.
        let mut stray = BezPath::new();
        stray.move_to((10.0, 5.0));
        stray.line_to((10.0, 15.0));
        let Enclosed::Area(a) = enclosed_area(&[frame.clone(), stray], Point::new(30.0, 10.0))
        else {
            panic!("no area");
        };
        assert!((a.bounding_box().width() - 40.0).abs() < 1e-3);
        // An outline's own ends: a ring left open by a hairline closes
        // into an area of its own.
        let mut ring = BezPath::new();
        ring.move_to((5.0, 5.0));
        ring.line_to((15.0, 5.0));
        ring.line_to((15.0, 15.0));
        ring.line_to((5.0, 15.0));
        ring.line_to((5.0, 5.0002));
        let Enclosed::Area(a) = enclosed_area(&[ring], Point::new(10.0, 10.0)) else {
            panic!("ring not closed");
        };
        assert!((a.bounding_box().width() - 10.0).abs() < 1e-3);
    }

    /// #1281: a line whose ends stop within a unit of the overlay grid
    /// of the frame's sloped sides (a few hundred millionths of a
    /// millimetre short of them or past them, as the pieces an opaque
    /// fill cuts away come back) divides the frame all the same,
    /// whichever side the ends round to.
    #[test]
    fn enclosed_area_closes_gaps_below_the_grid() {
        use super::{enclosed_area, Enclosed};
        use crate::geometry::{Affine, BezPath, Point, Rect};
        use kurbo::Shape as _;
        for turn in [0.3, 1.1, 2.0] {
            let rot = Affine::rotate(turn);
            let frame = rot * crate::geometry::rect_path(Rect::new(0.0, 0.0, 40.0, 20.0), 0.0);
            for gap in [0.0, 1e-9, 5e-9, 1e-8, 2e-8, 4e-8, 8e-8, 1.6e-7] {
                for (top, bottom) in [
                    (gap, 20.0 - gap),
                    (-gap, 20.0 + gap),
                    (gap, 20.0 + gap),
                    (-gap, 20.0 - gap),
                ] {
                    let mut divider = BezPath::new();
                    divider.move_to(rot * Point::new(20.0, top));
                    divider.line_to(rot * Point::new(20.0, bottom));
                    let click = rot * Point::new(10.0, 10.0);
                    let r = enclosed_area(&[frame.clone(), divider], click);
                    let Enclosed::Area(a) = r else {
                        panic!("turn {turn} gap {gap} ({top}, {bottom}): {r:?}");
                    };
                    let area = a.area().abs();
                    assert!(
                        (area - 400.0).abs() < 1e-2,
                        "turn {turn} gap {gap} ({top}, {bottom}): {area}"
                    );
                }
            }
        }
    }

    /// #1281: the outline of a filled object hidden under another filled
    /// object is no wall; under an empty one it still is.
    #[test]
    fn enclosed_visible_area_ignores_hidden_outlines() {
        use super::{enclosed_visible_area, Enclosed};
        use kurbo::Shape as _;
        let back = kurbo::Rect::new(0.0, 0.0, 20.0, 20.0).to_path(0.01);
        let front = kurbo::Rect::new(10.0, 10.0, 40.0, 40.0).to_path(0.01);
        // Inside the front square, over the corner of the one behind: the
        // whole front square.
        let Enclosed::Area(a) = enclosed_visible_area(
            &[(back.clone(), true), (front.clone(), true)],
            Point::new(15.0, 15.0),
        ) else {
            panic!("an area");
        };
        let b = a.bounding_box();
        assert!(
            (b.x0 - 10.0).abs() < 1e-3 && (b.x1 - 40.0).abs() < 1e-3,
            "{b:?}"
        );
        assert!((a.area().abs() - 900.0).abs() < 0.5, "{}", a.area());
        // What shows of the back square: an L, its corner cut away.
        let Enclosed::Area(a) = enclosed_visible_area(
            &[(back.clone(), true), (front.clone(), true)],
            Point::new(5.0, 5.0),
        ) else {
            panic!("an area");
        };
        assert!((a.area().abs() - 300.0).abs() < 0.5, "{}", a.area());
        // The front square without a fill: the back square's corner shows
        // through and cuts the area.
        let Enclosed::Area(a) =
            enclosed_visible_area(&[(back, true), (front, false)], Point::new(15.0, 15.0))
        else {
            panic!("an area");
        };
        assert!((a.area().abs() - 100.0).abs() < 0.5, "{}", a.area());
    }

    #[test]
    /// The width eases between nodes along a smooth curve however short
    /// the span on a long path: half-way into the ease the reach is the
    /// smoothstep's, not that of a few straight pieces (#492).
    fn variable_band_eases_smoothly_between_close_nodes() {
        use super::variable_band;
        use crate::geometry::{BezPath, Point, Shape as _};
        use crate::style::WidthNode;
        let mut line = BezPath::new();
        line.move_to(Point::new(0.0, 0.0));
        line.line_to(Point::new(1000.0, 0.0));
        // 2 mm wide at 500, 10 mm at 510.
        let band = variable_band(
            &line,
            2.0,
            &[
                WidthNode::symmetric(0.5, 2.0),
                WidthNode::symmetric(0.51, 10.0),
            ],
        );
        // A quarter into the ease: 1 + 4 * smoothstep(0.25) = 1.625.
        assert!(band.contains(Point::new(502.5, 1.58)));
        assert!(!band.contains(Point::new(502.5, 1.67)));
        // Three quarters: 1 + 4 * 0.84375 = 4.375.
        assert!(band.contains(Point::new(507.5, 4.33)));
        assert!(!band.contains(Point::new(507.5, 4.42)));
    }

    /// #4927: a band already kept for a curve of 10,000 elements is
    /// handed over shared, and its key takes the curve in blocks; an edit
    /// of the curve, the outline or the scale gives another band.
    #[test]
    fn a_kept_band_of_a_long_curve_is_shared() {
        use super::{outline_band, outline_band_shared};
        use crate::style::{Stroke, WidthNode};
        let mut line = BezPath::new();
        line.move_to((0.0, 0.0));
        for i in 0..10_000 {
            let x = i as f64 * 0.1;
            line.curve_to((x + 0.03, 0.2), (x + 0.07, -0.2), (x + 0.1, 0.0));
        }
        let mut st = Stroke::new(crate::Color::BLACK, 0.4);
        st.widths = vec![WidthNode::symmetric(0.5, 0.2)];
        let t = std::time::Instant::now();
        let first = outline_band_shared(&line, &st, 1.0).expect("band");
        let miss = t.elapsed();
        let t = std::time::Instant::now();
        for _ in 0..20 {
            let again = outline_band_shared(&line, &st, 1.0).expect("band");
            assert!(std::sync::Arc::ptr_eq(&first, &again));
        }
        let hit = t.elapsed() / 20;
        let t = std::time::Instant::now();
        for _ in 0..20 {
            assert!(outline_band(&line, &st, 1.0).is_some());
        }
        let copied = t.elapsed() / 20;
        eprintln!("#4927 band of 10,000 elements: miss {miss:?}, kept {hit:?} shared, {copied:?} copied");
        assert!(hit * 10 < miss, "{hit:?} vs {miss:?}");
        let mut edited = line.clone();
        edited.line_to((1_001.0, 1.0));
        assert!(!std::sync::Arc::ptr_eq(&first, &outline_band_shared(&edited, &st, 1.0).unwrap()));
        assert!(!std::sync::Arc::ptr_eq(&first, &outline_band_shared(&line, &st, 2.0).unwrap()));
        let mut wider = st.clone();
        wider.width = 0.5;
        assert!(!std::sync::Arc::ptr_eq(&first, &outline_band_shared(&line, &wider, 1.0).unwrap()));
    }

    /// Along a curve the pieces of the band meet without cracks: one
    /// outline, no slivers or spikes into it (#627).
    /// A variable outline keeps the line's round or square caps: the
    /// band ended square whatever the cap (#2390).
    /// #2463: a dashed outline whose nib is not round (99 % here, as the
    /// seams of a file had it) is dashed, the nib running along each
    /// dash; it was one solid band.
    #[test]
    fn a_dashed_outline_drawn_with_a_nib_keeps_its_gaps() {
        use super::outline_band;
        use crate::style::Stroke;
        use kurbo::Shape as _;
        let mut line = BezPath::new();
        line.move_to((0.0, 0.0));
        line.line_to((50.0, 0.0));
        let mut st = Stroke::new(crate::Color::BLACK, 1.0);
        st.stretch = 0.99;
        st.dash = vec![2.0, 3.0];
        let band = outline_band(&line, &st, 1.0).expect("band");
        // 2 on, 3 off, in widths: ink at 1 and 6, none at 3.5 and 8.5.
        for (x, ink) in [(1.0, true), (3.5, false), (6.0, true), (8.5, false)] {
            assert_eq!(band.winding(Point::new(x, 0.0)) != 0, ink, "at {x}");
        }
        // Aligned to the corners and ends, it is still dashed.
        st.align_dashes = true;
        let band = outline_band(&line, &st, 1.0).expect("band");
        let pieces = band
            .elements()
            .iter()
            .filter(|e| matches!(e, PathEl::MoveTo(_)))
            .count();
        assert!(pieces >= 9, "{pieces} pieces");
        // Without dashes the band is whole, as before.
        st.dash.clear();
        let band = outline_band(&line, &st, 1.0).expect("band");
        assert!(band.winding(Point::new(3.5, 0.0)) != 0);
    }

    #[test]
    fn a_variable_outline_keeps_the_line_caps() {
        use super::outline_band;
        use crate::style::{LineCap, Stroke, WidthNode};
        let mut line = BezPath::new();
        line.move_to((0.0, 0.0));
        line.line_to((50.0, 0.0));
        let mut st = Stroke::new(crate::Color::BLACK, 4.0);
        st.widths = vec![WidthNode::symmetric(0.5, 3.0)];
        let width = |st: &Stroke| outline_band(&line, st, 1.0).expect("band").bounding_box();
        // Butt: the band stops at the ends.
        let b = width(&st);
        assert!(
            (b.x0 - 0.0).abs() < 0.01 && (b.x1 - 50.0).abs() < 0.01,
            "{b:?}"
        );
        // Round: half the width past each end, and round, so a point
        // past an end off the axis is outside.
        st.cap = LineCap::Round;
        let band = outline_band(&line, &st, 1.0).expect("band");
        let b = band.bounding_box();
        assert!(
            (b.x0 + 2.0).abs() < 0.02 && (b.x1 - 52.0).abs() < 0.02,
            "{b:?}"
        );
        assert!(band.winding(Point::new(51.5, 0.0)) != 0);
        assert!(band.winding(Point::new(-1.5, 0.5)) != 0);
        assert!(
            band.winding(Point::new(51.8, 1.8)) == 0,
            "round, not square"
        );
        // The area: the band plus a whole circle of the end width.
        let want = band_area_without_caps(&line, &st) + std::f64::consts::PI * 4.0;
        assert!(
            (band.area().abs() - want).abs() < 0.1,
            "{} {want}",
            band.area()
        );
        // Square: a box half the width deep at each end.
        st.cap = LineCap::Square;
        let band = outline_band(&line, &st, 1.0).expect("band");
        let b = band.bounding_box();
        assert!(
            (b.x0 + 2.0).abs() < 0.02 && (b.x1 - 52.0).abs() < 0.02,
            "{b:?}"
        );
        assert!(band.winding(Point::new(51.8, 1.8)) != 0);
        // An asymmetric reach at the end: the round cap spans it.
        st.cap = LineCap::Round;
        st.widths = vec![WidthNode {
            at: 1.0,
            left: 3.0,
            right: 1.0,
        }];
        let b = outline_band(&line, &st, 1.0).expect("band").bounding_box();
        assert!((b.x1 - 52.0).abs() < 0.02, "{b:?}");
        assert!(
            (b.y1 - 3.0).abs() < 0.02 && (b.y0 + 2.0).abs() < 0.02,
            "{b:?}"
        );
        // A closed path has no ends, and no caps.
        let sq = BezPath::from_vec(vec![
            PathEl::MoveTo((0.0, 0.0).into()),
            PathEl::LineTo((10.0, 0.0).into()),
            PathEl::LineTo((10.0, 10.0).into()),
            PathEl::LineTo((0.0, 10.0).into()),
            PathEl::ClosePath,
        ]);
        let round = outline_band(&sq, &st, 1.0).expect("band").area();
        st.cap = LineCap::Butt;
        let butt = outline_band(&sq, &st, 1.0).expect("band").area();
        assert!((round - butt).abs() < 1e-6);
    }

    fn band_area_without_caps(line: &BezPath, st: &crate::style::Stroke) -> f64 {
        let mut butt = st.clone();
        butt.cap = crate::style::LineCap::Butt;
        super::outline_band(line, &butt, 1.0)
            .expect("band")
            .area()
            .abs()
    }

    /// #5065: a variable outline keeps the outline's join at a corner: a
    /// mitre comes to a point, a bevel cuts it off, a round join rounds it.
    #[test]
    fn a_variable_outline_corner_takes_the_join() {
        use crate::style::{LineCap, LineJoin, WidthNode};
        let mut l = BezPath::new();
        l.move_to((0.0, 0.0));
        l.line_to((20.0, 0.0));
        l.line_to((20.0, 20.0));
        // No width nodes: a reach of 1 all along.
        let nodes: [WidthNode; 0] = [];
        let band = |join| variable_band_joined(&l, 2.0, &nodes, 0.05, LineCap::Butt, join, 2.6);
        // The outer corner (a left turn: on the right) is at (21, -1).
        let tip = Point::new(20.9, -0.9);
        let miter = band(LineJoin::Miter);
        assert!(miter.contains(tip), "a mitre reaches the corner");
        let b = miter.bounding_box();
        assert!((b.x1 - 21.0).abs() < 1e-3 && (b.y0 + 1.0).abs() < 1e-3, "{b:?}");
        assert!(!band(LineJoin::Round).contains(tip), "a round join");
        assert!(!band(LineJoin::Bevel).contains(tip), "a bevel");
        // Past the mitre limit the corner is bevelled.
        let tight = variable_band_joined(&l, 2.0, &nodes, 0.05, LineCap::Butt, LineJoin::Miter, 1.2);
        assert!(!tight.contains(tip));
    }

    /// #5065: between width nodes on the corners of a rectangle the reach
    /// changes evenly along each side, so the band's edges are straight.
    #[test]
    fn a_variable_band_runs_straight_between_corner_nodes() {
        use crate::style::WidthNode;
        let mut r = BezPath::new();
        r.move_to((0.0, 0.0));
        r.line_to((40.0, 0.0));
        r.line_to((40.0, 20.0));
        r.line_to((0.0, 20.0));
        r.close_path();
        let nodes = [
            WidthNode::symmetric(0.0, 2.0),
            WidthNode::symmetric(40.0 / 120.0, 10.0),
            WidthNode::symmetric(0.5, 10.0),
            WidthNode::symmetric(100.0 / 120.0, 2.0),
        ];
        let band = variable_band(&r, 2.0, &nodes);
        // A quarter along the bottom: a reach of 2, half way from 1 to 5.
        assert!(band.contains(Point::new(10.0, -1.95)));
        assert!(!band.contains(Point::new(10.0, -2.05)));
        assert!(band.contains(Point::new(30.0, -3.95)));
        assert!(!band.contains(Point::new(30.0, -4.05)));
    }

    /// #5065 again: one width node on a corner of a rectangle tapers to
    /// the base width half way round, and the sides between ran bowed:
    /// the point it tapers to was not counted as a node, so no side
    /// counted as straight. The reach now changes evenly along them.
    #[test]
    fn a_lone_variable_width_node_tapers_with_straight_sides() {
        use crate::style::WidthNode;
        let mut r = BezPath::new();
        r.move_to((0.0, 0.0));
        r.line_to((40.0, 0.0));
        r.line_to((40.0, 20.0));
        r.line_to((0.0, 20.0));
        r.close_path();
        let nodes = [WidthNode::symmetric(0.0, 10.0)];
        let band = variable_band(&r, 2.0, &nodes);
        // From a reach of 5 at the node to 1 at the far corner, 60 on:
        // at 20 along the bottom, 5 - 4 / 3; eased it was about 3.96.
        assert!(band.contains(Point::new(20.0, -3.6)));
        assert!(!band.contains(Point::new(20.0, -3.75)));
        // Coming back up the left side, 10 before the node: 5 - 4 / 6.
        assert!(band.contains(Point::new(-4.27, 10.0)));
        assert!(!band.contains(Point::new(-4.40, 10.0)));
    }

    /// #5065 once more: a mitred corner on a width node whose reach falls
    /// away along both sides comes to the point where the two slanted
    /// outer edges meet; it stood along the halfway normal, off both
    /// edges, so each edge bent at the corner.
    #[test]
    fn a_mitred_corner_meets_the_slanted_edges() {
        use crate::style::{LineCap, LineJoin, WidthNode};
        let mut r = BezPath::new();
        r.move_to((0.0, 0.0));
        r.line_to((40.0, 0.0));
        r.line_to((40.0, 20.0));
        r.line_to((0.0, 20.0));
        r.close_path();
        let nodes = [WidthNode::symmetric(0.0, 10.0)];
        let band = variable_band_joined(&r, 2.0, &nodes, 0.005, LineCap::Butt, LineJoin::Miter, 4.0);
        // The bottom edge, y = -5 + x / 15, run on to the left side's
        // edge, x = -5 + y / 15: they meet at -5.357 on both axes.
        assert!(band.contains(Point::new(-5.3, -5.3)));
        assert!(!band.contains(Point::new(-5.42, -5.42)));
        // On the bottom edge run on past the corner (-5.133 at x = -2).
        assert!(band.contains(Point::new(-2.0, -5.1)));
        assert!(!band.contains(Point::new(-2.0, -5.17)));
    }

    /// #5065: width nodes partway along the sides of a rectangle, the
    /// stretches between them running past a corner (one across the
    /// shape's closing point): the reach changes evenly along the sides,
    /// so the band's edges are straight there too, not bowed.
    #[test]
    fn a_variable_band_runs_straight_between_nodes_along_the_sides() {
        use crate::style::WidthNode;
        let mut r = BezPath::new();
        r.move_to((0.0, 0.0));
        r.line_to((40.0, 0.0));
        r.line_to((40.0, 20.0));
        r.line_to((0.0, 20.0));
        r.close_path();
        let nodes = [
            WidthNode::symmetric(20.0 / 120.0, 2.0),
            WidthNode::symmetric(50.0 / 120.0, 10.0),
            WidthNode::symmetric(80.0 / 120.0, 2.0),
            WidthNode::symmetric(110.0 / 120.0, 10.0),
        ];
        let band = variable_band(&r, 2.0, &nodes);
        // 10 of the 30 from the node at 20 to the one at 50: a reach of
        // 1 + 4 / 3; eased it was about 2.04.
        assert!(band.contains(Point::new(30.0, -2.28)));
        assert!(!band.contains(Point::new(30.0, -2.39)));
        // Across the closing point, 20 of the 30 from the node at 110 to
        // the one at 20: 5 - 8 / 3.
        assert!(band.contains(Point::new(10.0, -2.28)));
        assert!(!band.contains(Point::new(10.0, -2.39)));
    }

    #[test]
    fn a_variable_band_along_a_curve_has_no_cracks() {
        use super::variable_band;
        use crate::geometry::{BezPath, PathEl, Point};
        use crate::style::WidthNode;
        let mut arch = BezPath::new();
        arch.move_to(Point::new(10.0, 10.0));
        arch.curve_to(
            Point::new(30.0, 60.0),
            Point::new(80.0, 60.0),
            Point::new(110.0, 10.0),
        );
        let band = variable_band(&arch, 2.0, &[WidthNode::symmetric(0.5, 10.0)]);
        let moves = band
            .elements()
            .iter()
            .filter(|e| matches!(e, PathEl::MoveTo(_)))
            .count();
        assert_eq!(moves, 1);
        // No vertex of the outline comes near the path itself, but for
        // the middle of each butt end.
        let ends = [Point::new(10.0, 10.0), Point::new(110.0, 10.0)];
        let mut near = 0;
        crate::geometry::flatten(&band, 0.05, &mut |el| {
            if let PathEl::LineTo(p) | PathEl::MoveTo(p) = el {
                let (_, d, _) = super::locate_on_path(&arch, p).unwrap_or((0.0, 9.0, true));
                if d < 0.5 && ends.iter().all(|e| (*e - p).hypot() > 1e-6) {
                    near += 1;
                }
            }
        });
        assert_eq!(near, 0);
    }

    #[test]
    fn variable_band_follows_the_width_nodes() {
        use super::{locate_on_path, outline_band, variable_band};
        use crate::geometry::{BezPath, Point, Shape as _};
        use crate::style::{Stroke, WidthNode};
        let mut line = BezPath::new();
        line.move_to(Point::new(0.0, 0.0));
        line.line_to(Point::new(100.0, 0.0));
        // No nodes: the base width everywhere, butt ends.
        let b = variable_band(&line, 2.0, &[]).bounding_box();
        assert!((b.height() - 2.0).abs() < 1e-6 && (b.width() - 100.0).abs() < 1e-6);
        // A 10 mm node in the middle: 10 mm there, 2 mm at the ends.
        let band = variable_band(&line, 2.0, &[WidthNode::symmetric(0.5, 10.0)]);
        let b = band.bounding_box();
        assert!((b.height() - 10.0).abs() < 1e-3, "{b:?}");
        assert!(band.contains(Point::new(50.0, 4.9)));
        assert!(!band.contains(Point::new(2.0, 1.5)));
        assert!(band.contains(Point::new(2.0, 0.9)));
        // Only to the left (up, for a line going right).
        let node = WidthNode {
            at: 0.5,
            left: 6.0,
            right: 0.0,
        };
        let b = variable_band(&line, 0.0, &[node]).bounding_box();
        assert!(b.y0 > -1e-6 && (b.y1 - 6.0).abs() < 1e-3, "{b:?}");
        // Through the stroke, scaled with the object.
        let mut s = Stroke::new(crate::color::Color::BLACK, 2.0);
        assert!(outline_band(&line, &s, 1.0).is_none());
        s.widths.push(WidthNode::symmetric(0.5, 10.0));
        let b = outline_band(&line, &s, 2.0)
            .map(|p| p.bounding_box())
            .unwrap_or_default();
        assert!((b.height() - 20.0).abs() < 1e-3, "{b:?}");
        // Locating: a quarter along, 3 mm to the right.
        let (t, d, left) = locate_on_path(&line, Point::new(25.0, -3.0)).unwrap_or_default();
        assert!((t - 0.25).abs() < 1e-9 && (d - 3.0).abs() < 1e-9 && !left);
    }

    /// #1322: an ellipse is one closed loop, so wide nodes at its top
    /// and bottom give the band that width all the way round, across
    /// the seam at the ellipse's start too; the open arc of the same
    /// size thins to the base width at its ends.
    #[test]
    fn a_closed_loops_variable_band_runs_on_across_its_seam() {
        use super::{is_single_loop, variable_band};
        use crate::geometry::{ellipse_arc_path, ellipse_path, BezPath, Point, Rect, Shape as _};
        use crate::style::WidthNode;
        let rect = Rect::new(0.0, 0.0, 100.0, 100.0);
        let circle = ellipse_path(rect);
        assert!(is_single_loop(&circle));
        let wide = [
            WidthNode::symmetric(0.25, 10.0),
            WidthNode::symmetric(0.75, 10.0),
        ];
        let band = variable_band(&circle, 2.0, &wide);
        let b = band.bounding_box();
        // 5 mm out on every side, the seam (the start, at the right) too.
        assert!((b.x1 - 105.0).abs() < 0.05, "{b:?}");
        assert!((b.x0 + 5.0).abs() < 0.05, "{b:?}");
        assert!(band.contains(Point::new(104.5, 50.0)));
        assert!(band.contains(Point::new(104.5, 52.0)));
        assert!(band.contains(Point::new(104.5, 48.0)));
        // The open arc: half the base width (1 mm) at its ends.
        let arc = ellipse_arc_path(rect, 0.0, 359.0, false);
        assert!(!is_single_loop(&arc));
        let b = variable_band(&arc, 2.0, &wide).bounding_box();
        assert!((b.x1 - 101.0).abs() < 0.1, "{b:?}");
        // Two loops are not one.
        let mut two = circle.clone();
        two.extend(ellipse_path(Rect::new(20.0, 20.0, 80.0, 80.0)));
        assert!(!is_single_loop(&two));
        assert!(!is_single_loop(&BezPath::new()));
    }

    /// A live test of 0.41: on a circle the band tapers as on an open
    /// path and stays one ring, an outer and an inner contour. One node
    /// is wide at its place and eases to the base width half way round;
    /// a reach to the inside only (Shift), wider than the circle's
    /// radius, runs past its centre with smooth edges: no staircase, no
    /// loose slivers or extra contours.
    #[test]
    fn a_closed_loops_variable_band_is_a_tapering_ring() {
        use super::variable_band;
        use crate::geometry::{ellipse_path, PathEl, Point, Rect, Shape as _};
        use crate::style::WidthNode;
        // Counter-clockwise from the right: its left (inside) faces the
        // centre, (50, 50); a quarter of the way round is the top.
        let circle = ellipse_path(Rect::new(0.0, 0.0, 100.0, 100.0));
        // The contours of a band: their points, each one closed.
        let contours = |band: &crate::geometry::BezPath| {
            let mut out: Vec<Vec<Point>> = Vec::new();
            for el in band.elements() {
                match el {
                    PathEl::MoveTo(p) => out.push(vec![*p]),
                    PathEl::LineTo(p) => {
                        if let Some(c) = out.last_mut() {
                            c.push(*p);
                        }
                    }
                    _ => {}
                }
            }
            out
        };
        // The sharp corners of a set of contours: a smooth edge has
        // none, a staircase dozens.
        let sharp = |rings: &[Vec<Point>]| {
            rings
                .iter()
                .map(|c| {
                    let n = c.len();
                    (0..n)
                        .filter(|&i| {
                            let (a, b, d) = (c[i], c[(i + 1) % n], c[(i + 2) % n]);
                            let (u, v) = (b - a, d - b);
                            let turn = (u.x * v.y - u.y * v.x).atan2(u.x * v.x + u.y * v.y);
                            turn.abs() > 0.6
                        })
                        .count()
                })
                .sum::<usize>()
        };
        // One node, 10 mm wide at the top.
        let band = variable_band(&circle, 2.0, &[WidthNode::symmetric(0.25, 10.0)]);
        let rings = contours(&band);
        assert_eq!(rings.len(), 2, "an outer and an inner contour");
        // 5 mm each way at the top, half the base width (1 mm) at the
        // bottom, between the two at the sides, the same on both.
        assert!(band.contains(Point::new(50.0, 104.8)));
        assert!(band.contains(Point::new(50.0, 95.2)));
        assert!(!band.contains(Point::new(50.0, 105.3)));
        assert!(band.contains(Point::new(50.0, -0.9)));
        assert!(!band.contains(Point::new(50.0, -1.2)));
        assert!(!band.contains(Point::new(50.0, 1.2)));
        let reach_out = |x: f64| {
            (0..400)
                .map(|i| x.signum() * (50.0 + i as f64 * 0.025))
                .take_while(|d| band.contains(Point::new(50.0 + d, 50.0)))
                .last()
                .map_or(0.0, |d| d.abs() - 50.0)
        };
        let (right, left) = (reach_out(1.0), reach_out(-1.0));
        assert!(right > 1.5 && right < 4.5, "{right}");
        assert!((right - left).abs() < 0.1, "{right} {left}");
        assert!(!band.contains(Point::new(50.0, 50.0)), "a ring");
        // Both smooth.
        assert_eq!(sharp(&rings), 0);
        // A reach of 75 mm inside at the top, easing to 1 mm by 0.6,
        // the outside 1 mm all round: still one ring with smooth edges.
        let inside = [
            WidthNode {
                at: 0.25,
                left: 75.0,
                right: 1.0,
            },
            WidthNode::symmetric(0.6, 2.0),
        ];
        let band = variable_band(&circle, 2.0, &inside);
        let rings = contours(&band);
        assert_eq!(rings.len(), 2, "an outer and an inner contour");
        // The centre is covered, the top a ring's width out and no more.
        assert!(band.contains(Point::new(50.0, 50.0)));
        assert!(band.contains(Point::new(50.0, 100.9)));
        assert!(!band.contains(Point::new(50.0, 101.2)));
        // Smooth but for a few short notches where the pieces meet at the
        // centre; their far ends zigzagged into over a hundred corners
        // and left a sliver.
        let corners = sharp(&rings);
        assert!(corners <= 16, "{corners}");
        // Wider than the whole circle: no slivers, no staircase.
        let band = variable_band(
            &circle,
            2.0,
            &[
                WidthNode {
                    at: 0.25,
                    left: 120.0,
                    right: 1.0,
                },
                WidthNode::symmetric(0.6, 2.0),
            ],
        );
        let rings = contours(&band);
        assert!(rings.len() <= 2, "{}", rings.len());
        assert!(rings.iter().all(|c| c.len() > 20), "a sliver");
        let corners = sharp(&rings);
        assert!(corners <= 16, "{corners}");
    }

    #[test]
    fn closed_variable_bands_have_no_gaps_at_the_corners() {
        use super::variable_band;
        use crate::geometry::{Point, Rect, Shape as _};
        let sq = Rect::new(0.0, 0.0, 50.0, 50.0).to_path(0.01);
        let band = variable_band(&sq, 4.0, &[]);
        // The outer corner is covered on both sides of the seam.
        assert!(band.contains(Point::new(-1.2, -1.2)));
        assert!(band.contains(Point::new(51.2, 51.2)));
        assert!(!band.contains(Point::new(-1.6, -1.6)));
        assert!(!band.contains(Point::new(25.0, 25.0)));
    }

    /// A live test of 0.41: on a closed object the variable outline made
    /// a step and left an open node where the path closes. Nodes either
    /// side of the closing point, or on it, taper across it as anywhere
    /// else: the reach there is the eased one, the same just before and
    /// just after it, and the band stays one ring of two smooth contours.
    #[test]
    fn a_variable_band_tapers_across_the_closing_point() {
        use super::variable_band;
        use crate::geometry::{ellipse_path, PathEl, Point, Rect};
        use crate::style::WidthNode;
        // Starts and closes at the right, (100, 50), running up.
        let circle = ellipse_path(Rect::new(0.0, 0.0, 100.0, 100.0));
        let ring_count = |band: &crate::geometry::BezPath| {
            band.elements()
                .iter()
                .filter(|e| matches!(e, PathEl::MoveTo(_)))
                .count()
        };
        // How far out the band reaches at `deg` degrees round from the
        // closing point.
        let reach = |band: &crate::geometry::BezPath, deg: f64| {
            let (c, s) = (deg.to_radians().cos(), deg.to_radians().sin());
            (0..800)
                .map(|i| 50.0 + i as f64 * 0.01)
                .take_while(|r| band.contains(Point::new(50.0 + r * c, 50.0 + r * s)))
                .last()
                .map_or(0.0, |r| r - 50.0)
        };
        // A node a twentieth before the close and one after, 10 mm wide.
        let band = variable_band(
            &circle,
            2.0,
            &[
                WidthNode::symmetric(0.05, 10.0),
                WidthNode::symmetric(0.95, 10.0),
            ],
        );
        assert_eq!(ring_count(&band), 2);
        for deg in [-10.0, -3.0, -0.5, 0.0, 0.5, 3.0, 10.0] {
            let r = reach(&band, deg);
            assert!((r - 5.0).abs() < 0.1, "{deg}: {r}");
        }
        // Half way round too: the two nodes say the same.
        assert!((reach(&band, 180.0) - 5.0).abs() < 0.1);
        // One node on the closing point itself: the same either side,
        // easing away smoothly with no step.
        let band = variable_band(&circle, 2.0, &[WidthNode::symmetric(0.0, 10.0)]);
        assert_eq!(ring_count(&band), 2);
        assert!((reach(&band, 0.0) - 5.0).abs() < 0.1);
        let mut last = reach(&band, 0.0);
        for deg in (1..=180).step_by(3) {
            let (up, down) = (reach(&band, deg as f64), reach(&band, -deg as f64));
            assert!((up - down).abs() < 0.1, "{deg}: {up} {down}");
            assert!(
                up <= last + 0.02 && last - up < 0.5,
                "{deg}: {last} to {up}"
            );
            last = up;
        }
        assert!((last - 1.0).abs() < 0.1, "{last}");
    }

    /// #776: a wide node at a rectangle's corner, its reach falling away
    /// down the next side. The inside of the corner follows that fall
    /// with no round bulge as wide as the corner's reach standing out
    /// and a notch where it met the band; the outside of the corner
    /// stays round, and its arc is drawn within a hundredth of a
    /// millimetre.
    #[test]
    fn a_wide_corner_node_leaves_no_notch_inside_and_a_smooth_arc_outside() {
        use super::variable_band;
        use crate::geometry::{Point, Rect, Shape as _};
        use crate::style::WidthNode;
        // From the bottom-left corner: bottom, right side, top (leftwards)
        // and the left side down; the top-left corner 317 mm along.
        let path = Rect::new(0.0, 0.0, 113.0, 91.0).to_path(0.01);
        let total = 2.0 * (113.0 + 91.0);
        let c = (113.0 + 91.0 + 113.0) / total;
        // The rectangle is a closed loop, so a thin node at its start
        // (its end) makes the reach fall away down the left side; without
        // one the reach would ease all the way round to the first node
        // (#1322).
        let nodes = [
            WidthNode::symmetric(c - 9.0 / total, 0.2),
            WidthNode::symmetric(c - 0.3 / total, 118.0),
            WidthNode::symmetric(1.0, 0.2),
        ];
        let band = variable_band(&path, 0.2, &nodes);
        // 20 mm down the left side the reach has fallen to about 45.9 mm
        // inside, evenly from the corner to the bottom along the straight
        // side (#5065); the old bulge reached 55.5 mm there.
        assert!(band.contains(Point::new(44.5, 71.0)));
        assert!(!band.contains(Point::new(47.5, 71.0)), "a bulge inside");
        // Outside, round about the corner with the corner's reach.
        let r = 59.0 - 0.01;
        for deg in [100.0f64, 135.0, 170.0] {
            let (sin, cos) = deg.to_radians().sin_cos();
            assert!(band.contains(Point::new(r * 0.98 * cos, 91.0 + r * 0.98 * sin)));
            assert!(!band.contains(Point::new(r * 1.01 * cos, 91.0 + r * 1.01 * sin)));
        }
        // The arc's chords stay close to it: no corner of the outline
        // between its points lies far inside the circle.
        let corner = Point::new(0.0, 91.0);
        let mut worst: f64 = 0.0;
        let mut last: Option<Point> = None;
        for el in band.elements() {
            let p = match el {
                crate::geometry::PathEl::MoveTo(p) | crate::geometry::PathEl::LineTo(p) => *p,
                crate::geometry::PathEl::CurveTo(_, _, p)
                | crate::geometry::PathEl::QuadTo(_, p) => *p,
                crate::geometry::PathEl::ClosePath => continue,
            };
            if let Some(q) = last {
                let on_arc = |p: Point| {
                    let d = p - corner;
                    (d.hypot() - 59.0).abs() < 0.05 && d.x < -5.0 && d.y > 5.0
                };
                if on_arc(p) && on_arc(q) {
                    let mid = Point::new((p.x + q.x) / 2.0, (p.y + q.y) / 2.0);
                    worst = worst.max(59.0 - (mid - corner).hypot());
                }
            }
            last = Some(p);
        }
        assert!(worst < 0.01, "chords {worst} mm inside the arc");
    }

    /// A reach wider than a curve's radius fills the curve's inside
    /// whole, with the joins on the outside only (#776).
    #[test]
    fn a_reach_wider_than_the_curve_fills_its_inside() {
        use super::variable_band;
        use crate::geometry::{Circle, Point, Shape as _};
        use crate::style::WidthNode;
        let circle = Circle::new((0.0, 0.0), 2.0).to_path(0.01);
        let band = variable_band(&circle, 10.0, &[WidthNode::symmetric(0.5, 10.0)]);
        for (x, y) in [
            (0.0, 0.0),
            (0.5, -0.3),
            (-1.0, 1.0),
            (6.5, 0.0),
            (0.0, -6.5),
        ] {
            assert!(band.contains(Point::new(x, y)), "({x}, {y})");
        }
        assert!(!band.contains(Point::new(7.3, 0.0)));
        let area = band.area().abs();
        let want = std::f64::consts::PI * 49.0;
        assert!((area - want).abs() < want * 0.02, "{area} against {want}");
    }

    /// #1005: a closed region split along open cutters: a line across a
    /// circle halves it, two lines make three pieces, a polyline and a
    /// curve cut off exactly what they enclose, and a cutter that ends
    /// inside or misses leaves one piece. The areas always add up.
    #[test]
    fn closed_regions_are_split_along_open_cutters() {
        use super::slice_open;
        use crate::geometry::{BezPath, PathEl, Rect, Shape as _};
        use std::f64::consts::PI;
        let area = |p: &BezPath| p.area().abs();
        let total = |ps: &[BezPath]| ps.iter().map(area).sum::<f64>();
        let line = |pts: &[(f64, f64)]| {
            let mut p = BezPath::new();
            p.move_to(pts[0]);
            for q in &pts[1..] {
                p.line_to(*q);
            }
            p
        };
        let r = 20.0;
        let circle = kurbo::Circle::new((0.0, 0.0), r).to_path(1e-4);
        let full = area(&circle);
        assert!((full - PI * r * r).abs() < 0.01, "{full}");
        // A line through the centre: two halves, each keeping its arc.
        let halves = slice_open(&circle, &[line(&[(-30.0, 0.0), (30.0, 0.0)])]);
        assert_eq!(halves.len(), 2, "{halves:?}");
        for h in &halves {
            assert!((area(h) - full / 2.0).abs() < 1e-3, "{}", area(h));
            assert!(h
                .elements()
                .iter()
                .any(|e| matches!(e, PathEl::CurveTo(..))));
        }
        // The issue's slanted line, past the outline at both ends.
        let slanted = slice_open(&circle, &[line(&[(-25.0, -18.0), (22.0, 15.0)])]);
        assert_eq!(slanted.len(), 2);
        assert!(
            (total(&slanted) - full).abs() < 1e-4,
            "{} {full}",
            total(&slanted)
        );
        // Two lines 5 mm either side of the centre: three pieces, the
        // outer two circular segments (430.42 mm2 each, the circle drawn
        // with curves a hair larger than the true one), the middle band
        // the rest (395.79 mm2).
        let d: f64 = 5.0;
        let segment = r * r * (d / r).acos() - d * (r * r - d * d).sqrt();
        let three = slice_open(
            &circle,
            &[
                line(&[(-30.0, -d), (30.0, -d)]),
                line(&[(-30.0, d), (30.0, d)]),
            ],
        );
        assert_eq!(three.len(), 3, "{three:?}");
        let mut areas: Vec<f64> = three.iter().map(area).collect();
        areas.sort_by(f64::total_cmp);
        assert!(
            (areas[0] - (full - 2.0 * segment)).abs() < 0.01,
            "{areas:?}"
        );
        assert!((areas[1] - segment).abs() < 0.005, "{areas:?}");
        assert!((areas[2] - segment).abs() < 0.005, "{areas:?}");
        assert!((total(&three) - full).abs() < 1e-4);
        // A line that ends inside, or misses: one piece, the whole.
        for cutter in [
            line(&[(-30.0, 0.0), (0.0, 0.0)]),
            line(&[(-30.0, 30.0), (30.0, 30.0)]),
        ] {
            let one = slice_open(&circle, &[cutter]);
            assert_eq!(one.len(), 1, "{one:?}");
            assert!((area(&one[0]) - full).abs() < 1e-3);
        }
        // A polyline entering on the left and leaving at the top cuts off
        // a 10 by 10 corner of a 40 by 20 rectangle.
        let rect = Rect::new(0.0, 0.0, 40.0, 20.0).to_path(0.01);
        let corner = slice_open(&rect, &[line(&[(-10.0, 10.0), (10.0, 10.0), (10.0, 30.0)])]);
        assert_eq!(corner.len(), 2);
        let mut areas: Vec<f64> = corner.iter().map(area).collect();
        areas.sort_by(f64::total_cmp);
        assert!((areas[0] - 100.0).abs() < 1e-6, "{areas:?}");
        assert!((areas[1] - 700.0).abs() < 1e-6, "{areas:?}");
        // A curved cutter: a half circle of radius 10 standing on the
        // bottom edge cuts off a half disc, its arc kept as curves.
        let mut bump = line(&[(10.0, -5.0), (10.0, 0.0)]);
        let arc = kurbo::Arc::new((20.0, 0.0), (10.0, 10.0), PI, -PI, 0.0);
        arc.to_cubic_beziers(1e-4, |a, b, p| bump.curve_to(a, b, p));
        bump.line_to((30.0, -5.0));
        let cut = slice_open(&rect, &[bump]);
        assert_eq!(cut.len(), 2, "{cut:?}");
        let mut areas: Vec<f64> = cut.iter().map(area).collect();
        areas.sort_by(f64::total_cmp);
        let disc = PI * 100.0 / 2.0;
        assert!((areas[0] - disc).abs() < 0.01, "{areas:?}");
        assert!((areas[1] - (800.0 - disc)).abs() < 0.01, "{areas:?}");
        assert!(cut.iter().all(|p| p
            .elements()
            .iter()
            .any(|e| matches!(e, PathEl::CurveTo(..)))));
        // No cutter: the region as it is.
        assert_eq!(slice_open(&rect, &[]).len(), 1);
    }

    /// #828: an open path cut by closed regions keeps its pieces outside
    /// them (or inside), open, each a part of its own line or curve.
    #[test]
    fn open_paths_are_cut_by_closed_regions() {
        use super::{cut_open, Keep};
        use crate::geometry::{BezPath, PathEl, Point, Rect, Shape as _};
        let rect = Rect::new(20.0, -10.0, 60.0, 10.0).to_path(0.01);
        let mut line = BezPath::new();
        line.move_to((0.0, 0.0));
        line.line_to((80.0, 0.0));
        let outside = cut_open(&line, std::slice::from_ref(&rect), Keep::Outside);
        let starts: Vec<Point> = outside
            .elements()
            .iter()
            .filter_map(|e| match e {
                PathEl::MoveTo(p) => Some(*p),
                _ => None,
            })
            .collect();
        assert_eq!(starts.len(), 2, "{outside:?}");
        let b = outside.bounding_box();
        assert!((b.x0 - 0.0).abs() < 1e-9 && (b.x1 - 80.0).abs() < 1e-9);
        assert!(!outside
            .elements()
            .iter()
            .any(|e| matches!(e, PathEl::ClosePath)));
        let len: f64 = outside.segments().map(|s| s.arclen(1e-6)).sum();
        assert!((len - 40.0).abs() < 1e-6, "{len}");
        let inside = cut_open(&line, std::slice::from_ref(&rect), Keep::Inside);
        let b = inside.bounding_box();
        assert!(
            (b.x0 - 20.0).abs() < 1e-6 && (b.x1 - 60.0).abs() < 1e-6,
            "{b:?}"
        );
        // A curve keeps its curve: the cut pieces are parts of it.
        let mut arc = BezPath::new();
        arc.move_to((0.0, 0.0));
        arc.curve_to((20.0, 40.0), (60.0, 40.0), (80.0, 0.0));
        let cut = cut_open(
            &arc,
            &[Rect::new(30.0, 0.0, 50.0, 50.0).to_path(0.01)],
            Keep::Outside,
        );
        let curves = cut
            .elements()
            .iter()
            .filter(|e| matches!(e, PathEl::CurveTo(..)))
            .count();
        assert_eq!(curves, 2, "{cut:?}");
        let full: f64 = arc.segments().map(|s| s.arclen(1e-6)).sum();
        let kept: f64 = cut.segments().map(|s| s.arclen(1e-6)).sum();
        assert!(kept < full - 15.0 && kept > full - 25.0, "{kept} of {full}");
        // Two regions: outside both.
        let two = cut_open(
            &line,
            &[rect.clone(), Rect::new(70.0, -5.0, 90.0, 5.0).to_path(0.01)],
            Keep::Outside,
        );
        let len: f64 = two.segments().map(|s| s.arclen(1e-6)).sum();
        assert!((len - 30.0).abs() < 1e-6, "{len}");
    }

    /// A slanted flat nib (45 degrees, 2 mm, stretch 0.1) along a
    /// horizontal line: the band's top edge runs through the point of the
    /// nib that touches it, 0.7 mm to the right of the line's start, so
    /// near the start the band is only as high as the nib there. Each
    /// segment's band stood straight above its own ends instead, a step
    /// off the nibs at the joints, so a drawn stroke was edged with teeth
    /// and blocks (#2334).
    #[test]
    fn a_slanted_nib_band_meets_the_nib_at_its_touching_point() {
        use super::calligraphic_band;
        use crate::geometry::{BezPath, Point, Shape as _};
        let mut line = BezPath::new();
        line.move_to(Point::new(0.0, 0.0));
        line.line_to(Point::new(10.0, 0.0));
        let band = calligraphic_band(&line, 2.0, 0.1, 45.0);
        // Support of the nib straight up: h = sqrt((a sin45)^2 + (b cos45)^2),
        // touching at x = (a^2 - b^2) sin45 cos45 / h.
        let (a, b) = (1.0f64, 0.1f64);
        let s = std::f64::consts::FRAC_1_SQRT_2;
        let h = ((a * s).powi(2) + (b * s).powi(2)).sqrt();
        let x = (a * a - b * b) * s * s / h;
        assert!(
            (band.bounding_box().y1 - h).abs() < 0.01,
            "{:?}",
            band.bounding_box()
        );
        assert!(band.contains(Point::new(5.0, h - 0.02)));
        assert!(band.contains(Point::new(x + 0.05, h - 0.02)));
        // Above the start of the line, left of the touching point, the nib
        // is low: nothing of the band is there.
        assert!(!band.contains(Point::new(0.05, h - 0.02)));
        assert!(!band.contains(Point::new(10.0 - 0.05, -(h - 0.02))));
        // Along a bent line the edge has no notches: every point a little
        // inside the swept nibs is in the band.
        let mut bent = BezPath::new();
        bent.move_to(Point::new(0.0, 0.0));
        for i in 1..=60 {
            let t = i as f64 / 60.0 * std::f64::consts::PI;
            bent.line_to(Point::new(10.0 * t, 5.0 * t.sin()));
        }
        let band = calligraphic_band(&bent, 2.0, 0.1, 45.0);
        for i in 0..=600 {
            let t = i as f64 / 600.0 * std::f64::consts::PI;
            let c = Point::new(10.0 * t, 5.0 * t.sin());
            for k in 0..16 {
                let u = k as f64 / 16.0 * std::f64::consts::TAU;
                let (ex, ey) = (0.95 * a * u.cos(), 0.95 * b * u.sin());
                let q = Point::new(c.x + (ex - ey) * s, c.y + (ex + ey) * s);
                assert!(band.contains(q), "{q:?} of the nib at {c:?}");
            }
        }
    }

    #[test]
    fn calligraphic_band_ends_flat_for_butt_caps_and_further_for_square_ones() {
        use super::calligraphic_band_capped;
        use crate::geometry::{BezPath, Point, Shape as _};
        use crate::style::LineCap;
        // A nib 5 mm wide along the line, 0.6 mm across it (#5427).
        let mut line = BezPath::new();
        line.move_to(Point::new(0.0, 0.0));
        line.line_to(Point::new(100.0, 0.0));
        let band = |cap| calligraphic_band_capped(&line, 5.0, 0.12, 0.0, cap).bounding_box();
        let butt = band(LineCap::Butt);
        assert!(butt.x0.abs() < 1e-6 && (butt.x1 - 100.0).abs() < 1e-6, "{butt:?}");
        assert!((butt.height() - 0.6).abs() < 0.01, "{butt:?}");
        let square = band(LineCap::Square);
        assert!((square.x0 + 2.5).abs() < 1e-6 && (square.x1 - 102.5).abs() < 1e-6, "{square:?}");
        let round = band(LineCap::Round);
        assert!((round.x0 + 2.5).abs() < 0.01 && (round.x1 - 102.5).abs() < 0.01, "{round:?}");
        // A closed path has no ends to cap.
        let mut ring = BezPath::new();
        ring.move_to(Point::new(0.0, 0.0));
        ring.line_to(Point::new(10.0, 0.0));
        ring.line_to(Point::new(10.0, 10.0));
        ring.close_path();
        let closed = calligraphic_band_capped(&ring, 2.0, 0.5, 0.0, LineCap::Butt).bounding_box();
        assert!((closed.x0 + 1.0).abs() < 0.01, "{closed:?}");
    }

    /// #6057: a calligraphic outline round a small circle (10 mm across)
    /// is round when zoomed in: its outer edge keeps within a few
    /// thousandths of a millimetre of the circle it follows, where it was
    /// a polygon of about two dozen sides, sagging 0.05 mm between them.
    #[test]
    fn calligraphic_band_round_a_small_circle_stays_round() {
        use super::calligraphic_band;
        use crate::geometry::{Circle, PathEl, Point, Shape as _};
        let ring = Circle::new(Point::new(0.0, 0.0), 4.0).to_path(1e-6);
        // Nearly round nib, 1.7 mm: the outer edge at about 4.85 mm.
        let band = calligraphic_band(&ring, 1.7, 0.99, 0.0);
        let mut corners = Vec::new();
        for el in band.elements() {
            match *el {
                PathEl::MoveTo(p) | PathEl::LineTo(p) => corners.push(p),
                _ => {}
            }
        }
        let outer: Vec<Point> = corners.iter().copied().filter(|p| p.to_vec2().hypot() > 4.5).collect();
        assert!(outer.len() > 40, "{}", outer.len());
        let least = outer
            .iter()
            .zip(outer.iter().skip(1))
            .filter(|(p, q)| (**p - **q).hypot() < 3.0)
            .map(|(p, q)| p.midpoint(*q).to_vec2().hypot())
            .fold(f64::MAX, f64::min);
        assert!(least > 4.835, "an edge sags to {least}");
    }

    #[test]
    fn calligraphic_band_is_thin_along_the_nib_and_full_across_it() {
        use super::calligraphic_band;
        use crate::geometry::{BezPath, Point, Shape as _};
        // Flat nib at 0 degrees, 2 mm wide, stretch 0.1.
        let mut horizontal = BezPath::new();
        horizontal.move_to(Point::new(0.0, 0.0));
        horizontal.line_to(Point::new(50.0, 0.0));
        let hb = calligraphic_band(&horizontal, 2.0, 0.1, 0.0).bounding_box();
        // Across a horizontal stroke the nib offers only its 0.2 mm side.
        assert!(hb.height() < 0.25 && hb.height() > 0.15, "{hb:?}");
        let mut vertical = BezPath::new();
        vertical.move_to(Point::new(0.0, 0.0));
        vertical.line_to(Point::new(0.0, 50.0));
        let vb = calligraphic_band(&vertical, 2.0, 0.1, 0.0).bounding_box();
        assert!((vb.width() - 2.0).abs() < 0.05, "{vb:?}");
        // The round pen (stretch 1) is a plain 2 mm stroke with round ends.
        let rb = calligraphic_band(&horizontal, 2.0, 1.0, 0.0).bounding_box();
        assert!(
            (rb.height() - 2.0).abs() < 0.05 && (rb.width() - 52.0).abs() < 0.05,
            "{rb:?}"
        );
    }

    use super::*;
    use crate::geometry::{Rect, Shape as _};

    fn square(x: f64) -> BezPath {
        Rect::new(x, 0.0, x + 10.0, 10.0).to_path(0.01)
    }

    fn square_side(side: f64) -> BezPath {
        let mut p = BezPath::new();
        p.move_to((0.0, 0.0));
        p.line_to((side, 0.0));
        p.line_to((side, side));
        p.line_to((0.0, side));
        p.close_path();
        p
    }

    #[test]
    fn inside_and_outside_outlines_cover_one_side_of_the_path() {
        use crate::style::{OutlinePosition, Stroke};
        let sq = square_side(20.0);
        let mut st = Stroke::new(crate::Color::BLACK, 2.0);
        // Centred: a plain stroke, no band.
        assert!(outline_band(&sq, &st, 1.0).is_none());
        st.position = OutlinePosition::Inside;
        let inside = outline_band(&sq, &st, 1.0).expect("band");
        let b = inside.bounding_box();
        assert!(
            b.x0.abs() < 0.01 && (b.x1 - 20.0).abs() < 0.01,
            "inside stays in the path: {b:?}"
        );
        // A 2 mm frame inside a 20 mm square: 400 - 256.
        assert!(
            (inside.area().abs() - 144.0).abs() < 0.5,
            "{}",
            inside.area()
        );
        st.position = OutlinePosition::Outside;
        let outside = outline_band(&sq, &st, 1.0).expect("band");
        let b = outside.bounding_box();
        assert!(
            (b.x0 + 2.0).abs() < 0.01 && (b.x1 - 22.0).abs() < 0.01,
            "outside reaches the full width out: {b:?}"
        );
        // Mitred corners: 576 - 400.
        assert!(
            (outside.area().abs() - 176.0).abs() < 0.5,
            "{}",
            outside.area()
        );
        // The scale applies to the width.
        let scaled = outline_band(&sq, &st, 2.0).expect("band");
        assert!((scaled.bounding_box().x0 + 4.0).abs() < 0.01);
        // An open line keeps a centred outline.
        let mut line = BezPath::new();
        line.move_to((0.0, 0.0));
        line.line_to((30.0, 0.0));
        let open = outline_band(&line, &st, 1.0).expect("band");
        let b = open.bounding_box();
        assert!(
            (b.y0 + 1.0).abs() < 0.01 && (b.y1 - 1.0).abs() < 0.01,
            "{b:?}"
        );
        // Hairlines stay plain.
        let mut hair = Stroke::hairline(crate::Color::BLACK);
        hair.position = OutlinePosition::Inside;
        assert!(outline_band(&sq, &hair, 1.0).is_none());
    }

    #[test]
    fn the_mitre_limit_bevels_sharp_corners() {
        use crate::style::Stroke;
        // A narrow spike: about 11 degrees at the tip.
        let mut spike = BezPath::new();
        spike.move_to((0.0, 0.0));
        spike.line_to((50.0, 5.0));
        spike.line_to((0.0, 10.0));
        let mut st = Stroke::new(crate::Color::BLACK, 1.0);
        st.miter_limit = 5.0;
        let sharp = stroke_area(&spike, &st).bounding_box().x1;
        st.miter_limit = 30.0;
        let cut = stroke_area(&spike, &st).bounding_box().x1;
        assert!(sharp > 54.0, "{sharp}");
        assert!(cut < 51.0, "{cut}");
    }

    /// A thick outline with the default mitre limit keeps narrow turns
    /// (the joins inside lettering) to a bevel, not a long spike (#894).
    #[test]
    fn a_thick_default_outline_grows_no_spikes() {
        use crate::style::Stroke;
        // Two turns of about 20 degrees, like a stem meeting a serifless
        // curve; the outline is as wide as the shape is tall.
        let mut shape = BezPath::new();
        shape.move_to((0.0, 0.0));
        shape.line_to((40.0, 0.0));
        shape.line_to((0.0, 7.0));
        shape.line_to((0.0, 14.0));
        shape.line_to((40.0, 14.0));
        shape.close_path();
        let st = Stroke::new(crate::Color::BLACK, 14.0);
        let reach = stroke_area(&shape, &st).bounding_box();
        // Half the width each side and a bevel: never several widths out.
        assert!(reach.x1 < 40.0 + 14.0, "{reach:?}");
        assert!(reach.x0 > -14.0, "{reach:?}");
    }

    /// Whether `p` is on the drawn part of `dashes` (within `tol`).
    fn covered(dashes: &BezPath, p: Point, tol: f64) -> bool {
        use kurbo::ParamCurveNearest as _;
        dashes
            .segments()
            .any(|s| s.nearest(p, 1e-6).distance_sq <= tol * tol)
    }

    #[test]
    fn aligned_dashes_put_corners_and_ends_on_dashes() {
        use kurbo::ParamCurveArclen as _;
        let sq = square_side(20.0);
        // 3 on, 2 off: 20 / 5 = 4 repeats per side exactly.
        let d = aligned_dashes(&sq, &[3.0, 2.0]);
        for corner in [(0.0, 0.0), (20.0, 0.0), (20.0, 20.0), (0.0, 20.0)] {
            assert!(
                covered(&d, Point::new(corner.0, corner.1), 1e-6),
                "{corner:?}"
            );
        }
        // Every side has 4 dashes, the corner ones shared: 16 pieces.
        let pieces = d
            .elements()
            .iter()
            .filter(|e| matches!(e, PathEl::MoveTo(_)))
            .count();
        assert_eq!(pieces, 16);
        // Gaps fall between them: 2.5 mm from a corner is off.
        assert!(!covered(&d, Point::new(2.5, 0.0), 0.01));
        // A side that does not hold whole repeats is stretched: 23 mm with
        // a 5 mm pattern takes 5 repeats of 4.6 mm, still on the corners.
        let mut line = BezPath::new();
        line.move_to((0.0, 0.0));
        line.line_to((23.0, 0.0));
        let d = aligned_dashes(&line, &[3.0, 2.0]);
        assert!(covered(&d, Point::new(0.0, 0.0), 1e-6));
        assert!(covered(&d, Point::new(23.0, 0.0), 1e-6));
        let total: f64 = d.segments().map(|s| s.arclen(1e-6)).sum();
        // 5 dashes of 2.76 mm (two halves at the ends): 3/5 of the length.
        assert!((total - 23.0 * 0.6).abs() < 1e-3, "{total}");
        // A smooth closed curve has no corners: one run around it.
        let circle = kurbo::Circle::new((0.0, 0.0), 10.0).to_path(0.01);
        let d = aligned_dashes(&circle, &[3.0, 2.0]);
        assert!(!d.elements().is_empty());
        // In the outline: aligned dashes go through the band.
        let mut st = crate::style::Stroke::new(crate::Color::BLACK, 1.0);
        st.dash = vec![3.0, 2.0];
        assert!(outline_band(&sq, &st, 1.0).is_none());
        st.align_dashes = true;
        let band = outline_band(&sq, &st, 1.0).expect("band");
        assert!(band.area().abs() > 1.0);
        // Degenerate patterns leave the path as it is.
        assert_eq!(aligned_dashes(&sq, &[0.0, 0.0]).elements(), sq.elements());
        assert_eq!(aligned_dashes(&sq, &[]).elements(), sq.elements());
    }

    #[test]
    fn stroke_area_covers_the_outline_and_hairlines_cover_nothing() {
        let mut line = BezPath::new();
        line.move_to((0.0, 0.0));
        line.line_to((50.0, 0.0));
        let s = crate::style::Stroke::new(crate::Color::BLACK, 2.0);
        let a = stroke_area(&line, &s);
        let b = a.bounding_box();
        assert!(
            (b.width() - 50.0).abs() < 0.01 && (b.height() - 2.0).abs() < 0.01,
            "{b:?}"
        );
        assert!((a.area().abs() - 100.0).abs() < 0.5, "{}", a.area());
        // Round caps reach half the width past the ends.
        let mut round = s.clone();
        round.cap = crate::style::LineCap::Round;
        assert!((stroke_area(&line, &round).bounding_box().width() - 52.0).abs() < 0.05);
        // Dashes leave gaps: half on, half off.
        let mut dashed = s.clone();
        dashed.dash = vec![2.5, 2.5];
        let d = stroke_area(&line, &dashed).area().abs();
        assert!((d - 50.0).abs() < 2.0, "{d}");
        let hair = crate::style::Stroke::hairline(crate::Color::BLACK);
        assert!(stroke_area(&line, &hair).elements().is_empty());
    }

    #[test]
    fn weld_two_overlapping_squares() {
        let w = overlay(&square(0.0), &square(5.0), Op::Weld);
        let b = w.bounding_box();
        assert!((b.x0 - 0.0).abs() < 1e-6 && (b.x1 - 15.0).abs() < 1e-6);
        assert!((w.area().abs() - 150.0).abs() < 1e-3);
    }

    #[test]
    fn offset_grows_and_shrinks() {
        let grown = offset(&square(0.0), 2.0);
        let b = grown.bounding_box();
        assert!(
            (b.x0 + 2.0).abs() < 0.05 && (b.x1 - 12.0).abs() < 0.05,
            "{b:?}"
        );
        let shrunk = offset(&square(0.0), -2.0);
        let b = shrunk.bounding_box();
        assert!(
            (b.x0 - 2.0).abs() < 0.05 && (b.x1 - 8.0).abs() < 0.05,
            "{b:?}"
        );
    }

    #[test]
    fn offset_corners_are_mitred_round_or_bevelled() {
        let area = |j: Join| offset_with(&square(0.0), 2.0, j).area().abs();
        assert!(
            (area(Join::Miter) - 196.0).abs() < 0.2,
            "{}",
            area(Join::Miter)
        );
        let round = 180.0 + std::f64::consts::PI * 4.0;
        assert!(
            (area(Join::Round) - round).abs() < 0.3,
            "{}",
            area(Join::Round)
        );
        assert!(
            (area(Join::Bevel) - 188.0).abs() < 0.2,
            "{}",
            area(Join::Bevel)
        );
        assert!(offset_with(&square(0.0), f64::NAN, Join::Miter)
            .elements()
            .is_empty());
    }

    /// A plus sign drawn as two crossing bars turning the same way, as the
    /// strokes of a letter in a variable font: 20 x 10 and 10 x 20.
    fn crossing_bars() -> BezPath {
        let mut cross = Rect::new(0.0, 5.0, 20.0, 15.0).to_path(0.01);
        cross.extend(Rect::new(5.0, 0.0, 15.0, 20.0).to_path(0.01));
        cross
    }

    fn subpath_count(p: &BezPath) -> usize {
        p.elements()
            .iter()
            .filter(|e| matches!(e, PathEl::MoveTo(_)))
            .count()
    }

    /// Read with the nonzero rule, the overlap of two strokes is no hole:
    /// the inside offset is one plus sign, where the even-odd rule made a
    /// contour round the overlap too (#2156).
    #[test]
    fn offset_reads_overlapping_strokes_with_the_fill_rule_given() {
        let cross = crossing_bars();
        let nonzero = offset_filled(&cross, -1.0, Join::Miter, FillRule::NonZero);
        assert_eq!(subpath_count(&nonzero), 1);
        // Bars 8 wide, 18 long: 2 * 144 - 64.
        assert!(
            (nonzero.area().abs() - 224.0).abs() < 0.2,
            "{}",
            nonzero.area()
        );
        let even = offset_filled(&cross, -1.0, Join::Miter, FillRule::EvenOdd);
        assert!(subpath_count(&even) > 1);
        assert_eq!(
            offset_with(&cross, -1.0, Join::Miter).elements(),
            even.elements()
        );
    }

    /// A square slid along (5, 3): the square, its copy and the band
    /// between, 100 + 10 * 3 + 10 * 5.
    #[test]
    fn sweep_of_a_square() {
        let s = sweep(&square(0.0), Vec2::new(5.0, 3.0), FillRule::EvenOdd);
        assert_eq!(subpath_count(&s), 1);
        assert!((s.area().abs() - 180.0).abs() < 1e-6, "{}", s.area());
        let b = s.bounding_box();
        assert!((b.x0, b.y0, b.x1, b.y1) == (0.0, 0.0, 15.0, 13.0), "{b:?}");
        // Corners stay sharp: six nodes, joined by straight lines.
        assert_eq!(nodes(&s).len(), 6);
        assert_eq!(count(&s, true), 0);
    }

    /// Each contour is swept within itself: two squares far apart stay
    /// two solids, with nothing joining the end of one to the start of the
    /// other (the shards of #2156).
    #[test]
    fn filled_area_takes_holes_out_and_follows_curves() {
        use crate::geometry::Shape as _;
        let circle = kurbo::Circle::new((0.0, 0.0), 50.0).to_path(1e-9);
        let a = filled_area(&circle, FillRule::NonZero);
        let want = std::f64::consts::PI * 2500.0;
        assert!((a - want).abs() < want * 1e-5, "{a} {want}");
        // A 10 x 10 square with a 4 x 4 hole, both turning the same way:
        // even-odd takes the hole out, non-zero fills it.
        let mut p = BezPath::new();
        for (x0, y0, x1, y1) in [(0.0, 0.0, 10.0, 10.0), (3.0, 3.0, 7.0, 7.0)] {
            p.move_to((x0, y0));
            p.line_to((x1, y0));
            p.line_to((x1, y1));
            p.line_to((x0, y1));
            p.close_path();
        }
        assert!((filled_area(&p, FillRule::EvenOdd) - 84.0).abs() < 1e-6);
        assert!((filled_area(&p, FillRule::NonZero) - 100.0).abs() < 1e-6);
    }

    #[test]
    fn sweep_keeps_each_contour_to_itself() {
        let mut two = square(0.0);
        two.extend(square(40.0).elements().iter().copied());
        let s = sweep(&two, Vec2::new(4.2, -0.2), FillRule::NonZero);
        assert_eq!(subpath_count(&s), 2);
        let expected = 2.0 * (100.0 + 10.0 * 4.2 + 10.0 * 0.2);
        assert!((s.area().abs() - expected).abs() < 1e-3, "{}", s.area());
        let b = s.bounding_box();
        assert!(
            (b.x1 - 54.2).abs() < 1e-5 && (b.y0 + 0.2).abs() < 1e-5,
            "{b:?}"
        );
    }

    /// A ring slid less than its hole is wide keeps a smaller hole; slid
    /// further, the hole is filled.
    #[test]
    fn sweep_of_a_ring() {
        let mut ring = Rect::new(0.0, 0.0, 20.0, 20.0).to_path(0.01);
        ring.extend(Rect::new(5.0, 5.0, 15.0, 15.0).to_path(0.01));
        let short = sweep(&ring, Vec2::new(3.0, 0.0), FillRule::EvenOdd);
        assert_eq!(subpath_count(&short), 2);
        // 20 x 23 less a hole of 7 x 10.
        assert!(
            (short.area().abs() - 390.0).abs() < 1e-6,
            "{}",
            short.area()
        );
        let long = sweep(&ring, Vec2::new(12.0, 0.0), FillRule::EvenOdd);
        assert_eq!(subpath_count(&long), 1);
        assert!((long.area().abs() - 640.0).abs() < 1e-6, "{}", long.area());
    }

    /// Overlapping strokes read with the nonzero rule sweep as one plus
    /// sign, which no horizontal line crosses twice: its area and the
    /// height it is slid across (1 * 20).
    #[test]
    fn sweep_reads_overlapping_strokes_with_the_fill_rule_given() {
        let s = sweep(&crossing_bars(), Vec2::new(1.0, 0.0), FillRule::NonZero);
        assert_eq!(subpath_count(&s), 1);
        assert!((s.area().abs() - 320.0).abs() < 1e-6, "{}", s.area());
    }

    /// Curves stay curves, and bad input gives nothing or the area as it
    /// is.
    #[test]
    fn sweep_keeps_curves_and_takes_bad_input() {
        let c = circle(0.0, 0.0, 5.0);
        let s = sweep(&c, Vec2::new(10.0, 0.0), FillRule::EvenOdd);
        assert!(count(&s, true) >= 4, "{s:?}");
        // Within the overlay's tolerance (0.02 mm) along the outline.
        let expected = std::f64::consts::PI * 25.0 + 100.0;
        assert!((s.area().abs() - expected).abs() < 0.5, "{}", s.area());
        assert!(sweep(&c, Vec2::new(f64::NAN, 0.0), FillRule::EvenOdd)
            .elements()
            .is_empty());
        assert!(
            sweep(&BezPath::new(), Vec2::new(1.0, 1.0), FillRule::EvenOdd)
                .elements()
                .is_empty()
        );
        let still = sweep(&c, Vec2::ZERO, FillRule::EvenOdd);
        assert!((still.area().abs() - std::f64::consts::PI * 25.0).abs() < 0.5);
    }

    fn circle(cx: f64, cy: f64, r: f64) -> BezPath {
        use crate::geometry::Shape as _;
        kurbo::Circle::new((cx, cy), r).to_path(1e-4)
    }

    /// The end points of a path's elements.
    fn nodes(p: &BezPath) -> Vec<Point> {
        p.elements()
            .iter()
            .filter_map(|e| match *e {
                PathEl::MoveTo(q) | PathEl::LineTo(q) => Some(q),
                PathEl::QuadTo(_, q) => Some(q),
                PathEl::CurveTo(_, _, q) => Some(q),
                PathEl::ClosePath => None,
            })
            .collect()
    }

    /// A comb of `teeth` thin teeth 1 mm apart, each 20 mm long, on a
    /// back 2 mm wide, as one contour: many edges facing every way.
    fn comb(teeth: usize) -> BezPath {
        let mut pts = vec![(0.0, 0.0)];
        for k in 0..teeth {
            let x = k as f64;
            pts.extend([(x, 22.0), (x + 0.5, 22.0), (x + 0.5, 2.0), (x + 1.0, 2.0)]);
        }
        pts.push((teeth as f64, 0.0));
        let mut p = BezPath::new();
        p.move_to(pts[0]);
        for q in &pts[1..] {
            p.line_to(*q);
        }
        p.close_path();
        p
    }

    /// The outline of a pointer test's object (see
    /// `a_sweep_along_a_side_of_many_nodes_stays_quick`).
    const SLANTED_LINE_AND_BOX: &str = "
        M157.4991455078125,206.06871032714844 L158.04826681954523,206.6886880057199 L158.59738813127782,207.30866568429136
        L159.14650944301067,207.92864336286283 L159.6956307547433,208.54862104143416 L160.24475206647614,209.16859872000575
        L160.79387337820864,209.788576398577 L161.34299468994138,210.4085540771484 L161.8921160016742,211.02853175571985
        L162.44123731340682,211.64850943429136 L162.9903586251395,212.26848711286274 L163.53947993687223,212.88846479143422
        L164.0886012486049,213.5084424700056 L164.63772256033766,214.128420148577 L165.18684387207034,214.74839782714844
        L164.69086456298828,215.36837387084958 L164.19488525390616,215.98834991455078 L163.6989059448242,216.60832595825192
        L163.2029266357422,217.2283020019532 M162.2029266357422,214.2930806477865 L163.06394358489467,214.2930806477864
        L163.92496053404733,214.29308064778652 L164.78597748319982,214.2930806477865 L165.64699443235236,214.29308064778652
        L166.50801138150484,214.2930806477865 L167.36902833065744,214.29308064778655 L168.23004527980999,214.29308064778644
        L169.09106222896253,214.29308064778644 L169.95207917811507,214.29308064778652 L170.81309612726756,214.2930806477865
        L171.67411307642018,214.2930806477865 L172.53513002557264,214.29308064778655 L173.39614697472527,214.29308064778652
        L174.25716392387778,214.29308064778652 L175.11818087303038,214.29308064778652 L175.97919782218287,214.29308064778655
        L176.8402147713354,214.2930806477865 L177.70123172048795,214.29308064778644 L178.5622486696405,214.29308064778652
        L179.423265618793,214.2930806477865 L180.2842825679456,214.29308064778647 L181.14529951709815,214.29308064778655
        L182.00631646625067,214.29308064778644 L182.86733341540318,214.29308064778647 L183.7283503645558,214.2930806477865
        L184.5893673137083,214.29308064778647 L185.45038426286087,214.29308064778638 L186.31140121201335,214.2930806477865
        L187.17241816116587,214.29308064778644 L188.03343511031846,214.2930806477865 L188.89445205947098,214.29308064778652
        L189.75546900862355,214.29308064778655 L190.616485957776,214.29308064778647 L191.47750290692863,214.2930806477865
        L192.33851985608123,214.2930806477865 L193.19953680523372,214.29308064778652 L194.0605537543863,214.29308064778644
        L194.92157070353875,214.29308064778655 L195.78258765269138,214.2930806477865 L196.64360460184392,214.2930806477865
        L197.50462155099638,214.2930806477864 L198.36563850014895,214.29308064778644 L199.2266554493014,214.29308064778655
        L200.08767239845395,214.29308064778655 L200.94868934760652,214.2930806477865 L201.80970629675906,214.29308064778652
        L202.67072324591172,214.2930806477865 L203.53174019506412,214.29308064778652 L204.3927571442168,214.2930806477865
        L205.25377409336923,214.29308064778652 L206.11479104252177,214.2930806477865 L206.97580799167437,214.29308064778652
        L207.83682494082683,214.29308064778652 L208.69784188997946,214.29308064778652 L209.55885883913191,214.29308064778652
        L210.41987578828451,214.29308064778652 L211.28089273743703,214.29308064778655 L212.14190968658966,214.29308064778652
        L213.00292663574217,214.29308064778652 L213.0029266357421,215.13974731445313 L213.00292663574217,215.9864139811198
        L213.0029266357422,216.83308064778646 L213.00292663574214,217.67974731445307 L213.0029266357422,218.5264139811198
        L213.0029266357421,219.37308064778648 L213.0029266357421,220.2197473144532 L213.00292663574217,221.0664139811198
        L213.0029266357421,221.91308064778647 L213.00292663574217,222.75974731445314 L212.14190968658963,222.75974731445314
        L211.28089273743703,222.75974731445314 L210.41987578828454,222.75974731445314 L209.55885883913194,222.75974731445314
        L208.69784188997946,222.75974731445314 L207.83682494082686,222.75974731445314 L206.97580799167437,222.75974731445314
        L206.11479104252177,222.75974731445314 L205.25377409336923,222.75974731445314 L204.39275714421683,222.75974731445314
        L203.53174019506417,222.75974731445314 L202.67072324591172,222.75974731445308 L201.80970629675906,222.75974731445314
        L200.94868934760652,222.75974731445314 L200.08767239845398,222.75974731445314 L199.22665544930143,222.75974731445314
        L198.36563850014895,222.75974731445314 L197.50462155099635,222.75974731445314 L196.64360460184392,222.75974731445314
        L195.78258765269138,222.75974731445314 L194.92157070353875,222.75974731445314 L194.06055375438626,222.75974731445314
        L193.19953680523366,222.75974731445314 L192.3385198560812,222.75974731445314 L191.47750290692863,222.75974731445314
        L190.6164859577761,222.75974731445314 L189.75546900862355,222.7597473144532 L188.894452059471,222.75974731445314
        L188.03343511031846,222.75974731445314 L187.17241816116587,222.75974731445308 L186.31140121201332,222.75974731445314
        L185.45038426286084,222.75974731445314 L184.5893673137083,222.75974731445314 L183.7283503645558,222.75974731445314
        L182.86733341540315,222.75974731445314 L182.00631646625067,222.75974731445314 L181.14529951709812,222.75974731445314
        L180.28428256794564,222.75974731445314 L179.42326561879304,222.75974731445314 L178.5622486696405,222.7597473144532
        L177.70123172048795,222.75974731445314 L176.8402147713354,222.75974731445325 L175.97919782218287,222.7597473144532
        L175.11818087303038,222.7597473144531 L174.25716392387778,222.75974731445314 L173.39614697472524,222.75974731445314
        L172.53513002557264,222.75974731445314 L171.67411307642016,222.75974731445314 L170.81309612726756,222.75974731445308
        L169.95207917811507,222.75974731445314 L169.09106222896253,222.7597473144532 L168.23004527980999,222.75974731445314
        L167.36902833065747,222.7597473144531 L166.50801138150484,222.75974731445308 L165.64699443235236,222.75974731445314
        L164.7859774831998,222.75974731445314 L163.9249605340473,222.75974731445314 L163.06394358489467,222.75974731445314
        L162.2029266357422,222.7597473144532 L162.2029266357422,221.91308064778647 L162.2029266357422,221.06641398111987
        L162.20292663574222,220.21974731445317 L162.2029266357422,219.3730806477865 L162.20292663574222,218.5264139811198
        L162.2029266357422,217.67974731445307 L162.2029266357422,216.83308064778646 L162.2029266357422,215.9864139811197
        L162.2029266357422,215.13974731445313 Z";

    /// An area slid along its own slanted side, whose nodes lie close
    /// together on it (as a curve drawn by hand or a dimension's arrow
    /// gives them, at the precision of single floats): the edges along the
    /// slide sweep nothing and are left out, so the sweep is quick and
    /// is the parallelogram the side and the slide make. Their bands, each
    /// a line lying on the others, took the overlay over a minute.
    #[test]
    fn a_sweep_along_a_side_of_many_nodes_stays_quick() {
        let side = Vec2::new(7.6876983642578125, 8.6796875);
        let at = |x: f64, y: f64| Point::new(x as f32 as f64, y as f32 as f64);
        let steps = 14;
        let mut p = BezPath::new();
        p.move_to(at(157.5, 206.0));
        p.line_to(at(167.5, 206.0));
        for k in 1..=steps {
            let t = k as f64 / steps as f64;
            p.line_to(at(167.5 + side.x * t, 206.0 + side.y * t));
        }
        for k in (1..=steps).rev() {
            let t = k as f64 / steps as f64;
            p.line_to(at(157.5 + side.x * t, 206.0 + side.y * t));
        }
        p.close_path();
        let t = std::time::Instant::now();
        let s = sweep(&p, side * 0.5, FillRule::EvenOdd);
        let took = t.elapsed();
        assert!(took < std::time::Duration::from_secs(5), "{took:?}");
        // Base 10, height 1.5 times the side's.
        let expected = 10.0 * side.y * 1.5;
        assert!((s.area().abs() - expected).abs() < 0.01, "{}", s.area());
        assert_eq!(subpath_count(&s), 1);
        // The object the block shadow tool met in the pointer test (a
        // bent line with its first leg along the slide, and a box drawn
        // as lines of close nodes), as the tool gave it: the sweep took
        // 75 s and made 644177 elements.
        let p = BezPath::from_svg(SLANTED_LINE_AND_BOX).expect("path");
        let t = std::time::Instant::now();
        let s = sweep(
            &p,
            Vec2::new(7.6876983642578125, 8.6796875),
            FillRule::EvenOdd,
        );
        let took = t.elapsed();
        assert!(took < std::time::Duration::from_secs(5), "{took:?}");
        assert!(s.elements().len() < 200, "{}", s.elements().len());
    }

    /// A long sweep of an outline with many edges stays quick: the edges
    /// facing the offset one after another make one band, so the bands
    /// do not all cross one another (a block shadow dragged far from a
    /// line of text took minutes, #2156). The comb's sweep along its
    /// teeth, far past them, is the comb and the band over its back.
    #[test]
    fn a_long_sweep_of_many_edges_stays_quick() {
        let c = comb(300);
        let t = std::time::Instant::now();
        let s = sweep(&c, Vec2::new(150.0, 200.0), FillRule::EvenOdd);
        let took = t.elapsed();
        assert!(took < std::time::Duration::from_secs(5), "{took:?}");
        assert!(!s.elements().is_empty());
        // Straight up, 100 mm: the comb, its copy and the band the back
        // and the teeth sweep, 300 mm wide and 122 mm tall but for the
        // gaps between the copy's teeth: 300 * 102 + 300 * 20 / 2.
        let up = sweep(&c, Vec2::new(0.0, 100.0), FillRule::EvenOdd);
        let expected = 300.0 * 102.0 + 300.0 * 20.0 / 2.0;
        assert!((up.area().abs() - expected).abs() < 1e-3, "{}", up.area());
    }

    fn count(p: &BezPath, curves: bool) -> usize {
        p.elements()
            .iter()
            .filter(|e| match e {
                PathEl::LineTo(_) => !curves,
                PathEl::QuadTo(..) | PathEl::CurveTo(..) => curves,
                _ => false,
            })
            .count()
    }

    /// Two squares overlapping in one path, both turning the same way, as
    /// the strokes of a glyph: even-odd leaves their overlap out, nonzero
    /// keeps it; `overlay` stays even-odd.
    #[test]
    fn overlay_reads_its_inputs_with_the_fill_rule_given() {
        use kurbo::Shape as _;
        let rect =
            |x0: f64, y0: f64, x1: f64, y1: f64| kurbo::Rect::new(x0, y0, x1, y1).to_path(0.01);
        // 20 x 10 and 10 x 20 crossing in a 10 x 10 square.
        let mut cross = rect(0.0, 5.0, 20.0, 15.0);
        cross.extend(rect(5.0, 0.0, 15.0, 20.0));
        let far = rect(100.0, 100.0, 101.0, 101.0);
        let middle = rect(5.0, 5.0, 15.0, 15.0);
        let area = |p: &BezPath| p.area().abs();
        // Weld with a far square: the cross itself, plus 1.
        let even = overlay_with(&cross, &far, Op::Weld, FillRule::EvenOdd);
        let nonzero = overlay_with(&cross, &far, Op::Weld, FillRule::NonZero);
        assert!(
            (area(&even) - (400.0 - 200.0 + 1.0)).abs() < 1e-6,
            "{}",
            area(&even)
        );
        assert!(
            (area(&nonzero) - (300.0 + 1.0)).abs() < 1e-6,
            "{}",
            area(&nonzero)
        );
        assert_eq!(overlay(&cross, &far, Op::Weld), even);
        // Intersect with the middle square: nothing, or all of it.
        let even = overlay_with(&cross, &middle, Op::Intersect, FillRule::EvenOdd);
        let nonzero = overlay_with(&cross, &middle, Op::Intersect, FillRule::NonZero);
        assert!(area(&even) < 1e-6, "{even:?}");
        assert!((area(&nonzero) - 100.0).abs() < 1e-6, "{nonzero:?}");
        // A hole turning the other way stays a hole under both rules.
        let mut ring = rect(0.0, 0.0, 30.0, 30.0);
        let hole = rect(10.0, 10.0, 20.0, 20.0);
        ring.extend(crate::nodes::reverse(&hole).elements().iter().copied());
        for fill in [FillRule::EvenOdd, FillRule::NonZero] {
            let w = overlay_with(&ring, &far, Op::Weld, fill);
            assert!((area(&w) - (900.0 - 100.0 + 1.0)).abs() < 1e-6, "{fill:?}");
        }
    }

    /// Welding two circles keeps their arcs: the result is a few curve
    /// segments with nodes only at the circles' own nodes and where they
    /// cross, not hundreds of tiny lines.
    #[test]
    fn welding_circles_keeps_their_arcs() {
        let (a, b) = (circle(0.0, 0.0, 10.0), circle(12.0, 0.0, 10.0));
        let w = overlay(&a, &b, Op::Weld);
        assert_eq!(count(&w, false), 0, "{w:?}");
        let curves = count(&w, true);
        assert!((4..=12).contains(&curves), "{curves} curve segments");
        // The area of the union of two discs of radius 10, 12 apart.
        let lens = 200.0 * (0.6f64).acos() - 6.0 * (400.0f64 - 144.0).sqrt();
        let expect = 2.0 * std::f64::consts::PI * 100.0 - lens;
        assert!((w.area().abs() - expect).abs() < 0.3, "{}", w.area());
        for q in nodes(&w) {
            let on_a = ((q - Point::new(0.0, 0.0)).hypot() - 10.0).abs();
            let on_b = ((q - Point::new(12.0, 0.0)).hypot() - 10.0).abs();
            assert!(on_a < 2e-3 || on_b < 2e-3, "{q:?} off both circles");
        }
        // Trim and Intersect the same way.
        let t = overlay(&a, &b, Op::Trim);
        assert_eq!(count(&t, false), 0, "{t:?}");
        assert!((t.area().abs() - (std::f64::consts::PI * 100.0 - lens)).abs() < 0.3);
        let i = overlay(&a, &b, Op::Intersect);
        assert_eq!(count(&i, false), 0, "{i:?}");
        assert!((i.area().abs() - lens).abs() < 0.3);
        // Nodes at the two crossings and at the circles' own nodes on
        // the lens, nowhere else.
        assert!(count(&i, true) <= 7, "{} {i:?}", count(&i, true));
        // The last piece ends at the start: no node is repeated.
        assert_eq!(nodes(&i).len(), count(&i, true) + 1, "{i:?}");
    }

    /// The first index of two consecutive end points at the same place
    /// within a subpath (a segment of no length), if any.
    fn repeated_node(p: &BezPath) -> Option<usize> {
        let els = p.elements();
        (1..els.len()).find(|&i| {
            !matches!(els[i], PathEl::MoveTo(_))
                && match (els[i - 1].end_point(), els[i].end_point()) {
                    (Some(a), Some(b)) => (a - b).hypot() < 1e-6,
                    _ => false,
                }
        })
    }

    /// Circles crossing at a shallow angle: the flattening has several
    /// vertices near each crossing, and they become one node, not a node
    /// followed by lines of no length.
    #[test]
    fn shallow_crossings_give_one_node_each() {
        let ellipse = |cx: f64, cy: f64, r: f64| {
            crate::geometry::ellipse_path(crate::geometry::Rect::new(
                cx - r,
                cy - r,
                cx + r,
                cy + r,
            ))
        };
        // Crossing at (75, +-6.6892).
        let r = (2.0f64.powi(2) + 6.6892f64.powi(2)).sqrt();
        for (a, b) in [
            (ellipse(73.0, 0.0, r), ellipse(77.0, 0.0, r)),
            (ellipse(50.0, 50.0, 5.0), ellipse(53.75, 57.0, 5.0)),
            (ellipse(50.0, 50.0, 5.0), ellipse(56.25, 50.3, 5.0)),
        ] {
            for op in [Op::Weld, Op::Intersect, Op::Trim, Op::Exclude] {
                for (s, c) in [(&a, &b), (&b, &a)] {
                    let out = overlay(s, c, op);
                    assert!(!out.elements().is_empty(), "{op:?}");
                    assert_eq!(repeated_node(&out), None, "{op:?} {out:?}");
                    assert_eq!(count(&out, false), 0, "{op:?}: no lines {out:?}");
                }
            }
        }
        let w = overlay(&ellipse(73.0, 0.0, r), &ellipse(77.0, 0.0, r), Op::Weld);
        // The circles' nodes outside the lens and the two crossings.
        assert_eq!(count(&w, true), 8, "{w:?}");
        let crossings = nodes(&w)
            .into_iter()
            .filter(|q| (q.x - 75.0).abs() < 1e-6)
            .count();
        assert_eq!(crossings, 2, "{w:?}");
    }

    /// A square and a circle: the result has the square's straight sides
    /// and the circle's arcs, and nothing else.
    #[test]
    fn lines_and_arcs_both_come_back() {
        let sq = square(0.0);
        let c = circle(10.0, 5.0, 4.0);
        let i = overlay(&sq, &c, Op::Intersect);
        // The left half of the disc: one straight edge, the arc in a few pieces.
        assert_eq!(count(&i, false), 1, "{i:?}");
        assert!(count(&i, true) <= 4, "{i:?}");
        assert!((i.area().abs() - std::f64::consts::PI * 8.0).abs() < 0.1);
        // Polygons stay polygons: two squares side by side weld to a
        // rectangle of four corners, none repeated.
        let w = overlay(&square(0.0), &square(5.0), Op::Weld);
        assert_eq!(count(&w, true), 0);
        assert_eq!(count(&w, false), 3, "{w:?}");
        assert_eq!(nodes(&w).len(), 4, "{w:?}");
    }

    /// Where the result cuts straight across a circle (a trim by a
    /// half-plane), the cut is a line, not the arc it replaces.
    #[test]
    fn a_chord_stays_a_line() {
        let c = circle(0.0, 0.0, 10.0);
        let mut half = BezPath::new();
        half.move_to((0.0, -20.0));
        half.line_to((20.0, -20.0));
        half.line_to((20.0, 20.0));
        half.line_to((0.0, 20.0));
        half.close_path();
        let t = overlay(&c, &half, Op::Trim);
        assert!(
            (t.area().abs() - std::f64::consts::PI * 50.0).abs() < 0.2,
            "{}",
            t.area()
        );
        assert_eq!(count(&t, false), 1, "{t:?}");
        let chord = t
            .elements()
            .iter()
            .find_map(|e| match e {
                PathEl::LineTo(q) => Some(*q),
                _ => None,
            })
            .unwrap();
        assert!(
            chord.x.abs() < 1e-3 && (chord.y.abs() - 10.0).abs() < 1e-3,
            "{chord:?}"
        );
        // Simplify keeps curves too.
        let s = simplify(&c);
        assert_eq!(count(&s, false), 0, "{s:?}");
    }

    /// Polygon sources skip the curve recovery (a block shadow welds
    /// thousands of them), and a curved source of thousands of segments
    /// is looked up through the grid, not segment by segment: both are
    /// quick.
    #[test]
    fn recovery_is_quick_on_big_inputs() {
        let t = std::time::Instant::now();
        // Many thin quads welded one by one, as a block shadow is made.
        let mut solid = square(0.0);
        for k in 0..300 {
            let x = k as f64 * 0.1;
            let mut quad = BezPath::new();
            quad.move_to((x, 0.0));
            quad.line_to((x + 0.3, 0.0));
            quad.line_to((x + 0.3 + 20.0, 30.0));
            quad.line_to((x + 20.0, 30.0));
            quad.close_path();
            solid = overlay(&solid, &quad, Op::Weld);
        }
        assert!(count(&solid, true) == 0);
        // A curve of 4,000 segments against a circle.
        let n = 4000;
        let mut wavy = BezPath::new();
        for k in 0..n {
            let a = k as f64 / n as f64 * std::f64::consts::TAU;
            let r = 50.0 + 3.0 * (a * 40.0).sin();
            let q = Point::new(r * a.cos(), r * a.sin());
            if k == 0 {
                wavy.move_to(q);
            } else {
                let b = (k as f64 - 0.5) / n as f64 * std::f64::consts::TAU;
                let rb = 50.0 + 3.0 * (b * 40.0).sin();
                let m = Point::new(rb * b.cos(), rb * b.sin());
                wavy.curve_to(m, m, q);
            }
        }
        wavy.close_path();
        let w = overlay(&wavy, &circle(30.0, 0.0, 40.0), Op::Weld);
        assert!(count(&w, true) > 100, "{}", count(&w, true));
        assert!(t.elapsed().as_secs() < 20, "{:?}", t.elapsed());
    }

    #[test]
    fn intersect_and_trim() {
        let i = overlay(&square(0.0), &square(5.0), Op::Intersect);
        assert!((i.area().abs() - 50.0).abs() < 1e-3);
        let t = overlay(&square(0.0), &square(5.0), Op::Trim);
        assert!((t.area().abs() - 50.0).abs() < 1e-3);
        assert!((t.bounding_box().x1 - 5.0).abs() < 1e-6);
    }
}

#[cfg(test)]
mod contour_timing {
    /// How long contours take on many curves (#821): `cargo test
    /// --release -p tracedraw-core -- --ignored frame_times_of_contours
    /// --nocapture`.
    #[test]
    #[ignore]
    fn frame_times_of_contours() {
        use crate::geometry::{BezPath, Point, Shape as _};
        let mut p = BezPath::new();
        for k in 0..40 {
            let c = kurbo::Circle::new(
                Point::new((k % 8) as f64 * 30.0, (k / 8) as f64 * 30.0),
                12.0,
            );
            p.extend(c.to_path(0.01).elements().iter().copied());
        }
        let t = std::time::Instant::now();
        let mut n = 0;
        for i in 1..=20 {
            n += super::offset_with(&p, i as f64 * 0.8, super::Join::Round)
                .elements()
                .len();
        }
        eprintln!("20 steps over 40 circles: {:?}, {n} elements", t.elapsed());
    }
}

#[cfg(test)]
mod contour_step_tests {
    use super::*;
    use kurbo::{Ellipse, ParamCurve, Shape as _};

    /// How far the worst point of each inward step of an ellipse strays
    /// from its distance to the outline, mm.
    fn worst_step_error(rx: f64, ry: f64, spacing: f64, steps: usize) -> f64 {
        let base = Ellipse::new((0.0, 0.0), (rx, ry), 0.0).to_path(1e-6);
        let outline: Vec<Point> = (0..8000)
            .map(|k| {
                let t = k as f64 / 8000.0 * std::f64::consts::TAU;
                Point::new(rx * t.cos(), ry * t.sin())
            })
            .collect();
        let mut worst: f64 = 0.0;
        for i in 1..=steps {
            let d = spacing * i as f64;
            let q = offset_step(&base, -d, spacing, Join::Round, FillRule::NonZero);
            assert!(!q.elements().is_empty(), "step {i} is missing");
            for seg in q.segments() {
                for s in 0..=6 {
                    let p = seg.eval(s as f64 / 6.0);
                    let m = outline.iter().map(|e| (*e - p).hypot()).fold(f64::MAX, f64::min);
                    worst = worst.max((m - d).abs());
                }
            }
        }
        worst
    }

    /// Close contour steps on a small ellipse or circle keep their
    /// spacing: each stays within a fifth of the gap of where it belongs,
    /// instead of up to a whole gap off, so the steps no longer waver and
    /// bunch into bands (#5351).
    #[test]
    fn close_contour_steps_on_small_ellipses_keep_their_spacing() {
        let circle = worst_step_error(4.0, 4.0, 0.05, 70);
        assert!(circle < 0.01, "circle steps off by {circle} mm");
        let ellipse = worst_step_error(6.45, 1.5, 0.02, 70);
        assert!(ellipse < 0.004, "ellipse steps off by {ellipse} mm");
    }
    /// A rounded box with short straight sides, as the C and O of a
    /// collegiate font: its outer contour keeps every side straight, near
    /// or far out, instead of bending them into the round corners (#5534).
    #[test]
    fn a_contour_keeps_the_short_straight_sides_of_a_rounded_letter() {
        let (w, h, r) = (4.0, 6.0, 1.5);
        let k = 0.5523 * r;
        let mut box_ = BezPath::new();
        box_.move_to((r, 0.0));
        box_.line_to((w - r, 0.0));
        box_.curve_to((w - r + k, 0.0), (w, r - k), (w, r));
        box_.line_to((w, h - r));
        box_.curve_to((w, h - r + k), (w - r + k, h), (w - r, h));
        box_.line_to((r, h));
        box_.curve_to((r - k, h), (0.0, h - r + k), (0.0, h - r));
        box_.line_to((0.0, r));
        box_.curve_to((0.0, r - k), (r - k, 0.0), (r, 0.0));
        box_.close_path();
        for d in [0.5, 2.0, 5.0] {
            let out = offset_filled(&box_, d, Join::Round, FillRule::NonZero);
            let lines: Vec<kurbo::Line> = out
                .segments()
                .filter_map(|s| match s {
                    kurbo::PathSeg::Line(l) => Some(l),
                    _ => None,
                })
                .collect();
            // Each side of the box, moved out by d, is one of the lines.
            let sides = [
                ((r, -d), (w - r, -d)),
                ((w + d, r), (w + d, h - r)),
                ((w - r, h + d), (r, h + d)),
                ((-d, h - r), (-d, r)),
            ];
            for (a, b) in sides {
                let mid = Point::new((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
                let along = lines.iter().any(|l| {
                    let t = kurbo::ParamCurveNearest::nearest(l, mid, 1e-9);
                    t.distance_sq.sqrt() < 0.01 && l.length() > 0.8 * (w - 2.0 * r).min(h - 2.0 * r)
                });
                assert!(along, "d {d}: the side through {mid:?} is not a line: {lines:?}");
            }
        }
    }

    /// An outline of very many nodes, offset in stages, lands where one
    /// offset puts it: a closed curve of twenty thousand nodes keeps its
    /// distance in every step, out or in, and a sheet of over a thousand
    /// squares (as a long text) keeps their mitred corners (D#5257).
    #[test]
    fn a_contour_of_an_outline_of_many_nodes_keeps_its_distance() {
        let n = 20_000;
        let mut ring = BezPath::new();
        for i in 0..n {
            let a = i as f64 / n as f64 * std::f64::consts::TAU;
            let r = 50.0 + if i % 2 == 0 { 0.05 } else { -0.05 };
            let p = (r * a.cos(), r * a.sin());
            if i == 0 {
                ring.move_to(p)
            } else {
                ring.line_to(p)
            }
        }
        ring.close_path();
        for d in [2.0, -2.0] {
            let out = offset_step(&ring, d, 2.0, Join::Round, FillRule::NonZero);
            assert!(!out.elements().is_empty(), "{d}");
            for seg in out.segments() {
                for k in 0..4 {
                    let r = seg.eval(k as f64 / 4.0).to_vec2().hypot();
                    assert!((r - (50.0 + d)).abs() < 0.12, "{d}: a point {r} from the centre");
                }
            }
        }
        let mut sheet = BezPath::new();
        for i in 0..1100 {
            let (x, y) = ((i % 40) as f64 * 10.0, (i / 40) as f64 * 10.0);
            sheet.move_to((x, y));
            sheet.line_to((x + 3.0, y));
            sheet.line_to((x + 3.0, y + 3.0));
            sheet.line_to((x, y + 3.0));
            sheet.close_path();
        }
        for (d, side) in [(2.0, 7.0), (-1.0, 1.0)] {
            let out = offset_step(&sheet, d, d.abs(), Join::Miter, FillRule::NonZero);
            let area = filled_area(&out, FillRule::NonZero);
            let want = 1100.0 * side * side;
            assert!((area - want).abs() < want * 1e-3, "{d}: area {area}, not {want}");
        }
    }
}
