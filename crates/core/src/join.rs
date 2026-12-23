//! Join curves (the Join Curves panel): the open
//! subpaths of the curves given are joined end to end, nearest ends
//! first, as long as the ends are within the gap tolerance. The two ends
//! of one subpath close it. The joint takes the mode's shape: the ends
//! extended to where they meet, a straight line between them, a fillet,
//! or a Bezier curve that carries on both directions.

use crate::corner_cut::{cut_corners, CornerCut};
use crate::geometry::{BezPath, PathEl, Point, Vec2};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum JoinMode {
    /// Extend both ends to their intersection (a straight line when they
    /// do not meet ahead of both ends).
    Extend,
    /// A straight line between the ends.
    Chamfer,
    /// Extend, then round the corner with this radius.
    Fillet(f64),
    /// A curve that leaves and arrives along the ends' directions.
    Bezier,
}

/// A subpath as its elements after the move-to.
#[derive(Debug, Clone)]
struct Open {
    start: Point,
    els: Vec<PathEl>,
}

impl Open {
    fn end(&self) -> Point {
        match self.els.last() {
            Some(PathEl::LineTo(p))
            | Some(PathEl::CurveTo(_, _, p))
            | Some(PathEl::QuadTo(_, p)) => *p,
            _ => self.start,
        }
    }

    /// Point before the end, for the direction the subpath arrives in.
    fn before_end(&self) -> Option<Point> {
        let end = self.end();
        let prev = |i: usize| -> Point {
            if i == 0 {
                return self.start;
            }
            match self.els[i - 1] {
                PathEl::LineTo(p) | PathEl::CurveTo(_, _, p) | PathEl::QuadTo(_, p) => p,
                _ => self.start,
            }
        };
        let i = self.els.len().checked_sub(1)?;
        let candidates = match self.els[i] {
            PathEl::CurveTo(c1, c2, _) => vec![c2, c1, prev(i)],
            PathEl::QuadTo(c, _) => vec![c, prev(i)],
            _ => vec![prev(i)],
        };
        candidates.into_iter().find(|q| (end - *q).hypot() > 1e-12)
    }

    /// Direction of travel at the end.
    fn end_dir(&self) -> Option<Vec2> {
        let q = self.before_end()?;
        let d = self.end() - q;
        Some(d / d.hypot())
    }

    /// Direction of travel at the start.
    fn start_dir(&self) -> Option<Vec2> {
        self.reversed().end_dir().map(|d| -d)
    }

    fn reversed(&self) -> Open {
        let mut pts = vec![self.start];
        for el in &self.els {
            match el {
                PathEl::LineTo(p) | PathEl::CurveTo(_, _, p) | PathEl::QuadTo(_, p) => pts.push(*p),
                _ => {}
            }
        }
        let mut els = Vec::new();
        for (k, el) in self.els.iter().enumerate().rev() {
            let to = pts[k];
            els.push(match *el {
                PathEl::CurveTo(c1, c2, _) => PathEl::CurveTo(c2, c1, to),
                PathEl::QuadTo(c, _) => PathEl::QuadTo(c, to),
                _ => PathEl::LineTo(to),
            });
        }
        Open {
            start: self.end(),
            els,
        }
    }
}

/// Where the ray from `a` along `da` meets the ray back from `b` against
/// `db` (both ahead of their ends).
fn meet(a: Point, da: Vec2, b: Point, db: Vec2) -> Option<Point> {
    let denom = da.cross(db);
    if denom.abs() < 1e-12 {
        return None;
    }
    // a + da s = b - db t, with s and t not behind the ends.
    let w = b - a;
    let s = w.cross(db) / denom;
    let t = -w.cross(da) / denom;
    (s >= -1e-9 && t >= -1e-9).then(|| a + da * s)
}

