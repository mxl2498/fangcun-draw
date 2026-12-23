//! The extruded body of an object: side faces between its outline and a
//! second copy of it, and that copy as the far or the near face.
//!
//! - Back parallel: the copy is the outline moved by `vector`, behind the
//!   object. Front parallel: the same copy in front, the object behind.
//! - Small back and Big back: the copy is the outline drawn toward the
//!   vanishing point `v` by `depth` (a share 0 to 0.99 of the way: each
//!   point `p` goes to `p + (v - p) * depth`), or away from it
//!   (`p + (p - v) * depth`), behind the object. Small front and Big
//!   front: the same copies in front, the object behind.
//!
//! Every subpath of the outline gives faces: one quad for each flattened
//! edge (the closing edge of a closed subpath included) to the copy of
//! that edge. A face shows when it faces the viewer: its normal (away from
//! the filled side of the edge) points along the way the body runs from
//! the object at that face (back types) or against it (front types).
//! Faces are drawn farthest first: along the vector for parallel bodies,
//! by their distance from the vanishing point for the others.
//!
//! Colour: the object's fill, one solid colour, or a shade from one
//! colour at the object's side of each face to another at the copy's
//! side; each face is darkened by how far its normal turns from the light
//! (`0.55 + 0.45 * k * (n . l + 1) / 2 + 0.45 * (1 - k)`, `k` the
//! intensity over 100). The far face takes the darkest colour; a near
//! face looks like the object (its fill and outline).

use crate::document::{Shape, ShapeKind};
use crate::geometry::{Affine, BezPath, PathEl, Point, Vec2};
use crate::style::{lerp_color, Fill};
use crate::Color;
use kurbo::{ParamCurve, ParamCurveDeriv, ParamCurveNearest, PathSeg};
use serde::{Deserialize, Serialize};

/// A linear fountain over `path` running from colour `a.1` at the point
/// `a.0` to `b.1` at `b.0` (laid out over the path's box as the renderer
/// lays a linear fountain), or `None` when the two points coincide
/// across the run or the colours match.
pub(crate) fn fountain_between(
    path: &BezPath,
    a: (Point, Color),
    b: (Point, Color),
) -> Option<Fill> {
    if a.1.to_rgb8() == b.1.to_rgb8() {
        return None;
    }
    let along = b.0 - a.0;
    if along.hypot() <= 1e-9 || !along.hypot().is_finite() {
        return None;
    }
    let dir = along.normalize();
    let bb = kurbo::Shape::bounding_box(path);
    let half = (bb.width() * dir.x.abs() + bb.height() * dir.y.abs()) / 2.0;
    if !(half.is_finite() && half > 1e-9) {
        return None;
    }
    let at = |p: Point| (((p - bb.center()).dot(dir) + half) / (2.0 * half)).clamp(0.0, 1.0);
    let (pa, pb) = (at(a.0), at(b.0));
    if pb - pa < 1e-6 {
        return None;
    }
    let angle = dir.y.atan2(dir.x).to_degrees();
    let mut f = crate::style::Fountain::two(crate::style::FountainKind::Linear, a.1, b.1, angle);
    f.stops = vec![
        crate::style::Stop::new(pa, a.1),
        crate::style::Stop::new(pb, b.1),
    ];
    Some(Fill::Fountain(f))
}

/// How the body runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtrudeKind {
    #[default]
    BackParallel,
    FrontParallel,
    SmallBack,
    BigBack,
    SmallFront,
    BigFront,
}

impl ExtrudeKind {
    pub const ALL: [ExtrudeKind; 6] = [
        ExtrudeKind::SmallBack,
        ExtrudeKind::SmallFront,
        ExtrudeKind::BigBack,
        ExtrudeKind::BigFront,
        ExtrudeKind::BackParallel,
        ExtrudeKind::FrontParallel,
    ];

    /// Runs along a vector (no vanishing point).
    pub fn parallel(self) -> bool {
        matches!(self, ExtrudeKind::BackParallel | ExtrudeKind::FrontParallel)
    }

    /// The copy is in front of the object.
    pub fn front(self) -> bool {
        matches!(
            self,
            ExtrudeKind::FrontParallel | ExtrudeKind::SmallFront | ExtrudeKind::BigFront
        )
    }
}

/// How the body is coloured.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Coloring {
    /// The object's fill colour.
    Object,
    Solid(Color),
    /// From the first colour at the object's side to the second at the
    /// copy's.
    Shade(Color, Color),
}

/// What a body is built from, in the object's parent space.
#[derive(Debug, Clone, PartialEq)]
pub struct Body {
    pub kind: ExtrudeKind,
    /// Parallel bodies: from the object to the copy.
    pub vector: Vec2,
    /// The others: the vanishing point and the share of the way, 0 to
    /// 0.99.
    pub vanishing: Point,
    pub depth: f64,
    pub coloring: Coloring,
    /// Degrees (0 = from the right, counterclockwise) and 0 to 100.
    pub light_angle: f64,
    pub light_intensity: f64,
    /// Width of the bevel on the near cap's edge, mm (0: none).
    pub bevel: f64,
    /// Turn in space and further lights (see [`crate::extrude3d`]).
    pub solid: crate::extrude3d::Solid,
}

/// The faces behind the object and in front of it, and what the object
/// itself becomes when the body is turned or bevelled.
#[derive(Debug, Clone, Default)]
pub struct Faces {
    pub below: Vec<Shape>,
    pub above: Vec<Shape>,
    pub main: Option<Shape>,
}

/// Points per subpath before an outline is resampled.
const MAX_POINTS: usize = 400;

fn finite(p: Point) -> bool {
    p.x.is_finite() && p.y.is_finite()
}

/// Where the points of a flattened subpath lie on the outline it was
/// flattened from, so a side can follow the outline's own curves.
struct Source {
    /// The subpath's segments, its closing line included.
    segs: Vec<PathSeg>,
    /// For each point its place along `segs`: a whole number `k` at the
    /// end of segment `k - 1` (0 at the start), or `-(k + 1 + f)` inside
    /// segment `k`, `f` (under 1) the point's share of the segment's
    /// flattened points.
    knots: Vec<f64>,
}

impl Source {
    /// How far along `segs` point `i`, at `p`, lies: the segment's index
    /// plus the parameter on it.
    fn at(&self, i: usize, p: Point) -> Option<f64> {
        let k = *self.knots.get(i)?;
        if k >= 0.0 {
            return Some(k);
        }
        let seg = (-k - 1.0) as usize;
        let guess = -k - 1.0 - seg as f64;
        let curve = self.segs.get(seg)?;
        // The flattened points lie on the curve or a hair off it: a few
        // steps from the guess find the parameter.
        let c = curve.to_cubic();
        let (d1, d2) = (c.deriv(), c.deriv().deriv());
        let mut t = guess;
        for _ in 0..4 {
            let (r, v, a) = (c.eval(t) - p, d1.eval(t).to_vec2(), d2.eval(t).to_vec2());
            let den = v.dot(v) + r.dot(a);
            if den.abs() < 1e-12 {
                break;
            }
            t = (t - r.dot(v) / den).clamp(0.0, 1.0);
        }
        if !t.is_finite() || (c.eval(t) - p).hypot() > 0.06 {
            t = curve.nearest(p, 1e-6).t;
        }
        Some(seg as f64 + t.clamp(0.0, 1.0))
    }

    /// The outline from `a` to `b` (as [`Source::at`] gives them), going
    /// round through the start when `wrap` and `b` is not past `a`.
    fn piece(&self, a: f64, b: f64, wrap: bool) -> Vec<PathSeg> {
        let n = self.segs.len() as f64;
        let spans: Vec<(f64, f64)> = if b > a {
            vec![(a, b)]
        } else if wrap {
            vec![(a, n), (0.0, b)]
        } else {
            Vec::new()
        };
        let mut out = Vec::new();
        for (from, to) in spans {
            for (k, seg) in self.segs.iter().enumerate() {
                let t0 = (from - k as f64).max(0.0);
                let t1 = (to - k as f64).min(1.0);
                if t1 - t0 > 1e-9 {
                    out.push(if t0 <= 0.0 && t1 >= 1.0 {
                        *seg
                    } else {
                        seg.subsegment(t0..t1)
                    });
                }
            }
        }
        out
    }
}

/// `segs` end to end, each moved by `t`, appended to `path` after its
/// current point; backwards when `reverse`.
fn push_segs(path: &mut BezPath, segs: &[PathSeg], t: Affine, reverse: bool) {
    let mut add = |seg: &PathSeg| match t * *seg {
        PathSeg::Line(l) if reverse => path.line_to(l.p0),
        PathSeg::Line(l) => path.line_to(l.p1),
        PathSeg::Quad(q) if reverse => path.quad_to(q.p1, q.p0),
        PathSeg::Quad(q) => path.quad_to(q.p1, q.p2),
        PathSeg::Cubic(c) if reverse => path.curve_to(c.p2, c.p1, c.p0),
        PathSeg::Cubic(c) => path.curve_to(c.p1, c.p2, c.p3),
    };
    if reverse {
        segs.iter().rev().for_each(&mut add);
    } else {
        segs.iter().for_each(&mut add);
    }
}

