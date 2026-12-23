//! Even curves for a traced border: its points placed where the
//! picture's edge runs inside the pixels, and each stretch between two
//! corners drawn with the fewest straight lines and curves that stay
//! within the tolerance, joined smoothly. See
//! docs/behavior/bitmap-tracing.md, "Even curves".
//!
//! A border walked along the pixels is a staircase. Smoothing it a
//! little and fitting curves to within less than a pixel of it follows
//! the steps: a long curve of a large picture comes out as dozens of
//! short ones that ripple. Here the steps are taken out first, by the
//! picture itself (an anti-aliased edge says where it runs to a small
//! fraction of a pixel), and the curves are then chosen all together
//! for a stretch: the fewest that fit, not the first that do.

use image::RgbaImage;
use tracedraw_core::geometry::{BezPath, CubicBez, ParamCurve, ParamCurveDeriv, Point, Vec2};

/// The picture as it is seen: its colours weighed by how opaque they
/// are, and the opacity, so the edge of a shape on nothing is an edge
/// like any other.
pub(crate) struct Seen {
    px: Vec<[u8; 4]>,
    w: usize,
    h: usize,
}

impl Seen {
    pub(crate) fn of(img: &RgbaImage) -> Seen {
        let px = img
            .pixels()
            .map(|p| {
                let a = p[3] as u32;
                let m = |v: u8| ((v as u32 * a + 127) / 255) as u8;
                [m(p[0]), m(p[1]), m(p[2]), p[3]]
            })
            .collect();
        Seen {
            px,
            w: img.width() as usize,
            h: img.height() as usize,
        }
    }