/// Append to `a` the joint to `b`'s start and `b` itself; returns the
/// joined subpath and the element index (in its own elements, move-to
/// counted) of a corner made by extending, for a fillet.
fn joint(a: Open, b: &Open, mode: JoinMode) -> (Open, Option<usize>) {
    let (pa, pb) = (a.end(), b.start);
    let (da, db) = (a.end_dir(), b.start_dir());
    let mut out = a;
    let mut corner = None;
    let gap = (pb - pa).hypot();
    let straight = |out: &mut Open| {
        if gap > 1e-12 {
            out.els.push(PathEl::LineTo(pb));
        }
    };
    match mode {
        JoinMode::Chamfer => straight(&mut out),
        JoinMode::Bezier => match (da, db) {
            (Some(da), Some(db)) if gap > 1e-12 => {
                let h = gap / 3.0;
                out.els.push(PathEl::CurveTo(pa + da * h, pb - db * h, pb));
            }
            _ => straight(&mut out),
        },
        JoinMode::Extend | JoinMode::Fillet(_) => {
            let x = match (da, db) {
                (Some(da), Some(db)) if gap > 1e-12 => meet(pa, da, pb, db),
                _ => None,
            };
            match x {
                Some(x) => {
                    // A straight end moves to the meeting point; a curved
                    // one gets a straight piece to it.
                    match out.els.last_mut() {
                        Some(PathEl::LineTo(p)) => *p = x,
                        _ => {
                            if (x - pa).hypot() > 1e-12 {
                                out.els.push(PathEl::LineTo(x));
                            }
                        }
                    }
                    corner = Some(out.els.len());
                    let b_line = matches!(b.els.first(), Some(PathEl::LineTo(_)));
                    if !b_line && (pb - x).hypot() > 1e-12 {
                        out.els.push(PathEl::LineTo(pb));
                    }
                    if b_line {
                        // B's straight first segment now starts at the meeting point.
                        out.els.extend(b.els.iter().copied());
                        return (out, corner);
                    }
                }
                None => straight(&mut out),
            }
        }
    }
    out.els.extend(b.els.iter().copied());
    (out, corner)
}

/// Close `a` onto its own start with the mode's joint (the close itself
/// draws a straight line); returns the closed subpath and the element
/// index of a corner made by extending.
fn close(a: &Open, mode: JoinMode) -> (Open, Option<usize>) {
    let mut out = a.clone();
    let (pe, ps) = (a.end(), a.start);
    let gap = (ps - pe).hypot();
    let mut corner = None;
    match mode {
        JoinMode::Chamfer => {}
        JoinMode::Bezier => {
            if let (Some(da), Some(db), true) = (a.end_dir(), a.start_dir(), gap > 1e-12) {
                let h = gap / 3.0;
                out.els.push(PathEl::CurveTo(pe + da * h, ps - db * h, ps));
            }
        }
        JoinMode::Extend | JoinMode::Fillet(_) => {
            let x = match (a.end_dir(), a.start_dir()) {
                (Some(da), Some(db)) if gap > 1e-12 => meet(pe, da, ps, db),
                _ => None,
            };
            if let Some(x) = x {
                match out.els.last_mut() {
                    Some(PathEl::LineTo(p)) => *p = x,
                    _ => out.els.push(PathEl::LineTo(x)),
                }
                if matches!(a.els.first(), Some(PathEl::LineTo(_))) {
                    // The first side now starts at the meeting point, which
                    // is the start node; the close draws the last side.
                    out.start = x;
                    if let Some(PathEl::LineTo(p)) = out.els.last() {
                        if (*p - x).hypot() < 1e-12 {
                            out.els.pop();
                        }
                    }
                    corner = Some(0);
                } else {
                    corner = Some(out.els.len());
                }
            }
        }
    }
    (out, corner)
}

/// Round the corner at element `corner` of one subpath.
fn fillet_at(o: Open, closed: bool, corner: usize, r: f64) -> Open {
    let single = to_path(&[(o.clone(), closed)]);
    let (cut, n) = cut_corners(&single, CornerCut::Fillet(r), Some(&[corner]));
    if n == 0 {
        return o;
    }
    let Some(PathEl::MoveTo(start)) = cut.elements().first().copied() else {
        return o;
    };
    let mut els: Vec<PathEl> = cut.elements()[1..].to_vec();
    if els.last() == Some(&PathEl::ClosePath) {
        els.pop();
    }
    Open { start, els }
}

fn to_path(subs: &[(Open, bool)]) -> BezPath {
    let mut p = BezPath::new();
    for (o, closed) in subs {
        p.move_to(o.start);
        for el in &o.els {
            p.push(*el);
        }
        if *closed {
            p.close_path();
        }
    }
    p
}