/// The whole subpath of `source` moved by `t` as a subpath of `path`,
/// closed when `closed`; `reversed` runs it backwards from where its
/// last segment starts, as the reversed points of its polyline run.
fn push_sub(path: &mut BezPath, source: &Source, t: Affine, closed: bool, reversed: bool) {
    let Some((last, rest)) = source.segs.split_last() else {
        return;
    };
    // The line back to the start is what closing the subpath draws.
    let closing = closed && matches!(last, PathSeg::Line(_));
    if reversed {
        path.move_to(t * last.start());
        push_segs(path, rest, t, true);
        if !closing {
            push_segs(path, std::slice::from_ref(last), t, true);
        }
    } else {
        path.move_to(t * source.segs[0].start());
        push_segs(path, if closing { rest } else { &source.segs }, t, false);
    }
    if closed {
        path.close_path();
    }
}

/// The flattened subpaths of `path` and whether each closes.
#[cfg(test)]
fn polylines(path: &BezPath) -> Vec<(Vec<Point>, bool)> {
    polylines_from(path).0
}

/// The flattened subpaths of `path`, whether each closes and where its
/// points lie on `path`.
fn polylines_from(path: &BezPath) -> (Vec<(Vec<Point>, bool)>, Vec<Source>) {
    let mut out: Vec<(Vec<Point>, bool)> = Vec::new();
    let mut sources: Vec<Source> = Vec::new();
    let mut cur: Vec<Point> = Vec::new();
    let mut knots: Vec<f64> = Vec::new();
    let mut segs: Vec<PathSeg> = Vec::new();
    let mut flush =
        |cur: &mut Vec<Point>, knots: &mut Vec<f64>, segs: &mut Vec<PathSeg>, closed: bool| {
            let all = std::mem::take(cur);
            let all_knots = std::mem::take(knots);
            let mut segs = std::mem::take(segs);
            // Points that repeat (a curve ending where it started) would make
            // edges with no direction.
            let mut pts: Vec<Point> = Vec::with_capacity(all.len());
            let mut at: Vec<f64> = Vec::with_capacity(all.len());
            for (p, k) in all.into_iter().zip(all_knots) {
                if pts.last().is_some_and(|a| (p - *a).hypot() < 1e-6) {
                    continue;
                }
                pts.push(p);
                at.push(k);
            }
            // An outline that ends where it started is closed (an ellipse has
            // no closing element).
            let ends_at_start = pts.len() > 2 && (pts[0] - pts[pts.len() - 1]).hypot() < 1e-6;
            let closed = closed || ends_at_start;
            if ends_at_start {
                pts.pop();
                at.pop();
            } else if closed {
                if let (Some(a), Some(b)) = (pts.last(), pts.first()) {
                    segs.push(PathSeg::Line(kurbo::Line::new(*a, *b)));
                }
            }
            if pts.len() >= 2 {
                if pts.len() > MAX_POINTS {
                    let step = pts.len() as f64 / MAX_POINTS as f64;
                    let pick = |i: usize| ((i as f64 * step) as usize).min(pts.len() - 1);
                    at = (0..MAX_POINTS).map(|i| at[pick(i)]).collect();
                    pts = (0..MAX_POINTS).map(|i| pts[pick(i)]).collect();
                }
                if pts.iter().all(|p| finite(*p)) {
                    out.push((pts, closed));
                    sources.push(Source { segs, knots: at });
                }
            }
        };
    for el in path.elements() {
        let last = cur.last().copied();
        match (*el, last) {
            (PathEl::MoveTo(p), _) => {
                flush(&mut cur, &mut knots, &mut segs, false);
                cur.push(p);
                knots.push(0.0);
            }
            (PathEl::ClosePath, _) => flush(&mut cur, &mut knots, &mut segs, true),
            (PathEl::LineTo(p), None)
            | (PathEl::QuadTo(_, p), None)
            | (PathEl::CurveTo(_, _, p), None) => {
                cur.push(p);
                knots.push(0.0);
            }
            (PathEl::LineTo(p), Some(a)) => {
                segs.push(PathSeg::Line(kurbo::Line::new(a, p)));
                cur.push(p);
                knots.push(segs.len() as f64);
            }
            (el, Some(a)) => {
                let seg = match el {
                    PathEl::QuadTo(p1, p2) => PathSeg::Quad(kurbo::QuadBez::new(a, p1, p2)),
                    PathEl::CurveTo(p1, p2, p3) => {
                        PathSeg::Cubic(kurbo::CubicBez::new(a, p1, p2, p3))
                    }
                    _ => continue,
                };
                let from = knots.len();
                kurbo::flatten([PathEl::MoveTo(a), el], 0.05, |e| {
                    if let PathEl::LineTo(p) = e {
                        cur.push(p);
                        knots.push(0.0);
                    }
                });
                // Each point's share of the way, the last one the end.
                let inside = segs.len() as f64 + 1.0;
                let count = (knots.len() - from) as f64;
                for (j, k) in knots[from..].iter_mut().enumerate() {
                    *k = -(inside + (j + 1) as f64 / count);
                }
                segs.push(seg);
                if let Some(k) = knots.last_mut() {
                    *k = segs.len() as f64;
                }
            }
        }
    }
    flush(&mut cur, &mut knots, &mut segs, false);
    (out, sources)
}

/// Twice the signed area (counterclockwise positive).
fn area2(pts: &[Point]) -> f64 {
    let n = pts.len();
    (0..n)
        .map(|i| {
            let (a, b) = (pts[i], pts[(i + 1) % n]);
            a.x * b.y - b.x * a.y
        })
        .sum()
}

/// Even-odd: is `p` inside the closed polyline `pts`?
fn inside(pts: &[Point], p: Point) -> bool {
    let n = pts.len();
    let mut c = false;
    let mut j = n - 1;
    for i in 0..n {
        let (a, b) = (pts[i], pts[j]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            c = !c;
        }
        j = i;
    }
    c
}

fn scale(c: Color, k: f64) -> Color {
    let [r, g, b] = c.to_rgb8();
    Color::rgb8(
        (r as f64 * k).round().clamp(0.0, 255.0) as u8,
        (g as f64 * k).round().clamp(0.0, 255.0) as u8,
        (b as f64 * k).round().clamp(0.0, 255.0) as u8,
    )
}

/// A cap drawn in page space (its transform the identity) that looks like
/// the object: a mesh fill's nodes and a mesh outline's are local to the
/// object, so they go to the page through `t`, the object's transform and
/// the move to the cap. Left local, the mesh stayed where the object was
/// first drawn when it was moved, scaled or reshaped (#2337).
pub(crate) fn place_paint(cap: &mut Shape, t: Affine) {
    if let Fill::Mesh(m) = &mut cap.fill {
        *m = m.transformed(t);
    }
    if let Some(Fill::Mesh(m)) = cap.stroke.as_mut().and_then(|s| s.fill.as_deref_mut()) {
        *m = m.transformed(t);
    }
}

impl Body {
    /// Where the copy of `p` goes.
    pub fn copy_of(&self, p: Point) -> Point {
        let d = self.depth.clamp(0.0, 0.99);
        match self.kind {
            ExtrudeKind::BackParallel | ExtrudeKind::FrontParallel => p + self.vector,
            ExtrudeKind::SmallBack | ExtrudeKind::SmallFront => p + (self.vanishing - p) * d,
            ExtrudeKind::BigBack | ExtrudeKind::BigFront => p + (p - self.vanishing) * d,
        }
    }

    /// [`Body::copy_of`] as a transform: the copy is the outline moved, or
    /// scaled about the vanishing point.
    fn copy_transform(&self) -> Affine {
        let d = self.depth.clamp(0.0, 0.99);
        let about =
            |k: f64| Affine::translate(self.vanishing.to_vec2() * (1.0 - k)) * Affine::scale(k);
        match self.kind {
            ExtrudeKind::BackParallel | ExtrudeKind::FrontParallel => {
                Affine::translate(self.vector)
            }
            ExtrudeKind::SmallBack | ExtrudeKind::SmallFront => about(1.0 - d),
            ExtrudeKind::BigBack | ExtrudeKind::BigFront => about(1.0 + d),
        }
    }

    /// How deep a face with its middle at `m` lies (the larger, the
    /// farther from the viewer).
    fn depth_key(&self, m: Point) -> f64 {
        let to_v = (m - self.vanishing).hypot();
        match self.kind {
            ExtrudeKind::BackParallel => m.to_vec2().dot(self.vector),
            ExtrudeKind::FrontParallel => -m.to_vec2().dot(self.vector),
            ExtrudeKind::SmallBack | ExtrudeKind::BigFront => -to_v,
            ExtrudeKind::BigBack | ExtrudeKind::SmallFront => to_v,
        }
    }

