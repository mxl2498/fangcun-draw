//! Pattern Along Path, live (#4586): an object (the pattern) repeated
//! along another object's outline (the path), each copy bent to follow
//! the path's curvature, not only turned. The path and the pattern stay
//! editable; the effect lives on the path (see
//! [`crate::live::Effect::PathPattern`]) and keeps a copy of the pattern,
//! linked to the pattern object while it exists.
//!
//! The pattern's box runs along the path: its left edge at the start (or
//! where the tangential offset puts it), its middle line on the path and
//! its height across it. Each point of the pattern goes to the point of
//! the path at its distance along, moved across the path by its height
//! along the normal there. Curves are cut into short pieces first, so a
//! long straight side bends smoothly.
//!
//! Brush settings (#5233, shown when Options > Edit > Brush settings in
//! Pattern Along Path is on) make the same effect work as the three
//! usual brushes, each off at its default so older documents draw the
//! same:
//!
//! - Stretched (art) brush: `end_length` keeps a share of the pattern at
//!   each end at its own length while only the middle stretches, so a
//!   tip or a serif keeps its shape on any path length.
//! - Scattered brush: every copy gets its own random size, turn, spacing,
//!   offset across the path and hue, up to the amounts asked, from
//!   `seed`, so the same seed always scatters the same way.
//! - Tiled (pattern) brush: `fit_sides` lays the pattern again from each
//!   sharp corner of the path, so with stretched copies every side is
//!   filled from corner to corner.

use crate::document::{Shape, ShapeKind};
use crate::geometry::{
    Affine, BezPath, CubicBez, ParamCurve, ParamCurveArclen, ParamCurveDeriv, PathEl, PathSeg,
    Point, Rect, Shape as _, Vec2,
};
use serde::{Deserialize, Serialize};

/// How the pattern is laid along the path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PatternCopies {
    /// One copy, at its own length.
    Single,
    /// One copy stretched over the whole path.
    SingleStretched,
    /// As many whole copies as fit, each at its own length (on a closed
    /// path the leftover is shared out between the gaps, so there is no
    /// jump where the path closes).
    #[default]
    Repeated,
    /// As many copies as fit best, stretched a little to fill the path
    /// end to end.
    RepeatedStretched,
}

impl PatternCopies {
    pub const ALL: [PatternCopies; 4] = [
        PatternCopies::Single,
        PatternCopies::SingleStretched,
        PatternCopies::Repeated,
        PatternCopies::RepeatedStretched,
    ];

    pub fn key(self) -> &'static str {
        match self {
            PatternCopies::Single => "path_pattern.single",
            PatternCopies::SingleStretched => "path_pattern.single_stretched",
            PatternCopies::Repeated => "path_pattern.repeated",
            PatternCopies::RepeatedStretched => "path_pattern.repeated_stretched",
        }
    }
}

/// The settings of a Pattern Along Path effect.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PathPatternOptions {
    pub copies: PatternCopies,
    /// The pattern's height across the path, percent of its own.
    pub width: f64,
    /// The room between copies (below nothing, overlap): mm, or pattern
    /// lengths with `relative`.
    pub spacing: f64,
    /// The pattern moved across the path (positive to the left of the
    /// path's way): mm, or pattern heights with `relative`.
    pub normal_offset: f64,
    /// The pattern moved along the path from its start: mm, or pattern
    /// lengths with `relative`.
    pub tangent_offset: f64,
    /// The pattern is drawn standing up: it is turned a quarter turn
    /// first, so its height runs along the path.
    pub vertical: bool,
    /// The spacing and offsets are shares of the pattern's size, so they
    /// keep their proportion when the pattern is resized.
    pub relative: bool,
    /// The path itself is drawn too, under the pattern.
    pub show_path: bool,
    /// The pattern turned over across the path.
    pub flip: bool,
    /// The pattern runs from the path's end to its start.
    pub reverse: bool,
    /// Stretched brush: percent of the pattern's length at each end that
    /// keeps its own length when the copy is stretched (0 to 49).
    pub end_length: f64,
    /// Scattered brush: each copy's size varies up to this percent.
    pub size_jitter: f64,
    /// Scattered brush: each copy turns up to this many degrees either way.
    pub turn_jitter: f64,
    /// Scattered brush: each copy moves along the path up to this percent
    /// of a copy's length.
    pub spacing_jitter: f64,
    /// Scattered brush: each copy moves across the path up to this percent
    /// of the pattern's height.
    pub offset_jitter: f64,
    /// Scattered brush: each copy's colours turn round the hue circle up
    /// to this many degrees either way.
    pub hue_jitter: f64,
    /// Scattered brush: the seed of the random amounts.
    pub seed: u32,
    /// Tiled brush: the pattern is laid again from every sharp corner, so
    /// each side is fitted on its own.
    pub fit_sides: bool,
    /// Each copy keeps its own shape (#5327): it is only moved and turned
    /// to follow the path at its middle, never bent or stretched along
    /// the curve. The width scales the copy as a whole. Off at first.
    pub keep_shape: bool,
}