/// The pairs of `ends` (a number and a place each) no further apart than
/// `gap`, with their distance, the lower number first. The ends are
/// sorted into squares as wide as the gap, so only neighbours are
/// measured.
fn near_pairs(ends: &[(usize, Point)], gap: f64) -> Vec<(f64, usize, usize)> {
    let cell = gap.max(1e-9);
    let key = |p: Point| ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64);
    let mut grid: std::collections::HashMap<(i64, i64), Vec<usize>> =
        std::collections::HashMap::new();
    for (n, (_, p)) in ends.iter().enumerate() {
        if p.x.is_finite() && p.y.is_finite() {
            grid.entry(key(*p)).or_default().push(n);
        }
    }
    let mut out = Vec::new();
    for (n, (e, p)) in ends.iter().enumerate() {
        if !(p.x.is_finite() && p.y.is_finite()) {
            continue;
        }
        let (cx, cy) = key(*p);
        for dx in -1..=1 {
            for dy in -1..=1 {
                let Some(there) = grid.get(&(cx + dx, cy + dy)) else {
                    continue;
                };
                for &m in there {
                    if m <= n {
                        continue;
                    }
                    let (f, q) = ends[m];
                    // The two ends of one subpath close it; an end is
                    // never joined to itself.
                    let d = (*p - q).hypot();
                    if d <= gap {
                        out.push((d, (*e).min(f), (*e).max(f)));
                    }
                }
            }
        }
    }
    out
}