    /// The picture at a place (pixels; a pixel's middle lies half a
    /// pixel in), laid evenly between the four pixels round it.
    fn at(&self, p: Point) -> [f32; 4] {
        let (x, y) = (
            (p.x - 0.5).clamp(0.0, (self.w - 1) as f64),
            (p.y - 0.5).clamp(0.0, (self.h - 1) as f64),
        );
        let (x0, y0) = (x.floor() as usize, y.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
        let (tx, ty) = ((x - x0 as f64) as f32, (y - y0 as f64) as f32);
        let c = |x: usize, y: usize| self.px[y * self.w + x];
        std::array::from_fn(|k| {
            let top = c(x0, y0)[k] as f32 * (1.0 - tx) + c(x1, y0)[k] as f32 * tx;
            let bottom = c(x0, y1)[k] as f32 * (1.0 - tx) + c(x1, y1)[k] as f32 * tx;
            top * (1.0 - ty) + bottom * ty
        })
    }
}

/// How far (pixels) either side of the border the picture is looked at,
/// in steps of [`LOOK_STEP`].
const LOOK_REACH: f64 = 2.0;
const LOOK_STEP: f64 = 0.25;
/// The least the picture changes across a border (colour distance over
/// two pixels) for its edge to be placed by it.
const LOOK_CONTRAST: f32 = 30.0;
/// How much of that change the two sides found must be apart, and how
/// little a change along the look counts as none.
const LOOK_STEP_SHARE: f32 = 0.5;
const LOOK_FLAT: f32 = 0.02;
/// How much of the change across a border the picture comes back by,
/// past a side, for that side to be the core of a thin stroke.
const LOOK_BACK: f32 = 0.2;
/// The furthest (pixels) a point is moved.
const LOOK_MOST: f64 = 1.25;
/// The share of a border's points the picture must place for any to
/// move.
const LOOK_FOUND: f64 = 0.5;
/// How far (pixels) from an end of an open border its points are held
/// back: the end itself is where the other borders end.
const LOOK_EASE: f64 = 1.5;

/// How much (pixels, squared) the border is smoothed to tell the way
/// across it, and how far (pixels) a point may be placed from the
/// middle of the two beside it.
const LOOK_EVEN: f64 = 4.0;
const LOOK_ALONE: f64 = 0.9;

/// `pts` blurred along the border by `passes` rounds of quarter, half,
/// quarter; an open border keeps its two ends.
pub(crate) fn eased(pts: &[Point], passes: usize, closed: bool) -> Vec<Point> {
    let n = pts.len();
    let mut cur = pts.to_vec();
    if n < 3 {
        return cur;
    }
    let mut prev = cur.clone();
    for _ in 0..passes {
        std::mem::swap(&mut cur, &mut prev);
        for i in 0..n {
            let (a, c) = if closed {
                (prev[(i + n - 1) % n], prev[(i + 1) % n])
            } else if i == 0 || i == n - 1 {
                cur[i] = prev[i];
                continue;
            } else {
                (prev[i - 1], prev[i + 1])
            };
            cur[i] = Point::new(
                (a.x + 2.0 * prev[i].x + c.x) / 4.0,
                (a.y + 2.0 * prev[i].y + c.y) / 4.0,
            );
        }
    }
    cur
}

fn unit(v: Vec2) -> Vec2 {
    let l = v.hypot();
    if l > 1e-12 && l.is_finite() {
        v / l
    } else {
        Vec2::ZERO
    }
}

/// The points of a border (`mids`, on a grid `k` times the picture's)
/// moved across it to where the edge runs in the picture: half way
/// between what the picture shows on the one side and on the other,
/// looked at point by point, so a border between regions of many
/// colours (a black and white trace of a colour drawing) is placed
/// too. A point the picture shows no plain step at takes its
/// neighbours' move; the ends of an open border stay.
pub(crate) fn placed(mids: &[Point], closed: bool, pic: &Seen, k: f64) -> Vec<Point> {
    let n = mids.len();
    if n < 6 || pic.w < 2 || pic.h < 2 {
        return mids.to_vec();
    }
    // The way across the border at each point, from the border with
    // its steps smoothed away: the way across a staircase changes from
    // step to step, and points moved along it would crowd and thin out.
    let even = eased(mids, (LOOK_EVEN * k * k).round().max(2.0) as usize, closed);
    let reach = (2.0 * k).round().max(2.0) as usize;
    let across: Vec<Vec2> = (0..n)
        .map(|i| {
            let (a, b) = if closed {
                (even[(i + n - reach % n) % n], even[(i + reach) % n])
            } else {
                (even[i.saturating_sub(reach)], even[(i + reach).min(n - 1)])
            };
            let t = unit(b - a);
            Vec2::new(t.y, -t.x)
        })
        .collect();
    let steps = (LOOK_REACH / LOOK_STEP).round() as isize;
    let one = (1.0 / LOOK_STEP).round() as isize;
    let mut found = 0usize;
    let mut look = vec![0.0f32; (2 * steps + 1) as usize];
    let mut off: Vec<Option<f64>> = (0..n)
        .map(|i| {
            if across[i] == Vec2::ZERO {
                return None;
            }
            let at = Point::new(mids[i].x / k, mids[i].y / k);
            let see = |j: isize| pic.at(at + across[i] * (j as f64 * LOOK_STEP));
            // The change across the border, and the picture along the
            // look measured along that change.
            let (lo, hi) = (see(-one), see(one));
            let d: [f32; 4] = std::array::from_fn(|c| hi[c] - lo[c]);
            let len2: f32 = d.iter().map(|v| v * v).sum();
            if len2 < LOOK_CONTRAST * LOOK_CONTRAST {
                return None;
            }
            for j in -steps..=steps {
                let c = see(j);
                look[(j + steps) as usize] =
                    (0..4).map(|q| (c[q] - lo[q]) * d[q]).sum::<f32>() / len2;
            }
            let v = |j: isize| look[(j + steps) as usize];
            // Out from the border either way for as long as the picture
            // keeps going the same way: the two sides.
            let mut top = 0isize;
            for j in 1..=steps {
                if v(j) < v(top) - LOOK_FLAT {
                    break;
                }
                if v(j) > v(top) {
                    top = j;
                }
            }
            let mut bottom = 0isize;
            for j in 1..=steps {
                if v(-j) > v(bottom) + LOOK_FLAT {
                    break;
                }
                if v(-j) < v(bottom) {
                    bottom = -j;
                }
            }
            if v(top) - v(bottom) < LOOK_STEP_SHARE {
                return None;
            }
            // A side that turns back within the look is no side but the
            // core of a stroke a pixel or two wide, which never reaches
            // its colour: half-way to it is not where its edge runs,
            // and the border stays where the finer grid put it.
            let back = (top..=steps).any(|j| v(j) < v(top) - LOOK_BACK)
                || (-steps..=bottom).any(|j| v(j) > v(bottom) + LOOK_BACK);
            if back {
                return None;
            }
            let half = (v(top) + v(bottom)) / 2.0;
            let mut best: Option<f64> = None;
            for j in bottom..top {
                let (a, b) = (v(j), v(j + 1));
                if a < half && b >= half {
                    let cut = (j as f64 + ((half - a) / (b - a)) as f64) * LOOK_STEP;
                    if best.is_none_or(|x| cut.abs() < x.abs()) {
                        best = Some(cut);
                    }
                }
            }
            let cut = best?;
            if cut.abs() > LOOK_MOST {
                return None;
            }
            found += 1;
            Some(cut)
        })
        .collect();
    if (found as f64) < LOOK_FOUND * n as f64 {
        return mids.to_vec();
    }
    // One point moved far from where the two beside it were found
    // another edge.
    let spot = |i: usize, o: f64| mids[i] + across[i] * (o * k);
    let raw = off.clone();
    for i in 0..n {
        let (a, b) = if closed {
            ((i + n - 1) % n, (i + 1) % n)
        } else if i == 0 || i == n - 1 {
            continue;
        } else {
            (i - 1, i + 1)
        };
        if let (Some(x), Some(m), Some(y)) = (raw[a], raw[i], raw[b]) {
            let between = spot(a, x).midpoint(spot(b, y));
            if (spot(i, m) - between).hypot() > LOOK_ALONE * k {
                off[i] = None;
            }
        }
    }
    // The points not placed move as the placed ones before and after
    // them do.
    let first = off.iter().position(|o| o.is_some()).unwrap_or(0);
    let mut moved = vec![0.0f64; n];
    let mut last: Option<(usize, f64)> = None;
    let rounds = if closed { 2 * n } else { n };
    for step in 0..rounds {
        let i = if closed { (first + step) % n } else { step };
        if let Some(o) = off[i] {
            if let Some((at, was)) = last {
                let gap = if closed { (i + n - at) % n } else { i - at };
                for g in 1..gap {
                    moved[(at + g) % n] = was + (o - was) * g as f64 / gap as f64;
                }
            } else if !closed {
                for m in moved.iter_mut().take(i) {
                    *m = o;
                }
            }
            moved[i] = o;
            last = Some((i, o));
        }
    }
    if let (false, Some((at, was))) = (closed, last) {
        for m in moved.iter_mut().skip(at + 1) {
            *m = was;
        }
    }
    (0..n)
        .map(|i| {
            let ease = if closed {
                1.0
            } else {
                (i.min(n - 1 - i) as f64 / (LOOK_EASE * k).max(1.0)).min(1.0)
            };
            mids[i] + across[i] * (moved[i] * ease * k)
        })
        .collect()
}

/// The border through `corners` (the pixel corners it passes, a unit
/// step apart on a grid `k` times the picture's; a closed one without
/// its first point repeated) with its stair steps taken out, as points
/// about a step apart: what a picture drawn without anti-aliasing has
/// in place of [`placed`].
///
/// A slanted line drawn in pixels is a staircase whose treads all have
/// nearly the same length and whose risers are one pixel high (or the
/// other way round), and the line itself runs through the middle of
/// every tread and riser. So each run of steps in one direction that
/// is such a tread gives its middle alone; a run that is no tread (a
/// long side beside short steps) gives its two ends, a little way in
/// where the stairs begin; and the corner between two runs of two
/// pixels or more is a corner of the drawing and stays where it is.
pub(crate) fn unstepped(corners: &[Point], closed: bool, k: f64) -> Vec<Point> {
    let n = corners.len();
    let steps = if closed { n } else { n.saturating_sub(1) };
    if steps < 4 {
        return Vec::new();
    }
    let dir = |i: usize| corners[(i + 1) % n] - corners[i];
    let same = |a: Vec2, b: Vec2| (a - b).hypot() < 1e-9;
    // The runs: (first step, steps).
    let first = if closed {
        match (0..n).find(|i| !same(dir(*i), dir((*i + n - 1) % n))) {
            Some(i) => i,
            None => return Vec::new(),
        }
    } else {
        0
    };
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for s in 0..steps {
        let i = (first + s) % n;
        match runs.last_mut() {
            Some((at, len)) if same(dir(*at), dir(i)) => *len += 1,
            _ => runs.push((i, 1)),
        }
    }
    let count = runs.len();
    if count < 2 {
        return Vec::new();
    }
    let run = |j: isize| -> Option<(usize, usize)> {
        if closed {
            Some(runs[j.rem_euclid(count as isize) as usize])
        } else {
            usize::try_from(j).ok().and_then(|j| runs.get(j).copied())
        }
    };
    let (one, two) = (k + 1e-9, 2.0 * k - 1e-9);
    let long = |r: Option<(usize, usize)>| r.is_some_and(|(_, l)| l as f64 >= two);
    let mut anchors: Vec<Point> = Vec::new();
    let push = |p: Point, anchors: &mut Vec<Point>| {
        if anchors.last().is_none_or(|q| (*q - p).hypot() > 1e-6) {
            anchors.push(p);
        }
    };
    for j in 0..count as isize {
        let (at, len) = runs[j as usize];
        let d = dir(at);
        let (start, end) = (corners[at], corners[at] + d * len as f64);
        let (before, after) = (run(j - 1), run(j + 1));
        // A tread: beside it, past a run of one pixel, runs another of
        // its direction at least half as long.
        let tread = len as f64 <= one
            || [-1isize, 1].into_iter().any(|s| {
                run(j + s).is_some_and(|(_, l)| l as f64 <= one)
                    && run(j + 2 * s).is_some_and(|(a, l)| same(dir(a), d) && 2 * l >= len)
                    && (closed || count > 2)
            });
        let sharp_start = before.is_none() || long(before) && len as f64 >= two;
        let sharp_end = after.is_none() || long(after) && len as f64 >= two;
        if sharp_start {
            push(start, &mut anchors);
        }
        if tread {
            push(start.midpoint(end), &mut anchors);
        } else {
            let inset = (k / 2.0).min(len as f64 / 4.0);
            if !sharp_start {
                push(start + d * inset, &mut anchors);
            }
            if !sharp_end {
                push(end - d * inset, &mut anchors);
            }
        }
        if after.is_none() {
            push(end, &mut anchors);
        }
    }
    if closed && anchors.len() > 1 && (anchors[0] - anchors[anchors.len() - 1]).hypot() < 1e-6 {
        anchors.pop();
    }
    let m = anchors.len();
    if m < 2 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let pairs = if closed { m } else { m - 1 };
    for i in 0..pairs {
        let (a, b) = (anchors[i], anchors[(i + 1) % m]);
        let parts = (b - a).hypot().round().max(1.0) as usize;
        for t in 0..parts {
            out.push(a.lerp(b, t as f64 / parts as f64));
        }
    }
    if !closed {
        out.push(anchors[m - 1]);
    }
    out
}

/// A sharp corner is looked for between two sides, each starting
/// [`SHARP_GAP`] pixels from it and [`SHARP_SIDE`] long.
const SHARP_GAP: f64 = 1.5;
const SHARP_SIDE: f64 = 4.0;
/// The most a side of a sharp corner turns over its length (radians).
const SHARP_SIDE_TURN: f64 = 0.22;
/// How far (pixels) from the border the place its two sides meet may
/// lie.
const SHARP_REACH: f64 = 1.5;

fn turn(a: Vec2, b: Vec2) -> f64 {
    a.cross(b).atan2(a.dot(b))
}

/// The sharp corners of a border (`p`, lightly smoothed, `k` points a
/// pixel): (the point of the border, where its two sides meet, how many
/// points either side of it are its rounding). A corner is where the
/// border turns by `least` radians or more than its two sides, each
/// nearly straight, would turn by themselves over the same way: an
/// arc, however tight, turns no more between its sides than along
/// them, and is none.
pub(crate) fn sharp_corners(p: &[Point], closed: bool, k: f64, least: f64) -> Vec<(usize, Point, usize)> {
    let n = p.len();
    let gap = ((SHARP_GAP * k).round() as usize).max(1);
    let half = ((SHARP_SIDE * k / 2.0).round() as usize).max(1);
    let span = gap + 2 * half;
    if n < 4 * span {
        return Vec::new();
    }
    let at = |i: isize| p[i.rem_euclid(n as isize) as usize];
    // How much more the border turns at each point than its sides do.
    let excess: Vec<f64> = (0..n)
        .map(|i| {
            if !closed && (i < span || i + span >= n) {
                return 0.0;
            }
            let i = i as isize;
            let (g, h) = (gap as isize, half as isize);
            let (b0, b1, b2) = (at(i - g - 2 * h), at(i - g - h), at(i - g));
            let (f2, f1, f0) = (at(i + g), at(i + g + h), at(i + g + 2 * h));
            let (back, fwd) = (turn(b1 - b0, b2 - b1), turn(f1 - f2, f0 - f1));
            if back.abs() > SHARP_SIDE_TURN || fwd.abs() > SHARP_SIDE_TURN {
                return 0.0;
            }
            let all = turn(b2 - b1, f1 - f2);
            // The sides' own bend, carried from the middle of the one
            // half side to the middle of the other.
            let own = (back + fwd) / 2.0 * (2 * g + h) as f64 / h as f64;
            all - own
        })
        .collect();
    let mut out = Vec::new();
    let around = gap + 1;
    for i in 0..n {
        let e = excess[i].abs();
        if e < least {
            continue;
        }
        let top = (1..=around).all(|d| {
            let (a, b) = if closed {
                (excess[(i + n - d) % n], excess[(i + d) % n])
            } else {
                (
                    if i >= d { excess[i - d] } else { 0.0 },
                    if i + d < n { excess[i + d] } else { 0.0 },
                )
            };
            a.abs() <= e && b.abs() < e
        });
        if !top {
            continue;
        }
        let j = i as isize;
        let (g, h) = (gap as isize, half as isize);
        let (b1, b2) = (at(j - g - h), at(j - g));
        let (f2, f1) = (at(j + g), at(j + g + h));
        let (d1, d2) = (b2 - b1, f1 - f2);
        let den = d1.cross(d2);
        let mut point = p[i];
        if den.abs() > 1e-9 {
            let t = (f2 - b2).cross(d2) / den;
            let meet = b2 + d1 * t;
            if (meet - p[i]).hypot() <= SHARP_REACH * k {
                point = meet;
            }
        }
        out.push((i, point, gap));
    }
    out
}

/// The most points a curve is fitted to: a longer run is thinned to
/// about this many.
const FIT_POINTS: usize = 40;
/// The most rounds a curve is fitted in.
const FIT_ROUNDS: usize = 24;
/// The most places of a stretch a curve may start or end at.
const KNOTS: usize = 72;
/// What a straight line costs beside a curve's one: three lines are
/// dearer than a curve, a line and a curve cheaper than two curves, so
/// a straight side stays a straight line and an arc is never drawn in
/// short lines.
const LINE_COST: f64 = 0.45;
/// What a straight line right after another costs more.
const LINES_COST: f64 = 0.6;
/// How much the curves' distance from the border weighs beside their
/// number: only between ways with the same number.
const ERROR_COST: f64 = 1e-3;
/// The furthest (pixels) a straight line may stray from the border.
const LINE_MOST: f64 = 0.2;
/// How much further than the tolerance a curve made to leave along the
/// straight line beside it may stray.
const JOINED_SLACK: f64 = 1.3;
/// A curve turning less than this (radians) from the straight line
/// beside it leaves along the line.
const JOIN_TURN: f64 = 0.35;
/// How far (pixels) either side of a point the border's direction there
/// is taken from.
const WAY_REACH: f64 = 5.0;
/// The most a single curve turns (radians): a little over a quarter
/// turn, so a small circle is four curves and stays round.
const TURN_MOST: f64 = 1.8;
/// The shortest curve (pixels along the border) held to that; a
/// shorter one turns [`TURN_MOST_SHORT`] at most, so the half turn at
/// the end of a thin stroke is two curves and a dot is three.
const TURN_FROM: f64 = 30.0;
const TURN_MOST_SHORT: f64 = 2.4;
/// How many longer pieces in a row may fail before no longer one from
/// the same place is tried.
const MISSES: usize = 3;

/// One piece of a stretch, between the points `a` and `b` of it.
#[derive(Clone, Copy)]
struct Piece {
    a: usize,
    b: usize,
    /// The curve fitted with nothing but its ends held; none for a
    /// straight line.
    curve: Option<CubicBez>,
}

/// `pts` thinned to about [`FIT_POINTS`], its ends kept.
fn thinned(pts: &[Point]) -> Vec<Point> {
    let n = pts.len();
    if n <= FIT_POINTS {
        return pts.to_vec();
    }
    (0..FIT_POINTS)
        .map(|i| pts[i * (n - 1) / (FIT_POINTS - 1)])
        .collect()
}

/// Each point's share of the way along `pts`.
fn chord_params(pts: &[Point]) -> Option<Vec<f64>> {
    let n = pts.len();
    let mut u = vec![0.0; n];
    for i in 1..n {
        u[i] = u[i - 1] + (pts[i] - pts[i - 1]).hypot();
    }
    let total = u[n - 1];
    if total < 1e-12 {
        return None;
    }
    for v in u.iter_mut() {
        *v /= total;
    }
    Some(u)
}

/// Each parameter moved towards the place of the curve nearest its
/// point (a Newton step).
fn nearer(c: &CubicBez, pts: &[Point], u: &mut [f64]) {
    let d1 = c.deriv();
    let d2 = d1.deriv();
    for (p, t) in pts.iter().zip(u.iter_mut()) {
        let diff = c.eval(*t) - *p;
        let q1 = d1.eval(*t).to_vec2();
        let q2 = d2.eval(*t).to_vec2();
        let den = q1.dot(q1) + diff.dot(q2);
        if den.abs() > 1e-12 {
            *t = (*t - diff.dot(q1) / den).clamp(0.0, 1.0);
        }
    }
}

/// The furthest a point lies from the curve at its parameter.
fn furthest(c: &CubicBez, pts: &[Point], u: &[f64]) -> (f64, usize) {
    let mut worst = (0.0, pts.len() / 2);
    for (i, (p, t)) in pts.iter().zip(u).enumerate() {
        let d = (c.eval(*t) - *p).hypot2();
        if d > worst.0 {
            worst = (d, i);
        }
    }
    (worst.0.sqrt(), worst.1)
}

/// The curve from the first point of `pts` to the last nearest all of
/// them (least squares, its two handles free), and the furthest a point
/// lies from it.
fn free_curve(pts: &[Point], good: f64) -> (CubicBez, f64) {
    let n = pts.len();
    let (p0, p3) = (pts[0], pts[n - 1]);
    let thirds = CubicBez::new(p0, p0.lerp(p3, 1.0 / 3.0), p0.lerp(p3, 2.0 / 3.0), p3);
    if n < 3 {
        return (thirds, 0.0);
    }
    let Some(mut u) = chord_params(pts) else {
        return (thirds, 0.0);
    };
    let solve = |u: &[f64]| -> CubicBez {
        let (mut a11, mut a12, mut a22) = (0.0, 0.0, 0.0);
        let (mut r1, mut r2) = (Vec2::ZERO, Vec2::ZERO);
        for (p, &t) in pts.iter().zip(u) {
            let mt = 1.0 - t;
            let (b0, b1, b2, b3) = (mt * mt * mt, 3.0 * t * mt * mt, 3.0 * t * t * mt, t * t * t);
            a11 += b1 * b1;
            a12 += b1 * b2;
            a22 += b2 * b2;
            let rest = p.to_vec2() - p0.to_vec2() * b0 - p3.to_vec2() * b3;
            r1 += rest * b1;
            r2 += rest * b2;
        }
        let det = a11 * a22 - a12 * a12;
        if det.abs() < 1e-12 {
            return thirds;
        }
        let p1 = (r1 * a22 - r2 * a12) / det;
        let p2 = (r2 * a11 - r1 * a12) / det;
        if !(p1.x.is_finite() && p1.y.is_finite() && p2.x.is_finite() && p2.y.is_finite()) {
            return thirds;
        }
        CubicBez::new(p0, p1.to_point(), p2.to_point(), p3)
    };
    let mut curve = solve(&u);
    nearer(&curve, pts, &mut u);
    let mut err = furthest(&curve, pts, &u).0;
    // Each round moves the parameters to the nearest places of the
    // curve and fits again; a wide arc needs many.
    for _ in 0..FIT_ROUNDS {
        if err <= good {
            break;
        }
        let next = solve(&u);
        nearer(&next, pts, &mut u);
        let e = furthest(&next, pts, &u).0;
        let gained = err - e;
        if e < err {
            curve = next;
            err = e;
        }
        if gained < 0.0005 * err {
            break;
        }
    }
    (curve, err)
}

/// The curve from the first point of `pts` to the last that leaves
/// along `t1` and arrives back along `t2` (unit vectors pointing into
/// the curve from its ends) nearest all of them, the furthest a point
/// lies from it and which point that is.
fn held_curve(pts: &[Point], t1: Vec2, t2: Vec2, good: f64) -> (CubicBez, f64, usize) {
    let n = pts.len();
    let (p0, p3) = (pts[0], pts[n - 1]);
    let dist = (p3 - p0).hypot();
    let plain = CubicBez::new(p0, p0 + t1 * (dist / 3.0), p3 + t2 * (dist / 3.0), p3);
    if n < 3 {
        return (plain, 0.0, 0);
    }
    let Some(mut u) = chord_params(pts) else {
        return (plain, 0.0, 0);
    };
    let solve = |u: &[f64]| -> CubicBez {
        let (mut c00, mut c01, mut c11, mut x0, mut x1) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for (p, &t) in pts.iter().zip(u) {
            let mt = 1.0 - t;
            let (b0, b1, b2, b3) = (mt * mt * mt, 3.0 * t * mt * mt, 3.0 * t * t * mt, t * t * t);
            let (a1, a2) = (t1 * b1, t2 * b2);
            c00 += a1.dot(a1);
            c01 += a1.dot(a2);
            c11 += a2.dot(a2);
            let rest = p.to_vec2() - (p0.to_vec2() * (b0 + b1) + p3.to_vec2() * (b2 + b3));
            x0 += a1.dot(rest);
            x1 += a2.dot(rest);
        }
        let det = c00 * c11 - c01 * c01;
        let (mut l1, mut l2) = if det.abs() > 1e-12 {
            ((x0 * c11 - x1 * c01) / det, (c00 * x1 - c01 * x0) / det)
        } else {
            (0.0, 0.0)
        };
        // A handle of no length or pointing backwards is no fit: each
        // a third of the way, and no longer than the whole way.
        let least = 0.02 * dist;
        if !(l1.is_finite() && l2.is_finite()) || l1 < least || l2 < least {
            l1 = dist / 3.0;
            l2 = dist / 3.0;
        }
        let most = 1.5 * dist;
        CubicBez::new(p0, p0 + t1 * l1.min(most), p3 + t2 * l2.min(most), p3)
    };
    let mut curve = solve(&u);
    nearer(&curve, pts, &mut u);
    let (mut err, mut at) = furthest(&curve, pts, &u);
    for _ in 0..FIT_ROUNDS {
        if err <= good {
            break;
        }
        let next = solve(&u);
        nearer(&next, pts, &mut u);
        let (e, a) = furthest(&next, pts, &u);
        let gained = err - e;
        if e < err {
            curve = next;
            err = e;
            at = a;
        }
        if gained < 0.0005 * err {
            break;
        }
    }
    (curve, err, at)
}

/// The furthest a point of `pts` lies from the straight line between
/// its ends (far past an end counts as far from it).
fn off_line(pts: &[Point]) -> f64 {
    let n = pts.len();
    let (a, b) = (pts[0], pts[n - 1]);
    let chord = b - a;
    let len = chord.hypot();
    if len < 1e-9 {
        return pts.iter().map(|q| (*q - a).hypot()).fold(0.0, f64::max);
    }
    let mut most: f64 = 0.0;
    for q in &pts[1..n - 1] {
        let d = *q - a;
        let t = d.dot(chord) / (len * len);
        if !(-0.05..=1.05).contains(&t) {
            return f64::MAX;
        }
        most = most.max((d.cross(chord) / len).abs());
    }
    most
}

/// How much a curve turns from its start to its end (radians), by its
/// handles.
fn turn_of(c: &CubicBez) -> f64 {
    let legs = [c.p1 - c.p0, c.p2 - c.p1, c.p3 - c.p2];
    let legs: Vec<Vec2> = legs.into_iter().filter(|v| v.hypot() > 1e-9).collect();
    legs.windows(2)
        .map(|w| w[0].cross(w[1]).atan2(w[0].dot(w[1])).abs())
        .sum()
}

/// A stretch being drawn: its points, how it may be drawn and the way
/// it runs at each of its points (found once, when first asked for).
struct Stretch<'a> {
    pts: &'a [Point],
    tol: f64,
    line: f64,
    /// How many points either side of one its direction is taken from.
    reach: usize,
    /// A closed border without corners: its last point is its first.
    ring: bool,
    /// The fewest points of a piece held to [`TURN_MOST`].
    turn_from: f64,
    ways: std::cell::RefCell<Vec<Option<Option<Vec2>>>>,
}