    /// Where the ray of sight along the body through `p` runs: its
    /// place across the rays (the angle round the vanishing point, or the
    /// place across the vector) and its unit direction away from the
    /// object's front, with the point it starts from.
    fn ray_frame(&self) -> Option<(Point, Vec2)> {
        if self.kind.parallel() {
            let len = self.vector.hypot();
            (len > 1e-9).then(|| (Point::ZERO, self.vector / len))
        } else {
            Some((self.vanishing, Vec2::ZERO))
        }
    }

    /// The order the side surfaces are drawn in, farthest first. Where
    /// two surfaces cover the same place, the one nearer there is drawn
    /// over the other, found along the lines of sight the body runs on
    /// (to the vanishing point, or along the vector) through their front
    /// edges; the rest keep the order of their mean depth. Sorted by mean
    /// depth alone, a narrow face at a sharp point (a star's tip) and a
    /// broad one beside it came out the wrong way round and the faces
    /// overlapped (#4993).
    fn drawing_order(&self, surfaces: &[(f64, Shape)], fronts: &[Vec<(Point, Point)>]) -> Vec<usize> {
        let n = surfaces.len();
        let mut by_key: Vec<usize> = (0..n).collect();
        by_key.sort_by(|&a, &b| surfaces[b].0.partial_cmp(&surfaces[a].0).unwrap_or(std::cmp::Ordering::Equal));
        let Some((origin, along)) = self.ray_frame() else {
            return by_key;
        };
        let parallel = along != Vec2::ZERO;
        let d = self.depth.clamp(0.0, 0.99);
        if !(2..=400).contains(&n) || (!parallel && d <= 1e-9) {
            return by_key;
        }
        // Across the rays: an angle round the vanishing point measured from
        // the direction to the body's middle, or a place across the vector.
        let mid = {
            let all: Vec<Point> = fronts.iter().flatten().flat_map(|(a, b)| [*a, *b]).collect();
            if all.is_empty() {
                return by_key;
            }
            let sum = all.iter().fold(Vec2::ZERO, |acc, p| acc + p.to_vec2());
            (sum / all.len() as f64).to_point()
        };
        let base = (mid - origin).atan2();
        let across = |p: Point| -> f64 {
            if parallel {
                (p - origin).cross(along)
            } else {
                let mut a = (p - origin).atan2() - base;
                while a > std::f64::consts::PI {
                    a -= std::f64::consts::TAU;
                }
                while a < -std::f64::consts::PI {
                    a += std::f64::consts::TAU;
                }
                a
            }
        };
        // The ray through the place `u` across: a point on it and its
        // direction.
        let ray = |u: f64| -> (Point, Vec2) {
            if parallel {
                let side = Vec2::new(-along.y, along.x);
                (origin - side * u, along)
            } else {
                let a = base + u;
                (origin, Vec2::new(a.cos(), a.sin()))
            }
        };
        // Where the ray meets the edge from `a` to `b`: how far along it.
        let meet = |o: Point, dir: Vec2, a: Point, b: Point| -> Option<f64> {
            let e = b - a;
            let den = dir.cross(e);
            if den.abs() < 1e-12 {
                return None;
            }
            let w = a - o;
            let s = w.cross(e) / den;
            let t = w.cross(dir) / den;
            (-1e-9..=1.0 + 1e-9).contains(&t).then_some(s)
        };
        let front = self.kind.front();
        // How deep the point `s` along the ray lies on the face whose
        // edge the ray meets `s0` along (0 at the object, 1 at the copy;
        // turned round for a body in front, whose copy is the near face).
        let depth_at = |o: Point, dir: Vec2, s0: f64, s: f64| -> Option<(f64, f64, f64)> {
            let p = o + dir * s0;
            let c = self.copy_of(p);
            let s1 = (c - o).dot(dir);
            if (s1 - s0).abs() < 1e-9 {
                return None;
            }
            let t = (s - s0) / (s1 - s0);
            Some((s0.min(s1), s0.max(s1), if front { 1.0 - t } else { t }))
        };
        // votes[a][b] > 0: a lies behind b where they overlap.
        let mut behind = vec![vec![0.0f64; n]; n];
        let spans: Vec<Vec<(f64, f64, Point, Point)>> = fronts
            .iter()
            .map(|f| {
                f.iter()
                    .map(|&(a, b)| {
                        let (ua, ub) = (across(a), across(b));
                        (ua.min(ub), ua.max(ub), a, b)
                    })
                    .collect()
            })
            .collect();
        for i in 0..n {
            for j in (i + 1)..n {
                for &(lo_a, hi_a, a0, a1) in &spans[i] {
                    for &(lo_b, hi_b, b0, b1) in &spans[j] {
                        let (lo, hi) = (lo_a.max(lo_b), hi_a.min(hi_b));
                        if hi - lo <= 1e-9 {
                            continue;
                        }
                        let (o, dir) = ray((lo + hi) / 2.0);
                        let (Some(sa), Some(sb)) = (meet(o, dir, a0, a1), meet(o, dir, b0, b1)) else {
                            continue;
                        };
                        let (Some((alo, ahi, _)), Some((blo, bhi, _))) =
                            (depth_at(o, dir, sa, sa), depth_at(o, dir, sb, sb))
                        else {
                            continue;
                        };
                        let (lo_s, hi_s) = (alo.max(blo), ahi.min(bhi));
                        if hi_s - lo_s <= 1e-9 {
                            continue;
                        }
                        let s = (lo_s + hi_s) / 2.0;
                        let (Some((_, _, da)), Some((_, _, db))) =
                            (depth_at(o, dir, sa, s), depth_at(o, dir, sb, s))
                        else {
                            continue;
                        };
                        let w = hi - lo;
                        if da > db + 1e-9 {
                            behind[i][j] += w;
                        } else if db > da + 1e-9 {
                            behind[j][i] += w;
                        }
                    }
                }
            }
        }
        // Drawn farthest first: among the surfaces nothing still to draw
        // lies behind, the deepest by mean depth; where the overlaps go
        // round in a ring, the deepest left.
        let mut done = vec![false; n];
        let mut out = Vec::with_capacity(n);
        while out.len() < n {
            let free = by_key.iter().copied().find(|&c| {
                !done[c]
                    && (0..n).all(|o| done[o] || o == c || behind[o][c] <= behind[c][o])
            });
            let Some(c) = free.or_else(|| by_key.iter().copied().find(|&c| !done[c])) else {
                break;
            };
            done[c] = true;
            out.push(c);
        }
        out
    }

    /// The face over the edge from `a` to `b` and how deep it lies, when
    /// it shows.
    #[allow(clippy::too_many_arguments)]
    fn face(
        &self,
        a: Point,
        b: Point,
        out_right: bool,
        closed: bool,
        sign: f64,
        (from, to, k, light): (Color, Color, f64, Vec2),
        template: &dyn Fn() -> Shape,
    ) -> Option<(f64, Shape)> {
        let (a2, b2) = (self.copy_of(a), self.copy_of(b));
        let e = b - a;
        let len = e.hypot();
        if len < 1e-9 {
            return None;
        }
        let mut normal = Vec2::new(e.y, -e.x) / len;
        if !out_right {
            normal = -normal;
        }
        let run = a2.midpoint(b2) - a.midpoint(b);
        // Open subpaths show both sides.
        if sign * normal.dot(run) <= 0.0 {
            if closed {
                return None;
            }
            // The other side of an open ribbon is what shows: lit as
            // that side (#5156).
            normal = -normal;
        }
        let lit =
            (0.55 + 0.45 * k * (normal.dot(light) + 1.0) / 2.0 + 0.45 * (1.0 - k)).clamp(0.2, 1.0);
        let mut s = template();
        let mut quad = BezPath::new();
        quad.move_to(a);
        quad.line_to(b);
        quad.line_to(b2);
        quad.line_to(a2);
        quad.close_path();
        s.kind = ShapeKind::Path {
            path: quad,
            closed: true,
        };
        let (fill, edge) = match self.coloring {
            Coloring::Shade(..) => {
                let ang = run.y.atan2(run.x).to_degrees();
                (
                    Fill::linear(scale(from, lit), scale(to, lit), ang),
                    scale(lerp_color(from, to, 0.5), lit),
                )
            }
            _ => (Fill::Solid(scale(from, lit)), scale(from, lit)),
        };
        s.fill = fill;
        // A hairline of its own colour closes the seams between faces.
        s.stroke = Some(crate::Stroke::hairline(edge));
        Some((self.depth_key(a.midpoint(b2)), s))
    }