/// Join the open subpaths of `paths` (all in one space) whose ends lie
/// within `gap` of each other; returns the joined outline and the number
/// of joints made.
pub fn join_curves(paths: &[BezPath], mode: JoinMode, gap: f64) -> (BezPath, usize) {
    let mut subs: Vec<(Open, bool)> = Vec::new();
    for path in paths {
        let mut cur: Option<Open> = None;
        for el in path.elements() {
            match *el {
                PathEl::MoveTo(p) => {
                    if let Some(o) = cur.take() {
                        subs.push((o, false));
                    }
                    cur = Some(Open {
                        start: p,
                        els: Vec::new(),
                    });
                }
                PathEl::ClosePath => {
                    if let Some(o) = cur.take() {
                        subs.push((o, true));
                    }
                }
                other => {
                    if let Some(o) = cur.as_mut() {
                        o.els.push(other);
                    }
                }
            }
        }
        if let Some(o) = cur.take() {
            subs.push((o, false));
        }
    }
    let gap = if gap.is_finite() { gap.max(0.0) } else { 0.0 };
    // The free ends: two for each open subpath with a segment, numbered
    // 2k (its start) and 2k + 1 (its end). A joint uses up two ends and
    // moves no other, so the pairs of ends within the gap are found once
    // and taken nearest first; looking for the nearest pair again after
    // every joint took minutes with a few thousand curves (#5647).
    let free: Vec<usize> = (0..subs.len())
        .filter(|k| !subs[*k].1 && !subs[*k].0.els.is_empty())
        .collect();
    let at = |subs: &[(Open, bool)], e: usize| {
        if e.is_multiple_of(2) {
            subs[e / 2].0.start
        } else {
            subs[e / 2].0.end()
        }
    };
    let mut pairs: Vec<(f64, usize, usize)> = near_pairs(
        &free
            .iter()
            .flat_map(|k| [2 * k, 2 * k + 1])
            .map(|e| (e, at(&subs, e)))
            .collect::<Vec<_>>(),
        gap,
    );
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    // The chain each end is a free end of now, and whether it is that
    // chain's end (not its start); `None` once the end is joined.
    let mut place: Vec<Option<(usize, bool)>> = vec![None; subs.len() * 2];
    // Each chain's subpath and the ends it starts and ends with; a
    // chain joined into another one is gone.
    let mut chains: Vec<Option<(Open, bool)>> = Vec::with_capacity(subs.len());
    let mut chain_ends: Vec<(usize, usize)> = Vec::with_capacity(subs.len());
    for (k, sub) in subs.into_iter().enumerate() {
        if !sub.1 && !sub.0.els.is_empty() {
            place[2 * k] = Some((k, false));
            place[2 * k + 1] = Some((k, true));
        }
        chains.push(Some(sub));
        chain_ends.push((2 * k, 2 * k + 1));
    }
    let mut joints = 0;
    for (_, e1, e2) in pairs {
        let (Some(p1), Some(p2)) = (place[e1], place[e2]) else {
            continue;
        };
        // The chain earlier in the outline takes the other one in.
        let ((i, ei, e1), (j, ej, e2)) = if p1.0 <= p2.0 {
            ((p1.0, p1.1, e1), (p2.0, p2.1, e2))
        } else {
            ((p2.0, p2.1, e2), (p1.0, p1.1, e1))
        };
        joints += 1;
        place[e1] = None;
        place[e2] = None;
        if i == j {
            let Some((sub, _)) = chains[i].take() else {
                continue;
            };
            let (mut o, corner) = close(&sub, mode);
            if let (JoinMode::Fillet(r), Some(c)) = (mode, corner) {
                o = fillet_at(o, true, c, r);
            }
            chains[i] = Some((o, true));
            continue;
        }
        let (Some((a, _)), Some((b, _))) = (chains[i].take(), chains[j].take()) else {
            continue;
        };
        // A ends at its chosen end, B starts at its chosen end.
        let a = if ei { a } else { a.reversed() };
        let b = if ej { b.reversed() } else { b };
        let (mut o, corner) = joint(a, &b, mode);
        if let (JoinMode::Fillet(r), Some(c)) = (mode, corner) {
            o = fillet_at(o, false, c, r);
        }
        chains[i] = Some((o, false));
        // The joined chain runs from A's other end to B's other end.
        let other = |ends: (usize, usize), used: usize| {
            if ends.0 == used {
                ends.1
            } else {
                ends.0
            }
        };
        let (start, end) = (other(chain_ends[i], e1), other(chain_ends[j], e2));
        chain_ends[i] = (start, end);
        place[start] = Some((i, false));
        place[end] = Some((i, true));
    }
    let subs: Vec<(Open, bool)> = chains.into_iter().flatten().collect();
    (to_path(&subs), joints)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Shape as _;

    fn line(a: (f64, f64), b: (f64, f64)) -> BezPath {
        let mut p = BezPath::new();
        p.move_to(a);
        p.line_to(b);
        p
    }

    fn nodes(p: &BezPath) -> Vec<Point> {
        crate::nodes::nodes(p).into_iter().map(|n| n.pos).collect()
    }

    /// Thousands of short curves end to end, in any order and direction,
    /// are one curve at once (#5647): the nearest ends were looked for
    /// anew after every joint, which took minutes.
    #[test]
    fn thousands_of_pieces_join_at_once() {
        let n = 6000usize;
        let at = |k: usize| {
            let t = k as f64 * 0.01;
            Point::new(t.cos() * (50.0 + t), t.sin() * (50.0 + t))
        };
        // The pieces in a mixed order, every third one backwards.
        let mut pieces: Vec<BezPath> = (0..n)
            .map(|k| {
                let k = (k * 3571) % n;
                let (a, b) = (at(k), at(k + 1));
                if k % 3 == 0 {
                    line((b.x, b.y), (a.x, a.y))
                } else {
                    line((a.x, a.y), (b.x, b.y))
                }
            })
            .collect();
        // A closed square among them stays as it is.
        let mut square = BezPath::new();
        square.move_to((500.0, 500.0));
        square.line_to((510.0, 500.0));
        square.line_to((510.0, 510.0));
        square.close_path();
        pieces.insert(7, square);
        let started = std::time::Instant::now();
        let (p, joints) = join_curves(&pieces, JoinMode::Chamfer, 0.001);
        assert!(started.elapsed().as_secs() < 20);
        assert_eq!(joints, n - 1);
        let els = p.elements();
        assert_eq!(els.iter().filter(|e| matches!(e, PathEl::MoveTo(_))).count(), 2);
        assert_eq!(els.iter().filter(|e| matches!(e, PathEl::ClosePath)).count(), 1);
        // One curve from the first point to the last, every node kept.
        let ns = nodes(&p);
        assert_eq!(ns.len(), n + 1 + 3);
        let ends = [at(0), at(n)];
        let open: Vec<Point> = ns
            .iter()
            .copied()
            .filter(|q| ends.iter().any(|e| (*e - *q).hypot() < 1e-9))
            .collect();
        assert_eq!(open.len(), 2);
    }

    /// The nearest ends join first, whatever the order of the curves.
    #[test]
    fn the_nearest_ends_join_first() {
        // B's start is 1 from A's end, C's start 0.5 from it.
        let a = line((0.0, 0.0), (10.0, 0.0));
        let b = line((11.0, 0.0), (20.0, 0.0));
        let c = line((10.0, 0.5), (10.0, 9.0));
        let (p, n) = join_curves(&[a, b, c], JoinMode::Chamfer, 2.0);
        // A joins C; B's start then has no free end within the gap.
        assert_eq!(n, 1);
        let ns = nodes(&p);
        assert_eq!(
            ns[..4],
            [
                Point::new(0.0, 0.0),
                Point::new(10.0, 0.0),
                Point::new(10.0, 0.5),
                Point::new(10.0, 9.0)
            ]
        );
    }

    #[test]
    fn extend_meets_at_the_corner() {
        // Two lines that would meet at (10, 0).
        let a = line((0.0, 0.0), (8.0, 0.0));
        let b = line((10.0, 2.0), (10.0, 10.0));
        let (p, n) = join_curves(&[a, b], JoinMode::Extend, 5.0);
        assert_eq!(n, 1);
        assert_eq!(
            nodes(&p),
            vec![
                Point::new(0.0, 0.0),
                Point::new(10.0, 0.0),
                Point::new(10.0, 10.0)
            ]
        );
    }

    #[test]
    fn chamfer_and_bezier_bridge_the_gap() {
        let a = line((0.0, 0.0), (8.0, 0.0));
        let b = line((10.0, 2.0), (10.0, 10.0));
        let (p, _) = join_curves(&[a.clone(), b.clone()], JoinMode::Chamfer, 5.0);
        assert_eq!(nodes(&p).len(), 4);
        let (p, _) = join_curves(&[a, b], JoinMode::Bezier, 5.0);
        assert!(p
            .elements()
            .iter()
            .any(|e| matches!(e, PathEl::CurveTo(..))));
        assert_eq!(nodes(&p).len(), 4);
    }

    #[test]
    fn fillet_rounds_the_extended_corner() {
        let a = line((0.0, 0.0), (8.0, 0.0));
        let b = line((10.0, 2.0), (10.0, 10.0));
        let (p, _) = join_curves(&[a, b], JoinMode::Fillet(3.0), 5.0);
        let ns = nodes(&p);
        assert!(ns.contains(&Point::new(7.0, 0.0)), "{ns:?}");
        assert!(
            ns.iter()
                .any(|q| (*q - Point::new(10.0, 3.0)).hypot() < 1e-9),
            "{ns:?}"
        );
    }

    #[test]
    fn ends_too_far_apart_stay_open_and_one_subpath_closes() {
        let a = line((0.0, 0.0), (8.0, 0.0));
        let b = line((30.0, 2.0), (30.0, 10.0));
        let (p, n) = join_curves(&[a, b], JoinMode::Extend, 5.0);
        assert_eq!(n, 0);
        assert_eq!(
            p.elements()
                .iter()
                .filter(|e| matches!(e, PathEl::MoveTo(_)))
                .count(),
            2
        );
        // An open triangle: its own two ends close it.
        let mut t = BezPath::new();
        t.move_to((0.0, 1.0));
        t.line_to((10.0, 0.0));
        t.line_to((5.0, 8.0));
        t.line_to((0.5, 1.5));
        let (p, n) = join_curves(&[t], JoinMode::Chamfer, 2.0);
        assert_eq!(n, 1);
        assert_eq!(p.elements().last(), Some(&PathEl::ClosePath));
        assert!(p.area().abs() > 30.0);
    }

    #[test]
    fn several_pieces_join_nearest_first_into_one_closed_outline() {
        // Four sides of a square with small gaps at each corner.
        let sides = [
            line((1.0, 0.0), (9.0, 0.0)),
            line((10.0, 1.0), (10.0, 9.0)),
            line((9.0, 10.0), (1.0, 10.0)),
            line((0.0, 9.0), (0.0, 1.0)),
        ];
        let (p, n) = join_curves(&sides, JoinMode::Extend, 3.0);
        assert_eq!(n, 4);
        assert_eq!(
            p.elements()
                .iter()
                .filter(|e| matches!(e, PathEl::MoveTo(_)))
                .count(),
            1
        );
        assert_eq!(p.elements().last(), Some(&PathEl::ClosePath));
        assert!((p.area().abs() - 100.0).abs() < 1e-9, "{p:?}");
    }

    #[test]
    fn closed_and_empty_input_is_kept() {
        let sq = crate::geometry::Rect::new(0.0, 0.0, 5.0, 5.0).to_path(0.01);
        let (p, n) = join_curves(std::slice::from_ref(&sq), JoinMode::Extend, 100.0);
        assert_eq!(n, 0);
        assert!((p.area() - sq.area()).abs() < 1e-9);
        let (p, n) = join_curves(&[], JoinMode::Bezier, f64::NAN);
        assert_eq!(n, 0);
        assert!(p.elements().is_empty());
    }
}