impl Stretch<'_> {
    /// The way the border runs at its point `i`, along its direction of
    /// travel: the slope of the points either side of it (least
    /// squares, as far either way as the nearer end allows). None at
    /// the two ends of an open stretch, where it turns a corner or ends
    /// at other borders: a curve leaves them as it fits best.
    fn way(&self, i: usize) -> Option<Vec2> {
        if let Some(known) = self.ways.borrow()[i] {
            return known;
        }
        let n = self.pts.len();
        let found = if self.ring {
            // The last point is the first again.
            let m = n - 1;
            let reach = self.reach.min(m / 4).max(1);
            let mut sum = Vec2::ZERO;
            for s in 1..=reach {
                sum += (self.pts[(i + s) % m] - self.pts[(i + m - s % m) % m]) * s as f64;
            }
            Some(unit(sum)).filter(|v| *v != Vec2::ZERO)
        } else if i == 0 || i == n - 1 {
            None
        } else {
            let reach = self.reach.min(i).min(n - 1 - i);
            let mut sum = Vec2::ZERO;
            for s in 1..=reach {
                sum += (self.pts[i + s] - self.pts[i - s]) * s as f64;
            }
            Some(unit(sum)).filter(|v| *v != Vec2::ZERO)
        };
        self.ways.borrow_mut()[i] = Some(found);
        found
    }

    /// Whether the curve `c` of the points `a..=b` turns too far for
    /// one curve of its length.
    fn wide(&self, a: usize, b: usize, c: &CubicBez) -> bool {
        turn_of(c) > if (b - a) as f64 > self.turn_from { TURN_MOST } else { TURN_MOST_SHORT }
    }

    /// The curve of the points `a..=b` meeting the border's direction
    /// at both ends, and the furthest it strays.
    fn curve(&self, a: usize, b: usize, good: f64) -> (CubicBez, f64) {
        let part = thinned(&self.pts[a..=b]);
        let (ta, tb) = (self.way(a), self.way(b));
        let (ta, tb) = match (ta, tb) {
            (Some(x), Some(y)) => (x, y),
            _ => {
                // An end left free: the way the freely fitted curve
                // takes there.
                let (free, err) = free_curve(&part, good);
                if ta.is_none() && tb.is_none() {
                    return (free, if self.wide(a, b, &free) { f64::MAX } else { err });
                }
                let leave = unit(free.p1 - free.p0);
                let arrive = unit(free.p3 - free.p2);
                let chord = unit(free.p3 - free.p0);
                (
                    ta.unwrap_or(if leave == Vec2::ZERO { chord } else { leave }),
                    tb.unwrap_or(if arrive == Vec2::ZERO { chord } else { arrive }),
                )
            }
        };
        let (c, err, _) = held_curve(&part, ta, -tb, good);
        (c, if self.wide(a, b, &c) { f64::MAX } else { err })
    }

    /// The pieces drawing the points `from..=to`: the cheapest way
    /// through the places a piece may end at (every point of a short
    /// stretch, evenly spread ones of a long one), each piece a straight
    /// line or a curve within the tolerance.
    fn choose(&self, from: usize, to: usize, out: &mut Vec<Piece>) {
        let pts = self.pts;
        let len = to - from;
        if len == 0 {
            return;
        }
        if len == 1 || off_line(&pts[from..=to]) <= self.line {
            out.push(Piece {
                a: from,
                b: to,
                curve: None,
            });
            return;
        }
        let within = self.tol;
        // The whole stretch in one curve.
        let (whole, err) = self.curve(from, to, within);
        if err <= within {
            out.push(Piece {
                a: from,
                b: to,
                curve: Some(whole),
            });
            return;
        }
        if len == 2 {
            for m in from..to {
                out.push(Piece {
                    a: m,
                    b: m + 1,
                    curve: None,
                });
            }
            return;
        }
        let count = len.min(KNOTS);
        let knot = |i: usize| from + i * len / count;
        // best[j][t]: the cheapest way from the start to knot j ending in
        // a straight line (t = 0) or in a curve (t = 1): (cost, the knot
        // before, how the way ended there, the last piece's curve, whether
        // that piece fits).
        type Way = (f64, usize, usize, Option<CubicBez>, bool);
        let mut best: Vec<[Way; 2]> = vec![[(f64::MAX, 0, 0, None, false); 2]; count + 1];
        best[0] = [(0.0, 0, 0, None, true), (0.0, 0, 1, None, true)];
        for i in 0..count {
            if best[i][0].0 == f64::MAX && best[i][1].0 == f64::MAX {
                continue;
            }
            let mut misses = 0;
            for j in i + 1..=count {
                let (a, b) = (knot(i), knot(j));
                let (cost, curve, fits) = if b - a == 1 || off_line(&pts[a..=b]) <= self.line {
                    (LINE_COST, None, true)
                } else {
                    let (c, err) = self.curve(a, b, within);
                    if err <= within {
                        let rel = err / within;
                        (1.0 + ERROR_COST * rel * rel, Some(c), true)
                    } else if j == i + 1 {
                        // No piece between two knots next to each other:
                        // the points between them are gone through again
                        // below.
                        (4.0, None, false)
                    } else {
                        misses += 1;
                        if misses > MISSES {
                            break;
                        }
                        continue;
                    }
                };
                misses = 0;
                let t = usize::from(curve.is_some() || !fits);
                for was in 0..2 {
                    if best[i][was].0 == f64::MAX {
                        continue;
                    }
                    // Two straight lines in a row inside a stretch without
                    // corners are a curve drawn badly.
                    let bent = if was == 0 && t == 0 && i > 0 {
                        LINES_COST
                    } else {
                        0.0
                    };
                    let total = best[i][was].0 + cost + bent;
                    if total < best[j][t].0 {
                        best[j][t] = (total, i, was, curve, fits);
                    }
                }
            }
        }
        let mut chain = Vec::new();
        let mut j = count;
        let mut t = usize::from(best[count][1].0 < best[count][0].0);
        while j > 0 {
            let (_, i, was, curve, fits) = best[j][t];
            chain.push((i, j, curve, fits));
            j = i;
            t = was;
        }
        for (i, j, curve, fits) in chain.into_iter().rev() {
            if fits {
                out.push(Piece {
                    a: knot(i),
                    b: knot(j),
                    curve,
                });
            } else {
                self.choose(knot(i), knot(j), out);
            }
        }
    }
}