    /// The fill of a surface made of `faces` (edge index, depth, face) of
    /// the outline `pts`: the faces' one colour, or a fountain across the
    /// surface through their colours where the light changes along a
    /// curved side; a shade keeps the middle face's fountain.
    fn surface_fill(
        &self,
        faces: &[(usize, f64, Shape)],
        pts: &[Point],
        outline: &BezPath,
        all_round: bool,
        light: Vec2,
    ) -> Fill {
        let middle = faces
            .get(faces.len() / 2)
            .map(|(_, _, s)| s.fill.clone())
            .unwrap_or(Fill::None);
        if matches!(self.coloring, Coloring::Shade(..)) {
            return middle;
        }
        let colors: Vec<(Point, Color)> = faces
            .iter()
            .filter_map(|(i, _, s)| {
                let a = *pts.get(*i)?;
                let b = *pts.get((*i + 1) % pts.len().max(1))?;
                match s.fill {
                    Fill::Solid(c) => Some((a.midpoint(b), c)),
                    _ => None,
                }
            })
            .collect();
        let (Some(first), Some(last)) = (colors.first(), colors.last()) else {
            return middle;
        };
        if colors.iter().all(|(_, c)| c.to_rgb8() == first.1.to_rgb8()) {
            return Fill::Solid(first.1);
        }
        // Across the surface: from the first face to the last, or along
        // the light all round.
        let along = if all_round { light } else { last.0 - first.0 };
        if along.hypot() < 1e-9 {
            return middle;
        }
        let dir = along.normalize();
        let angle = dir.y.atan2(dir.x).to_degrees();
        // Where a point falls on the fountain's span over the outline's
        // box (as the renderer lays a linear fountain out).
        let b = kurbo::Shape::bounding_box(outline);
        let half = (b.width() * dir.x.abs() + b.height() * dir.y.abs()) / 2.0;
        if !(half.is_finite() && half > 1e-9) {
            return middle;
        }
        let at = |p: Point| (((p - b.center()).dot(dir) + half) / (2.0 * half)).clamp(0.0, 1.0);
        // At most a dozen stops, evenly through the faces.
        let step = (colors.len() / 12).max(1);
        let mut stops: Vec<crate::style::Stop> = colors
            .iter()
            .step_by(step)
            .chain(std::iter::once(last))
            .map(|(p, c)| crate::style::Stop::new(at(*p), *c))
            .collect();
        stops.sort_by(|a, b| {
            a.pos
                .partial_cmp(&b.pos)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        stops.dedup_by(|a, b| (a.pos - b.pos).abs() < 1e-6);
        if stops.len() < 2 {
            return Fill::Solid(first.1);
        }
        let mut f =
            crate::style::Fountain::two(crate::style::FountainKind::Linear, first.1, last.1, angle);
        f.stops = stops;
        Fill::Fountain(f)
    }

    /// The body of `shape` (its outline in its parent's space).
    pub fn faces(&self, shape: &Shape) -> Faces {
        let mut out = Faces::default();
        if !(finite(self.vanishing)
            && self.vector.x.is_finite()
            && self.vector.y.is_finite()
            && self.depth.is_finite())
        {
            return out;
        }
        let (subs, sources) = polylines_from(&shape.page_path());
        if subs.is_empty() {
            return out;
        }
        if !self.solid.is_plain() || (self.bevel.is_finite() && self.bevel > 0.0) {
            // Each subpath with the outside on the right of travel, and
            // the same with the outline's curves.
            let mut curves = BezPath::new();
            let oriented: Vec<(Vec<Point>, bool, bool)> = subs
                .iter()
                .enumerate()
                .map(|(i, (pts, c))| {
                    let hole = *c
                        && subs
                            .iter()
                            .enumerate()
                            .filter(|(j, (o, oc))| {
                                *j != i && *oc && o.len() >= 3 && inside(o, pts[0])
                            })
                            .count()
                            % 2
                            == 1;
                    let mut pts = pts.clone();
                    let reversed = *c && (area2(&pts) >= 0.0) == hole;
                    if reversed {
                        pts.reverse();
                    }
                    push_sub(&mut curves, &sources[i], Affine::IDENTITY, *c, reversed);
                    (pts, *c, hole)
                })
                .collect();
            return crate::extrude3d::faces(self, shape, &oriented, &curves);
        }
        let base = shape.fill.preview_color().unwrap_or(Color::WHITE);
        let (from, to) = match self.coloring {
            Coloring::Object => (base, lerp_color(base, Color::BLACK, 0.5)),
            Coloring::Solid(c) => (c, lerp_color(c, Color::BLACK, 0.5)),
            Coloring::Shade(a, b) => (a, b),
        };
        let k = if self.light_intensity.is_finite() {
            (self.light_intensity / 100.0).clamp(0.0, 1.0)
        } else {
            0.5
        };
        let la = if self.light_angle.is_finite() {
            self.light_angle.to_radians()
        } else {
            0.0
        };
        let light = Vec2::new(la.cos(), la.sin());
        let sign = if self.kind.front() { -1.0 } else { 1.0 };
        let to_copy = self.copy_transform();
        let template = || {
            let mut s = shape.clone();
            s.effects.clear();
            s.shadow = None;
            s.transform = Affine::IDENTITY;
            if let Some(st) = &mut s.stroke {
                st.width = st.width.min(0.1);
                st.start_arrow = Default::default();
                st.end_arrow = Default::default();
            }
            s
        };
        // Which closed subpaths are holes (inside an odd number of others).
        let holes: Vec<bool> = subs
            .iter()
            .enumerate()
            .map(|(i, (pts, c))| {
                *c && subs
                    .iter()
                    .enumerate()
                    .filter(|(j, (o, oc))| *j != i && *oc && o.len() >= 3 && inside(o, pts[0]))
                    .count()
                    % 2
                    == 1
            })
            .collect();
        let outline_stroke = template().stroke;
        // Outline only: an object without a fill whose body takes its
        // colour is drawn as a wire frame, every side and the copy as
        // outlines with no fill, the sides turned away included, so the
        // edges behind show as they do through an empty object (#1281).
        let wire = matches!(self.coloring, Coloring::Object) && shape.fill == Fill::None;
        // One face for each flattened edge that shows; the faces between
        // corners make a surface, outlined as one (a curved side is not
        // drawn as a row of slats).
        let corner = 20f64.to_radians().cos();
        let mut surfaces: Vec<(f64, Shape)> = Vec::new();
        // The front edges of each surface, for the order they are drawn in.
        let mut fronts: Vec<Vec<(Point, Point)>> = Vec::new();
        // The sides turned away first (wire frames only), then the ones
        // that show.
        let passes: &[f64] = if wire { &[-1.0, 1.0] } else { &[1.0] };
        for &pass in passes {
            let sign = sign * pass;
            for (((pts, is_closed), hole), source) in
                subs.iter().zip(holes.iter().copied()).zip(&sources)
            {
                let closed = *is_closed;
                // An open subpath already shows both its sides.
                if pass < 0.0 && !closed {
                    continue;
                }
                // The right of travel is outside a counterclockwise outline.
                let out_right = (area2(pts) >= 0.0) != hole;
                let n = pts.len();
                let edges = if closed { n } else { n - 1 };
                let shown: Vec<Option<(f64, Shape)>> = (0..edges)
                    .map(|i| {
                        self.face(
                            pts[i],
                            pts[(i + 1) % n],
                            out_right,
                            closed,
                            sign,
                            (from, to, k, light),
                            &template,
                        )
                    })
                    .collect();
                let dir = |i: usize| (pts[(i + 1) % n] - pts[i]).normalize();
                // Which side of an open subpath's edge shows: where it turns
                // over (a spiral's rim) the ribbon has an edge of its own,
                // a silhouette, and the side before and after are surfaces
                // of their own; one surface round a whole spiral crossed
                // itself into rings of fill and drew no walls (#5156).
                let facing = |i: usize| -> bool {
                    let (a, b) = (pts[i], pts[(i + 1) % n]);
                    let e = b - a;
                    let mut normal = Vec2::new(e.y, -e.x);
                    if !out_right {
                        normal = -normal;
                    }
                    let run = self.copy_of(a).midpoint(self.copy_of(b)) - a.midpoint(b);
                    sign * normal.dot(run) > 0.0
                };
                let starts = |i: usize| -> bool {
                    if shown[i].is_none() {
                        return false;
                    }
                    let prev = match (i, closed) {
                        (0, true) => Some(edges - 1),
                        (0, false) => None,
                        _ => Some(i - 1),
                    };
                    match prev {
                        None => true,
                        Some(p) => {
                            shown[p].is_none()
                                || dir(p).dot(dir(i)) < corner
                                || (!closed && facing(p) != facing(i))
                        }
                    }
                };
                let runs: Vec<Vec<usize>> = match (0..edges).find(|&i| starts(i)) {
                    // A smooth closed outline that shows all round.
                    None if edges > 0 && shown.iter().all(|f| f.is_some()) => {
                        vec![(0..edges).collect()]
                    }
                    None => Vec::new(),
                    Some(f) => {
                        let order: Vec<usize> = if closed {
                            (0..edges).map(|k| (f + k) % edges).collect()
                        } else {
                            (f..edges).collect()
                        };
                        let mut runs: Vec<Vec<usize>> = Vec::new();
                        let mut cur: Vec<usize> = Vec::new();
                        for i in order {
                            if (shown[i].is_none() || starts(i)) && !cur.is_empty() {
                                runs.push(std::mem::take(&mut cur));
                            }
                            if shown[i].is_some() {
                                cur.push(i);
                            }
                        }
                        if !cur.is_empty() {
                            runs.push(cur);
                        }
                        runs
                    }
                };
                for run in runs {
                    let all_round = closed && run.len() == edges;
                    let front: Vec<Point> = if all_round {
                        pts.clone()
                    } else {
                        let mut v: Vec<Point> = run.iter().map(|&i| pts[i]).collect();
                        if let Some(&last) = run.last() {
                            v.push(pts[(last + 1) % n]);
                        }
                        v
                    };
                    // The side follows the outline's own curves between its
                    // ends, and the copy's (the copy is the outline moved or
                    // scaled), so it has the outline's nodes there and not a
                    // node for each flattened edge (#2208).
                    let curved = (|| {
                        let (&first, &last) = (run.first()?, run.last()?);
                        let end = (last + 1) % n;
                        if all_round {
                            return Some(source.segs.clone());
                        }
                        let a = source.at(first, pts[first])?;
                        let b = source.at(end, pts[end])?;
                        let piece = source.piece(a, b, closed);
                        (!piece.is_empty()).then_some(piece)
                    })();
                    let mut outline = BezPath::new();
                    if let Some(piece) = curved.filter(|_| !front.is_empty()) {
                        let start = piece.first().map(|s| s.start()).unwrap_or(front[0]);
                        if all_round {
                            for t in [Affine::IDENTITY, to_copy] {
                                push_sub(&mut outline, source, t, true, false);
                            }
                        } else {
                            let end = piece.last().map(|s| s.end()).unwrap_or(start);
                            outline.move_to(start);
                            push_segs(&mut outline, &piece, Affine::IDENTITY, false);
                            outline.line_to(to_copy * end);
                            push_segs(&mut outline, &piece, to_copy, true);
                            outline.close_path();
                        }
                    } else if all_round {
                        for loop_pts in [
                            front.clone(),
                            front.iter().map(|p| self.copy_of(*p)).collect::<Vec<_>>(),
                        ] {
                            for (j, p) in loop_pts.iter().enumerate() {
                                if j == 0 {
                                    outline.move_to(*p);
                                } else {
                                    outline.line_to(*p);
                                }
                            }
                            outline.close_path();
                        }
                    } else {
                        for (j, p) in front.iter().enumerate() {
                            if j == 0 {
                                outline.move_to(*p);
                            } else {
                                outline.line_to(*p);
                            }
                        }
                        for p in front.iter().rev() {
                            outline.line_to(self.copy_of(*p));
                        }
                        outline.close_path();
                    }
                    // One object for the surface (#1281): its outline filled
                    // with the faces' colours, so a side is one part to paint
                    // or colour, not a row of slats.
                    let faces: Vec<(usize, f64, Shape)> = run
                        .iter()
                        .filter_map(|&i| shown[i].clone().map(|(k, s)| (i, k, s)))
                        .collect();
                    let Some((_, _, middle)) = faces.get(faces.len() / 2) else {
                        continue;
                    };
                    let key = faces.iter().map(|(_, k, _)| *k).sum::<f64>() / faces.len() as f64;
                    let mut surface = middle.clone();
                    surface.fill = if wire {
                        Fill::None
                    } else {
                        self.surface_fill(&faces, pts, &outline, all_round, light)
                    };
                    surface.stroke = match &outline_stroke {
                        Some(st) => Some(st.clone()),
                        None => surface.fill.preview_color().map(crate::Stroke::hairline),
                    };
                    surface.kind = ShapeKind::Path {
                        path: outline,
                        closed: true,
                    };
                    surfaces.push((key, surface));
                    fronts.push(run.iter().map(|&i| (pts[i], pts[(i + 1) % n])).collect());
                }
            }
        }
        let order = self.drawing_order(&surfaces, &fronts);
        let mut surfaces: Vec<Option<Shape>> = surfaces.into_iter().map(|(_, s)| Some(s)).collect();
        let faces: Vec<Shape> = order
            .into_iter()
            .filter_map(|i| surfaces.get_mut(i).and_then(Option::take))
            .collect();
        // The copy: the far face, or the near face looking like the object.
        // The copy is the outline moved or scaled: its curves and nodes.
        let mut copy_path = BezPath::new();
        for ((_, is_closed), source) in subs.iter().zip(&sources) {
            push_sub(&mut copy_path, source, to_copy, *is_closed, false);
        }
        let any_closed = subs.iter().any(|(_, c)| *c);
        if self.kind.front() {
            let mut near = shape.clone();
            near.effects.clear();
            near.shadow = None;
            near.transform = Affine::IDENTITY;
            place_paint(&mut near, to_copy * shape.transform);
            near.kind = ShapeKind::Path {
                path: copy_path,
                closed: any_closed,
            };
            out.above.extend(faces);
            out.above.push(near);
        } else {
            // The far face lies behind the object and the sides: hidden
            // behind a filled object, it shows through an empty one or an
            // open outline and is a part of its own when the body breaks
            // apart (#1281).
            let mut far = template();
            far.kind = ShapeKind::Path {
                path: copy_path,
                closed: any_closed,
            };
            far.fill = if any_closed && !wire {
                Fill::Solid(to)
            } else {
                Fill::None
            };
            out.below.push(far);
            out.below.extend(faces);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{Rect, Shape as _};
    use crate::ShapeId;

    fn square(fill: Fill) -> Shape {
        let mut s = Shape::new(
            ShapeId(1),
            ShapeKind::Rect {
                rect: Rect::new(0.0, 0.0, 20.0, 20.0),
                radius: 0.0,
                corners: None,
            },
        );
        s.fill = fill;
        s
    }

    fn filled(shapes: &[Shape]) -> Vec<&Shape> {
        shapes.iter().filter(|s| s.fill != Fill::None).collect()
    }

    fn body(kind: ExtrudeKind) -> Body {
        Body {
            kind,
            vector: Vec2::new(10.0, 10.0),
            vanishing: Point::new(60.0, 60.0),
            depth: 0.25,
            coloring: Coloring::Object,
            light_angle: 135.0,
            light_intensity: 50.0,
            bevel: 0.0,
            solid: Default::default(),
        }
    }

    /// #5156: an open spiral extrudes as a rolled ribbon: a surface for
    /// each stretch between the rims where the ribbon turns over, each
    /// with a silhouette line at its ends, none crossing itself. One
    /// surface ran round the whole spiral, its fill crossed into rings
    /// and no walls showed.
    #[test]
    fn an_open_spiral_extrudes_as_a_ribbon_with_walls() {
        let mut path = BezPath::new();
        let turns = 3.0;
        let steps = 240;
        for i in 0..=steps {
            let t = i as f64 / steps as f64 * turns * std::f64::consts::TAU;
            let r = 2.0 + 3.0 * t;
            let p = Point::new(50.0 + r * t.cos(), 50.0 + r * t.sin());
            if i == 0 {
                path.move_to(p);
            } else {
                path.line_to(p);
            }
        }
        let mut s = Shape::new(ShapeId(1), ShapeKind::Path { path, closed: false });
        s.fill = Fill::Solid(Color::rgb8(0, 160, 60));
        s.stroke = Some(crate::Stroke::hairline(Color::BLACK));
        let f = body(ExtrudeKind::BackParallel).faces(&s);
        // The far copy, then the sides: two a turn, give or take one at
        // the ends.
        let sides = &f.below[1..];
        assert!(sides.len() >= 2 * turns as usize - 1, "{}", sides.len());
        for side in sides {
            let ShapeKind::Path { path, .. } = &side.kind else {
                panic!("a path");
            };
            // A side's outline does not cross itself: its signed area is
            // its whole area.
            let signed = path.area().abs();
            let whole = crate::shaping::filled_area(path, crate::shaping::FillRule::NonZero);
            assert!((signed - whole).abs() < 0.05 * whole.max(1.0), "{signed} vs {whole}");
            assert!(side.fill != Fill::None);
        }
        // As a wire frame, the silhouette lines join the front and back.
        let mut wire = s.clone();
        wire.fill = Fill::None;
        let f = body(ExtrudeKind::BackParallel).faces(&wire);
        assert!(f.below.len() >= 2 * turns as usize, "{}", f.below.len());
        assert!(f.below.iter().all(|s| s.fill == Fill::None));
    }

    #[test]
    fn back_parallel_shows_the_faces_toward_the_vector() {
        let s = square(Fill::Solid(Color::rgb8(200, 0, 0)));
        let f = body(ExtrudeKind::BackParallel).faces(&s);
        assert!(f.above.is_empty());
        // The far face first, hidden behind the object and the sides,
        // then the top and right faces only (the others face away), each
        // one object with its outline.
        assert_eq!(f.below.len(), 3, "the far face and two sides");
        assert_eq!(filled(&f.below).len(), 3);
        assert!(f.below.iter().all(|s| s.stroke.is_some()));
        let far = f.below[0].bounds();
        assert!((far.x0 - 10.0).abs() < 1e-6 && (far.width() - 20.0).abs() < 1e-6);
        // Lit from the top left: the top face is lighter than the right.
        let shade = |s: &Shape| match s.fill {
            Fill::Solid(c) => c.to_rgb8()[0],
            _ => 0,
        };
        let (top, right): (Vec<&Shape>, Vec<&Shape>) = filled(&f.below[1..])
            .into_iter()
            .partition(|s| s.bounds().y1 > 25.0 && s.bounds().height() < 15.0);
        assert_eq!((top.len(), right.len()), (1, 1));
        assert!(shade(top[0]) > shade(right[0]));
        // Without a fill the far face shows through: first, at (10, 10).
        // The body is a wire frame: the far face and all four sides as
        // outlines, the two turned away included (#1281).
        let mut hollow = square(Fill::None);
        hollow.stroke = Some(crate::Stroke::hairline(Color::BLACK));
        let f = body(ExtrudeKind::BackParallel).faces(&hollow);
        let far = f.below[0].bounds();
        assert!(
            (far.x0 - 10.0).abs() < 1e-6 && (far.y0 - 10.0).abs() < 1e-6,
            "{far:?}"
        );
        assert_eq!(f.below.len(), 5);
        assert!(filled(&f.below).is_empty());
        assert!(f.below.iter().all(|s| s.stroke.is_some()));
        // A body of one colour keeps its filled sides and far face.
        let mut solid = body(ExtrudeKind::BackParallel);
        solid.coloring = Coloring::Solid(Color::rgb8(0, 0, 200));
        let f = solid.faces(&hollow);
        assert_eq!(filled(&f.below).len(), 3);
    }

    /// #1281: a square's body is its two sides, a circle's its one
    /// curved side: parts to paint whole, not slats.
    #[test]
    fn a_body_is_one_object_per_side() {
        let s = square(Fill::Solid(Color::rgb8(200, 0, 0)));
        for kind in [
            ExtrudeKind::BackParallel,
            ExtrudeKind::SmallBack,
            ExtrudeKind::BigBack,
        ] {
            let f = body(kind).faces(&s);
            // The far face and the two sides.
            assert_eq!(f.below.len(), 3, "{kind:?}");
        }
        let mut c = s.clone();
        c.kind = ShapeKind::Ellipse {
            rect: Rect::new(0.0, 0.0, 20.0, 20.0),
            arc: None,
        };
        let f = body(ExtrudeKind::BackParallel).faces(&c);
        assert_eq!(f.below.len(), 2, "the far face and one curved side");
        // Its colours follow the light round the side.
        let Fill::Fountain(fill) = &f.below[1].fill else {
            panic!("a fountain across the side: {:?}", f.below[1].fill);
        };
        assert!(fill.stops.len() >= 3, "{}", fill.stops.len());
        assert!(fill.stops.windows(2).all(|w| w[0].pos <= w[1].pos));
        // It covers the half of the side toward the vector.
        let b = f.below[1].bounds();
        assert!(
            b.x1 > 29.0 && b.y1 > 29.0 && b.x0 < 4.0 && b.y0 < 4.0,
            "{b:?}"
        );
    }

    #[test]
    fn front_and_vanishing_bodies() {
        let s = square(Fill::Solid(Color::rgb8(0, 0, 200)));
        // Front parallel: the near face looks like the object, on top;
        // the bottom and left faces show.
        let f = body(ExtrudeKind::FrontParallel).faces(&s);
        assert!(f.below.is_empty());
        assert_eq!(filled(&f.above).len(), 3);
        let near = f.above.last().expect("near face");
        assert_eq!(near.fill, s.fill);
        assert!((near.bounds().x0 - 10.0).abs() < 1e-6);
        // Small back: the far face a quarter of the way to (60, 60)
        // (shown through an object without a fill).
        let hollow = square(Fill::None);
        let f = body(ExtrudeKind::SmallBack).faces(&hollow);
        let far = f.below[0].bounds();
        assert!(
            (far.x0 - 15.0).abs() < 1e-6 && (far.width() - 15.0).abs() < 1e-6,
            "{far:?}"
        );
        // Big back: a quarter farther from it, bigger.
        let f = body(ExtrudeKind::BigBack).faces(&hollow);
        let far = f.below[0].bounds();
        assert!((far.width() - 25.0).abs() < 1e-6, "{far:?}");
        // Shade: fountains from the first colour to the second.
        let mut b = body(ExtrudeKind::BackParallel);
        b.coloring = Coloring::Shade(Color::WHITE, Color::BLACK);
        b.light_intensity = 0.0;
        let f = b.faces(&s);
        assert!(matches!(f.below[1].fill, Fill::Fountain(_)));
        let f = b.faces(&hollow);
        assert_eq!(f.below[0].fill, Fill::Solid(Color::BLACK));
    }

    #[test]
    fn every_subpath_extrudes_and_holes_show_their_far_walls() {
        // A square with a square hole (even-odd), both counterclockwise.
        let mut path = Rect::new(0.0, 0.0, 30.0, 30.0).to_path(0.01);
        path.extend(Rect::new(10.0, 10.0, 20.0, 20.0).to_path(0.01));
        let mut s = square(Fill::Solid(Color::BLACK));
        s.kind = ShapeKind::Path { path, closed: true };
        let f = body(ExtrudeKind::BackParallel).faces(&s);
        // The far face, two faces of the outer square and two of the
        // hole (its bottom and left walls).
        assert_eq!(filled(&f.below).len(), 5);
        let walls: Vec<_> = filled(&f.below)
            .into_iter()
            .filter(|s| s.bounds().x0 >= 9.9 && s.bounds().x1 <= 30.1 && s.bounds().y1 <= 30.1)
            .collect();
        assert_eq!(walls.len(), 2);
        // Without a fill: a wire frame, the far face with both subpaths
        // first, then all eight walls.
        s.fill = Fill::None;
        let f = body(ExtrudeKind::BackParallel).faces(&s);
        assert_eq!(f.below.len(), 9);
        assert!(filled(&f.below).is_empty());
        let moves = f.below[0]
            .local_path()
            .elements()
            .iter()
            .filter(|e| matches!(e, PathEl::MoveTo(_)))
            .count();
        assert_eq!(moves, 2);
    }

    #[test]
    fn a_curved_side_is_one_outlined_surface() {
        let mut s = square(Fill::Solid(Color::rgb8(0, 120, 0)));
        s.kind = ShapeKind::Ellipse {
            rect: Rect::new(0.0, 0.0, 30.0, 20.0),
            arc: None,
        };
        let f = body(ExtrudeKind::BackParallel).faces(&s);
        assert_eq!(f.below.len(), 2);
        let side = &f.below[1];
        assert_ne!(side.fill, Fill::None);
        assert_eq!(
            side.stroke.as_ref().map(|x| x.color),
            s.stroke.as_ref().map(|x| x.color),
            "outlined like the object"
        );
        // An ellipse has no closing element but is closed: only the half
        // toward the vector shows.
        let b = side.bounds();
        assert!(b.center().x + b.center().y > 20.0, "{b:?}");
        // Not even where the outline starts and ends (an ellipse's first
        // point), turned any way.
        for t in [0.3, 1.7, 3.0] {
            let mut r = s.clone();
            r.transform = Affine::rotate(t);
            let f = body(ExtrudeKind::BackParallel).faces(&r);
            assert_eq!(f.below.len(), 2, "{t}");
        }
        // No outline on the object: a hairline of the side's own colour
        // closes its seams.
        s.stroke = None;
        let f = body(ExtrudeKind::BackParallel).faces(&s);
        let side = &f.below[1];
        let st = side.stroke.as_ref().expect("a hairline");
        assert_eq!(Some(st.color), side.fill.preview_color());
    }

    /// #2208: the sides and the copy of a curved outline are curves with
    /// the outline's nodes, not a node for each flattened edge (a circle's
    /// body broke apart into polygons of 36 nodes and more).
    #[test]
    fn a_body_keeps_the_curves_of_its_outline() {
        use kurbo::{ParamCurveNearest, PathEl};
        let mut c = square(Fill::Solid(Color::rgb8(0, 0, 200)));
        c.kind = ShapeKind::Ellipse {
            rect: Rect::new(0.0, 0.0, 20.0, 20.0),
            arc: None,
        };
        let outline = c.page_path();
        let near = |path: &BezPath, p: Point| {
            path.segments()
                .map(|s| s.nearest(p, 1e-9).distance_sq.sqrt())
                .fold(f64::INFINITY, f64::min)
        };
        for kind in [
            ExtrudeKind::BackParallel,
            ExtrudeKind::FrontParallel,
            ExtrudeKind::SmallBack,
            ExtrudeKind::SmallFront,
            ExtrudeKind::BigBack,
            ExtrudeKind::BigFront,
        ] {
            let body = body(kind);
            let f = body.faces(&c);
            let parts: Vec<&Shape> = f.below.iter().chain(&f.above).collect();
            assert_eq!(parts.len(), 2, "{kind:?}: the copy and one curved side");
            for part in &parts {
                let path = part.page_path();
                let els = path.elements();
                assert!(els.len() <= 12, "{kind:?}: {} elements", els.len());
                assert!(
                    els.iter().any(|e| matches!(e, PathEl::CurveTo(..))),
                    "{kind:?}: {els:?}"
                );
            }
            // The copy is the outline's copy, the side runs along the
            // outline and its copy.
            let (copy, side) = if kind.front() {
                (parts[1].page_path(), parts[0].page_path())
            } else {
                (parts[0].page_path(), parts[1].page_path())
            };
            assert_eq!(copy.elements().len(), outline.elements().len(), "{kind:?}");
            for seg in outline.segments() {
                for t in [0.0, 0.3, 0.7] {
                    let q = body.copy_of(kurbo::ParamCurve::eval(&seg, t));
                    assert!(near(&copy, q) < 1e-6, "{kind:?}: {q:?} off the copy");
                }
            }
            for el in side.elements() {
                let p = match el {
                    PathEl::MoveTo(p) | PathEl::LineTo(p) | PathEl::CurveTo(_, _, p) => *p,
                    _ => continue,
                };
                assert!(
                    near(&outline, p).min(near(&copy, p)) < 1e-6,
                    "{kind:?}: the side's node {p:?} is on neither outline"
                );
            }
        }
        // The side of a parallel body covers what the half circle sweeps:
        // its width across the offset times the offset's length.
        let f = body(ExtrudeKind::BackParallel).faces(&c);
        let area = kurbo::Shape::area(&f.below[1].page_path()).abs();
        let want = 20.0 * Vec2::new(10.0, 10.0).hypot();
        assert!((area - want).abs() < 2.0, "{area} vs {want}");
        // Straight sides stay as they were: four nodes each.
        let s = square(Fill::Solid(Color::rgb8(0, 0, 200)));
        let f = body(ExtrudeKind::BackParallel).faces(&s);
        for side in &f.below[1..] {
            assert_eq!(side.page_path().elements().len(), 5);
        }
    }

    /// #1281: Area Fill reaches the curved side of a circle extruded
    /// backwards, with any Back type and wherever the body runs: the
    /// outlines that show (the far face and the side, cut where the
    /// filled circle hides them, and the circle) enclose the side from a
    /// click anywhere in it, and it is one area.
    #[test]
    fn area_fill_reaches_the_side_of_a_back_cylinder() {
        use crate::shaping::{enclosed_visible_area, Enclosed};
        use kurbo::ParamCurveNearest as _;
        let mut c = square(Fill::Solid(Color::rgb8(0, 120, 0)));
        c.kind = ShapeKind::Ellipse {
            rect: Rect::new(0.0, 0.0, 20.0, 20.0),
            arc: None,
        };
        let center = Point::new(10.0, 10.0);
        for kind in [
            ExtrudeKind::SmallBack,
            ExtrudeKind::BigBack,
            ExtrudeKind::BackParallel,
        ] {
            for (vx, vy) in [(60.0, 60.0), (-40.0, 10.0), (10.0, 90.0), (37.0, -23.0)] {
                let mut b = body(kind);
                b.vanishing = Point::new(vx, vy);
                b.vector = Vec2::new((vx - 10.0) / 5.0, (vy - 10.0) / 5.0);
                let f = b.faces(&c);
                assert_eq!(f.below.len(), 2, "{kind:?} ({vx}, {vy})");
                let side = f.below[1].page_path();
                let edges: Vec<kurbo::Line> = polylines(&side)
                    .into_iter()
                    .flat_map(|(pts, _)| {
                        let n = pts.len();
                        (0..n)
                            .map(|i| kurbo::Line::new(pts[i], pts[(i + 1) % n]))
                            .collect::<Vec<_>>()
                    })
                    .collect();
                // Bottom to top, every part filled.
                let mut parts: Vec<(BezPath, bool)> =
                    f.below.iter().map(|s| (s.page_path(), true)).collect();
                parts.push((c.page_path(), true));
                let mut areas = Vec::new();
                for i in 0..36 {
                    // Half way from a point of the circle to its copy, well
                    // inside the side (not on its edges, where a click makes
                    // nothing by design) and outside the circle.
                    let t = (i as f64 * 10.0 + 3.7).to_radians();
                    let p = center + Vec2::new(10.0 * t.cos(), 10.0 * t.sin());
                    let m = p.midpoint(b.copy_of(p));
                    let clear = edges
                        .iter()
                        .map(|e| e.nearest(m, 1e-9).distance_sq.sqrt())
                        .fold(f64::INFINITY, f64::min);
                    if (m - center).hypot() <= 10.2
                        || clear < 0.2
                        || !kurbo::Shape::contains(&side, m)
                    {
                        continue;
                    }
                    match enclosed_visible_area(&parts, m) {
                        Enclosed::Area(a) => areas.push(kurbo::Shape::area(&a).abs()),
                        other => panic!("{kind:?} ({vx}, {vy}) at {m:?}: {other:?}"),
                    }
                }
                // Several clicks across the side, all giving the one side.
                assert!(areas.len() >= 3, "{kind:?} ({vx}, {vy}): {areas:?}");
                assert!(
                    areas.iter().all(|a| (a - areas[0]).abs() < 0.5),
                    "{kind:?} ({vx}, {vy}): {areas:?}"
                );
                assert!(areas[0] > 50.0, "{kind:?} ({vx}, {vy}): {areas:?}");
            }
        }
    }

    /// #4993: a star welded onto a box, its body running to a vanishing
    /// point up and to the right: where the side of a star's point and
    /// the box's side cover the same place, the point's side, nearer
    /// there, is drawn over the box's, not under it.
    #[test]
    fn the_nearer_side_is_drawn_over_where_sides_overlap() {
        use kurbo::Shape as _;
        let mut star = BezPath::new();
        for k in 0..10 {
            let r = if k % 2 == 0 { 28.0 } else { 11.0 };
            let a = std::f64::consts::FRAC_PI_2 + k as f64 * std::f64::consts::PI / 5.0;
            let p = Point::new(50.0 + r * a.cos(), 66.0 + r * a.sin());
            if k == 0 {
                star.move_to(p)
            } else {
                star.line_to(p)
            }
        }
        star.close_path();
        let mut rect = BezPath::new();
        rect.move_to((38.0, 10.0));
        rect.line_to((62.0, 10.0));
        rect.line_to((62.0, 62.0));
        rect.line_to((38.0, 62.0));
        rect.close_path();
        let path = crate::shaping::overlay(&star, &rect, crate::shaping::Op::Weld);
        let mut shape = Shape::new(crate::ShapeId(1), ShapeKind::Path { path, closed: true });
        shape.fill = Fill::Solid(Color::rgb8(255, 240, 0));
        let mut b = body(ExtrudeKind::SmallBack);
        b.vanishing = Point::new(98.0, 98.0);
        b.depth = 0.2;
        let faces = b.faces(&shape);
        let path_of = |s: &Shape| match &s.kind {
            ShapeKind::Path { path, .. } => path.clone(),
            _ => BezPath::new(),
        };
        // (66, 30) lies on the box's side alone; (66, 52) where the side of
        // the star's lower right point covers it.
        let sides: Vec<BezPath> = faces.below.iter().skip(1).map(path_of).collect();
        let box_side = sides
            .iter()
            .position(|p| p.contains(Point::new(66.0, 30.0)))
            .expect("the box's side");
        let top = sides
            .iter()
            .rposition(|p| p.contains(Point::new(66.0, 52.0)))
            .expect("a side there");
        assert_ne!(top, box_side, "the point's side is drawn over the box's");
    }

    #[test]
    fn odd_values_give_no_faces() {
        let s = square(Fill::None);
        let mut b = body(ExtrudeKind::SmallBack);
        b.vanishing = Point::new(f64::NAN, 0.0);
        let f = b.faces(&s);
        assert!(f.below.is_empty() && f.above.is_empty());
        let mut b = body(ExtrudeKind::BackParallel);
        b.light_intensity = f64::NAN;
        b.depth = 50.0;
        assert!(!b.faces(&s).below.is_empty());
        let empty = Shape::new(
            ShapeId(2),
            ShapeKind::Path {
                path: BezPath::new(),
                closed: false,
            },
        );
        assert!(body(ExtrudeKind::BackParallel)
            .faces(&empty)
            .below
            .is_empty());
    }

    /// The cap that looks like the object keeps the object's mesh on it
    /// after the object is moved and scaled: the mesh's nodes are local
    /// to the object and the cap is drawn in page space. They stayed
    /// where the object was first drawn (#2337).
    #[test]
    fn a_mesh_fill_goes_with_the_cap() {
        let mesh = crate::style::Mesh::new(Rect::new(0.0, 0.0, 20.0, 20.0), 1, 1, Color::BLACK);
        let mut s = square(Fill::Mesh(mesh));
        s.transform = Affine::translate((100.0, 40.0)) * Affine::scale(2.0);
        let mesh_box = |f: &Fill| {
            let Fill::Mesh(m) = f else {
                panic!("a mesh: {f:?}");
            };
            m.nodes
                .iter()
                .map(|n| Rect::from_points(n.pos, n.pos))
                .reduce(|a, b| a.union(b))
                .expect("nodes")
        };
        let near_of = |f: &Faces| -> Shape {
            f.above
                .iter()
                .rev()
                .find(|c| matches!(c.fill, Fill::Mesh(_)))
                .cloned()
                .expect("a cap with the mesh")
        };
        // Front parallel: the near face is the copy, 10 by 10 off.
        let near = near_of(&body(ExtrudeKind::FrontParallel).faces(&s));
        let b = mesh_box(&near.fill);
        assert!(
            (b.x0 - 110.0).abs() < 1e-6
                && (b.y0 - 50.0).abs() < 1e-6
                && (b.x1 - 150.0).abs() < 1e-6,
            "{b:?}"
        );
        let nb = near.bounds();
        assert!(
            (nb.x0 - b.x0).abs() < 1e-6 && (nb.y1 - b.y1).abs() < 1e-6,
            "{nb:?} {b:?}"
        );
        // A bevelled body: its near cap is the object, the mesh on it.
        let mut bevelled = body(ExtrudeKind::BackParallel);
        bevelled.bevel = 1.0;
        let near = near_of(&bevelled.faces(&s));
        let b = mesh_box(&near.fill);
        assert!(
            (b.x0 - 100.0).abs() < 1e-6
                && (b.y0 - 40.0).abs() < 1e-6
                && (b.x1 - 140.0).abs() < 1e-6,
            "{b:?}"
        );
    }
    /// Concave shapes (such as a star, square and circle welded together,
    /// or a long slanted edge behind a protruding tooth) have side surfaces
    /// that overlap on the page. For every extrusion type, where two filled
    /// sides overlap, the farther one must be drawn before the nearer one
    /// so back sides stay hidden behind nearer sides.
    #[test]
    fn overlapping_sides_draw_farther_before_nearer() {
        let depth_at = |b: &Body, poly: &[Point], p: Point| -> Option<f64> {
            let n = poly.len();
            let d = b.depth.clamp(0.0, 0.99);
            for i in 0..n {
                let (ea, eb) = (poly[i], poly[(i + 1) % n]);
                let e = eb - ea;
                if b.kind.parallel() {
                    let det = e.cross(b.vector);
                    if det.abs() < 1e-9 {
                        continue;
                    }
                    let r = p - ea;
                    let u = r.cross(b.vector) / det;
                    let t = e.cross(r) / det;
                    if (-1e-6..=1.0 + 1e-6).contains(&u) && (0.01..0.99).contains(&t) {
                        return Some(t);
                    }
                } else {
                    let dv = p - b.vanishing;
                    let lp = dv.hypot();
                    if lp < 1e-9 || d <= 1e-9 {
                        continue;
                    }
                    let dir = dv / lp;
                    let p0 = ea - b.vanishing;
                    let det = dir.cross(e);
                    if det.abs() < 1e-9 {
                        continue;
                    }
                    let s_seg = p0.cross(e) / det;
                    let u = p0.cross(dir) / det;
                    if (-1e-6..=1.0 + 1e-6).contains(&u) && s_seg > 1e-9 {
                        let t = match b.kind {
                            ExtrudeKind::SmallBack | ExtrudeKind::SmallFront => {
                                (1.0 - lp / s_seg) / d
                            }
                            _ => (lp / s_seg - 1.0) / d,
                        };
                        if (0.01..0.99).contains(&t) {
                            return Some(t);
                        }
                    }
                }
            }
            None
        };

        // Star + square + circle welded into one outline, as Shape Builder does.
        let star = crate::geometry::polygon_path(Rect::new(0.0, 10.0, 40.0, 50.0), 5, 0.5);
        let rect = Rect::new(25.0, 15.0, 60.0, 45.0).to_path(0.01);
        let circle = crate::geometry::ellipse_path(Rect::new(45.0, 5.0, 85.0, 45.0));
        let welded = crate::shaping::overlay(
            &crate::shaping::overlay(&star, &rect, crate::shaping::Op::Weld),
            &circle,
            crate::shaping::Op::Weld,
        );
        let combo = crate::shaping::onto_sources(&welded, &[&star, &rect, &circle]);

        // Long slanted edge behind a short protruding tooth: the mean depth
        // key alone misorders this pair even with the right sign.
        let mut tooth = BezPath::new();
        for (i, (x, y)) in [
            (0.0, 0.0),
            (10.0, 0.0),
            (10.0, 10.0),
            (16.0, 10.0),
            (16.0, 18.0),
            (10.0, 18.0),
            (10.0, 22.0),
            (35.0, 100.0),
            (20.0, 100.0),
            (0.0, 20.0),
        ]
        .into_iter()
        .enumerate()
        {
            if i == 0 {
                tooth.move_to((x, y));
            } else {
                tooth.line_to((x, y));
            }
        }
        tooth.close_path();

        for (label, path) in [("combo", combo), ("tooth", tooth)] {
            let mut s = square(Fill::Solid(Color::rgb8(40, 120, 200)));
            s.stroke = Some(crate::Stroke::hairline(Color::BLACK));
            s.kind = ShapeKind::Path { path, closed: true };
            for kind in ExtrudeKind::ALL {
                let mut b = body(kind);
                b.vector = Vec2::new(25.0, 15.0);
                b.vanishing = Point::new(140.0, 95.0);
                b.depth = 0.45;
                let f = b.faces(&s);
                let sides: &[Shape] = if kind.front() {
                    let keep = f.above.len().saturating_sub(1);
                    &f.above[..keep]
                } else {
                    f.below.get(1..).unwrap_or(&[])
                };
                let polys: Vec<(BezPath, Vec<Point>, Rect)> = sides
                    .iter()
                    .map(|side| {
                        let p = side.page_path();
                        let pts = polylines(&p)
                            .into_iter()
                            .next()
                            .map(|(v, _)| v)
                            .unwrap_or_default();
                        let bb = kurbo::Shape::bounding_box(&p);
                        (p, pts, bb)
                    })
                    .collect();
                let mut overlaps = 0usize;
                for i in 0..polys.len() {
                    for j in (i + 1)..polys.len() {
                        let inter = polys[i].2.intersect(polys[j].2);
                        if inter.width() <= 1e-6 || inter.height() <= 1e-6 {
                            continue;
                        }
                        let mut diffs = Vec::new();
                        for gx in 1..10 {
                            for gy in 1..10 {
                                let p = Point::new(
                                    inter.x0 + inter.width() * gx as f64 / 10.0,
                                    inter.y0 + inter.height() * gy as f64 / 10.0,
                                );
                                if !kurbo::Shape::contains(&polys[i].0, p)
                                    || !kurbo::Shape::contains(&polys[j].0, p)
                                {
                                    continue;
                                }
                                let (Some(ti), Some(tj)) = (
                                    depth_at(&b, &polys[i].1, p),
                                    depth_at(&b, &polys[j].1, p),
                                ) else {
                                    continue;
                                };
                                let zi = if kind.front() { ti } else { -ti };
                                let zj = if kind.front() { tj } else { -tj };
                                diffs.push(zi - zj);
                            }
                        }
                        if !diffs.is_empty() {
                            overlaps += 1;
                            let worst = diffs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                            assert!(
                                worst <= 1e-3,
                                "{label} {kind:?}: side {i} drawn before {j} is nearer by {worst}"
                            );
                        }
                    }
                }
                assert!(overlaps >= 1, "{label} {kind:?}: expected overlapping side surfaces");
            }
        }
    }

    #[test]
    fn a_non_wrapping_piece_does_not_wrap_around_the_outline() {
        let circle = crate::geometry::ellipse_path(Rect::new(0.0, 0.0, 20.0, 20.0));
        let (_, sources) = polylines_from(&circle);
        let source = &sources[0];
        // Passing wrap = false with b <= a must yield nothing instead of
        // sweeping all the way around the back of the closed outline.
        assert!(source.piece(1.5, 1.5, false).is_empty());
        assert!(source.piece(1.5, 1.4, false).is_empty());
        assert!(!source.piece(1.5, 1.4, true).is_empty());
    }
}
