//! Freehand, Change selected curve (#4852): with the option on the
//! Freehand bar, a stroke drawn from a point of the selected curve to
//! another point of it takes the place of the stretch of curve between
//! them. On a closed curve the shorter way round between the two points
//! goes, so a stroke drawn outside adds to the shape and one drawn inside
//! takes from it (a wedge cut into a circle); on an open curve the part
//! between the two points goes and its two ends stay.

use crate::app::App;
use tracedraw_core::document::ShapeKind;
use tracedraw_core::geometry::{Affine, BezPath, ParamCurve, ParamCurveArclen, PathEl, PathSeg, Point};
use kurbo::ParamCurveNearest;
use tracedraw_core::{Command, ShapeId};

/// A place on a run of segments: the segment's index and where on it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct At {
    seg: usize,
    t: f64,
}

impl At {
    fn key(self) -> f64 {
        self.seg as f64 + self.t
    }
}

/// The segments of one subpath and whether it closes.
struct Sub {
    segs: Vec<PathSeg>,
    closed: bool,
}

fn subpaths(path: &BezPath) -> Vec<Sub> {
    let mut out: Vec<Sub> = Vec::new();
    let mut start = Point::ZERO;
    let mut last = Point::ZERO;
    let mut cur: Vec<PathSeg> = Vec::new();
    let mut flush = |cur: &mut Vec<PathSeg>, closed: bool, out: &mut Vec<Sub>| {
        if !cur.is_empty() {
            out.push(Sub {
                segs: std::mem::take(cur),
                closed,
            });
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
                cur.push(PathSeg::Line(tracedraw_core::geometry::Line::new(last, p)));
                last = p;
            }
            PathEl::QuadTo(a, p) => {
                cur.push(PathSeg::Quad(kurbo::QuadBez::new(last, a, p)));
                last = p;
            }
            PathEl::CurveTo(a, b, p) => {
                cur.push(PathSeg::Cubic(kurbo::CubicBez::new(last, a, b, p)));
                last = p;
            }
            PathEl::ClosePath => {
                if (last - start).hypot() > 1e-9 {
                    cur.push(PathSeg::Line(tracedraw_core::geometry::Line::new(last, start)));
                }
                last = start;
                flush(&mut cur, true, &mut out);
            }
        }
    }
    flush(&mut cur, false, &mut out);
    out
}