/// Append the stretch of border `pts` to `out` (which stands at its
/// first point): the fewest straight lines and curves within
/// `tolerance` of it, meeting smoothly wherever the border does not
/// turn a corner. `k`: points of the border's grid per pixel. `ring`:
/// the stretch is a closed border without corners (its last point is
/// its first again), smooth where it closes too.
pub(crate) fn stretch(pts: &[Point], tolerance: f64, k: f64, ring: bool, out: &mut BezPath) {
    let n = pts.len();
    if n < 2 {
        return;
    }
    let ring = ring && n > 8;
    let st = Stretch {
        pts,
        tol: tolerance,
        line: tolerance.min(LINE_MOST * k),
        reach: ((WAY_REACH * k).round() as usize).max(2),
        ring,
        turn_from: TURN_FROM * k,
        ways: std::cell::RefCell::new(vec![None; n]),
    };
    let mut pieces = Vec::new();
    st.choose(0, n - 1, &mut pieces);
    let count = pieces.len();
    for (i, p) in pieces.iter().enumerate() {
        let Some(c) = p.curve else {
            out.line_to(pts[p.b]);
            continue;
        };
        // A curve beside a straight line leaves along the line, when
        // it can: the two are one smooth run.
        let beside = |q: Option<&Piece>| {
            q.filter(|q| q.curve.is_none())
                .map(|q| unit(pts[q.b] - pts[q.a]))
                .filter(|v| *v != Vec2::ZERO)
        };
        let before = if i > 0 {
            beside(pieces.get(i - 1))
        } else if ring {
            beside(pieces.last())
        } else {
            None
        };
        let after = if i + 1 < count {
            beside(pieces.get(i + 1))
        } else if ring {
            beside(pieces.first())
        } else {
            None
        };
        if before.is_none() && after.is_none() {
            out.curve_to(c.p1, c.p2, c.p3);
            continue;
        }
        let near = |line: Option<Vec2>, own: Vec2| match line {
            Some(l) if l.cross(own).atan2(l.dot(own)).abs() <= JOIN_TURN => l,
            _ => own,
        };
        let leave = near(before, unit(c.p1 - c.p0));
        let arrive = near(after, unit(c.p3 - c.p2));
        let part = thinned(&pts[p.a..=p.b]);
        let (held, err, _) = held_curve(&part, leave, -arrive, tolerance);
        if err <= tolerance * JOINED_SLACK {
            out.curve_to(held.p1, held.p2, held.p3);
        } else {
            out.curve_to(c.p1, c.p2, c.p3);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::geometry::PathEl;

    fn curves(path: &BezPath) -> usize {
        path.elements()
            .iter()
            .filter(|e| matches!(e, PathEl::CurveTo(..) | PathEl::LineTo(_)))
            .count()
    }

    /// A circle walked a pixel at a time, each point rounded to the
    /// pixel grid as a border is: four curves or fewer, none further
    /// than the tolerance from the circle.
    #[test]
    fn a_stepped_circle_is_a_few_curves() {
        let r = 200.0;
        let n = (std::f64::consts::TAU * r) as usize;
        let mut pts: Vec<Point> = (0..n)
            .map(|i| {
                let a = std::f64::consts::TAU * i as f64 / n as f64;
                Point::new(300.0 + r * a.cos(), 300.0 + r * a.sin())
            })
            .collect();
        pts.push(pts[0]);
        let mut out = BezPath::new();
        out.move_to(pts[0]);
        stretch(&pts, 0.45, 1.0, true, &mut out);
        assert!(curves(&out) <= 4, "{}", curves(&out));
        let flat = {
            let mut v = Vec::new();
            tracedraw_core::geometry::flatten(&out, 0.01, &mut |e| match e {
                PathEl::MoveTo(p) | PathEl::LineTo(p) => v.push(p),
                _ => {}
            });
            v
        };
        for p in flat {
            let d = ((p - Point::new(300.0, 300.0)).hypot() - r).abs();
            assert!(d < 0.6, "{d}");
        }
    }

    /// A straight side, a quarter turn and another straight side: two
    /// straight lines with one curve between, each line along its side.
    #[test]
    fn straight_sides_beside_a_round_corner_stay_lines() {
        let mut pts = Vec::new();
        for i in 0..=100 {
            pts.push(Point::new(i as f64, 0.0));
        }
        for i in 1..=46 {
            let a = std::f64::consts::FRAC_PI_2 * i as f64 / 47.0;
            pts.push(Point::new(100.0 + 30.0 * a.sin(), 30.0 - 30.0 * a.cos()));
        }
        for i in 0..=100 {
            pts.push(Point::new(130.0, 30.0 + i as f64));
        }
        let mut out = BezPath::new();
        out.move_to(pts[0]);
        stretch(&pts, 0.45, 1.0, false, &mut out);
        let els = out.elements();
        assert_eq!(els.len(), 4, "{els:?}");
        assert!(matches!(els[1], PathEl::LineTo(p) if p.y.abs() < 0.2), "{els:?}");
        assert!(matches!(els[2], PathEl::CurveTo(..)), "{els:?}");
        assert!(matches!(els[3], PathEl::LineTo(p) if (p.x - 130.0).abs() < 0.2), "{els:?}");
    }

    /// The edge of a soft-edged disc is placed inside its pixels: the
    /// staircase of its border comes to lie on the circle.
    #[test]
    fn a_border_is_placed_by_the_picture() {
        let (cx, cy, r) = (40.3f64, 39.6f64, 25.2f64);
        let img = RgbaImage::from_fn(80, 80, |x, y| {
            let mut cover = 0.0;
            for sy in 0..8 {
                for sx in 0..8 {
                    let (px, py) = (x as f64 + (sx as f64 + 0.5) / 8.0, y as f64 + (sy as f64 + 0.5) / 8.0);
                    if (px - cx).hypot(py - cy) <= r {
                        cover += 1.0 / 64.0;
                    }
                }
            }
            let v = (255.0 * (1.0 - cover)) as u8;
            image::Rgba([v, v, v, 255])
        });
        let n = 160;
        let mids: Vec<Point> = (0..n)
            .map(|i| {
                let a = std::f64::consts::TAU * i as f64 / n as f64;
                // Rounded to half pixels, as the middles of a border's
                // steps are.
                Point::new(
                    ((cx + r * a.cos()) * 2.0).round() / 2.0,
                    ((cy + r * a.sin()) * 2.0).round() / 2.0,
                )
            })
            .collect();
        let off = |pts: &[Point]| {
            pts.iter()
                .map(|p| ((*p - Point::new(cx, cy)).hypot() - r).abs())
                .fold(0.0, f64::max)
        };
        let moved = placed(&mids, true, &Seen::of(&img), 1.0);
        assert!(off(&mids) > 0.25, "{}", off(&mids));
        assert!(off(&moved) < 0.12, "{}", off(&moved));
    }

    /// A slanted side drawn in pixels, three across for each one up:
    /// the points left lie on the line through the middles of its
    /// steps, and the stair steps are gone.
    #[test]
    fn stair_steps_become_the_line_they_stand_for() {
        let mut ring = vec![Point::new(0.0, 0.0)];
        for x in 1..=90 {
            ring.push(Point::new(x as f64, 0.0));
        }
        for y in 1..=30 {
            ring.push(Point::new(90.0, y as f64));
        }
        for step in (0..30).rev() {
            for back in 1..=3 {
                ring.push(Point::new((step * 3 + 3 - back) as f64, (step + 1) as f64));
            }
            ring.push(Point::new((step * 3) as f64, step as f64));
        }
        // The ring ends where it began: the last point is the first.
        assert_eq!(ring.pop(), Some(Point::new(0.0, 0.0)));
        let even = unstepped(&ring, true, 1.0);
        let slanted: Vec<&Point> = even
            .iter()
            .filter(|p| p.x > 6.0 && p.x < 84.0 && p.y > 1.0)
            .collect();
        assert!(slanted.len() > 20, "{}", slanted.len());
        for p in slanted {
            let off = (p.y - (p.x / 3.0 + 0.5)).abs();
            assert!(off < 0.2, "{p:?} is {off} from the line");
        }
    }

    /// The corner of a square is a corner, found where its sides meet;
    /// a circle, however small, has none.
    #[test]
    fn a_corner_is_found_between_straight_sides_and_none_on_a_circle() {
        let mut side = Vec::new();
        for i in 0..=60 {
            side.push(Point::new(i as f64, 0.0));
        }
        for i in 1..=60 {
            side.push(Point::new(60.0, i as f64));
        }
        // Rounded as light smoothing rounds a corner.
        let side = eased(&side, 3, false);
        let found = sharp_corners(&side, false, 1.0, 0.7);
        assert_eq!(found.len(), 1, "{found:?}");
        let (at, point, _) = found[0];
        assert!(at.abs_diff(60) <= 2, "{at}");
        assert!((point - Point::new(60.0, 0.0)).hypot() < 0.3, "{point:?}");
        for r in [12.0, 40.0, 150.0] {
            let n = (std::f64::consts::TAU * r) as usize;
            let ring: Vec<Point> = (0..n)
                .map(|i| {
                    let a = std::f64::consts::TAU * i as f64 / n as f64;
                    Point::new(200.0 + r * a.cos(), 200.0 + r * a.sin())
                })
                .collect();
            let found = sharp_corners(&ring, true, 1.0, 0.7);
            assert!(found.is_empty(), "radius {r}: {found:?}");
        }
    }
}