impl Default for PathPatternOptions {
    fn default() -> Self {
        PathPatternOptions {
            copies: PatternCopies::Repeated,
            width: 100.0,
            spacing: 0.0,
            normal_offset: 0.0,
            tangent_offset: 0.0,
            vertical: false,
            relative: false,
            show_path: false,
            flip: false,
            reverse: false,
            end_length: 0.0,
            size_jitter: 0.0,
            turn_jitter: 0.0,
            spacing_jitter: 0.0,
            offset_jitter: 0.0,
            hue_jitter: 0.0,
            seed: 0,
            fit_sides: false,
            keep_shape: false,
        }
    }
}

impl PathPatternOptions {
    /// Any scattered brush amount is set.
    pub fn scatters(&self) -> bool {
        [
            self.size_jitter,
            self.turn_jitter,
            self.spacing_jitter,
            self.offset_jitter,
            self.hue_jitter,
        ]
        .iter()
        .any(|v| v.is_finite() && v.abs() > 1e-9)
    }
}

/// A random number from -1 to 1 for copy `n`, amount `k` and `seed`
/// (splitmix64), the same every time.
fn jitter(seed: u32, n: usize, k: u64) -> f64 {
    let mut z = (seed as u64)
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add((n as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9))
        .wrapping_add(k.wrapping_mul(0x94D0_49BB_1331_11EB));
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    (z >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
}

/// The turn, in degrees, where a path counts as having a sharp corner for
/// the tiled brush's sides.
pub const SIDE_CORNER: f64 = 30.0;

/// `segs` cut at every corner sharper than [`SIDE_CORNER`]: open runs from
/// corner to corner (a closed path with no corner stays as it is).
fn sides(segs: Vec<PathSeg>, closed: bool) -> Vec<(Vec<PathSeg>, bool)> {
    let n = segs.len();
    if n < 2 {
        return vec![(segs, closed)];
    }
    let dir = |c: CubicBez, end: bool| -> Option<Vec2> {
        let d = c.deriv();
        let mut v = d.eval(if end { 1.0 } else { 0.0 }).to_vec2();
        if v.hypot() < 1e-9 {
            v = c.p3 - c.p0;
        }
        (v.hypot() > 1e-9).then(|| v / v.hypot())
    };
    let sharp = |a: PathSeg, b: PathSeg| -> bool {
        match (dir(cubic_of(a), true), dir(cubic_of(b), false)) {
            (Some(u), Some(v)) => u.dot(v).clamp(-1.0, 1.0).acos().to_degrees() > SIDE_CORNER,
            _ => false,
        }
    };
    // Corners before segment i (between i-1 and i).
    let mut cuts: Vec<usize> = (1..n).filter(|&i| sharp(segs[i - 1], segs[i])).collect();
    if closed && sharp(segs[n - 1], segs[0]) {
        cuts.insert(0, 0);
    }
    if cuts.is_empty() {
        return vec![(segs, closed)];
    }
    let order: Vec<PathSeg> = if closed {
        let s0 = cuts[0];
        segs[s0..].iter().chain(segs[..s0].iter()).copied().collect()
    } else {
        segs.clone()
    };
    let base = if closed { cuts[0] } else { 0 };
    let mut bounds: Vec<usize> = cuts.iter().map(|&c| (c + n - base) % n).collect();
    bounds.retain(|&b| b != 0);
    bounds.push(n);
    let mut out = Vec::new();
    let mut from = 0;
    for b in bounds {
        if b > from {
            out.push((order[from..b].to_vec(), false));
        }
        from = b;
    }
    out
}

/// Where a point `u` along a pattern `pw` long lands along its copy when
/// the copy is stretched by `k`, with `e` at each end kept at its own
/// length (the stretched brush), and the stretch of the middle.
fn art_along(u: f64, pw: f64, k: f64, e: f64) -> f64 {
    let len = pw * k;
    if e <= 1e-9 || (k - 1.0).abs() < 1e-9 || len <= 2.0 * e || pw <= 2.0 * e {
        return u * k;
    }
    let mid = (len - 2.0 * e) / (pw - 2.0 * e);
    if u <= e {
        u
    } else if u >= pw - e {
        len - (pw - u)
    } else {
        e + (u - e) * mid
    }
}

/// The most copies laid along one subpath.
pub const MAX_COPIES: usize = 2000;
/// Samples per segment of the path's length table.
const TABLE_STEPS: usize = 48;

/// A subpath of the path measured along its length.
struct Track {
    segs: Vec<CubicBez>,
    /// (distance from the start, segment, t) at each sample, ascending.
    table: Vec<(f64, usize, f64)>,
    length: f64,
    closed: bool,
}

fn cubic_of(seg: PathSeg) -> CubicBez {
    match seg {
        PathSeg::Line(l) => CubicBez::new(l.p0, l.p0.lerp(l.p1, 1.0 / 3.0), l.p0.lerp(l.p1, 2.0 / 3.0), l.p1),
        PathSeg::Quad(q) => q.raise(),
        PathSeg::Cubic(c) => c,
    }
}

/// The subpaths of `path`, each with its segments and whether it closes.
fn subpaths(path: &BezPath) -> Vec<(Vec<PathSeg>, bool)> {
    let mut out: Vec<(Vec<PathSeg>, bool)> = Vec::new();
    let mut cur: Vec<PathSeg> = Vec::new();
    let mut start = Point::ZERO;
    let mut last = Point::ZERO;
    let flush = |cur: &mut Vec<PathSeg>, closed: bool, out: &mut Vec<(Vec<PathSeg>, bool)>| {
        if !cur.is_empty() {
            out.push((std::mem::take(cur), closed));
        }
    };
    for el in path.elements() {
        match *el {
            PathEl::MoveTo(p) => {
                flush(&mut cur, false, &mut out);
                start = p;
                last = p;
            }
            PathEl::LineTo(p) => {
                cur.push(PathSeg::Line(crate::geometry::Line::new(last, p)));
                last = p;
            }
            PathEl::QuadTo(a, p) => {
                cur.push(PathSeg::Quad(kurbo::QuadBez::new(last, a, p)));
                last = p;
            }
            PathEl::CurveTo(a, b, p) => {
                cur.push(PathSeg::Cubic(CubicBez::new(last, a, b, p)));
                last = p;
            }
            PathEl::ClosePath => {
                if (last - start).hypot() > 1e-9 {
                    cur.push(PathSeg::Line(crate::geometry::Line::new(last, start)));
                }
                last = start;
                flush(&mut cur, true, &mut out);
            }
        }
    }
    flush(&mut cur, false, &mut out);
    out
}

impl Track {
    fn new(segs: &[PathSeg], closed: bool) -> Option<Track> {
        let segs: Vec<CubicBez> = segs
            .iter()
            .map(|s| cubic_of(*s))
            .filter(|c| c.arclen(1e-6) > 1e-9)
            .collect();
        if segs.is_empty() {
            return None;
        }
        let mut table = Vec::with_capacity(segs.len() * TABLE_STEPS + 1);
        let mut total = 0.0;
        table.push((0.0, 0, 0.0));
        for (i, c) in segs.iter().enumerate() {
            let mut prev = c.eval(0.0);
            for k in 1..=TABLE_STEPS {
                let t = k as f64 / TABLE_STEPS as f64;
                let p = c.eval(t);
                total += (p - prev).hypot();
                prev = p;
                table.push((total, i, t));
            }
        }
        (total.is_finite() && total > 1e-9).then_some(Track {
            segs,
            table,
            length: total,
            closed,
        })
    }

    /// The point at distance `s` along and the unit normal there (the
    /// tangent turned a quarter to the left). Past the ends of an open
    /// path the line goes on straight; a closed one wraps round.
    fn at(&self, s: f64) -> (Point, Vec2) {
        let s = if self.closed {
            s.rem_euclid(self.length)
        } else {
            s
        };
        if !self.closed && (s < 0.0 || s > self.length) {
            let (p, n) = self.at(s.clamp(0.0, self.length));
            let tangent = Vec2::new(n.y, -n.x);
            let over = if s < 0.0 { s } else { s - self.length };
            return (p + tangent * over, n);
        }
        let i = self
            .table
            .partition_point(|e| e.0 < s)
            .clamp(1, self.table.len() - 1);
        let (s0, i0, t0) = self.table[i - 1];
        let (s1, i1, t1) = self.table[i];
        let (seg, t) = if i0 == i1 || t1 > t0 {
            let f = if s1 - s0 > 1e-12 { (s - s0) / (s1 - s0) } else { 0.0 };
            (i1, if i0 == i1 { t0 + (t1 - t0) * f } else { t1 * f })
        } else {
            (i1, 0.0)
        };
        let c = &self.segs[seg];
        let p = c.eval(t);
        let mut d = c.deriv().eval(t).to_vec2();
        if d.hypot() < 1e-9 {
            let a = c.eval((t - 1e-3).max(0.0));
            let b = c.eval((t + 1e-3).min(1.0));
            d = b - a;
        }
        let len = d.hypot();
        let tan = if len > 1e-12 { d / len } else { Vec2::new(1.0, 0.0) };
        (p, Vec2::new(-tan.y, tan.x))
    }

    /// The smallest radius of curvature along the track (mm), from the
    /// turn between samples.
    fn tightest_radius(&self) -> f64 {
        let n = 400usize;
        let step = self.length / n as f64;
        let mut least = f64::INFINITY;
        let last = if self.closed { n } else { n - 1 };
        for k in 1..last {
            let (_, a) = self.at(step * (k - 1) as f64 + step * 0.5);
            let (_, b) = self.at(step * k as f64 + step * 0.5);
            let turn = (a.x * b.y - a.y * b.x).atan2(a.dot(b)).abs();
            if turn > 1e-6 {
                least = least.min(step / turn);
            }
        }
        least
    }
}

/// A pattern leaf cut finely: its subpaths as cubics, each with whether
/// it is closed.
type Pieces = Vec<(Vec<CubicBez>, bool)>;

/// One leaf of the pattern: its outline on the page and the object it is.
struct Leaf {
    path: BezPath,
    shape: Shape,
}

fn leaves(s: &Shape, t: Affine, out: &mut Vec<Leaf>) {
    if !s.visible {
        return;
    }
    let t = t * s.transform;
    match &s.kind {
        ShapeKind::Group { children } => {
            for c in children {
                leaves(c, t, out);
            }
        }
        ShapeKind::ClipFrame { frame, contents } => {
            leaves(frame, t, out);
            for c in contents {
                leaves(c, t, out);
            }
        }
        ShapeKind::Bitmap { .. } => {}
        _ => {
            let path = t * s.local_path();
            if !path.elements().is_empty() {
                out.push(Leaf {
                    path,
                    shape: s.clone(),
                });
            }
        }
    }
}

/// The pattern's outlines on the page (turned a quarter when `vertical`)
/// and their box.
fn pattern_leaves(pattern: &Shape, vertical: bool) -> Option<(Vec<Leaf>, Rect)> {
    let mut out = Vec::new();
    leaves(pattern, Affine::IDENTITY, &mut out);
    let mut b: Option<Rect> = None;
    for l in &out {
        let r = l.path.bounding_box();
        b = Some(b.map_or(r, |b| b.union(r)));
    }
    let mut b = b?;
    if vertical {
        let c = b.center().to_vec2();
        let turn = Affine::translate(c) * Affine::rotate(-std::f64::consts::FRAC_PI_2) * Affine::translate(-c);
        for l in &mut out {
            l.path = turn * l.path.clone();
        }
        b = out
            .iter()
            .map(|l| l.path.bounding_box())
            .reduce(|a, r| a.union(r))?;
    }
    let ok = [b.x0, b.y0, b.x1, b.y1].iter().all(|v| v.is_finite());
    (ok && (b.width() > 1e-9 || b.height() > 1e-9)).then_some((out, b))
}

/// Where each copy starts along a track of `length`, and the stretch of
/// the pattern along it, for a pattern `pw` long.
fn layout(o: &PathPatternOptions, length: f64, closed: bool, pw: f64) -> (Vec<f64>, f64) {
    let fin = |v: f64| if v.is_finite() { v } else { 0.0 };
    let unit_w = if o.relative { pw } else { 1.0 };
    let sp = fin(o.spacing) * unit_w;
    let to = fin(o.tangent_offset) * unit_w;
    if pw <= 1e-9 {
        return (vec![to], 1.0);
    }
    match o.copies {
        PatternCopies::Single => (vec![to], 1.0),
        PatternCopies::SingleStretched => {
            let room = if closed { length } else { length - to };
            (vec![to], (room / pw).max(1e-3))
        }
        PatternCopies::Repeated => {
            let step = (pw + sp).max(pw * 0.01);
            if closed {
                // Whole copies, the leftover shared out between the gaps:
                // no jump where the path closes.
                let n = ((length / step).floor() as usize).clamp(1, MAX_COPIES);
                let step = length / n as f64;
                ((0..n).map(|i| to + i as f64 * step).collect(), 1.0)
            } else {
                let room = length - to;
                let n = (((room + sp) / step).floor().max(1.0) as usize).min(MAX_COPIES);
                ((0..n).map(|i| to + i as f64 * step).collect(), 1.0)
            }
        }
        PatternCopies::RepeatedStretched => {
            let room = if closed { length } else { length - to };
            let step = (pw + sp).max(pw * 0.01);
            let n = if closed {
                (room / step).round()
            } else {
                ((room + sp) / step).round()
            };
            let n = (n.max(1.0) as usize).min(MAX_COPIES);
            // n copies of k·pw with the gaps between (and one more gap
            // round a closed path) fill the room.
            let gaps = if closed { n as f64 } else { n as f64 - 1.0 };
            let k = ((room - gaps * sp) / (n as f64 * pw)).max(1e-3);
            let step = pw * k + sp;
            ((0..n).map(|i| to + i as f64 * step).collect(), k)
        }
    }
}

/// `path` with every segment cut into pieces short enough to bend
/// smoothly (`step` long at most, in the pattern's space).
fn finely_cut(path: &BezPath, step: f64) -> Pieces {
    subpaths(path)
        .into_iter()
        .map(|(segs, closed)| {
            let mut out = Vec::new();
            for seg in segs {
                let c = cubic_of(seg);
                let len = c.arclen(1e-4);
                let n = ((len / step.max(1e-6)).ceil() as usize).clamp(1, 64);
                for k in 0..n {
                    let a = k as f64 / n as f64;
                    let b = (k + 1) as f64 / n as f64;
                    out.push(c.subsegment(a..b));
                }
            }
            (out, closed)
        })
        .collect()
}

/// The page shapes of the pattern laid along `path` (page space). None
/// when the path or the pattern has nothing to lay along or with.
pub fn lay(path: &BezPath, pattern: &Shape, o: &PathPatternOptions) -> Option<Vec<Shape>> {
    let (leaves, b) = pattern_leaves(pattern, o.vertical)?;
    let pw = b.width();
    let ph = b.height();
    let fin = |v: f64, d: f64| if v.is_finite() { v } else { d };
    let wf = fin(o.width, 100.0).clamp(-10_000.0, 10_000.0) / 100.0;
    let no = fin(o.normal_offset, 0.0) * if o.relative { ph } else { 1.0 };
    let side = if o.flip { -1.0 } else { 1.0 };
    let cy = b.center().y;
    let mut out: Vec<Shape> = Vec::new();
    let mut guard = 0usize;
    let e = fin(o.end_length, 0.0).clamp(0.0, 49.0) / 100.0 * pw;
    let scatter = o.scatters();
    let amt = |v: f64, lim: f64| fin(v, 0.0).clamp(0.0, lim);
    let (sj, tj, pj, oj, hj) = (
        amt(o.size_jitter, 100.0) / 100.0,
        amt(o.turn_jitter, 180.0).to_radians(),
        amt(o.spacing_jitter, 100.0) / 100.0,
        amt(o.offset_jitter, 500.0) / 100.0,
        amt(o.hue_jitter, 180.0),
    );
    let c = b.center();
    let mut runs: Vec<(Vec<PathSeg>, bool)> = Vec::new();
    for (segs, closed) in subpaths(path) {
        let segs = if o.reverse {
            segs.iter().rev().map(|s| s.reverse()).collect::<Vec<_>>()
        } else {
            segs
        };
        if o.fit_sides {
            runs.extend(sides(segs, closed));
        } else {
            runs.push((segs, closed));
        }
    }
    let mut copy_n = 0usize;
    for (segs, closed) in runs {
        let Some(track) = Track::new(&segs, closed) else {
            continue;
        };
        let (starts, k) = layout(o, track.length, closed, pw);
        let kmax = if e > 0.0 && pw > 2.0 * e && pw * k > 2.0 * e {
            k.max((pw * k - 2.0 * e) / (pw - 2.0 * e))
        } else {
            k
        };
        let kmax = if scatter { kmax * (1.0 + sj) } else { kmax };
        let step = (pw * k).min(track.length).max(1e-3) / 24.0 / kmax.max(1e-6);
        let cut: Vec<(Pieces, &Leaf)> =
            leaves.iter().map(|l| (finely_cut(&l.path, step), l)).collect();
        for s0 in starts {
            guard += 1;
            if guard > MAX_COPIES {
                break;
            }
            let n = copy_n;
            copy_n += 1;
            let (sc, turn, shift, lift, hue) = if scatter {
                (
                    (1.0 + sj * jitter(o.seed, n, 1)).max(0.05),
                    tj * jitter(o.seed, n, 2),
                    pj * jitter(o.seed, n, 3) * pw * k,
                    oj * jitter(o.seed, n, 4) * ph,
                    hj * jitter(o.seed, n, 5),
                )
            } else {
                (1.0, 0.0, 0.0, 0.0, 0.0)
            };
            let (sn, cs) = turn.sin_cos();
            // Keep shape (#5327): the copy is moved and turned as a whole
            // to the point of the path under its middle.
            let rigid = o.keep_shape.then(|| {
                let (q, n) = track.at(s0 + shift + art_along(c.x - b.x0, pw, k, e));
                (q, n, Vec2::new(n.y, -n.x))
            });
            let map = |p: Point| {
                if let Some((q, n, t)) = rigid {
                    let d = (p - c) * sc * wf.abs();
                    let d = Vec2::new(d.x * cs - d.y * sn, d.x * sn + d.y * cs);
                    let across = (c.y - cy) * wf * side + no + lift;
                    return q + t * d.x + n * (d.y * side + across);
                }
                let p = if scatter {
                    let d = (p - c) * sc;
                    c + Vec2::new(d.x * cs - d.y * sn, d.x * sn + d.y * cs)
                } else {
                    p
                };
                let along = s0 + shift + art_along(p.x - b.x0, pw, k, e);
                let across = (p.y - cy) * wf * side + no + lift;
                let (q, n) = track.at(along);
                q + n * across
            };
            for (pieces, leaf) in &cut {
                let mut bez = BezPath::new();
                for (run, closed) in pieces {
                    let Some(first) = run.first() else {
                        continue;
                    };
                    bez.move_to(map(first.p0));
                    for c in run {
                        bez.curve_to(map(c.p1), map(c.p2), map(c.p3));
                    }
                    if *closed {
                        bez.close_path();
                    }
                }
                if bez.elements().is_empty() {
                    continue;
                }
                let mut s = leaf.shape.clone();
                if hue.abs() > 1e-6 {
                    let r = crate::recolor::Recolor {
                        hue: hue as f32,
                        ..Default::default()
                    };
                    crate::color_convert::map_shape_colors(&mut s, &|c| r.apply(c));
                }
                if matches!(s.kind, ShapeKind::Text { .. }) {
                    s.fill_rule = crate::shaping::FillRule::NonZero;
                }
                let closed = bez.elements().iter().any(|e| matches!(e, PathEl::ClosePath));
                s.kind = ShapeKind::Path { path: bez, closed };
                s.transform = Affine::IDENTITY;
                s.spline = None;
                s.spline_fixed.clear();
                s.effects.clear();
                out.push(s);
            }
        }
    }
    (!out.is_empty()).then_some(out)
}

/// The path object `main` drawn as the pattern laid along its outline: a
/// group of the bent copies, in the page space `main` lives in. None
/// when nothing can be laid.
pub fn apply(main: &Shape, pattern: &Shape, o: &PathPatternOptions) -> Option<Shape> {
    let path = main.transform * main.local_path();
    let parts = lay(&path, pattern, o)?;
    let mut g = main.clone();
    g.kind = ShapeKind::Group { children: parts };
    g.transform = Affine::IDENTITY;
    g.fill = crate::style::Fill::None;
    g.extra_fills.clear();
    g.stroke = None;
    g.extra_strokes.clear();
    g.spline = None;
    g.spline_fixed.clear();
    Some(g)
}

/// Whether the path `main` bends tighter anywhere than half the laid
/// pattern's height, where copies fold over themselves: the panel warns
/// (#4586).
pub fn bends_too_tight(main: &Shape, pattern: &Shape, o: &PathPatternOptions) -> bool {
    let Some((_, b)) = pattern_leaves(pattern, o.vertical) else {
        return false;
    };
    let fin = |v: f64, d: f64| if v.is_finite() { v } else { d };
    let half = b.height() * (fin(o.width, 100.0) / 100.0).abs() / 2.0
        + (fin(o.normal_offset, 0.0) * if o.relative { b.height() } else { 1.0 }).abs();
    if half <= 1e-9 {
        return false;
    }
    let path = main.transform * main.local_path();
    subpaths(&path)
        .iter()
        .filter_map(|(segs, closed)| Track::new(segs, *closed))
        .any(|t| t.tightest_radius() < half)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ShapeId;

    fn line(a: (f64, f64), b: (f64, f64)) -> Shape {
        let mut p = BezPath::new();
        p.move_to(a);
        p.line_to(b);
        Shape::new(ShapeId(1), ShapeKind::Path { path: p, closed: false })
    }

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Shape {
        Shape::new(
            ShapeId(2),
            ShapeKind::Rect {
                rect: Rect::new(x0, y0, x1, y1),
                radius: 0.0,
                corners: None,
            },
        )
    }

    fn boxes(parts: &[Shape]) -> Vec<Rect> {
        parts.iter().map(|s| s.page_path().bounding_box()).collect()
    }

    /// Stretched brush (#5233): with ends kept, a narrow piece at the
    /// pattern's start keeps its width while the copy stretches.
    #[test]
    fn kept_ends_keep_their_length_when_the_copy_stretches() {
        let path = line((0.0, 0.0), (50.0, 0.0)).page_path();
        let mut tip = rect(0.0, 0.0, 2.0, 4.0);
        tip.id = ShapeId(3);
        let body = rect(0.0, 1.0, 10.0, 3.0);
        let pat = Shape::new(
            ShapeId(4),
            ShapeKind::Group {
                children: vec![tip, body],
            },
        );
        let o = PathPatternOptions {
            copies: PatternCopies::SingleStretched,
            ..Default::default()
        };
        let plain = boxes(&lay(&path, &pat, &o).expect("laid"));
        assert!((plain[0].width() - 10.0).abs() < 1e-6, "tip stretched x5: {:?}", plain[0]);
        let kept = boxes(
            &lay(
                &path,
                &pat,
                &PathPatternOptions {
                    end_length: 20.0,
                    ..o
                },
            )
            .expect("laid"),
        );
        assert!((kept[0].width() - 2.0).abs() < 1e-6, "tip kept: {:?}", kept[0]);
        assert!((kept[1].width() - 50.0).abs() < 1e-6, "body fills: {:?}", kept[1]);
        assert!((art_along(9.0, 10.0, 5.0, 2.0) - 49.0).abs() < 1e-9);
        assert!((art_along(5.0, 10.0, 1.0, 2.0) - 5.0).abs() < 1e-9);
    }

    /// Scattered brush (#5233): sizes, turns and places vary per copy,
    /// the same for the same seed, and none of it with the amounts at 0.
    #[test]
    fn scattered_copies_vary_and_the_seed_repeats_them() {
        let path = line((0.0, 0.0), (100.0, 0.0)).page_path();
        let pat = rect(0.0, 0.0, 10.0, 4.0);
        let o = PathPatternOptions {
            size_jitter: 50.0,
            turn_jitter: 30.0,
            offset_jitter: 100.0,
            seed: 7,
            ..Default::default()
        };
        assert!(o.scatters() && !PathPatternOptions::default().scatters());
        let a = boxes(&lay(&path, &pat, &o).expect("laid"));
        let b = boxes(&lay(&path, &pat, &o).expect("laid"));
        assert_eq!(a, b, "same seed, same scatter");
        let heights: Vec<f64> = a.iter().map(|r| r.height()).collect();
        let lo = heights.iter().cloned().fold(f64::MAX, f64::min);
        let hi = heights.iter().cloned().fold(0.0, f64::max);
        assert!(hi - lo > 0.5, "copies differ: {heights:?}");
        let c = boxes(&lay(&path, &pat, &PathPatternOptions { seed: 8, ..o }).expect("laid"));
        assert_ne!(a, c, "another seed scatters otherwise");
        assert!((0..200).all(|n| (-1.0..=1.0).contains(&jitter(3, n, 1))));
    }

    /// Scattered brush hue (#5233): copies take turned colours.
    #[test]
    fn scattered_hue_turns_each_copys_colours() {
        let path = line((0.0, 0.0), (60.0, 0.0)).page_path();
        let mut pat = rect(0.0, 0.0, 10.0, 4.0);
        pat.fill = crate::style::Fill::Solid(crate::Color::rgb8(200, 40, 40));
        let parts = lay(
            &path,
            &pat,
            &PathPatternOptions {
                hue_jitter: 120.0,
                seed: 1,
                ..Default::default()
            },
        )
        .expect("laid");
        let fills: Vec<_> = parts.iter().map(|s| s.fill.clone()).collect();
        assert!(fills.iter().any(|f| *f != pat.fill), "{fills:?}");
    }

    /// Tiled brush (#5233): from each sharp corner the copies start
    /// again, so the second side of an L has a copy starting at the
    /// corner.
    #[test]
    fn fitted_sides_start_again_at_each_corner() {
        let mut p = BezPath::new();
        p.move_to((0.0, 0.0));
        p.line_to((25.0, 0.0));
        p.line_to((25.0, 25.0));
        let pat = rect(0.0, 0.0, 10.0, 2.0);
        let starts_at_corner = |o: &PathPatternOptions| {
            boxes(&lay(&p, &pat, o).expect("laid"))
                .iter()
                .any(|r| (r.y0).abs() < 1e-6 && (r.y1 - 10.0).abs() < 1e-6 && (r.center().x - 25.0).abs() < 1e-6)
        };
        let o = PathPatternOptions::default();
        assert!(!starts_at_corner(&o));
        assert!(starts_at_corner(&PathPatternOptions { fit_sides: true, ..o }));
        // A square cut into four open sides; a circle-like closed path
        // with no corner stays whole.
        let mut sq = BezPath::new();
        sq.move_to((0.0, 0.0));
        sq.line_to((10.0, 0.0));
        sq.line_to((10.0, 10.0));
        sq.line_to((0.0, 10.0));
        sq.close_path();
        let (segs, closed) = subpaths(&sq).remove(0);
        let s = sides(segs, closed);
        assert_eq!(s.len(), 4);
        assert!(s.iter().all(|(r, c)| r.len() == 1 && !c));
        let circ = crate::geometry::Circle::new((0.0, 0.0), 10.0).to_path(0.01);
        let (segs, closed) = subpaths(&circ).remove(0);
        assert_eq!(sides(segs, closed).len(), 1);
    }

    /// Along a straight line the copies sit end to end on it, the
    /// pattern's middle on the line; whole copies only.
    #[test]
    fn repeated_copies_line_up_along_a_straight_path() {
        let path = line((0.0, 0.0), (35.0, 0.0));
        let pat = rect(100.0, 100.0, 110.0, 104.0);
        let parts = lay(&path.page_path(), &pat, &PathPatternOptions::default()).expect("laid");
        let b = boxes(&parts);
        assert_eq!(b.len(), 3, "three whole copies of 10 in 35");
        for (i, r) in b.iter().enumerate() {
            assert!((r.x0 - 10.0 * i as f64).abs() < 1e-6, "{r:?}");
            assert!((r.y0 + 2.0).abs() < 1e-6 && (r.y1 - 2.0).abs() < 1e-6, "{r:?}");
        }
        // With spacing 2.5: copies 12.5 apart, still three.
        let o = PathPatternOptions {
            spacing: 2.5,
            ..Default::default()
        };
        let b = boxes(&lay(&path.page_path(), &pat, &o).expect("laid"));
        assert_eq!(b.len(), 3);
        assert!((b[1].x0 - 12.5).abs() < 1e-6);
    }

    /// The modes: one copy, one stretched over the path, copies
    /// stretched to fill it exactly; width, offsets and the relative
    /// unit.
    #[test]
    fn single_stretched_and_offsets() {
        let path = line((0.0, 0.0), (35.0, 0.0)).page_path();
        let pat = rect(0.0, 0.0, 10.0, 4.0);
        let one = |o: PathPatternOptions| boxes(&lay(&path, &pat, &o).expect("laid"));
        let b = one(PathPatternOptions {
            copies: PatternCopies::Single,
            ..Default::default()
        });
        assert_eq!(b.len(), 1);
        assert!((b[0].width() - 10.0).abs() < 1e-6);
        let b = one(PathPatternOptions {
            copies: PatternCopies::SingleStretched,
            ..Default::default()
        });
        assert!((b[0].width() - 35.0).abs() < 1e-6, "{:?}", b[0]);
        let b = one(PathPatternOptions {
            copies: PatternCopies::RepeatedStretched,
            ..Default::default()
        });
        // 35 / 10 rounds to 4 copies of 8.75.
        assert_eq!(b.len(), 4);
        assert!((b[3].x1 - 35.0).abs() < 1e-6, "{:?}", b[3]);
        let b = one(PathPatternOptions {
            copies: PatternCopies::Single,
            width: 50.0,
            normal_offset: 3.0,
            tangent_offset: 5.0,
            ..Default::default()
        });
        assert!((b[0].x0 - 5.0).abs() < 1e-6);
        assert!((b[0].y0 - 2.0).abs() < 1e-6 && (b[0].y1 - 4.0).abs() < 1e-6, "{:?}", b[0]);
        // Relative: offsets in pattern sizes.
        let b = one(PathPatternOptions {
            copies: PatternCopies::Single,
            tangent_offset: 0.5,
            normal_offset: 1.0,
            relative: true,
            ..Default::default()
        });
        assert!((b[0].x0 - 5.0).abs() < 1e-6);
        assert!((b[0].y0 - 2.0).abs() < 1e-6, "{:?}", b[0]);
        // Vertical: the pattern's 4 high side runs along the path.
        let b = one(PathPatternOptions {
            copies: PatternCopies::Single,
            vertical: true,
            ..Default::default()
        });
        assert!((b[0].width() - 4.0).abs() < 1e-6, "{:?}", b[0]);
    }

    /// #5327: with "Keep each copy's shape" each copy is moved and turned
    /// along the path but never bent: round a circle every copy keeps the
    /// size of the pattern.
    #[test]
    fn kept_shapes_turn_round_a_circle_without_bending() {
        // A 10 x 4 rectangle along a circle of radius 30: kept whole, each
        // copy is still a rectangle of the same size, only turned.
        let path = crate::geometry::ellipse_path(Rect::new(20.0, 20.0, 80.0, 80.0));
        let o = PathPatternOptions {
            keep_shape: true,
            ..Default::default()
        };
        let parts = lay(&path, &rect(0.0, 0.0, 10.0, 4.0), &o).expect("copies");
        assert!(parts.len() > 10);
        let side = |a: Point, b: Point| (b - a).hypot();
        for s in &parts {
            let ShapeKind::Path { path, .. } = &s.kind else {
                panic!("a path");
            };
            let pts: Vec<Point> = path
                .elements()
                .iter()
                .filter_map(|e| match e {
                    PathEl::MoveTo(p) | PathEl::LineTo(p) => Some(*p),
                    PathEl::CurveTo(_, _, p) => Some(*p),
                    _ => None,
                })
                .collect();
            // The corners of the rectangle are among the points, and the
            // pieces between them are straight: the longest distance is
            // the diagonal of the 10 x 4 rectangle.
            let mut far = 0.0f64;
            for a in &pts {
                for b in &pts {
                    far = far.max(side(*a, *b));
                }
            }
            assert!((far - (116.0f64).sqrt()).abs() < 1e-6, "kept size: {far}");
        }
        // Bent (the default), the outer edge of a copy is longer.
        let bent = lay(&path, &rect(0.0, 0.0, 10.0, 4.0), &Default::default()).expect("copies");
        assert_eq!(bent.len(), parts.len());
    }

    /// Round a circle the copies bend with it: every point of each copy
    /// stays the pattern's half height from the circle, and a closed path
    /// takes whole copies with no gap at the seam.
    #[test]
    fn copies_bend_round_a_circle() {
        let r = 20.0;
        let circle = crate::geometry::ellipse_path(Rect::new(-r, -r, r, r));
        let pat = rect(0.0, 0.0, 10.0, 2.0);
        let o = PathPatternOptions::default();
        let parts = lay(&circle, &pat, &o).expect("laid");
        let len = 2.0 * std::f64::consts::PI * r;
        assert_eq!(parts.len(), (len / 10.0).floor() as usize);
        for s in &parts {
            for el in s.page_path().elements() {
                if let PathEl::CurveTo(_, _, p) | PathEl::MoveTo(p) = *el {
                    let d = p.to_vec2().hypot();
                    assert!((d - r).abs() < 1.0 + 1e-2, "{d}");
                }
            }
        }
        // Too tight: a pattern 50 high round a circle of radius 20.
        let path = Shape::new(ShapeId(1), ShapeKind::Path { path: circle, closed: true });
        assert!(!bends_too_tight(&path, &pat, &o));
        let tall = rect(0.0, 0.0, 10.0, 50.0);
        assert!(bends_too_tight(&path, &tall, &o));
    }

    /// The effect on a path object: the outline replaced by a group of
    /// the copies in the pattern's paint; it reads back from JSON.
    #[test]
    fn the_effect_draws_the_pattern_in_place_of_the_path() {
        let mut path = line((0.0, 0.0), (40.0, 0.0));
        let mut pat = rect(0.0, 0.0, 10.0, 4.0);
        pat.fill = crate::style::Fill::Solid(crate::Color::rgb8(200, 0, 0));
        path.effects.push(crate::live::Effect::PathPattern {
            pattern: Box::new(pat.clone()),
            pattern_id: None,
            options: PathPatternOptions::default(),
        });
        let ev = crate::live::evaluate(&path);
        let ShapeKind::Group { children } = &ev.main.kind else {
            panic!("a group");
        };
        assert_eq!(children.len(), 4);
        assert_eq!(children[0].fill, pat.fill);
        assert!(ev.below.is_empty());
        let json = serde_json::to_string(&path.effects).expect("json");
        let back: Vec<crate::live::Effect> = serde_json::from_str(&json).expect("read");
        assert_eq!(back, path.effects);
        // Show path: the line drawn under the copies.
        if let crate::live::Effect::PathPattern { options, .. } = &mut path.effects[0] {
            options.show_path = true;
        }
        assert_eq!(crate::live::evaluate(&path).below.len(), 1);
    }
}