/// The nearest place to `p` on `segs`, and its distance.
fn nearest(segs: &[PathSeg], p: Point) -> Option<(At, f64)> {
    segs.iter()
        .enumerate()
        .map(|(i, s)| {
            let n = s.nearest(p, 1e-6);
            (At { seg: i, t: n.t }, n.distance_sq.sqrt())
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

/// The segments from `a` forward to `b`, round the end of a closed run.
fn run(segs: &[PathSeg], closed: bool, a: At, b: At) -> Vec<PathSeg> {
    let mut out = Vec::new();
    let n = segs.len();
    if a.seg == b.seg && a.t <= b.t {
        if b.t - a.t > 1e-9 {
            out.push(segs[a.seg].subsegment(a.t..b.t));
        }
        return out;
    }
    if !closed && a.key() > b.key() {
        return out;
    }
    if a.t < 1.0 - 1e-9 {
        out.push(segs[a.seg].subsegment(a.t..1.0));
    }
    let mut i = (a.seg + 1) % n;
    let mut guard = 0;
    while i != b.seg && guard <= n {
        out.push(segs[i]);
        i = (i + 1) % n;
        guard += 1;
    }
    if b.t > 1e-9 {
        out.push(segs[b.seg].subsegment(0.0..b.t));
    }
    out
}

fn length(segs: &[PathSeg]) -> f64 {
    segs.iter().map(|s| s.arclen(1e-3)).sum()
}

fn reversed(segs: &[PathSeg]) -> Vec<PathSeg> {
    segs.iter().rev().map(|s| s.reverse()).collect()
}

/// `segs` with their first point moved to `a` and their last to `b`.
fn pinned(mut segs: Vec<PathSeg>, a: Point, b: Point) -> Vec<PathSeg> {
    fn set_start(s: &mut PathSeg, p: Point) {
        match s {
            PathSeg::Line(l) => l.p0 = p,
            PathSeg::Quad(q) => q.p0 = p,
            PathSeg::Cubic(c) => c.p0 = p,
        }
    }
    fn set_end(s: &mut PathSeg, p: Point) {
        match s {
            PathSeg::Line(l) => l.p1 = p,
            PathSeg::Quad(q) => q.p2 = p,
            PathSeg::Cubic(c) => c.p3 = p,
        }
    }
    if let Some(f) = segs.first_mut() {
        set_start(f, a);
    }
    if let Some(l) = segs.last_mut() {
        set_end(l, b);
    }
    segs
}

fn push_segs(out: &mut BezPath, segs: &[PathSeg]) {
    for s in segs {
        match *s {
            PathSeg::Line(l) => out.line_to(l.p1),
            PathSeg::Quad(q) => out.quad_to(q.p1, q.p2),
            PathSeg::Cubic(c) => out.curve_to(c.p1, c.p2, c.p3),
        }
    }
}

fn sub_path(out: &mut BezPath, sub: &Sub) {
    if let Some(first) = sub.segs.first() {
        out.move_to(first.start());
        push_segs(out, &sub.segs);
        if sub.closed {
            out.close_path();
        }
    }
}

/// `path` with the stretch between the stroke's two ends replaced by
/// `stroke`, when both ends lie within `reach` of the same subpath of it
/// at two different places; None otherwise. All in one space.
pub fn reshape(path: &BezPath, stroke: &BezPath, reach: f64) -> Option<BezPath> {
    let stroke_segs: Vec<PathSeg> = stroke.segments().collect();
    let (s, e) = (stroke_segs.first()?.start(), stroke_segs.last()?.end());
    if length(&stroke_segs) <= reach.max(1e-6) {
        return None;
    }
    let subs = subpaths(path);
    // The subpath whose nearest points to both ends lie within reach.
    let (which, a, b) = subs
        .iter()
        .enumerate()
        .filter_map(|(k, sub)| {
            let (a, da) = nearest(&sub.segs, s)?;
            let (b, db) = nearest(&sub.segs, e)?;
            (da <= reach && db <= reach).then_some((k, a, b, da + db))
        })
        .min_by(|x, y| x.3.total_cmp(&y.3))
        .map(|(k, a, b, _)| (k, a, b))?;
    let sub = &subs[which];
    let pa = sub.segs[a.seg].eval(a.t);
    let pb = sub.segs[b.seg].eval(b.t);
    if (pa - pb).hypot() <= reach * 0.5 {
        return None;
    }
    let new_sub = if sub.closed {
        // Keep the longer way round; the stroke goes the other.
        let ab = run(&sub.segs, true, a, b);
        let ba = run(&sub.segs, true, b, a);
        let mut segs = if length(&ab) < length(&ba) {
            // a -> b goes: keep b -> a, then the stroke a -> b.
            let mut v = ba;
            v.extend(pinned(stroke_segs, pa, pb));
            v
        } else {
            // b -> a goes: keep a -> b, then the stroke backwards b -> a.
            let mut v = ab;
            v.extend(pinned(reversed(&stroke_segs), pb, pa));
            v
        };
        segs.retain(|s| s.arclen(1e-3) > 1e-9);
        Sub { segs, closed: true }
    } else {
        let (lo, hi, forward) = if a.key() <= b.key() {
            (a, b, true)
        } else {
            (b, a, false)
        };
        let (plo, phi) = if forward { (pa, pb) } else { (pb, pa) };
        let start = At { seg: 0, t: 0.0 };
        let end = At {
            seg: sub.segs.len() - 1,
            t: 1.0,
        };
        let mut segs = run(&sub.segs, false, start, lo);
        let middle = if forward {
            stroke_segs
        } else {
            reversed(&stroke_segs)
        };
        segs.extend(pinned(middle, plo, phi));
        segs.extend(run(&sub.segs, false, hi, end));
        segs.retain(|s| s.arclen(1e-3) > 1e-9);
        Sub {
            segs,
            closed: false,
        }
    };
    if new_sub.segs.is_empty() {
        return None;
    }
    let mut out = BezPath::new();
    for (k, sub) in subs.iter().enumerate() {
        sub_path(&mut out, if k == which { &new_sub } else { sub });
    }
    Some(out)
}

impl App {
    /// The selected curve a freehand stroke may change: the one selected
    /// object, a curve, when the bar's option is on.
    pub fn freehand_reshape_target(&self) -> Option<ShapeId> {
        if !self.settings.curves.freehand_edit_selected || self.selection.len() != 1 {
            return None;
        }
        let s = self.doc().shape_on_page(self.selection[0])?;
        // A rectangle, ellipse or polygon too, with the option (#5368).
        let shape = self.settings.curves.freehand_edit_shapes
            && matches!(
                s.kind,
                ShapeKind::Rect { .. } | ShapeKind::Ellipse { .. } | ShapeKind::Polygon { .. }
            );
        (matches!(s.kind, ShapeKind::Path { .. }) || shape).then_some(s.id)
    }

    /// The freehand `stroke` (page space) changes the selected curve as
    /// [`reshape`] says, as one undo step; false when it does not reach
    /// it at two places, and the stroke is then drawn as a new line.
    pub fn reshape_selected_with(&mut self, stroke: &BezPath) -> bool {
        let Some(id) = self.freehand_reshape_target() else {
            return false;
        };
        let doc = self.doc();
        let Some(shape) = doc.shape_on_page(id) else {
            return false;
        };
        // A rectangle, ellipse or polygon is changed as its outline, and
        // becomes a curve in the same step (#5368).
        let (path, closed) = match &shape.kind {
            ShapeKind::Path { path, closed } => (path.clone(), *closed),
            ShapeKind::Rect { .. } | ShapeKind::Ellipse { .. } | ShapeKind::Polygon { .. } => {
                (shape.local_path(), true)
            }
            _ => return false,
        };
        let (path, closed) = (&path, &closed);
        let to_page = doc.parent_transform(id).unwrap_or(Affine::IDENTITY) * shape.transform;
        if to_page.determinant().abs() < 1e-12 {
            return false;
        }
        let reach = self.curve_end_reach_px() / self.view.zoom.max(1e-6) as f64;
        let closed = *closed;
        let Some(new) = reshape(&(to_page * path.clone()), stroke, reach) else {
            return false;
        };
        let kind = ShapeKind::Path {
            path: to_page.inverse() * new,
            closed,
        };
        match self
            .engine
            .run_with_label(&Command::SetShapeKind { shape: id, kind }, "Freehand")
        {
            Ok(_) => {
                self.node_selection.clear();
                true
            }
            Err(e) => {
                self.status = e.to_string();
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::geometry::Shape as _;

    fn square() -> BezPath {
        let mut p = BezPath::new();
        p.move_to((0.0, 0.0));
        p.line_to((100.0, 0.0));
        p.line_to((100.0, 100.0));
        p.line_to((0.0, 100.0));
        p.close_path();
        p
    }

    fn polyline(points: &[(f64, f64)]) -> BezPath {
        let mut p = BezPath::new();
        p.move_to(points[0]);
        for q in &points[1..] {
            p.line_to(*q);
        }
        p
    }

    #[test]
    fn a_stroke_inside_a_closed_curve_cuts_into_it_and_one_outside_adds_to_it() {
        // From the top side to the top side, dipping down to the middle:
        // a wedge out of the square.
        let cut = polyline(&[(30.0, 99.0), (50.0, 50.0), (70.0, 101.0)]);
        let out = reshape(&square(), &cut, 3.0).expect("reshaped");
        let area = out.area().abs();
        assert!((area - (10_000.0 - 0.5 * 40.0 * 50.0)).abs() < 1.0, "{area}");
        assert!(!out.contains((50.0, 80.0).into()));
        assert!(out.contains((50.0, 20.0).into()));
        // Out above the top side: a peak on it.
        let bump = polyline(&[(30.0, 100.0), (50.0, 150.0), (70.0, 100.0)]);
        let out = reshape(&square(), &bump, 3.0).expect("reshaped");
        assert!((out.area().abs() - (10_000.0 + 0.5 * 40.0 * 50.0)).abs() < 1.0);
        assert!(out.contains((50.0, 120.0).into()));
        // Round a corner: the shorter way round goes, whichever way the
        // stroke was drawn.
        let corner = polyline(&[(100.0, 80.0), (80.0, 80.0), (80.0, 100.0)]);
        let out = reshape(&square(), &corner, 3.0).expect("reshaped");
        assert!((out.area().abs() - (10_000.0 - 400.0)).abs() < 1.0);
        assert!(!out.contains((90.0, 90.0).into()));
    }

    #[test]
    fn a_stroke_on_an_open_curve_replaces_the_part_between_its_ends() {
        let line = polyline(&[(0.0, 0.0), (100.0, 0.0)]);
        let detour = polyline(&[(70.0, 1.0), (50.0, 30.0), (30.0, -1.0)]);
        let out = reshape(&line, &detour, 3.0).expect("reshaped");
        let pts: Vec<Point> = out
            .elements()
            .iter()
            .filter_map(|e| match e {
                PathEl::MoveTo(p) | PathEl::LineTo(p) => Some(*p),
                _ => None,
            })
            .collect();
        assert_eq!(pts.first(), Some(&Point::new(0.0, 0.0)));
        assert_eq!(pts.last(), Some(&Point::new(100.0, 0.0)));
        assert!(pts.contains(&Point::new(50.0, 30.0)), "{pts:?}");
        // The ends pinned on the curve, in order along it.
        assert!(pts.contains(&Point::new(30.0, 0.0)) && pts.contains(&Point::new(70.0, 0.0)));
        let i30 = pts.iter().position(|p| *p == Point::new(30.0, 0.0));
        let i70 = pts.iter().position(|p| *p == Point::new(70.0, 0.0));
        assert!(i30 < i70);
    }

    #[test]
    fn a_stroke_that_does_not_reach_the_curve_twice_changes_nothing() {
        let far = polyline(&[(30.0, 99.0), (50.0, 50.0), (60.0, 60.0)]);
        assert!(reshape(&square(), &far, 3.0).is_none());
        let tiny = polyline(&[(30.0, 100.0), (31.0, 100.0)]);
        assert!(reshape(&square(), &tiny, 3.0).is_none());
    }

    #[test]
    fn with_the_option_on_a_freehand_stroke_changes_the_selected_curve() {
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Path {
                path: square(),
                closed: true,
            })
            .expect("square");
        app.select(vec![id]);
        let cut = polyline(&[(30.0, 100.0), (50.0, 50.0), (70.0, 100.0)]);
        assert!(!app.reshape_selected_with(&cut), "off by default");
        app.settings.curves.freehand_edit_selected = true;
        let before = app.doc().shape_on_page(id).expect("s").page_path().area().abs();
        assert!(app.reshape_selected_with(&cut));
        let after = app.doc().shape_on_page(id).expect("s").page_path().area().abs();
        assert!((before - after - 1000.0).abs() < 1.0, "{before} {after}");
        app.undo();
        let back = app.doc().shape_on_page(id).expect("s").page_path().area().abs();
        assert!((back - before).abs() < 1e-6, "one undo step");
    }

    /// #5368: with "Also rectangles and ellipses", the stroke changes a
    /// rectangle too, which becomes a curve in the same undo step; off,
    /// the rectangle is left alone.
    #[test]
    fn a_freehand_stroke_changes_a_rectangle_when_asked() {
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(0.0, 0.0, 100.0, 100.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.select(vec![id]);
        app.settings.curves.freehand_edit_selected = true;
        let cut = polyline(&[(30.0, 100.0), (50.0, 50.0), (70.0, 100.0)]);
        assert!(!app.reshape_selected_with(&cut), "only curves by default");
        app.settings.curves.freehand_edit_shapes = true;
        let before = app.doc().shape_on_page(id).expect("s").page_path().area().abs();
        assert!(app.reshape_selected_with(&cut));
        let s = app.doc().shape_on_page(id).expect("s");
        assert!(matches!(s.kind, ShapeKind::Path { closed: true, .. }), "now a curve");
        let after = s.page_path().area().abs();
        assert!((before - after - 1000.0).abs() < 1.0, "{before} {after}");
        app.undo();
        let s = app.doc().shape_on_page(id).expect("s");
        assert!(matches!(s.kind, ShapeKind::Rect { .. }), "one undo step");
    }
}
