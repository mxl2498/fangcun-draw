//! The Shape Builder tool (#1149): with overlapping objects selected,
//! each part of the drawing they cut each other into (a place inside the
//! same objects and outside the others) lights up under the pointer, and
//! a drag across parts merges the parts it crossed into one new object,
//! cut out of the objects they came from. Alt+drag (Option on macOS)
//! takes the parts away instead. A click on a part makes it an object of
//! its own; a click with nothing selected selects. See
//! docs/behavior/shape-builder.md.

use crate::app::{App, Drag};
use crate::tools::Tool;
use egui::{Color32, Modifiers, Painter, PointerButton, Response};
use tracedraw_core::geometry::{Affine, BezPath, ParamCurve as _, Point, Shape as _};
use tracedraw_core::shaping::{onto_sources, overlay, overlay_parts, Op};
use tracedraw_core::{Command, Shape, ShapeId, ShapeKind};

/// The tool's state: the parts the drag has crossed so far, on the page,
/// and the part under the pointer, kept while the drawing and the
/// selection stay as they are.
#[derive(Default)]
pub struct Builder {
    pub parts: Vec<BezPath>,
    /// Alt was held during the drag: the parts go instead of merging.
    pub remove: bool,
    /// The property bar's Delete mode: a drag or a click takes the parts
    /// away, and Alt merges them (#3220).
    pub delete_mode: bool,
    /// The property bar's Keep Originals: a merge makes the new object
    /// and leaves the objects it came from as they were (#3220).
    pub keep_originals: bool,
    /// The steps the tool made since it was chosen or since the last
    /// Accept, for Cancel to undo (#3220).
    pub session_steps: usize,
    /// The property bar's Use Guidelines, off by default: the guidelines
    /// shown cut the objects into parts too, and stay as they are
    /// (#3558).
    pub use_guides: bool,
    /// The property bar's Use Grid, off by default: the document grid's
    /// lines cut the objects into parts as guidelines do, and its cells
    /// are parts of their own (#4390).
    pub use_grid: bool,
    /// The property bar's Use Page, off by default: the page's edges cut
    /// the objects into parts as guidelines do, and the page is a part
    /// of its own with nothing selected (#4458).
    pub use_page: bool,
    /// Alt was held during the drag (not only the Delete mode): a drag
    /// over lines deletes their segments (#4079).
    pub alt: bool,
    /// While set, Segment Delete works on these objects alone: the
    /// Shape Builder's Alt deletes segments of the selection only.
    pub segment_scope: Option<Vec<ShapeId>>,
    /// The property bar's Remove Leftovers, off by default: Accept
    /// deletes what is left of the objects and lines the merges since the
    /// tool was chosen used, so only the shapes built stay (#4123).
    pub remove_leftovers: bool,
    /// The objects and lines the merges since the tool was chosen (or
    /// the last Accept) cut, and the objects they made (#4123).
    pub session_sources: Vec<ShapeId>,
    pub session_made: Vec<ShapeId>,
    /// The fill the shapes it builds get, chosen in the tool's right-click
    /// menu (#4744); None: the fill of the object they came from.
    pub fill: Option<tracedraw_core::Fill>,
    /// Their outline likewise; `Some(None)`: no outline (#4744).
    pub outline: Option<Option<tracedraw_core::Stroke>>,
    /// The property bar's Segments only, off by default: a drag or a
    /// click works on the segments of the outlines between their
    /// crossings and never on areas, so a small slip of the pointer
    /// cannot merge or take away a part (#4746). Add copies the segments
    /// into a new line, Delete takes them away; Alt does the other one.
    pub segment_mode: bool,
    hover: std::cell::RefCell<Option<Hover>>,
}

struct Hover {
    key: (u64, Vec<ShapeId>, bool, bool, bool),
    part: BezPath,
}

/// One object the tool works on: its area on the page and the transform
/// from its own space to the page.
pub struct Piece {
    pub id: ShapeId,
    pub area: BezPath,
    pub to_page: Affine,
}

/// The two ends of a one-run line.
fn line_ends(path: &BezPath) -> Option<(Point, Point)> {
    let mut segs = path.segments();
    let first = segs.next()?;
    let last = path.segments().last()?;
    Some((first.start(), last.end()))
}

/// `a` and `b` are the same stretch of line, either way round.
fn same_line(a: &BezPath, b: &BezPath) -> bool {
    let (Some((a0, a1)), Some((b0, b1))) = (line_ends(a), line_ends(b)) else {
        return false;
    };
    let near = |p: Point, q: Point| (p - q).hypot() < 1e-6;
    let mid = |p: &BezPath| p.segments().next().map(|s| s.eval(0.5));
    let same_mid = match (mid(a), mid(b), b.segments().last().map(|s| s.eval(0.5))) {
        (Some(m), Some(n), Some(o)) => near(m, n) || near(m, o),
        _ => false,
    };
    ((near(a0, b0) && near(a1, b1)) || (near(a0, b1) && near(a1, b0))) && same_mid
}

/// `path` run the other way.
fn reversed_line(path: &BezPath) -> BezPath {
    let segs: Vec<_> = path.segments().collect();
    let mut out = BezPath::new();
    for (i, seg) in segs.iter().rev().enumerate() {
        let seg = seg.reverse();
        if i == 0 {
            out.move_to(seg.start());
        }
        match seg {
            tracedraw_core::geometry::PathSeg::Line(l) => out.line_to(l.p1),
            tracedraw_core::geometry::PathSeg::Quad(q) => out.quad_to(q.p1, q.p2),
            tracedraw_core::geometry::PathSeg::Cubic(c) => out.curve_to(c.p1, c.p2, c.p3),
        }
    }
    out
}

/// `b` added to the end of `a` (its first point dropped, as it is
/// where `a` ends).
fn append_line(a: &mut BezPath, b: &BezPath) {
    for seg in b.segments() {
        match seg {
            tracedraw_core::geometry::PathSeg::Line(l) => a.line_to(l.p1),
            tracedraw_core::geometry::PathSeg::Quad(q) => a.quad_to(q.p1, q.p2),
            tracedraw_core::geometry::PathSeg::Cubic(c) => a.curve_to(c.p1, c.p2, c.p3),
        }
    }
}

/// Lines that meet end to end joined into one (either way round), each
/// keeping the object of its first piece (#4746).
fn chain_lines(lines: Vec<(Shape, BezPath)>) -> Vec<(Shape, BezPath)> {
    let near = |p: Point, q: Point| (p - q).hypot() < 1e-6;
    let mut left: Vec<(Shape, BezPath)> = lines
        .into_iter()
        .filter(|(_, l)| line_ends(l).is_some())
        .collect();
    let mut out = Vec::new();
    while !left.is_empty() {
        let (src, mut path) = left.remove(0);
        while let Some((s0, s1)) = line_ends(&path) {
            if near(s0, s1) {
                break;
            }
            let mut joined = false;
            for i in 0..left.len() {
                let Some((b0, b1)) = line_ends(&left[i].1) else {
                    continue;
                };
                if near(s1, b0) {
                    let (_, b) = left.remove(i);
                    append_line(&mut path, &b);
                } else if near(s1, b1) {
                    let (_, b) = left.remove(i);
                    append_line(&mut path, &reversed_line(&b));
                } else if near(s0, b1) {
                    let (_, b) = left.remove(i);
                    let mut front = b;
                    append_line(&mut front, &path);
                    path = front;
                } else if near(s0, b0) {
                    let (_, b) = left.remove(i);
                    let mut front = reversed_line(&b);
                    append_line(&mut front, &path);
                    path = front;
                } else {
                    continue;
                }
                joined = true;
                break;
            }
            if !joined {
                break;
            }
        }
        out.push((src, path));
    }
    out
}

/// Whether `p` lies inside `path`, read with the even-odd rule.
fn inside(path: &BezPath, p: Point) -> bool {
    path.bounding_box().contains(p) && path.winding(p) % 2 != 0
}

/// `path` flattened once into straight lines, as the overlay flattens
/// it. The parts are worked out from these, so two parts that share an
/// edge share its points exactly and merge with no seam; the curves are
/// laid back onto the objects at the end. Parts cut from the curves
/// themselves each flattened their stretch of a shared arc a little
/// differently, and the merge kept a zigzag of short pieces along it
/// (#4123: dozens of nodes on a circle merged with a square).
pub fn polygon(path: &BezPath) -> BezPath {
    let mut out = BezPath::new();
    for c in tracedraw_core::shaping::contours(path) {
        let mut pts = c.into_iter().map(|[x, y]| Point::new(x, y));
        let Some(first) = pts.next() else {
            continue;
        };
        out.move_to(first);
        for q in pts {
            out.line_to(q);
        }
        out.close_path();
    }
    out
}

/// The part of the drawing the `areas` cut each other into that holds
/// `p`: inside the areas that hold `p`, outside the others, the one
/// piece of that place around `p`. None outside every area or on an edge.
pub fn part_at(areas: &[BezPath], p: Point) -> Option<BezPath> {
    let (ins, outs): (Vec<&BezPath>, Vec<&BezPath>) = areas.iter().partition(|a| inside(a, p));
    let (first, rest) = ins.split_first()?;
    let mut part = (*first).clone();
    for a in rest {
        part = overlay(&part, a, Op::Intersect);
    }
    for a in outs {
        let b = part.bounding_box();
        if b.intersect(a.bounding_box()).area() <= 0.0 {
            continue;
        }
        part = overlay(&part, a, Op::Trim);
    }
    let piece = overlay_parts(&part, &BezPath::new(), Op::Weld)
        .into_iter()
        .find(|piece| inside(piece, p))?;
    // Laid back onto the objects, so a curve cut by an object that does
    // not bound the part is one piece again (#3587).
    let sources: Vec<&BezPath> = areas.iter().collect();
    Some(onto_sources(&piece, &sources))
}

/// The width open curves are thickened to when they cut parts: thin
/// enough that a part reaches the curve, wide enough to cut.
const OPEN_CUT: f64 = 0.002;

/// The piece of `area` around `p` left once it is split along the open
/// curves `open`.
fn cut_by_open(area: BezPath, open: &[BezPath], p: Point) -> Option<BezPath> {
    // The area is split along the curves all at once. Cut out one after
    // another as thin strips, the first left a slit in the area that the
    // next one crossed, and two curves crossing twice made their room or
    // not by the order they were picked in (#6047).
    let runs: Vec<BezPath> = open_runs_chained(open)
        .into_iter()
        .filter(|o| {
            let reach = o.bounding_box().inflate(OPEN_CUT, OPEN_CUT);
            reach.intersect(area.bounding_box()).area() > 0.0
        })
        .collect();
    // A chain that came back to its start is a ring: the place inside it
    // or outside it, as `p` lies.
    let (rings, runs): (Vec<BezPath>, Vec<BezPath>) = runs
        .into_iter()
        .partition(|r| r.elements().last() == Some(&kurbo::PathEl::ClosePath));
    let mut piece = area;
    for ring in &rings {
        let op = if inside(ring, p) { Op::Intersect } else { Op::Trim };
        piece = overlay_parts(&piece, ring, op)
            .into_iter()
            .find(|q| inside(q, p))?;
    }
    if runs.is_empty() {
        return Some(piece);
    }
    tracedraw_core::shaping::slice_open(&piece, &runs)
        .into_iter()
        .find(|q| inside(q, p))
}

/// The runs of the open curves `open`, those that meet end to end joined
/// into one, closed where a chain comes back to its start. Two curves
/// that only touch at their ends (the halves of a curve drawn with
/// Symmetry, meeting on its line) thickened apart had their round ends
/// lying exactly on each other, and the overlay read the ring they make
/// as open: the room inside them was no part (#6002).
fn open_runs_chained(open: &[BezPath]) -> Vec<BezPath> {
    let mut runs = Vec::new();
    for o in open {
        let mut run = BezPath::new();
        for el in o.elements() {
            if matches!(el, kurbo::PathEl::MoveTo(_)) && run.elements().len() > 1 {
                runs.push(std::mem::take(&mut run));
            } else if matches!(el, kurbo::PathEl::MoveTo(_)) {
                run = BezPath::new();
            }
            if !matches!(el, kurbo::PathEl::ClosePath) {
                run.push(*el);
            }
        }
        if run.elements().len() > 1 {
            runs.push(run);
        }
    }
    if runs.len() < 2 {
        return runs;
    }
    let near = |p: Point, q: Point| (p - q).hypot() < 1e-6;
    let mut left = runs;
    let mut out = Vec::new();
    while !left.is_empty() {
        let mut path = left.remove(0);
        while let Some((s0, s1)) = line_ends(&path) {
            if near(s0, s1) {
                break;
            }
            let found = left.iter().position(|b| {
                line_ends(b).is_some_and(|(b0, b1)| {
                    near(s1, b0) || near(s1, b1) || near(s0, b0) || near(s0, b1)
                })
            });
            let Some(i) = found else { break };
            let b = left.remove(i);
            let (b0, b1) = line_ends(&b).expect("ends");
            if near(s1, b0) {
                append_line(&mut path, &b);
            } else if near(s1, b1) {
                append_line(&mut path, &reversed_line(&b));
            } else {
                let mut front = if near(s0, b1) { b } else { reversed_line(&b) };
                append_line(&mut front, &path);
                path = front;
            }
        }
        if line_ends(&path).is_some_and(|(s0, s1)| near(s0, s1)) && path.segments().count() > 1 {
            path.close_path();
        }
        out.push(path);
    }
    out
}

/// `part` grown by `d` on every side, its corners kept sharp.
fn grown(part: &BezPath, d: f64) -> BezPath {
    let style = kurbo::Stroke::new(2.0 * d).with_join(kurbo::Join::Miter);
    let rim = kurbo::stroke(part.iter(), &style, &kurbo::StrokeOpts::default(), 1e-5);
    overlay(part, &rim, Op::Weld)
}

/// The room around `p` that the open curves `open` and the edges of the
/// objects `areas` close in on every side (a cell of a grid of lines,
/// #3814; the hole in the middle of a ring of overlapping circles, or a
/// place shut in by objects and lines together, #5296), with the
/// guidelines `lines` as walls too (#4681: a curve crossed by
/// guidelines); None when `p` is not closed in. `p` must lie outside
/// every area.
fn closed_in(
    areas: &[BezPath],
    open: &[BezPath],
    lines: &[tracedraw_core::document::GuideLine],
    p: Point,
) -> Option<BezPath> {
    let b = open
        .iter()
        .chain(areas)
        .map(|o| o.bounding_box())
        .reduce(|a, b| a.union(b))?
        .inflate(1.0, 1.0);
    if !b.contains(p) {
        return None;
    }
    let mut piece = if lines.is_empty() {
        b.to_path(1e-3)
    } else {
        cell_at(b, lines, p)?
    };
    for a in areas {
        if a.bounding_box().intersect(piece.bounding_box()).area() <= 0.0 {
            continue;
        }
        piece = overlay_parts(&piece, a, Op::Trim)
            .into_iter()
            .find(|q| inside(q, p))?;
    }
    let piece = cut_by_open(piece, open, p)?;
    let pb = piece.bounding_box();
    let touches = pb.x0 <= b.x0 + 1e-6
        || pb.y0 <= b.y0 + 1e-6
        || pb.x1 >= b.x1 - 1e-6
        || pb.y1 >= b.y1 - 1e-6;
    (!touches).then_some(piece)
}

/// The room around `p` that the guidelines `lines` close in on every
/// side, as far as `bounds` (which must hold every crossing of them);
/// None when `p` is on a line or its room is open on a side (#4123:
/// guidelines alone make parts).
pub fn guide_room(
    lines: &[tracedraw_core::document::GuideLine],
    bounds: tracedraw_core::geometry::Rect,
    p: Point,
) -> Option<BezPath> {
    let cell = cell_at(bounds, lines, p)?;
    let b = cell.bounding_box();
    let open = b.x0 <= bounds.x0 + 1e-6
        || b.y0 <= bounds.y0 + 1e-6
        || b.x1 >= bounds.x1 - 1e-6
        || b.y1 >= bounds.y1 - 1e-6;
    (!open).then_some(cell)
}

/// [`part_at`] with `lines` cutting the areas too: the part is kept to
/// the side of every line that `p` is on. None on a line. Selected open
/// curves `open` cut the parts as well, and the rooms they close in on
/// every side are parts of their own (#3814).
pub fn part_at_cut(
    areas: &[BezPath],
    lines: &[tracedraw_core::document::GuideLine],
    open: &[BezPath],
    p: Point,
) -> Option<BezPath> {
    let part = match part_at(areas, p) {
        Some(part) if !open.is_empty() => cut_by_open(part, open, p)?,
        Some(part) => part,
        // Outside every object: a place the objects and the open curves
        // close in together is a part too (#5296).
        None if areas.iter().any(|a| inside(a, p)) => return None,
        None => closed_in(areas, open, lines, p)?,
    };
    if lines.is_empty() {
        return Some(part);
    }
    let cell = cell_at(part.bounding_box().inflate(10.0, 10.0), lines, p)?;
    part_in_cell(&part, &cell, p)
}

/// The piece of `part` inside `cell` that holds `p`.
pub(crate) fn part_in_cell(part: &BezPath, cell: &BezPath, p: Point) -> Option<BezPath> {
    overlay_parts(part, cell, Op::Intersect)
        .into_iter()
        .find(|piece| inside(piece, p))
}

/// The room around `p` inside `bounds` that `lines` leave it, as a
/// closed outline: `bounds` cut by each line, the side `p` is on kept.
/// None when `p` is on a line or nothing is left.
pub(crate) fn cell_at(
    bounds: tracedraw_core::geometry::Rect,
    lines: &[tracedraw_core::document::GuideLine],
    p: Point,
) -> Option<BezPath> {
    let mut poly = vec![
        Point::new(bounds.x0, bounds.y0),
        Point::new(bounds.x1, bounds.y0),
        Point::new(bounds.x1, bounds.y1),
        Point::new(bounds.x0, bounds.y1),
    ];
    for line in lines {
        let side = line.distance(p);
        if side.abs() < 1e-9 {
            return None;
        }
        // Signed so that the side of `p` is positive.
        let d = |q: Point| line.distance(q) * side.signum();
        let mut out = Vec::with_capacity(poly.len() + 1);
        for i in 0..poly.len() {
            let a = poly[i];
            let b = poly[(i + 1) % poly.len()];
            let (da, db) = (d(a), d(b));
            if da >= 0.0 {
                out.push(a);
            }
            if (da >= 0.0) != (db >= 0.0) {
                out.push(a.lerp(b, da / (da - db)));
            }
        }
        if out.len() < 3 {
            return None;
        }
        poly = out;
    }
    let mut path = BezPath::new();
    path.move_to(poly[0]);
    for q in &poly[1..] {
        path.line_to(*q);
    }
    path.close_path();
    Some(path)
}

/// The parts crossed merged into one area, its curves those of the
/// `areas` the parts were cut from: each part has nodes where the others
/// cut it, and the merge kept them where the cut was gone, a curve in
/// many short pieces (#3587).
pub fn merged(parts: &[BezPath], areas: &[BezPath]) -> BezPath {
    // Each part is worked out on its own, and the edge two parts share
    // came out a hair different in each (millionths of a mm): the weld
    // then kept that edge as a line across the new object, or a step in
    // its outline (#5359). Points that close are made one before each
    // weld.
    let mut snap = Snap::default();
    let parts: Vec<BezPath> = parts.iter().map(|p| snap.path(p)).collect();
    let mut it = parts.iter();
    let Some(first) = it.next() else {
        return BezPath::new();
    };
    let all = it.fold(snap.path(&overlay(first, &BezPath::new(), Op::Weld)), |acc, p| {
        snap.path(&overlay(&acc, p, Op::Weld))
    });
    if all.elements().is_empty() || areas.is_empty() {
        return all;
    }
    let sources: Vec<&BezPath> = areas.iter().collect();
    onto_sources(&all, &sources)
}

/// Points of the parts closer than [`SNAP`] made one (the first one met
/// stands for the others), so an edge two parts share is the same edge
/// in both (#5359).
#[derive(Default)]
struct Snap {
    cells: std::collections::HashMap<(i64, i64), Vec<Point>>,
}

/// How near two points of the parts are to be one point, mm.
const SNAP: f64 = 1e-5;

impl Snap {
    fn point(&mut self, p: Point) -> Point {
        if !(p.x.is_finite() && p.y.is_finite()) {
            return p;
        }
        let (cx, cy) = ((p.x / SNAP).floor() as i64, (p.y / SNAP).floor() as i64);
        for dx in -1..=1 {
            for dy in -1..=1 {
                if let Some(v) = self.cells.get(&(cx + dx, cy + dy)) {
                    if let Some(q) = v.iter().find(|q| (**q - p).hypot() < SNAP) {
                        return *q;
                    }
                }
            }
        }
        self.cells.entry((cx, cy)).or_default().push(p);
        p
    }

    fn path(&mut self, path: &BezPath) -> BezPath {
        use tracedraw_core::geometry::PathEl;
        let mut out = BezPath::new();
        for el in path.elements() {
            match *el {
                PathEl::MoveTo(p) => out.move_to(self.point(p)),
                PathEl::LineTo(p) => out.line_to(self.point(p)),
                PathEl::QuadTo(c, p) => out.quad_to(c, self.point(p)),
                PathEl::CurveTo(c1, c2, p) => out.curve_to(c1, c2, self.point(p)),
                PathEl::ClosePath => out.close_path(),
            }
        }
        out
    }
}

/// Whether `s` is an open curve that cuts parts (#3814), not locked: a
/// curve left open, or an ellipse made an open arc. The arcs were left
/// out with neither the closed shapes nor the open curves, so crossing
/// arcs made no parts (#6274).
fn open_curve(s: &Shape) -> bool {
    !s.locked && s.kind.is_open_curve()
}

/// Whether the tool can cut `s`: a closed curve, rectangle, ellipse, pie
/// or polygon, not locked. A pie (an ellipse cut to a slice) is closed:
/// it was left out with the arcs, so pies made no parts (#6169).
fn usable(s: &Shape) -> bool {
    !s.locked
        && match &s.kind {
            ShapeKind::Path { closed, .. } => *closed,
            ShapeKind::Rect { .. } | ShapeKind::Polygon { .. } => true,
            ShapeKind::Ellipse { arc, .. } => arc.as_ref().is_none_or(|a| a.pie),
            // A clip frame lends its frame's outline: parts can be made
            // from it, but the clip frame itself is never cut (#4558).
            ShapeKind::ClipFrame { frame, .. } => usable(frame),
            _ => false,
        }
}

/// A clip frame: its outline makes parts, it is left as it is (#4558).
fn is_clip_frame(s: &Shape) -> bool {
    matches!(s.kind, ShapeKind::ClipFrame { .. })
}

impl App {
    /// The selected objects, a selected group standing for the objects in
    /// it (and in the groups inside it): the tool cuts and merges them
    /// where they are, in their group (#4223).
    fn builder_selected(&self) -> Vec<Shape> {
        fn walk(s: Shape, out: &mut Vec<Shape>) {
            match s.kind {
                ShapeKind::Group { children } if !s.locked => {
                    for c in children {
                        walk(c, out);
                    }
                }
                _ => out.push(s),
            }
        }
        let mut out = Vec::new();
        for s in self.selected_shapes() {
            walk(s, &mut out);
        }
        out
    }

    /// The selected objects the Shape Builder works on, bottom first.
    pub fn builder_pieces(&self) -> Vec<Piece> {
        let mut shapes: Vec<Shape> = self.builder_selected().into_iter().filter(usable).collect();
        shapes.sort_by_key(|s| self.z_key(s.id));
        shapes
            .iter()
            .map(|s| {
                let parent = self
                    .doc()
                    .parent_transform(s.id)
                    .unwrap_or(Affine::IDENTITY);
                Piece {
                    id: s.id,
                    area: parent * crate::ops::shaping_area(s),
                    to_page: parent * s.transform,
                }
            })
            .collect()
    }

    /// The selected open curves, on the page: they cut the objects into
    /// parts, and the rooms they close in are parts too (#3814: a grid
    /// of lines made no parts).
    pub fn builder_open_lines(&self) -> Vec<(ShapeId, BezPath)> {
        self.builder_selected()
            .into_iter()
            .filter(open_curve)
            .map(|s| {
                let parent = self
                    .doc()
                    .parent_transform(s.id)
                    .unwrap_or(Affine::IDENTITY);
                (s.id, parent * s.page_path())
            })
            .collect()
    }

    /// Whether the selection gives the tool anything to cut.
    fn builder_has_work(&self) -> bool {
        !self.builder_pieces().is_empty()
            || !self.builder_open_lines().is_empty()
            || !self.builder_lines().is_empty()
    }

    /// How far the rooms of guidelines alone are looked for: far round
    /// the page, so a room between guidelines off the page counts too.
    fn builder_guide_bounds(&self) -> tracedraw_core::geometry::Rect {
        let r = self.page_rect();
        let m = 10.0 * r.width().max(r.height()).max(1.0);
        r.inflate(m, m)
    }

    /// The guidelines that cut the objects with Use Guidelines on: those
    /// the page shows (#3558).
    pub fn builder_lines(&self) -> Vec<tracedraw_core::document::GuideLine> {
        let mut lines = self.builder_lines_off_page();
        if self.builder.use_page {
            use tracedraw_core::document::GuideLine;
            let r = self.page_rect();
            lines.extend([
                GuideLine::Vertical { x: r.x0 },
                GuideLine::Vertical { x: r.x1 },
                GuideLine::Horizontal { y: r.y0 },
                GuideLine::Horizontal { y: r.y1 },
            ]);
        }
        lines
    }

    /// The guidelines and grid lines that cut with the property bar's
    /// choices, without the page's edges.
    fn builder_lines_off_page(&self) -> Vec<tracedraw_core::document::GuideLine> {
        let mut lines = Vec::new();
        if self.builder.use_guides {
            lines = self.shown_guide_lines();
        }
        // Only a grid the page shows cuts, as with guidelines (#4682).
        if self.builder.use_grid && self.show_grid {
            lines.extend(self.builder_grid_lines());
        }
        lines
    }

    /// The document grid's lines over the page and the selected objects,
    /// through the grid's origin at its spacing (#4390). None when the
    /// grid is so fine that more than 400 lines a side would cross them.
    pub fn builder_grid_lines(&self) -> Vec<tracedraw_core::document::GuideLine> {
        let mut r = self.page_rect();
        for q in self.builder_pieces() {
            let b = q.area.bounding_box();
            if [b.x0, b.y0, b.x1, b.y1].iter().all(|v| v.is_finite()) {
                r = r.union(b);
            }
        }
        for (_, l) in self.builder_open_lines() {
            let b = l.bounding_box();
            if [b.x0, b.y0, b.x1, b.y1].iter().all(|v| v.is_finite()) {
                r = r.union(b);
            }
        }
        // The part of the window shown too, so the grid cuts off the page
        // as it does on it: lines over the page alone left the places
        // round it with only some of the grid's directions, cells of the
        // wrong shape (#5038). Too many lines that way: the page and the
        // selection only.
        let seen = self
            .view
            .visible_page_rect(self.canvas_rect)
            .intersect(self.builder_guide_bounds());
        if seen.width() > 1e-6 && seen.height() > 1e-6 && seen.union(r) != r {
            let lines = self.builder_grid_lines_over(r.union(seen));
            if !lines.is_empty() {
                return lines;
            }
        }
        self.builder_grid_lines_over(r)
    }

    /// The document grid's lines across `r` (see [`Self::builder_grid_lines`]).
    fn builder_grid_lines_over(
        &self,
        r: tracedraw_core::geometry::Rect,
    ) -> Vec<tracedraw_core::document::GuideLine> {
        use tracedraw_core::document::GuideLine;
        let g = self.doc().metadata.grid;
        let o = self.grid_origin();
        // An angled grid (isometric and the like, from the Grid panel):
        // its own lines, slanted, and its third direction. Only the
        // straight lines of the plain grid cut before (#4743).
        let geom = self.grid_geom();
        if !geom.rectilinear() {
            return angled_grid_lines(&geom, r, self.view.zoom as f64);
        }
        let steps = |lo: f64, hi: f64, step: f64, from: f64| -> Option<Vec<f64>> {
            if !(step.is_finite() && step > 1e-6) {
                return None;
            }
            let a = ((lo - from) / step).floor() as i64;
            let b = ((hi - from) / step).ceil() as i64;
            (b - a <= 400).then(|| (a..=b).map(|k| from + k as f64 * step).collect())
        };
        let (Some(xs), Some(ys)) = (
            steps(r.x0, r.x1, g.spacing_x, o.x),
            steps(r.y0, r.y1, g.spacing_y, o.y),
        ) else {
            return Vec::new();
        };
        xs.into_iter()
            .map(|x| GuideLine::Vertical { x })
            .chain(ys.into_iter().map(|y| GuideLine::Horizontal { y }))
            .collect()
    }

    /// The guidelines the page shows, hidden ones left out: what cuts
    /// the objects for the Shape Builder and Smart Fill with Use
    /// Guidelines on (#3558, #3863).
    pub fn shown_guide_lines(&self) -> Vec<tracedraw_core::document::GuideLine> {
        let mut lines = Vec::new();
        if self.edited_guides_shown() {
            lines.extend(self.page_guides());
        }
        if self.other_guides_shown() {
            lines.extend(self.other_guides_on_page());
        }
        lines
            .into_iter()
            .filter(|g| !g.hidden)
            .map(|g| g.line)
            .collect()
    }

    /// The part under `p`, worked out again only when `p` leaves the one
    /// found last or the drawing or the selection changed.
    pub fn builder_part_at(&self, p: Point) -> Option<BezPath> {
        let key = (
            self.engine.revision(),
            self.selection.clone(),
            self.builder.use_guides,
            self.builder.use_grid && self.show_grid,
            self.builder.use_page,
        );
        if let Some(h) = self.builder.hover.borrow().as_ref() {
            if h.key == key && inside(&h.part, p) {
                return Some(h.part.clone());
            }
        }
        let areas: Vec<BezPath> = self
            .builder_pieces()
            .into_iter()
            .map(|q| polygon(&q.area))
            .collect();
        let open: Vec<BezPath> = self.builder_open_lines().into_iter().map(|(_, o)| o).collect();
        let page = self.page_rect();
        let part = if self.builder.use_page && !page.contains(p) {
            // Off the page, its edges do not run on as lines across the
            // drawing: the part is found without them and the page cut
            // out of it (#5037: the edges cut objects and rooms far off
            // the page).
            let lines = self.builder_lines_off_page();
            let part = self.builder_part_among(&areas, &open, &lines, p)?;
            overlay_parts(&part, &page.to_path(1e-3), Op::Trim)
                .into_iter()
                .find(|q| inside(q, p))?
        } else {
            self.builder_part_among(&areas, &open, &self.builder_lines(), p)?
        };
        *self.builder.hover.borrow_mut() = Some(Hover {
            key,
            part: part.clone(),
        });
        Some(part)
    }

    /// The part under `p` that the selected `areas` and open curves
    /// `open` and the cutting `lines` make.
    fn builder_part_among(
        &self,
        areas: &[BezPath],
        open: &[BezPath],
        lines: &[tracedraw_core::document::GuideLine],
        p: Point,
    ) -> Option<BezPath> {
        // Nothing selected to cut, Use Guidelines on: the rooms the
        // guidelines close in are the parts (#4123).
        let part = if areas.is_empty() && open.is_empty() {
            guide_room(&lines, self.builder_guide_bounds(), p)?
        } else {
            match part_at_cut(&areas, &lines, &open, p) {
                Some(part) => part,
                // Off the selection, the rooms of the guidelines are
                // parts as well, at once, with no click to drop the
                // selection first (#4223).
                None => match self.builder_free_room(&areas, &open, &lines, p) {
                    Some(room) => room,
                    // A place off the objects that the guidelines and
                    // the objects' edges close in together (#4456).
                    None => self.builder_walled_room(&areas, &lines, p)?,
                },
            }
        };
        Some(part)
    }

    /// With Use Guidelines on, the room of the guidelines around `p` when
    /// it lies clear of every selected object `areas`, cut by the selected
    /// open curves `open` that cross it.
    fn builder_free_room(
        &self,
        areas: &[BezPath],
        open: &[BezPath],
        lines: &[tracedraw_core::document::GuideLine],
        p: Point,
    ) -> Option<BezPath> {
        if lines.is_empty() {
            return None;
        }
        let room = guide_room(lines, self.builder_guide_bounds(), p)?;
        let room = if open.is_empty() {
            room
        } else {
            cut_by_open(room, open, p)?
        };
        let b = room.bounding_box();
        let clear = areas.iter().all(|a| {
            a.bounding_box().intersect(b).area() <= 0.0
                || overlay_parts(&room, a, Op::Intersect)
                    .iter()
                    .all(|q| tracedraw_core::shaping::filled_area(q, Default::default()) < 1e-6)
        });
        clear.then_some(room)
    }

    /// With Use Guidelines on, the place around `p`, off every selected
    /// object `areas`, that the guidelines and the objects' edges close in
    /// on every side together: the room of the guidelines with the objects
    /// cut out of it, kept when it does not run out to the far bounds
    /// (#4456: two guidelines across a circle close in its corner).
    fn builder_walled_room(
        &self,
        areas: &[BezPath],
        lines: &[tracedraw_core::document::GuideLine],
        p: Point,
    ) -> Option<BezPath> {
        if lines.is_empty() || areas.is_empty() || areas.iter().any(|a| inside(a, p)) {
            return None;
        }
        let bounds = self.builder_guide_bounds();
        let mut piece = cell_at(bounds, lines, p)?;
        for a in areas {
            if a.bounding_box().intersect(piece.bounding_box()).area() <= 0.0 {
                continue;
            }
            piece = overlay_parts(&piece, a, Op::Trim)
                .into_iter()
                .find(|q| inside(q, p))?;
        }
        let pb = piece.bounding_box();
        let open = pb.x0 <= bounds.x0 + 1e-6
            || pb.y0 <= bounds.y0 + 1e-6
            || pb.x1 >= bounds.x1 - 1e-6
            || pb.y1 >= bounds.y1 - 1e-6;
        (!open).then_some(piece)
    }

    /// `p` is in a room of the guidelines off the selected objects: the
    /// selection is dropped so the room is made as one of guidelines
    /// alone (#4223).
    fn builder_off_selection(&self, p: Point) -> bool {
        if self.selection.is_empty() || self.builder_lines().is_empty() {
            return false;
        }
        let areas: Vec<BezPath> = self
            .builder_pieces()
            .into_iter()
            .map(|q| polygon(&q.area))
            .collect();
        let open: Vec<BezPath> = self.builder_open_lines().into_iter().map(|(_, o)| o).collect();
        if areas.is_empty() && open.is_empty() {
            return false;
        }
        let lines = self.builder_lines();
        if part_at_cut(&areas, &lines, &open, p).is_some() {
            return false;
        }
        // A room the selected open curves cut, or close a place in, is
        // theirs: dropping the selection there dropped the curves too, and
        // the click made the whole room of the guidelines or the page's
        // edges instead of the part the tool showed (#6472).
        let size = |q: &BezPath| tracedraw_core::shaping::filled_area(q, Default::default());
        match (
            self.builder_free_room(&areas, &open, &lines, p),
            self.builder_free_room(&areas, &[], &lines, p),
        ) {
            (Some(cut), Some(whole)) => {
                (size(&cut) - size(&whole)).abs() <= 1e-6 * size(&whole).max(1.0)
            }
            _ => false,
        }
    }

    /// Add the part under `p` to the drag's parts, once.
    fn builder_take(&mut self, p: Point) {
        if self.builder.parts.iter().any(|q| inside(q, p)) {
            return;
        }
        if let Some(part) = self.builder_part_at(p) {
            self.builder.parts.push(part);
        }
    }

    /// An outline of the selection (a line or a closed object) passes
    /// within a few pixels of `p`.
    fn builder_outline_near(&self, p: Point) -> bool {
        use tracedraw_core::geometry::ParamCurveNearest as _;
        let tol = 5.0 / self.view.zoom.max(1e-6) as f64;
        let paths: Vec<BezPath> = self
            .builder_open_lines()
            .into_iter()
            .map(|(_, l)| l)
            .chain(self.builder_pieces().into_iter().map(|q| q.area))
            .collect();
        paths.iter().any(|path| {
            path.bounding_box().inflate(tol, tol).contains(p)
                && path
                    .segments()
                    .any(|seg| seg.nearest(p, 1e-6).distance_sq.sqrt() <= tol)
        })
    }

    /// Alt with the Shape Builder: `f` (a Segment Delete action) on the
    /// selected objects only, a step Cancel takes back (#4079).
    fn builder_segment_delete(&mut self, f: impl FnOnce(&mut App) -> bool) -> bool {
        self.builder.segment_scope = Some(self.selection.clone());
        let done = f(self);
        self.builder.segment_scope = None;
        if done {
            self.builder.session_steps += 1;
        }
        done
    }

    /// The Shape Builder's drag ended (`points`, the pointer's way on the
    /// page). With Alt and no closed object selected (lines alone), the
    /// segments of the lines the drag crossed go, as far as their
    /// crossings, as Segment Delete takes them (#4079); otherwise the
    /// parts crossed merge, or with Alt or Delete go.
    pub fn builder_drag_end(&mut self, points: &[Point]) {
        if self.builder.segment_mode {
            self.builder.parts.clear();
            let pts = points.to_vec();
            if self.builder.remove {
                self.builder_segment_delete(|app| app.delete_virtual_segments_along(&pts));
            } else {
                let found = self.virtual_segments_with_source_along(&pts, Some(&self.selection.clone()));
                self.builder_segment_add(found);
            }
            return;
        }
        if self.builder.alt && self.builder_pieces().is_empty() {
            self.builder.parts.clear();
            let pts = points.to_vec();
            self.builder_segment_delete(|app| app.delete_virtual_segments_along(&pts));
            return;
        }
        let remove = self.builder.remove;
        self.builder_finish(remove);
    }

    pub fn shape_builder_input(&mut self, response: &Response, p: Point, mods: Modifiers) {
        if self.builder.segment_mode {
            self.builder_segment_input(response, p, mods);
            return;
        }
        let pieces = self.builder_has_work();
        // Alt and a click on an outline of the selection: its segment
        // between the nearest crossings goes, as with Segment Delete
        // (#4079).
        if response.clicked_by(PointerButton::Primary)
            && mods.alt
            && pieces
            && self.builder_outline_near(p)
        {
            self.builder_segment_delete(|app| app.delete_virtual_segment_at(p));
            return;
        }
        if response.clicked_by(PointerButton::Primary) {
            if !pieces || self.builder_part_at(p).is_none() {
                self.click_select(p, mods);
                if !self.builder_has_work() {
                    self.status = crate::i18n::tr("status.shape_builder_select");
                }
                return;
            }
            if self.builder_off_selection(p) {
                self.selection.clear();
            }
            self.builder.parts.clear();
            self.builder_take(p);
            let remove = mods.alt != self.builder.delete_mode;
            self.builder_finish(remove);
            return;
        }
        if response.drag_started_by(PointerButton::Primary) {
            if self.builder_off_selection(p) {
                self.selection.clear();
            }
            self.builder.parts.clear();
            self.builder.alt = mods.alt;
            self.builder.remove = mods.alt != self.builder.delete_mode;
            self.drag = Drag::Freehand { points: vec![p] };
            self.builder_take(p);
        }
        if response.dragged_by(PointerButton::Primary) {
            self.builder.alt = mods.alt;
            self.builder.remove = mods.alt != self.builder.delete_mode;
            let step = 1.0 / self.view.zoom.max(1e-6) as f64;
            let mut add = Vec::new();
            if let Drag::Freehand { points } = &mut self.drag {
                if let Some(last) = points.last().copied() {
                    // The parts between two pointer positions far apart
                    // are crossed too.
                    let d = (p - last).hypot();
                    if d > step {
                        let n = (d / (4.0 * step)).ceil().max(1.0) as usize;
                        for i in 1..=n {
                            add.push(last.lerp(p, i as f64 / n as f64));
                        }
                        points.push(p);
                    }
                }
            }
            for q in add {
                self.builder_take(q);
            }
        }
    }

    /// The Shape Builder in Segments only (#4746): a click on an outline
    /// of the selection adds its segment between the nearest crossings
    /// (a new line) or takes it away; a drag does so to every segment it
    /// crosses. Areas are never merged or taken away. A click away from
    /// every outline selects.
    fn builder_segment_input(&mut self, response: &Response, p: Point, mods: Modifiers) {
        let remove = mods.alt != self.builder.delete_mode;
        if response.clicked_by(PointerButton::Primary) {
            if self.selection.is_empty() || !self.builder_outline_near(p) {
                self.click_select(p, mods);
                if !self.builder_has_work() {
                    self.status = crate::i18n::tr("status.shape_builder_select");
                }
                return;
            }
            if remove {
                self.builder_segment_delete(|app| app.delete_virtual_segment_at(p));
            } else {
                let found = self.virtual_segment_with_source_at(p, Some(&self.selection.clone()));
                self.builder_segment_add(found.into_iter().collect());
            }
            return;
        }
        if response.drag_started_by(PointerButton::Primary) {
            self.builder.parts.clear();
            self.builder.alt = mods.alt;
            self.builder.remove = remove;
            self.drag = Drag::Freehand { points: vec![p] };
        }
        if response.dragged_by(PointerButton::Primary) {
            self.builder.alt = mods.alt;
            self.builder.remove = remove;
            let step = 1.0 / self.view.zoom.max(1e-6) as f64;
            if let Drag::Freehand { points } = &mut self.drag {
                if points.last().is_none_or(|last| (p - *last).hypot() > step) {
                    points.push(p);
                }
            }
        }
    }

    /// Segments only, Add (#4746): the segments `found` (page paths with
    /// the objects they are stretches of) become new lines, those that
    /// meet end to end joined into one, each with the outline of the
    /// object it came from; the objects stay as they are. One undo step.
    pub fn builder_segment_add(&mut self, found: Vec<(Shape, BezPath)>) -> bool {
        let Some(layer) = self.active_layer() else {
            return false;
        };
        let mut lines: Vec<(Shape, BezPath)> = Vec::new();
        for (src, path) in found {
            // A segment already taken (crossed twice) is added once.
            if lines.iter().any(|(_, l)| same_line(l, &path)) {
                continue;
            }
            lines.push((src, path));
        }
        let chains = chain_lines(lines);
        if chains.is_empty() {
            return false;
        }
        let mut cmds = Vec::new();
        let mut made = Vec::new();
        for (src, path) in chains {
            let id = self.engine.new_shape_id();
            let mut shape = Shape::new(id, ShapeKind::Path { path, closed: false });
            shape.fill = tracedraw_core::style::Fill::None;
            let mut stroke = src.stroke.clone().unwrap_or_default();
            // The width the source shows on the page.
            if stroke.scale_with_object {
                let [a, b, c, d, _, _] = src.transform.as_coeffs();
                let f = (a * d - b * c).abs().sqrt();
                if f.is_finite() && f > 1e-9 {
                    stroke.width *= f;
                }
                stroke.scale_with_object = false;
            }
            shape.stroke = Some(stroke);
            shape.opacity = src.opacity;
            cmds.push(Command::AddShape { layer, shape });
            made.push(id);
        }
        if let Err(e) = self.engine.run_batch("Shape Builder Segment", &cmds) {
            self.status = e.to_string();
            return false;
        }
        self.builder.session_steps += 1;
        self.builder.session_made.extend(made.iter().copied());
        self.status = crate::i18n::trf("status.shape_builder_segments", &[("n", &made.len().to_string())]);
        true
    }

    /// The drag ended: merge the parts crossed into a new object cut out
    /// of the objects they came from, or with `remove` (Alt) only cut
    /// them out. One undo step. Objects left with nothing are deleted.
    pub fn builder_finish(&mut self, remove: bool) {
        let parts = std::mem::take(&mut self.builder.parts);
        if parts.is_empty() {
            return;
        }
        let pieces = self.builder_pieces();
        let lines = self.builder_open_lines();
        let areas: Vec<BezPath> = pieces.iter().map(|q| q.area.clone()).collect();
        // The parts are straight-line pieces of the objects' flattenings
        // (see [`polygon`]): merged and cut out as such, and only then
        // laid back onto the objects' curves (#4123).
        // Open curves cut the parts apart by a thin gap (see
        // [`OPEN_CUT`]): each part grows over half of it first, so the
        // parts weld into one outline with no slit left along the lines
        // between them (#4678).
        let union = if lines.is_empty() {
            merged(&parts, &[])
        } else {
            // Grown as straight lines: a part that came with a stretch
            // of curve laid back on (where it lies inside one object)
            // grew with curves, the tidy step then left the weld as it
            // was, and its hair-width notches at every node came out as
            // dozens of tiny curves going back and forth (#6003).
            let grown: Vec<BezPath> = parts
                .iter()
                .map(|q| grown(&polygon(q), OPEN_CUT * 0.6))
                .collect();
            tidy_polygon(&without_slivers(&merged(&grown, &[])))
        };
        // The open curves are sources too: an edge a curve cut is laid
        // back onto that curve, as an object's edge is onto the object,
        // not left as the flattening of the thin gap round it (#5356).
        let sources: Vec<&BezPath> = areas.iter().chain(lines.iter().map(|(_, l)| l)).collect();
        let area = if sources.is_empty() {
            union.clone()
        } else {
            onto_sources(&union, &sources)
        };
        if area.elements().is_empty() {
            return;
        }
        // The new object looks like the front object over the first part
        // that lies inside an object; parts made only of holes between
        // objects (#5296) look like the front object around them.
        let lookable: Vec<&Piece> = pieces
            .iter()
            .rev()
            .filter(|q| !self.doc().find_shape(q.id).is_some_and(is_clip_frame))
            .collect();
        let look = parts
            .iter()
            .filter(|q| q.segments().next().is_some())
            .find_map(|q| {
                let probe = interior_point(q);
                lookable.iter().find(|o| inside(&o.area, probe)).map(|o| o.id)
            })
            .or_else(|| {
                let rim = grown(&parts[0], 1e-3);
                lookable
                    .iter()
                    .find(|o| {
                        o.area.bounding_box().intersect(rim.bounding_box()).area() > 0.0
                            && overlay_parts(&rim, &polygon(&o.area), Op::Intersect)
                                .iter()
                                .any(|x| tracedraw_core::shaping::filled_area(x, Default::default()) > 1e-9)
                    })
                    .map(|o| o.id)
            });
        let mut cmds = Vec::new();
        let mut gone = Vec::new();
        let mut kept = Vec::new();
        // What is left of the objects and lines a merge cut (#4123).
        let mut used = Vec::new();
        // Keep Originals: a merge leaves the objects as they were (#3220).
        let keep = self.builder.keep_originals && !remove;
        for q in &pieces {
            // A clip frame keeps its frame and contents whatever Keep
            // Originals says (#4558): its outline only lends parts.
            let clip = self.doc().find_shape(q.id).is_some_and(is_clip_frame);
            if keep || clip {
                kept.push(q.id);
                continue;
            }
            if q.area.bounding_box().intersect(area.bounding_box()).area() <= 0.0 {
                kept.push(q.id);
                continue;
            }
            let rest = without_slivers(&overlay(&polygon(&q.area), &union, Op::Trim));
            if tracedraw_core::shaping::filled_area(&rest, Default::default()) < 1e-6 {
                gone.push(q.id);
                continue;
            }
            let rest = onto_sources(&rest, &sources);
            if rest.elements().is_empty() {
                gone.push(q.id);
                continue;
            }
            if q.to_page.determinant().abs() < 1e-12 {
                kept.push(q.id);
                continue;
            }
            cmds.push(Command::SetShapeKind {
                shape: q.id,
                kind: ShapeKind::Path {
                    path: q.to_page.inverse() * rest,
                    closed: true,
                },
            });
            kept.push(q.id);
            if !remove {
                used.push(q.id);
            }
        }
        let mut made = None;
        if !remove {
            let Some(layer) = self.active_layer() else {
                return;
            };
            let id = self.engine.new_shape_id();
            let mut s = Shape::new(
                id,
                ShapeKind::Path {
                    path: area.clone(),
                    closed: true,
                },
            );
            if let Some(src) = look.and_then(|id| self.doc().find_shape(id).cloned()) {
                let t = pieces
                    .iter()
                    .find(|q| q.id == src.id)
                    .map_or(src.transform, |q| q.to_page);
                s.fill = src.fill.for_result(t, &area);
                s.stroke = src.stroke.clone();
                s.opacity = src.opacity;
            } else if let Some(src) = lines
                .first()
                .and_then(|(id, _)| self.doc().find_shape(*id).cloned())
            {
                // Made only of lines: drawn with the first line's outline.
                s.fill = tracedraw_core::Fill::None;
                s.stroke = src.stroke.clone();
            } else {
                // Made of guidelines alone: the default fill and outline
                // of a new curve (#4123).
                self.doc().defaults.apply_to(&mut s);
            }
            // The colours chosen in the tool's right-click menu (#4744).
            if let Some(fill) = &self.builder.fill {
                s.fill = fill.clone();
            }
            if let Some(outline) = &self.builder.outline {
                s.stroke = outline.clone();
            }
            cmds.push(Command::AddShape { layer, shape: s });
            made = Some(id);
        }
        // The lines that divided the parts merged lose the stretches
        // inside the new object, which is one object with no line across
        // it; the rest of each line stays (#4079).
        let mut lines_left: Vec<ShapeId> = Vec::new();
        for (id, line) in &lines {
            let trimmed = if remove || keep {
                None
            } else {
                line_outside(line, &area)
            };
            let Some(trimmed) = trimmed else {
                lines_left.push(*id);
                continue;
            };
            let to_page = self
                .doc()
                .find_shape(*id)
                .map(|s| self.doc().parent_transform(*id).unwrap_or(Affine::IDENTITY) * s.transform);
            match to_page {
                _ if trimmed.elements().is_empty() => gone.push(*id),
                Some(t) if t.determinant().abs() > 1e-12 => {
                    cmds.push(Command::SetShapeKind {
                        shape: *id,
                        kind: ShapeKind::Path {
                            path: t.inverse() * trimmed,
                            closed: false,
                        },
                    });
                    lines_left.push(*id);
                    used.push(*id);
                }
                _ => lines_left.push(*id),
            }
        }
        if !gone.is_empty() {
            cmds.push(Command::DeleteShapes {
                shapes: gone.clone(),
            });
        }
        let label = if remove {
            "Shape Builder Delete"
        } else {
            "Shape Builder"
        };
        if let Err(e) = self.engine.run_batch(label, &cmds) {
            self.status = e.to_string();
            return;
        }
        self.builder.session_steps += 1;
        for id in used {
            if !self.builder.session_sources.contains(&id) {
                self.builder.session_sources.push(id);
            }
        }
        self.builder.session_made.extend(made);
        // The objects stay selected, with the new one, to go on building;
        // the lines too (what is left of them).
        kept.extend(lines_left);
        // An object of a selected group stays selected as that group.
        let sel = self.selection.clone();
        let mut chosen: Vec<ShapeId> = Vec::new();
        for id in kept {
            let id = if sel.contains(&id) {
                id
            } else {
                self.doc()
                    .ancestors(id)
                    .into_iter()
                    .find(|a| sel.contains(a))
                    .unwrap_or(id)
            };
            if !chosen.contains(&id) && self.doc().find_shape(id).is_some() {
                chosen.push(id);
            }
        }
        chosen.extend(made);
        self.select(chosen);
    }
}

impl App {
    /// The Shape Builder's eyedropper (#4744): the shapes it builds next
    /// take the fill and outline of the object under `p`. False when no
    /// object is there.
    pub fn builder_take_colors_at(&mut self, p: Point) -> bool {
        let Some(src) = self.hit_test_to_read(p).and_then(|id| self.doc().find_shape(id).cloned()) else {
            return false;
        };
        self.builder.fill = Some(src.fill.clone());
        self.builder.outline = Some(src.stroke.clone());
        true
    }

    /// The Shape Builder's Accept (#3220): the shapes built stay, and the
    /// Pick tool comes back.
    pub fn builder_accept(&mut self) {
        // Remove Leftovers: what is left of the objects and lines the
        // merges used goes, one undo step, and the shapes built stay
        // (#4123).
        if self.builder.remove_leftovers {
            let made = std::mem::take(&mut self.builder.session_made);
            let left: Vec<ShapeId> = std::mem::take(&mut self.builder.session_sources)
                .into_iter()
                .filter(|id| !made.contains(id) && self.doc().find_shape(*id).is_some())
                .collect();
            if !left.is_empty() {
                if let Err(e) = self
                    .engine
                    .run_batch("Shape Builder Leftovers", &[Command::DeleteShapes { shapes: left }])
                {
                    self.status = e.to_string();
                }
                let ids: Vec<ShapeId> = made
                    .into_iter()
                    .filter(|id| self.doc().find_shape(*id).is_some())
                    .collect();
                self.select(ids);
            }
        }
        self.builder_forget_session();
        self.builder.parts.clear();
        self.set_tool(Tool::Pick);
    }

    /// A new session of the tool: no steps to cancel, nothing used or
    /// made yet.
    pub fn builder_forget_session(&mut self) {
        self.builder.session_steps = 0;
        self.builder.session_sources.clear();
        self.builder.session_made.clear();
    }

    /// The Shape Builder's Cancel (#3220): every step the tool made since
    /// it was chosen or since the last Accept is undone, so the drawing
    /// is as it was; the tool stays. Steps of other tools in between stop
    /// it (they are not the tool's to undo).
    pub fn builder_cancel(&mut self) {
        self.builder.parts.clear();
        while self.builder.session_steps > 0 {
            let ours = self
                .engine
                .undo_label()
                .is_some_and(|l| l.starts_with("Shape Builder") || l == "Delete Segment");
            if !ours || self.engine.undo().is_err() {
                break;
            }
            self.builder.session_steps -= 1;
        }
        self.builder_forget_session();
        let ids: Vec<ShapeId> = self
            .selection
            .iter()
            .copied()
            .filter(|id| self.doc().find_shape(*id).is_some())
            .collect();
        self.select(ids);
    }
}

/// `line` (an open curve on the page) without the stretches that run
/// through the inside of `area`, both sides of them inside it: the
/// dividing lines of the cells merged into `area` (#4079). Stretches
/// along its edge or outside it stay, exactly as they were drawn. `None`
/// when nothing of the line lies inside; an empty path when all of it
/// does.
pub fn line_outside(line: &BezPath, area: &BezPath) -> Option<BezPath> {
    use tracedraw_core::geometry::{ParamCurveDeriv as _, PathSeg, Vec2};
    let ab = area.bounding_box();
    let eps = 0.01;
    let lb = line.bounding_box().inflate(eps, eps);
    if lb.x0 > ab.x1 || lb.x1 < ab.x0 || lb.y0 > ab.y1 || lb.y1 < ab.y0 {
        return None;
    }
    let deriv = |seg: &PathSeg, t: f64| -> Vec2 {
        match seg {
            PathSeg::Line(l) => l.p1 - l.p0,
            PathSeg::Quad(q) => q.deriv().eval(t).to_vec2(),
            PathSeg::Cubic(c) => c.deriv().eval(t).to_vec2(),
        }
    };
    // Inside on both sides of the line at `t`.
    let within = |seg: &PathSeg, t: f64| -> bool {
        let q = seg.eval(t);
        if !ab.inflate(eps, eps).contains(q) {
            return false;
        }
        let d = deriv(seg, t);
        let len = d.hypot();
        if len < 1e-12 {
            return false;
        }
        let n = Vec2::new(-d.y, d.x) * (eps / len);
        inside(area, q + n) && inside(area, q - n)
    };
    const N: usize = 48;
    let mut out = BezPath::new();
    let mut changed = false;
    let mut last: Option<Point> = None;
    for seg in line.segments() {
        let cls: Vec<bool> = (0..N)
            .map(|i| within(&seg, (i as f64 + 0.5) / N as f64))
            .collect();
        if !cls.contains(&true) {
            if last.is_none_or(|l| (l - seg.start()).hypot() > 1e-9) {
                out.move_to(seg.start());
            }
            push_seg(&mut out, &seg);
            last = Some(seg.end());
            continue;
        }
        changed = true;
        // The places the class changes, found more closely by halving.
        let mut cuts = vec![0.0];
        for i in 1..N {
            if cls[i] != cls[i - 1] {
                let (mut lo, mut hi) = ((i as f64 - 0.5) / N as f64, (i as f64 + 0.5) / N as f64);
                for _ in 0..30 {
                    let mid = 0.5 * (lo + hi);
                    if within(&seg, mid) == cls[i - 1] {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                cuts.push(0.5 * (lo + hi));
            }
        }
        cuts.push(1.0);
        let mut class = cls[0];
        for w in cuts.windows(2) {
            let (a, b) = (w[0], w[1]);
            if !class && b - a > 1e-9 {
                let piece = seg.subsegment(a..b);
                if last.is_none_or(|l| (l - piece.start()).hypot() > 1e-9) {
                    out.move_to(piece.start());
                }
                push_seg(&mut out, &piece);
                last = Some(piece.end());
            } else if class {
                last = None;
            }
            class = !class;
        }
    }
    changed.then_some(out)
}

fn push_seg(path: &mut BezPath, seg: &tracedraw_core::geometry::PathSeg) {
    use tracedraw_core::geometry::PathSeg;
    match *seg {
        PathSeg::Line(l) => path.line_to(l.p1),
        PathSeg::Quad(q) => path.quad_to(q.p1, q.p2),
        PathSeg::Cubic(c) => path.curve_to(c.p1, c.p2, c.p3),
    }
}

/// A point well inside `path` (a part): the middle of its box when that
/// is inside, else a point just inside one of its edges.
fn interior_point(path: &BezPath) -> Point {
    let b = path.bounding_box();
    let c = b.center();
    if inside(path, c) {
        return c;
    }
    let step = (b.width().min(b.height()) * 0.01).max(1e-4);
    for seg in path.segments() {
        let a = seg.eval(0.5);
        let d = seg.eval(0.51) - seg.eval(0.49);
        let n = tracedraw_core::geometry::Vec2::new(-d.y, d.x);
        let len = n.hypot();
        if len < 1e-12 {
            continue;
        }
        for s in [1.0, -1.0] {
            let q = a + n * (s * step / len);
            if inside(path, q) {
                return q;
            }
        }
    }
    c
}

/// With the Shape Builder, the parts the drag crossed and the one under
/// the pointer, hatched over the drawing.
pub fn draw(app: &App, painter: &Painter) {
    if app.tool != Tool::ShapeBuilder {
        return;
    }
    // Taking parts away (Alt, or the Delete mode) shows them in red, a
    // merge in the selection colour (#4223).
    let removing = if matches!(app.drag, Drag::Freehand { .. }) && !app.builder.parts.is_empty() {
        app.builder.remove
    } else {
        painter.ctx().input(|i| i.modifiers.alt) != app.builder.delete_mode
    };
    let color = if removing {
        REMOVE_RED
    } else {
        crate::theme::Tokens::SELECTION
    };
    // The objects the tool works on are edged in grey, apart from the
    // usual selection colour, so the ones taking part show (#3220).
    // Each outline is drawn as one joined line, not a line per segment:
    // separate pieces left notches and doubled halo dots at the joins of
    // an ellipse's arcs when zoomed in (#4457).
    for q in app.builder_pieces() {
        for (pts, closed) in screen_runs(app, &q.area) {
            painter.add(run_shape(
                pts.clone(),
                closed,
                egui::Stroke::new(3.0, Color32::from_white_alpha(200)),
            ));
            painter.add(run_shape(pts, closed, egui::Stroke::new(1.5, Color32::from_gray(96))));
        }
    }
    // The stretches of lines Alt takes away, in red: those a drag has
    // crossed, or the one an Alt click under the pointer would (#4223).
    let scope = Some(&app.selection);
    if app.builder.segment_mode {
        draw_segments(app, painter, color);
        return;
    }
    let doomed: Vec<BezPath> = match &app.drag {
        Drag::Freehand { points } if app.builder.alt && app.builder_pieces().is_empty() => {
            app.virtual_segments_along(points, scope)
        }
        Drag::None if painter.ctx().input(|i| i.modifiers.alt) && !app.selection.is_empty() => painter
            .ctx()
            .pointer_hover_pos()
            .filter(|at| painter.clip_rect().contains(*at))
            .map(|at| app.view.to_page(at))
            .filter(|p| app.builder_outline_near(*p))
            .and_then(|p| app.virtual_segment_at(p, scope))
            .into_iter()
            .collect(),
        _ => Vec::new(),
    };
    let mut shown: Vec<BezPath> = app.builder.parts.clone();
    // A segment under the pointer is the only thing marked: the area
    // beside it is not lit as well (#4747).
    if let Some(at) = painter.ctx().pointer_hover_pos().filter(|_| doomed.is_empty()) {
        if painter.clip_rect().contains(at) {
            if let Some(part) = app.builder_part_at(app.view.to_page(at)) {
                if !shown.iter().any(|q| q == &part) {
                    shown.push(part);
                }
            }
        }
    }
    for part in &shown {
        hatch(app, painter, part, color);
    }
    for path in &doomed {
        for (pts, closed) in screen_runs(app, path) {
            painter.add(run_shape(
                pts.clone(),
                closed,
                egui::Stroke::new(4.0, Color32::from_white_alpha(200)),
            ));
            painter.add(run_shape(pts, closed, egui::Stroke::new(2.5, REMOVE_RED)));
        }
    }
}

/// Segments only (#4746): the segments a drag has crossed, or the one
/// under the pointer, marked in `color` (red when they go); no area is
/// lit.
fn draw_segments(app: &App, painter: &Painter, color: Color32) {
    let scope = Some(&app.selection);
    let marked: Vec<BezPath> = match &app.drag {
        Drag::Freehand { points } => app.virtual_segments_along(points, scope),
        Drag::None if !app.selection.is_empty() => painter
            .ctx()
            .pointer_hover_pos()
            .filter(|at| painter.clip_rect().contains(*at))
            .map(|at| app.view.to_page(at))
            .filter(|p| app.builder_outline_near(*p))
            .and_then(|p| app.virtual_segment_at(p, scope))
            .into_iter()
            .collect(),
        _ => Vec::new(),
    };
    for path in &marked {
        for (pts, closed) in screen_runs(app, path) {
            painter.add(run_shape(
                pts.clone(),
                closed,
                egui::Stroke::new(4.0, Color32::from_white_alpha(200)),
            ));
            painter.add(run_shape(pts, closed, egui::Stroke::new(2.5, color)));
        }
    }
}

/// Each subpath of `path` as one run of screen points, its curves cut
/// into short straight steps, and whether it closes.
fn screen_runs(app: &App, path: &BezPath) -> Vec<(Vec<egui::Pos2>, bool)> {
    use tracedraw_core::geometry::PathEl;
    let zoom = app.view.zoom.max(1e-6) as f64;
    let mut runs = Vec::new();
    let mut pts: Vec<egui::Pos2> = Vec::new();
    let mut last = Point::ZERO;
    let mut start = Point::ZERO;
    let steps = |len: f64| ((len * zoom / 4.0).ceil() as usize).clamp(1, 256);
    let flush = |pts: &mut Vec<egui::Pos2>, runs: &mut Vec<(Vec<egui::Pos2>, bool)>, closed: bool| {
        let run = tidy_run(std::mem::take(pts), closed);
        if run.len() >= 2 {
            runs.push((run, closed));
        }
    };
    for el in path.elements() {
        match *el {
            PathEl::MoveTo(p) => {
                flush(&mut pts, &mut runs, false);
                pts.push(app.view.to_screen(p));
                last = p;
                start = p;
            }
            PathEl::LineTo(p) => {
                pts.push(app.view.to_screen(p));
                last = p;
            }
            PathEl::QuadTo(a, b) => {
                let q = kurbo::QuadBez::new(last, a, b);
                let n = steps(q.perimeter(0.1));
                pts.extend((1..=n).map(|i| app.view.to_screen(q.eval(i as f64 / n as f64))));
                last = b;
            }
            PathEl::CurveTo(a, b, c) => {
                let cb = kurbo::CubicBez::new(last, a, b, c);
                let n = steps(cb.perimeter(0.1));
                pts.extend((1..=n).map(|i| app.view.to_screen(cb.eval(i as f64 / n as f64))));
                last = c;
            }
            PathEl::ClosePath => {
                // The closing point is the start again: dropped, the
                // closed line joins it back.
                if pts.len() > 1 && (last - start).hypot() * zoom < 0.01 {
                    pts.pop();
                }
                flush(&mut pts, &mut runs, true);
                last = start;
            }
        }
    }
    flush(&mut pts, &mut runs, false);
    runs
}

/// `pts` without the points that would make a joined screen line throw
/// long spikes across the canvas (#4663, #4675): a point on (or within
/// half a pixel of) the one before it, whose direction is undefined, and
/// a point where the line turns straight back on itself. Where a merge
/// meets an ellipse's arcs such points came in pairs at the crossings.
fn tidy_run(pts: Vec<egui::Pos2>, closed: bool) -> Vec<egui::Pos2> {
    const NEAR: f32 = 0.5;
    let mut out: Vec<egui::Pos2> = Vec::with_capacity(pts.len());
    for p in pts {
        if !(p.x.is_finite() && p.y.is_finite()) {
            continue;
        }
        if out.last().is_some_and(|q| q.distance(p) < NEAR) {
            continue;
        }
        out.push(p);
    }
    if closed {
        while out.len() > 2 && out[0].distance(out[out.len() - 1]) < NEAR {
            out.pop();
        }
    }
    // Back-and-forth turns, repeated until none is left (taking one out
    // can make its neighbours one).
    let mut changed = true;
    while changed && out.len() > 2 {
        changed = false;
        let n = out.len();
        let mut i = if closed { 0 } else { 1 };
        let end = if closed { n } else { n - 1 };
        while i < end && out.len() > 2 {
            let n = out.len();
            if i >= n || (!closed && i >= n - 1) {
                break;
            }
            let a = out[(i + n - 1) % n];
            let b = out[i];
            let c = out[(i + 1) % n];
            let (u, v) = (b - a, c - b);
            let (lu, lv) = (u.length(), v.length());
            let back = lu > 0.0 && lv > 0.0 && u.dot(v) / (lu * lv) < -0.995;
            if back || a.distance(b) < NEAR || a.distance(c) < NEAR {
                out.remove(i);
                changed = true;
            } else {
                i += 1;
            }
        }
    }
    out
}

/// `path` without its slivers: the subpaths a merge leaves along an
/// edge it shared with another object, thinner on average than a fiftieth
/// of a millimetre or smaller than a hundredth of a square millimetre.
/// They were kept as what was left of the object, stayed selected, and
/// their sharp ends drew stray lines across the canvas (#4663, #4675).
fn without_slivers(path: &BezPath) -> BezPath {
    use tracedraw_core::geometry::PathEl;
    let mut subs: Vec<BezPath> = Vec::new();
    for el in path.elements() {
        if matches!(el, PathEl::MoveTo(_)) || subs.is_empty() {
            subs.push(BezPath::new());
        }
        if let Some(last) = subs.last_mut() {
            last.push(*el);
        }
    }
    let mut out = BezPath::new();
    for sub in subs {
        let area = sub.area().abs();
        let per = sub.perimeter(1e-3);
        let thin = per > 0.0 && 2.0 * area / per < 0.02;
        if area < 0.01 || thin {
            continue;
        }
        for el in sub.elements() {
            out.push(*el);
        }
    }
    out
}

/// `path`, made of straight lines, without the nodes a weld of grown
/// parts leaves: nodes closer than 0.01 to the one before, and nodes on
/// the straight line between their neighbours. A path with curves is
/// left as it is.
fn tidy_polygon(path: &BezPath) -> BezPath {
    use tracedraw_core::geometry::{Line, ParamCurveNearest as _, PathEl};
    if path
        .elements()
        .iter()
        .any(|e| matches!(e, PathEl::QuadTo(..) | PathEl::CurveTo(..)))
    {
        return path.clone();
    }
    let mut rings: Vec<Vec<Point>> = Vec::new();
    for el in path.elements() {
        match el {
            PathEl::MoveTo(p) => rings.push(vec![*p]),
            PathEl::LineTo(p) => {
                if let Some(r) = rings.last_mut() {
                    r.push(*p);
                }
            }
            _ => {}
        }
    }
    let mut out = BezPath::new();
    for ring in rings {
        let mut pts: Vec<Point> = ring;
        while pts.len() > 1 && (pts[0] - pts[pts.len() - 1]).hypot() < 1e-9 {
            pts.pop();
        }
        // Of two nodes closer than 0.01, the one that turns the outline
        // less goes: dropping the later one always lost a corner where a
        // grown part's node sat a hair before it (a curve meeting a
        // straight side, #6003).
        let off = |a: Point, b: Point, c: Point| Line::new(a, c).nearest(b, 1e-9).distance_sq.sqrt();
        let mut changed = true;
        while changed && pts.len() > 3 {
            changed = false;
            let n = pts.len();
            for i in 0..n {
                let j = (i + 1) % n;
                if (pts[i] - pts[j]).hypot() >= 0.01 {
                    continue;
                }
                let before = pts[(i + n - 1) % n];
                let after = pts[(j + 1) % n];
                let drop = if off(before, pts[i], pts[j]) <= off(pts[i], pts[j], after) {
                    i
                } else {
                    j
                };
                pts.remove(drop);
                changed = true;
                break;
            }
        }
        let mut changed = true;
        while changed && pts.len() > 3 {
            changed = false;
            let n = pts.len();
            for i in 0..n {
                let (a, b, c) = (pts[(i + n - 1) % n], pts[i], pts[(i + 1) % n]);
                if Line::new(a, c).nearest(b, 1e-9).distance_sq.sqrt() < 0.003 {
                    pts.remove(i);
                    changed = true;
                    break;
                }
            }
        }
        if pts.len() < 3 {
            continue;
        }
        out.move_to(pts[0]);
        for p in &pts[1..] {
            out.line_to(*p);
        }
        out.close_path();
    }
    out
}

/// A run of points as one joined line, closed when it closes.
fn run_shape(pts: Vec<egui::Pos2>, closed: bool, stroke: egui::Stroke) -> egui::Shape {
    if closed {
        egui::Shape::closed_line(pts, stroke)
    } else {
        egui::Shape::line(pts, stroke)
    }
}

/// The colour of parts about to be taken away.
pub const REMOVE_RED: Color32 = Color32::from_rgb(0xE0, 0x24, 0x24);

/// `part` filled with thin diagonal lines in `color`, edged with it.
fn hatch(app: &App, painter: &Painter, part: &BezPath, color: Color32) {
    let b = part.bounding_box();
    let zoom = app.view.zoom.max(1e-6) as f64;
    let gap = 6.0 / zoom;
    let stroke = egui::Stroke::new(1.0, color.gamma_multiply(0.7));
    // Diagonals x - y = k across the box, each cut to the part.
    let mut k = (b.x0 - b.y1) - gap;
    let end = b.x1 - b.y0;
    let mut lines = 0;
    while k <= end && lines < 2000 {
        let a = Point::new(b.x0.max(b.y0 + k), b.y0.max(b.x0 - k));
        let z = Point::new(b.x1.min(b.y1 + k), b.y1.min(b.x1 - k));
        if (z - a).hypot() > 1e-9 {
            for (s, e) in clip_line(part, a, z) {
                painter.line_segment([app.view.to_screen(s), app.view.to_screen(e)], stroke);
            }
        }
        k += gap;
        lines += 1;
    }
    for (pts, closed) in screen_runs(app, part) {
        painter.add(run_shape(pts, closed, egui::Stroke::new(1.5, color)));
    }
}

/// The pieces of the line from `a` to `z` inside `part`.
fn clip_line(part: &BezPath, a: Point, z: Point) -> Vec<(Point, Point)> {
    use tracedraw_core::geometry::Line;
    let line = Line::new(a, z);
    let mut ts: Vec<f64> = vec![0.0, 1.0];
    for seg in part.segments() {
        for hit in seg.intersect_line(line) {
            ts.push(hit.line_t);
        }
    }
    pieces_inside(part, line, ts)
}

/// The stretches of `line` inside `part`, between the parameters `ts`
/// (0 and 1 among them) where it was found to cross the outline. A
/// crossing the search missed left a stretch half in and half out, which
/// was kept or dropped whole by its middle: the hatching ran past the
/// part's outline to its box (#6267). Each stretch is read at several
/// points and cut again where it goes in or out.
fn pieces_inside(
    part: &BezPath,
    line: tracedraw_core::geometry::Line,
    mut ts: Vec<f64>,
) -> Vec<(Point, Point)> {
    use kurbo::ParamCurve;
    const PROBES: usize = 8;
    ts.sort_by(|x, y| x.total_cmp(y));
    ts.dedup_by(|x, y| (*x - *y).abs() < 1e-9);
    let at = |t: f64| inside(part, line.eval(t));
    let mut out: Vec<(f64, f64)> = Vec::new();
    for w in ts.windows(2) {
        let (t0, t1) = (w[0], w[1]);
        // Each probe stands for the stretch around it; where two
        // neighbours differ, the crossing between them is found by halving.
        let probe = |i: usize| t0 + (t1 - t0) * (i as f64 + 0.5) / PROBES as f64;
        let mut from = t0;
        let mut state = at(probe(0));
        for i in 1..PROBES {
            let (mut lo, mut hi) = (probe(i - 1), probe(i));
            if at(hi) == state {
                continue;
            }
            for _ in 0..40 {
                let mid = (lo + hi) / 2.0;
                if at(mid) == state {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            if state {
                out.push((from, lo));
            }
            from = hi;
            state = !state;
        }
        if state {
            out.push((from, t1));
        }
    }
    // Stretches meeting end to end are one.
    let mut joined: Vec<(f64, f64)> = Vec::new();
    for (a, b) in out {
        match joined.last_mut() {
            Some(last) if (a - last.1).abs() < 1e-9 => last.1 = b,
            _ => joined.push((a, b)),
        }
    }
    joined
        .into_iter()
        .filter(|(a, b)| b - a > 1e-12)
        .map(|(a, b)| (line.eval(a), line.eval(b)))
        .collect()
}

/// The lines of the angled grid `geom` across `r`, as guidelines: both
/// families with their subdivisions, and the third direction when the
/// grid has it. None past 400 lines a family.
fn angled_grid_lines(
    geom: &crate::grid_geom::GridGeom,
    r: tracedraw_core::geometry::Rect,
    zoom: f64,
) -> Vec<tracedraw_core::document::GuideLine> {
    use tracedraw_core::document::GuideLine;
    use tracedraw_core::geometry::{Point, Vec2};
    let corners = [
        Point::new(r.x0, r.y0),
        Point::new(r.x1, r.y0),
        Point::new(r.x0, r.y1),
        Point::new(r.x1, r.y1),
    ];
    let uv: Vec<(f64, f64)> = corners.iter().map(|c| geom.to_uv(*c)).collect();
    let span = |f: &dyn Fn(&(f64, f64)) -> f64| {
        uv.iter()
            .map(f)
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)))
    };
    let line = |at: Point, dir: Vec2| GuideLine::Angled {
        x: at.x,
        y: at.y,
        angle: dir.y.atan2(dir.x).to_degrees(),
    };
    let [a, b] = geom.axes;
    let (u0, u1) = span(&|p| p.0);
    let (v0, v1) = span(&|p| p.1);
    // A cell's subdivisions cut only while the window shows them: hidden
    // at the zoom in use, they cut the objects along lines that were not
    // there (#4853, #4855).
    let sin = geom.skew_sine();
    let shows_sub = |axis: &crate::grid_geom::Axis| {
        let sub_px = axis.spacing / f64::from(axis.divisions.max(1)) * sin * zoom;
        axis.divisions > 1 && sub_px >= crate::canvas::GRID_MIN_SUB
    };
    let mut out: Vec<GuideLine> = a
        .lines_between(u0, u1, 1.0, shows_sub(&a), 400)
        .into_iter()
        .map(|(u, _)| line(geom.from_uv(u, 0.0), b.dir))
        .collect();
    out.extend(
        b.lines_between(v0, v1, 1.0, shows_sub(&b), 400)
            .into_iter()
            .map(|(v, _)| line(geom.from_uv(0.0, v), a.dir)),
    );
    if geom.third && a.spacing > 1e-6 && b.spacing > 1e-6 {
        let (k0, k1) = span(&|p| p.0 / a.spacing - p.1 / b.spacing);
        let (k0, k1) = (k0.floor() as i64, k1.ceil() as i64);
        if k1 - k0 <= 400 {
            let dir = a.dir * a.spacing + b.dir * b.spacing;
            for k in k0..=k1 {
                out.push(line(geom.from_uv(k as f64 * a.spacing, 0.0), dir));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::geometry::ParamCurveArclen as _;
    use tracedraw_core::geometry::Rect;

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> BezPath {
        Rect::new(x0, y0, x1, y1).to_path(0.1)
    }

    fn area(p: &BezPath) -> f64 {
        tracedraw_core::shaping::filled_area(p, Default::default())
    }

    /// Two squares overlapping by half: three parts, each found under a
    /// point of it, none on the outside.
    #[test]
    fn overlapping_squares_cut_each_other_into_three_parts() {
        let areas = vec![rect(0.0, 0.0, 20.0, 20.0), rect(10.0, 0.0, 30.0, 20.0)];
        let left = part_at(&areas, Point::new(5.0, 10.0)).unwrap();
        let mid = part_at(&areas, Point::new(15.0, 10.0)).unwrap();
        let right = part_at(&areas, Point::new(25.0, 10.0)).unwrap();
        for p in [&left, &mid, &right] {
            assert!((area(p) - 200.0).abs() < 1e-6, "{}", area(p));
        }
        assert!(part_at(&areas, Point::new(40.0, 10.0)).is_none());
        let both = merged(&[left, mid], &areas);
        assert!((area(&both) - 400.0).abs() < 1e-6);
    }

    /// Three circles overlapping (#3587): two parts merged come out with
    /// one curve for each stretch of a circle, as the circles draw it,
    /// not split again where the third circle had cut the parts; the
    /// merge covers the same area as the two parts.
    #[test]
    fn merged_parts_keep_the_curves_of_their_objects() {
        use tracedraw_core::geometry::{Circle, PathEl, Shape as _};
        let circle = |x: f64, y: f64| Circle::new((x, y), 10.0).to_path(0.1);
        let areas = vec![circle(0.0, 0.0), circle(12.0, 0.0), circle(6.0, 9.0)];
        let a = part_at(&areas, Point::new(-5.0, -3.0)).unwrap();
        let b = part_at(&areas, Point::new(6.0, -3.0)).unwrap();
        let both = merged(&[a.clone(), b.clone()], &areas);
        let curves = both
            .elements()
            .iter()
            .filter(|e| matches!(e, PathEl::CurveTo(..)))
            .count();
        // The left circle's outside run (two of its quarters and a piece
        // up to its own node at the left of the top circle), the right
        // circle's run inside, the top circle's run back: six, not eight.
        assert_eq!(curves, 6, "{:?}", both.elements());
        assert!(
            (area(&both) - area(&a) - area(&b)).abs() < 1e-2,
            "{} {} {}",
            area(&both),
            area(&a),
            area(&b)
        );
        // Every node lies on one of the circles.
        for el in both.elements() {
            if let PathEl::MoveTo(p) | PathEl::CurveTo(_, _, p) = el {
                let on = [(0.0, 0.0), (12.0, 0.0), (6.0, 9.0)].iter().any(|c| {
                    ((p.to_vec2() - Point::new(c.0, c.1).to_vec2()).hypot() - 10.0).abs() < 1e-3
                });
                assert!(on, "{p:?}");
            }
        }
    }

    /// The same place inside the same objects in two pieces apart: only
    /// the piece under the point is the part (a cross of two bars makes
    /// four arms of one bar alone, two of each).
    #[test]
    fn a_part_is_the_one_piece_under_the_point() {
        let areas = vec![rect(0.0, 10.0, 30.0, 20.0), rect(10.0, 0.0, 20.0, 30.0)];
        let arm = part_at(&areas, Point::new(5.0, 15.0)).unwrap();
        assert!((area(&arm) - 100.0).abs() < 1e-6, "{}", area(&arm));
        assert!(!inside(&arm, Point::new(25.0, 15.0)));
    }

    fn square(app: &mut App, x0: f64, y0: f64, x1: f64, y1: f64) -> ShapeId {
        let id = app.engine.new_shape_id();
        let layer = app.active_layer().unwrap();
        let mut s = Shape::new(
            id,
            ShapeKind::Rect {
                rect: Rect::new(x0, y0, x1, y1),
                radius: 0.0,
                corners: None,
            },
        );
        s.fill = tracedraw_core::Fill::Solid(tracedraw_core::Color::BLACK);
        app.run(Command::AddShape { layer, shape: s });
        id
    }

    fn page_area(app: &App, id: ShapeId) -> f64 {
        let s = app.doc().find_shape(id).unwrap();
        area(&s.page_path())
    }

    /// #6169: pies (ellipses cut to a slice) are parts as closed curves
    /// are: a small pie inside a large one makes the large one's part
    /// with a hole and the small one's part, as pies and as curves.
    #[test]
    fn pies_make_parts() {
        for curves in [false, true] {
            let mut app = App::headless();
            let layer = app.active_layer().unwrap();
            let mut ids = Vec::new();
            for (r, a0, a1) in [(Rect::new(0.0, 0.0, 100.0, 100.0), 0.0, 270.0), (Rect::new(55.0, 55.0, 75.0, 75.0), 90.0, 360.0)] {
                let id = app.engine.new_shape_id();
                app.run(Command::AddShape {
                    layer,
                    shape: Shape::new(
                        id,
                        ShapeKind::Ellipse {
                            rect: r,
                            arc: Some(tracedraw_core::document::EllipseArc {
                                start_deg: a0,
                                end_deg: a1,
                                pie: true,
                                inner: 0.0,
                            }),
                        },
                    ),
                });
                ids.push(id);
            }
            app.select(ids.clone());
            if curves {
                app.convert_to_curves();
                ids = app.selection.clone();
                app.select(ids.clone());
            }
            app.set_tool(Tool::ShapeBuilder);
            let big = app.builder_part_at(Point::new(20.0, 50.0));
            let small = app.builder_part_at(Point::new(62.0, 62.0));
            let (big, small) = (big.expect("the large pie's part"), small.expect("the small pie's part"));
            let three_quarters = |r: f64| 0.75 * std::f64::consts::PI * r * r;
            assert!((area(&small) - three_quarters(10.0)).abs() < 2.0, "curves {curves}: {}", area(&small));
            let rest = three_quarters(50.0) - three_quarters(10.0);
            assert!((area(&big) - rest).abs() < 10.0, "curves {curves}: {} for {rest}", area(&big));
            // A part taken is made, from the pies as they are.
            if !curves {
                app.builder_take(Point::new(62.0, 62.0));
                app.builder_finish(false);
                assert!(app.selection.iter().any(|id| !ids.contains(id)), "a new object");
            }
        }
    }

    /// #6003: a part cut by a circle, a square, an open curve and the
    /// grid comes out with a node where each of them cuts it, not with
    /// dozens of tiny curves going back and forth along the arc.
    #[test]
    fn a_part_cut_by_lines_and_curves_keeps_few_nodes() {
        let mut app = App::headless();
        let layer = app.active_layer().unwrap();
        let circle = app.engine.new_shape_id();
        app.run(Command::AddShape {
            layer,
            shape: Shape::new(
                circle,
                ShapeKind::Ellipse {
                    rect: Rect::new(30.0, 30.0, 70.0, 70.0),
                    arc: None,
                },
            ),
        });
        let sq = square(&mut app, 55.0, 55.0, 90.0, 90.0);
        let mut path = BezPath::new();
        path.move_to((20.0, 60.0));
        path.curve_to((40.0, 20.0), (60.0, 90.0), (95.0, 40.0));
        let line = app.engine.new_shape_id();
        app.run(Command::AddShape {
            layer,
            shape: Shape::new(line, ShapeKind::Path { path, closed: false }),
        });
        app.show_grid = true;
        app.builder.use_grid = true;
        let sel = vec![circle, sq, line];
        app.select(sel.clone());
        app.set_tool(Tool::ShapeBuilder);
        let p = Point::new(66.0, 66.0);
        let part = app.builder_part_at(p).expect("a part");
        app.builder_take(p);
        app.builder_finish(false);
        let made = *app.selection.iter().find(|id| !sel.contains(id)).expect("made");
        let got = app.doc().find_shape(made).unwrap().page_path();
        // Grid line, square's edge, the circle's arc, the open curve:
        // four sides.
        assert!(got.elements().len() <= 6, "{:?}", got.elements());
        assert!((area(&got) - area(&part)).abs() < 0.1, "{} vs {}", area(&got), area(&part));
    }

    /// A drag across the left part and the middle of two squares merges
    /// them into a new object; the left square is used up and goes, the
    /// right one keeps its own part; one undo brings both back.
    #[test]
    fn a_drag_merges_the_parts_it_crossed_into_a_new_object() {
        let mut app = App::headless();
        let a = square(&mut app, 0.0, 0.0, 20.0, 20.0);
        let b = square(&mut app, 10.0, 0.0, 30.0, 20.0);
        app.select(vec![a, b]);
        app.tool = Tool::ShapeBuilder;
        app.builder_take(Point::new(5.0, 10.0));
        app.builder_take(Point::new(15.0, 10.0));
        app.builder_take(Point::new(16.0, 11.0));
        assert_eq!(app.builder.parts.len(), 2, "each part once");
        app.builder_finish(false);
        assert!(app.doc().find_shape(a).is_none(), "used up");
        assert!((page_area(&app, b) - 200.0).abs() < 1e-6);
        let made = *app.selection.iter().find(|id| **id != b).unwrap();
        assert!((page_area(&app, made) - 400.0).abs() < 1e-6);
        assert!(matches!(
            app.doc().find_shape(made).unwrap().fill,
            tracedraw_core::Fill::Solid(_)
        ));
        app.engine.undo().unwrap();
        assert!(app.doc().find_shape(a).is_some());
        assert!(app.doc().find_shape(made).is_none());
    }

    /// #5296: the hole that a ring of overlapping objects closes in is a
    /// part of its own; merged alone it becomes an object that looks like
    /// the objects round it, and merged with the ring it fills it in.
    #[test]
    fn the_hole_in_a_ring_of_objects_is_a_part() {
        let mut app = App::headless();
        let ring = [
            square(&mut app, 0.0, 0.0, 30.0, 10.0),
            square(&mut app, 0.0, 20.0, 30.0, 30.0),
            square(&mut app, 0.0, 0.0, 10.0, 30.0),
            square(&mut app, 20.0, 0.0, 30.0, 30.0),
        ];
        app.select(ring.to_vec());
        app.tool = Tool::ShapeBuilder;
        let hole = app.builder_part_at(Point::new(15.0, 15.0)).expect("the hole is a part");
        assert!((area(&hole) - 100.0).abs() < 1e-6, "{}", area(&hole));
        // Outside the ring nothing is closed in.
        assert!(app.builder_part_at(Point::new(40.0, 15.0)).is_none());
        app.builder_take(Point::new(15.0, 15.0));
        app.builder_finish(false);
        let made = *app.selection.iter().find(|id| !ring.contains(id)).expect("made");
        assert!((page_area(&app, made) - 100.0).abs() < 1e-6);
        assert!(matches!(
            app.doc().find_shape(made).unwrap().fill,
            tracedraw_core::Fill::Solid(c) if c == tracedraw_core::Color::BLACK
        ));
        app.engine.undo().unwrap();
        app.select(ring.to_vec());
        for (x, y) in [5.0, 15.0, 25.0].into_iter().flat_map(|x| [5.0, 15.0, 25.0].map(|y| (x, y))) {
            app.builder_take(Point::new(x, y));
        }
        assert_eq!(app.builder.parts.len(), 9);
        app.builder_finish(false);
        let made = *app.selection.iter().find(|id| !ring.contains(id)).expect("made");
        assert!((page_area(&app, made) - 900.0).abs() < 1e-6, "{}", page_area(&app, made));
        assert!(ring.iter().all(|id| app.doc().find_shape(*id).is_none()), "used up");
    }

    /// #5296: a place closed in by an object's edge and an open line
    /// together, outside the object, is a part.
    #[test]
    fn an_object_and_a_line_close_in_a_part() {
        let mut app = App::headless();
        let a = square(&mut app, 0.0, 0.0, 20.0, 20.0);
        let id = app.engine.new_shape_id();
        let layer = app.active_layer().unwrap();
        let mut path = BezPath::new();
        path.move_to(Point::new(5.0, 10.0));
        path.line_to(Point::new(5.0, 30.0));
        path.line_to(Point::new(15.0, 30.0));
        path.line_to(Point::new(15.0, 10.0));
        app.run(Command::AddShape {
            layer,
            shape: Shape::new(id, ShapeKind::Path { path, closed: false }),
        });
        app.select(vec![a, id]);
        app.tool = Tool::ShapeBuilder;
        let part = app.builder_part_at(Point::new(10.0, 25.0)).expect("closed in");
        assert!((area(&part) - 100.0).abs() < 0.1, "{}", area(&part));
        assert!(app.builder_part_at(Point::new(25.0, 25.0)).is_none());
    }

    /// #4558: a clip frame's outline makes parts with the other objects;
    /// a merge over it makes the new object and leaves the clip frame, its
    /// frame and contents, as they were.
    #[test]
    fn a_clip_frame_lends_its_outline_and_stays_whole() {
        let mut app = App::headless();
        let frame = square(&mut app, 0.0, 0.0, 20.0, 20.0);
        let inner = square(&mut app, 5.0, 5.0, 15.0, 15.0);
        app.place_inside(vec![inner], frame);
        let clip = app.selection.first().copied().unwrap_or(frame);
        assert!(matches!(app.doc().find_shape(clip).map(|s| &s.kind), Some(ShapeKind::ClipFrame { .. })));
        let b = square(&mut app, 10.0, 0.0, 30.0, 20.0);
        app.select(vec![clip, b]);
        app.tool = Tool::ShapeBuilder;
        assert_eq!(app.builder_pieces().len(), 2);
        let before = app.doc().find_shape(clip).cloned();
        app.builder_take(Point::new(15.0, 10.0));
        app.builder_finish(false);
        assert_eq!(app.doc().find_shape(clip).cloned(), before, "the clip frame is untouched");
        let made = app
            .selection
            .iter()
            .copied()
            .find(|id| *id != clip && *id != b)
            .expect("a new object");
        assert!((page_area(&app, made) - 200.0).abs() < 1e-6);
    }

    /// #4223: a group selected works as the objects in it; the part left
    /// of a grouped square stays in the group, which stays selected.
    #[test]
    fn a_selected_group_is_cut_and_merged_as_its_objects() {
        let mut app = App::headless();
        let a = square(&mut app, 0.0, 0.0, 20.0, 20.0);
        let b = square(&mut app, 10.0, 0.0, 30.0, 20.0);
        app.select(vec![a, b]);
        app.group_selection();
        let g = app.selection[0];
        assert!(matches!(app.doc().find_shape(g).map(|s| &s.kind), Some(ShapeKind::Group { .. })));
        app.tool = Tool::ShapeBuilder;
        assert_eq!(app.builder_pieces().len(), 2);
        app.builder_take(Point::new(15.0, 10.0));
        app.builder_finish(false);
        assert!(app.selection.contains(&g), "{:?}", app.selection);
        assert!((page_area(&app, a) - 200.0).abs() < 1e-6);
        assert!((page_area(&app, b) - 200.0).abs() < 1e-6);
        let made = *app.selection.iter().find(|id| **id != g).unwrap();
        assert!((page_area(&app, made) - 200.0).abs() < 1e-6);
    }

    /// #6002: an open curve drawn with Symmetry, its link broken: the
    /// curve and its mirror image touch only at their ends, on the mirror
    /// line, and the room they close in is a part; so are the rooms of
    /// three lines meeting at one point.
    #[test]
    fn open_curves_meeting_end_to_end_close_in_a_part() {
        use tracedraw_core::live::Effect;
        let mut app = App::headless();
        let layer = app.active_layer().unwrap();
        let mut half = BezPath::new();
        half.move_to((100.0, 0.0));
        half.curve_to((80.0, 5.0), (80.0, 15.0), (100.0, 20.0));
        let id = app.engine.new_shape_id();
        let shape = Shape::new(id, ShapeKind::Path { path: half, closed: false });
        app.run(Command::AddShape { layer, shape });
        app.select(vec![id]);
        app.run(Command::SetEffects {
            shape: id,
            effects: vec![Effect::Symmetry {
                center: Point::new(100.0, 0.0),
                angle: 90.0,
                lines: 1,
                rotate: false,
            }],
        });
        app.break_symmetry_link();
        assert_eq!(app.selection.len(), 2, "the curve and its mirror image");
        app.tool = Tool::ShapeBuilder;
        let part = app.builder_part_at(Point::new(95.0, 10.0)).expect("the room inside");
        // Each half holds 3/4 of 20 x 15 = 150 mm² less its bulge's
        // inner side: the two together close to 2 x 210.
        assert!((area(&part) - 420.0).abs() < 2.0, "{}", area(&part));
        let same = app.builder_part_at(Point::new(105.0, 10.0)).expect("either side");
        assert!((area(&same) - area(&part)).abs() < 1e-6);
        assert!(app.builder_part_at(Point::new(70.0, 10.0)).is_none(), "outside");

        // A triangle of lines with three spokes from a point inside.
        let line = |a: (f64, f64), b: (f64, f64)| {
            let mut x = BezPath::new();
            x.move_to(a);
            x.line_to(b);
            x
        };
        let o = (200.0, 0.0);
        let (a, b, c) = ((200.0, 20.0), (180.0, -12.0), (220.0, -12.0));
        let open = vec![line(o, a), line(o, b), line(o, c), line(b, a), line(c, a), line(b, c)];
        let left = closed_in(&[], &open, &[], Point::new(195.0, 0.0)).expect("left room");
        let low = closed_in(&[], &open, &[], Point::new(200.0, -8.0)).expect("low room");
        assert!((area(&left) - 200.0).abs() < 0.5, "{}", area(&left));
        assert!((area(&low) - 240.0).abs() < 0.5, "{}", area(&low));
    }

    /// #6267: the hatching of a part keeps inside its outline also where
    /// the search for the line's crossings missed one: the stretch is read
    /// at several points and cut where it goes out, instead of kept whole
    /// up to the part's box.
    #[test]
    fn the_hatching_stays_inside_a_part_with_a_crossing_missed() {
        use tracedraw_core::geometry::Line;
        let mut sq = BezPath::new();
        sq.move_to((0.0, 0.0));
        sq.line_to((10.0, 0.0));
        sq.line_to((10.0, 10.0));
        sq.line_to((0.0, 10.0));
        sq.close_path();
        let line = Line::new(Point::new(-5.0, 5.0), Point::new(15.0, 5.0));
        // Both crossings missed, then one of them.
        for ts in [vec![0.0, 1.0], vec![0.0, 0.25, 1.0]] {
            let got = pieces_inside(&sq, line, ts.clone());
            assert_eq!(got.len(), 1, "{ts:?}: {got:?}");
            let (a, b) = got[0];
            assert!((a.x - 0.0).abs() < 1e-6 && (b.x - 10.0).abs() < 1e-6, "{ts:?}: {got:?}");
        }
        // All crossings found: as before.
        assert_eq!(clip_line(&sq, line.p0, line.p1).len(), 1);
        // Two rooms on one line, nothing found: both, apart.
        let mut two = sq.clone();
        two.move_to((20.0, 0.0));
        two.line_to((30.0, 0.0));
        two.line_to((30.0, 10.0));
        two.line_to((20.0, 10.0));
        two.close_path();
        let long = Line::new(Point::new(-5.0, 5.0), Point::new(35.0, 5.0));
        let got = pieces_inside(&two, long, vec![0.0, 1.0]);
        assert_eq!(got.len(), 2, "{got:?}");
        assert!((got[1].0.x - 20.0).abs() < 1e-6 && (got[1].1.x - 30.0).abs() < 1e-6, "{got:?}");
    }

    /// #6047: two one-segment curves crossing twice, as drawn with the
    /// 3-point curve tool. The room between them was a part only when
    /// they were picked in one order (from the Objects panel), not in the
    /// other (on the canvas).
    #[test]
    fn two_open_curves_crossing_twice_make_their_room_picked_either_way() {
        let mut app = App::headless();
        let layer = app.active_layer().unwrap();
        let mut ids = Vec::new();
        for pts in [
            [(20.0, -66.0), (5.0, 5.0), (35.0, -5.0), (69.3, -31.8)],
            [(6.8, -58.3), (60.0, -75.0), (70.0, -40.0), (58.0, -7.5)],
        ] {
            let mut path = BezPath::new();
            path.move_to(pts[0]);
            path.curve_to(pts[1], pts[2], pts[3]);
            let id = app.engine.new_shape_id();
            let shape = Shape::new(id, ShapeKind::Path { path, closed: false });
            app.run(Command::AddShape { layer, shape });
            ids.push(id);
        }
        app.tool = Tool::ShapeBuilder;
        let p = Point::new(38.0, -37.0);
        let mut areas = Vec::new();
        for order in [vec![ids[0], ids[1]], vec![ids[1], ids[0]]] {
            app.select(order);
            let room = app.builder_part_at(p).expect("the room between the curves");
            areas.push(area(&room));
        }
        assert!(areas[0] > 1000.0, "{areas:?}");
        assert!((areas[0] - areas[1]).abs() < 1e-6, "{areas:?}");
    }

    /// #6274: two open arcs (ellipses made arcs, not curves) crossing
    /// twice cut out the room between them, as open curves do; before,
    /// they gave the tool nothing to cut.
    #[test]
    fn two_open_arcs_crossing_twice_make_their_room() {
        for curves in [false, true] {
            let mut app = App::headless();
            let layer = app.active_layer().unwrap();
            let mut ids = Vec::new();
            for (r, a0, a1) in [
                (Rect::new(-50.0, -50.0, 50.0, 50.0), 280.0, 80.0),
                (Rect::new(10.0, -50.0, 110.0, 50.0), 100.0, 260.0),
            ] {
                let id = app.engine.new_shape_id();
                let shape = Shape::new(
                    id,
                    ShapeKind::Ellipse {
                        rect: r,
                        arc: Some(tracedraw_core::document::EllipseArc {
                            start_deg: a0,
                            end_deg: a1,
                            pie: false,
                            inner: 0.0,
                        }),
                    },
                );
                app.run(Command::AddShape { layer, shape });
                ids.push(id);
            }
            app.select(ids.clone());
            if curves {
                app.convert_to_curves();
                let now = app.selection.clone();
                app.select(now);
            }
            app.tool = Tool::ShapeBuilder;
            let room = app.builder_part_at(Point::new(30.0, 0.0)).expect("the room between the arcs");
            // The lens of two circles of radius 50 whose centres are 60 apart.
            let lens = 2.0 * 50f64.powi(2) * (0.6f64).acos() - 30.0 * (4.0 * 2500.0f64 - 3600.0).sqrt();
            assert!((area(&room) - lens).abs() < 0.03 * lens, "curves {curves}: {} for {lens}", area(&room));
            assert!(app.builder_part_at(Point::new(-30.0, 0.0)).is_none(), "curves {curves}: outside the room");
        }
    }

    /// #3814: a grid of 6 straight lines each way (open curves) makes
    /// 25 parts, its cells; a drag across two cells makes one object of
    /// them; outside the grid there is no part; the lines stay and stay
    /// selected, the one between the two cells without its stretch
    /// across the new object (#4079). A line across a square cuts it in
    /// two.
    #[test]
    fn a_grid_of_open_lines_makes_its_cells_into_parts() {
        let mut app = App::headless();
        let layer = app.active_layer().unwrap();
        let mut ids = Vec::new();
        for i in 0..6 {
            let v = 10.0 * i as f64;
            for (a, b) in [((v, -2.0), (v, 52.0)), ((-2.0, v), (52.0, v))] {
                let mut path = BezPath::new();
                path.move_to(a);
                path.line_to(b);
                let id = app.engine.new_shape_id();
                let shape = Shape::new(id, ShapeKind::Path { path, closed: false });
                app.run(Command::AddShape { layer, shape });
                ids.push(id);
            }
        }
        app.select(ids.clone());
        app.tool = Tool::ShapeBuilder;
        let cell = app.builder_part_at(Point::new(15.0, 25.0)).expect("a cell");
        assert!((area(&cell) - 100.0).abs() < 0.1, "{}", area(&cell));
        assert!(app.builder_part_at(Point::new(55.0, 25.0)).is_none(), "outside");
        assert!(app.builder_part_at(Point::new(51.0, 25.0)).is_none(), "open beyond the grid");
        app.builder_take(Point::new(15.0, 25.0));
        app.builder_take(Point::new(25.0, 25.0));
        assert_eq!(app.builder.parts.len(), 2);
        app.builder_finish(false);
        let made = *app.selection.iter().find(|id| !ids.contains(id)).expect("made");
        assert!((page_area(&app, made) - 200.0).abs() < 0.2, "{}", page_area(&app, made));
        assert!(ids.iter().all(|id| app.doc().find_shape(*id).is_some()));
        assert!(ids.iter().all(|id| app.selection.contains(id)));
        // The line x = 20 (the fifth added) lost its stretch from y = 20
        // to 30, inside the new object; the others are whole.
        let len = |app: &App, id: ShapeId| -> f64 {
            app.doc()
                .find_shape(id)
                .expect("line")
                .page_path()
                .segments()
                .map(|s| s.arclen(1e-6))
                .sum()
        };
        assert!((len(&app, ids[4]) - 44.0).abs() < 0.01, "{}", len(&app, ids[4]));
        assert!((len(&app, ids[0]) - 54.0).abs() < 0.01);
        assert!((len(&app, ids[5]) - 54.0).abs() < 0.01, "{}", len(&app, ids[5]));
        // A line across a square cuts it in two.
        let sq = square(&mut app, 100.0, 0.0, 120.0, 20.0);
        let mut path = BezPath::new();
        path.move_to((95.0, 10.0));
        path.line_to((125.0, 10.0));
        let id = app.engine.new_shape_id();
        let shape = Shape::new(id, ShapeKind::Path { path, closed: false });
        app.run(Command::AddShape { layer, shape });
        app.select(vec![sq, id]);
        let half = app.builder_part_at(Point::new(110.0, 5.0)).expect("half");
        assert!((area(&half) - 200.0).abs() < 0.1, "{}", area(&half));
    }

    /// #4079: with lines alone selected, Alt and a click on a line takes
    /// its segment between the two nearest crossings away; an Alt drag
    /// takes away every segment it crosses; lines not selected are left.
    #[test]
    fn alt_deletes_the_segments_of_lines() {
        let mut app = App::headless();
        let layer = app.active_layer().unwrap();
        let line = |app: &mut App, a: (f64, f64), b: (f64, f64)| {
            let mut path = BezPath::new();
            path.move_to(a);
            path.line_to(b);
            let id = app.engine.new_shape_id();
            let shape = Shape::new(id, ShapeKind::Path { path, closed: false });
            app.run(Command::AddShape { layer, shape });
            id
        };
        let v = line(&mut app, (10.0, 0.0), (10.0, 40.0));
        let h1 = line(&mut app, (0.0, 10.0), (40.0, 10.0));
        let h2 = line(&mut app, (0.0, 30.0), (40.0, 30.0));
        let other = line(&mut app, (20.0, 0.0), (20.0, 40.0));
        app.select(vec![v, h1, h2]);
        app.tool = Tool::ShapeBuilder;
        let len = |app: &App, id: ShapeId| -> f64 {
            app.doc().find_shape(id).map_or(0.0, |s| {
                s.page_path().segments().map(|s| s.arclen(1e-6)).sum()
            })
        };
        app.builder.alt = true;
        assert!(app.builder_outline_near(Point::new(10.0, 20.0)));
        app.builder_segment_delete(|app| app.delete_virtual_segment_at(Point::new(10.0, 20.0)));
        assert!((len(&app, v) - 20.0).abs() < 0.01, "{}", len(&app, v));
        // The line at x = 20 is not selected: it does not cut h1.
        assert!((len(&app, h1) - 40.0).abs() < 0.01);
        app.builder_drag_end(&[Point::new(30.0, 5.0), Point::new(30.0, 15.0)]);
        assert!((len(&app, h1) - 10.0).abs() < 0.01, "{}", len(&app, h1));
        assert!((len(&app, other) - 40.0).abs() < 0.01, "not selected, left");
        assert_eq!(app.builder.session_steps, 2);
        app.builder_cancel();
        assert!((len(&app, v) - 40.0).abs() < 0.01);
        assert!((len(&app, h1) - 40.0).abs() < 0.01);
    }

    /// Alt takes the parts away: the overlap of two squares cut out of
    /// both, nothing new made.
    #[test]
    fn alt_takes_the_parts_away() {
        let mut app = App::headless();
        let a = square(&mut app, 0.0, 0.0, 20.0, 20.0);
        let b = square(&mut app, 10.0, 0.0, 30.0, 20.0);
        app.select(vec![a, b]);
        app.builder_take(Point::new(15.0, 10.0));
        let before = app.doc().pages[0]
            .layers
            .iter()
            .map(|l| l.shapes.len())
            .sum::<usize>();
        app.builder_finish(true);
        let after = app.doc().pages[0]
            .layers
            .iter()
            .map(|l| l.shapes.len())
            .sum::<usize>();
        assert_eq!(before, after);
        assert!((page_area(&app, a) - 200.0).abs() < 1e-6);
        assert!((page_area(&app, b) - 200.0).abs() < 1e-6);
    }

    /// The bar's options (#3220): Keep Originals leaves the squares as
    /// they were while the merge makes the new object; Cancel undoes every
    /// step since the tool was chosen; Accept keeps them and goes back to
    /// the Pick tool.
    #[test]
    fn keep_originals_cancel_and_accept() {
        let mut app = App::headless();
        let a = square(&mut app, 0.0, 0.0, 20.0, 20.0);
        let b = square(&mut app, 10.0, 0.0, 30.0, 20.0);
        app.select(vec![a, b]);
        app.set_tool(Tool::ShapeBuilder);
        let count = |app: &App| {
            app.doc().pages[0]
                .layers
                .iter()
                .map(|l| l.shapes.len())
                .sum::<usize>()
        };
        let before = count(&app);
        app.builder.keep_originals = true;
        app.builder_take(Point::new(15.0, 10.0));
        app.builder_finish(false);
        assert_eq!(count(&app), before + 1, "the new object, the squares kept");
        assert!((page_area(&app, a) - 400.0).abs() < 1e-6);
        assert!((page_area(&app, b) - 400.0).abs() < 1e-6);
        app.builder.keep_originals = false;
        app.builder_take(Point::new(5.0, 10.0));
        app.builder_finish(true);
        assert_eq!(app.builder.session_steps, 2);
        app.builder_cancel();
        assert_eq!(count(&app), before, "both steps undone");
        assert!((page_area(&app, a) - 400.0).abs() < 1e-6);
        assert_eq!(app.tool, Tool::ShapeBuilder, "the tool stays");
        assert!(app.selection.iter().all(|id| app.doc().find_shape(*id).is_some()));
        // Accept keeps what was built.
        app.select(vec![a, b]);
        app.builder_take(Point::new(15.0, 10.0));
        app.builder_finish(false);
        app.builder_accept();
        assert_eq!(app.tool, Tool::Pick);
        assert_eq!(app.builder.session_steps, 0);
        assert!(app.doc().find_shape(a).is_some());
        // Steps of another tool in between stop Cancel.
        app.set_tool(Tool::ShapeBuilder);
        app.select(vec![a, b]);
        app.builder_take(Point::new(25.0, 10.0));
        app.builder_finish(true);
        let c = square(&mut app, 50.0, 50.0, 60.0, 60.0);
        app.builder_cancel();
        assert!(app.doc().find_shape(c).is_some(), "not the tool's to undo");
    }

    /// Lines cut the parts too: a square crossed by a vertical and a
    /// sloping line, each part on one side of both (#3558).
    #[test]
    fn lines_cut_a_square_into_parts() {
        use tracedraw_core::document::GuideLine;
        let areas = vec![rect(0.0, 0.0, 20.0, 20.0)];
        let lines = [
            GuideLine::Vertical { x: 5.0 },
            GuideLine::Angled {
                x: 0.0,
                y: 0.0,
                angle: 45.0,
            },
        ];
        let left = part_at_cut(&areas, &lines[..1], &[], Point::new(2.0, 10.0)).unwrap();
        assert!((area(&left) - 100.0).abs() < 1e-6, "{}", area(&left));
        let below = part_at_cut(&areas, &lines[1..], &[], Point::new(15.0, 5.0)).unwrap();
        assert!((area(&below) - 200.0).abs() < 1e-6, "{}", area(&below));
        let corner = part_at_cut(&areas, &lines, &[], Point::new(15.0, 5.0)).unwrap();
        assert!((area(&corner) - 187.5).abs() < 1e-6, "{}", area(&corner));
        assert!(part_at_cut(&areas, &lines, &[], Point::new(5.0, 10.0)).is_none(), "on a line");
    }

    /// #4743: an angled grid (here 30 and 150 degrees, with the third
    /// direction) cuts along its own slanted lines.
    #[test]
    fn an_angled_grid_gives_slanted_cutting_lines() {
        use tracedraw_core::document::{GridKind, GridMode, GridSettings, GuideLine};
        let g = GridSettings {
            mode: GridMode::Advanced,
            kind: GridKind::Isometric,
            third_axis: true,
            ..Default::default()
        };
        let geom = crate::grid_geom::GridGeom::of(&g, Point::ZERO, 1.0, 1.0);
        assert!(!geom.rectilinear());
        let r = tracedraw_core::geometry::Rect::new(0.0, 0.0, 100.0, 100.0);
        let lines = angled_grid_lines(&geom, r, 1.0);
        let angles: Vec<f64> = lines
            .iter()
            .filter_map(|l| match l {
                GuideLine::Angled { angle, .. } => Some(angle.rem_euclid(180.0).round()),
                _ => None,
            })
            .collect();
        assert_eq!(angles.len(), lines.len());
        for want in [30.0, 150.0, 90.0] {
            assert!(angles.contains(&want), "{want} in {angles:?}");
        }
    }

    /// #4390: with Use Grid on, the grid's lines cut the selected object
    /// into cells, and with nothing selected a grid cell is a part.
    #[test]
    fn use_grid_cuts_by_the_grid_lines() {
        let mut app = App::headless();
        let a = square(&mut app, 0.0, 0.0, 20.0, 20.0);
        app.select(vec![a]);
        app.set_tool(Tool::ShapeBuilder);
        let g = app.doc().metadata.grid;
        let o = app.grid_origin();
        let p = Point::new(5.0, 5.0);
        let whole = app.builder_part_at(p).expect("the square");
        assert!((area(&whole) - 400.0).abs() < 1e-6, "{}", area(&whole));
        app.builder.use_grid = true;
        assert!(!app.builder_grid_lines().is_empty());
        // A hidden grid cuts nothing (#4682).
        app.show_grid = false;
        let hidden = app.builder_part_at(p).expect("the square");
        assert!((area(&hidden) - 400.0).abs() < 1e-6, "{}", area(&hidden));
        app.show_grid = true;
        let cell = app.builder_part_at(p).expect("a cell of the square");
        let b = cell.bounding_box();
        assert!(b.width() <= g.spacing_x + 1e-6 && b.height() <= g.spacing_y + 1e-6, "{b:?}");
        // A whole grid cell off the selection, on the page.
        app.selection.clear();
        let q = Point::new(o.x + 5.5 * g.spacing_x, o.y - 5.5 * g.spacing_y);
        let room = app.builder_part_at(q).expect("a grid cell");
        assert!((area(&room) - g.spacing_x * g.spacing_y).abs() < 1e-6, "{}", area(&room));
    }

    /// #4458: with Use Page on, the page's edges cut an object running
    /// off the page, and with nothing selected the page is a part; with
    /// guidelines on too, they cut the page.
    #[test]
    fn use_page_cuts_by_the_page_edges() {
        use tracedraw_core::document::GuideLine;
        let mut app = App::headless();
        let r = app.page_rect();
        let a = square(&mut app, r.x1 - 10.0, r.y0 + 10.0, r.x1 + 10.0, r.y0 + 30.0);
        app.select(vec![a]);
        app.set_tool(Tool::ShapeBuilder);
        let on_page = Point::new(r.x1 - 5.0, r.y0 + 20.0);
        let whole = app.builder_part_at(on_page).expect("the square");
        assert!((area(&whole) - 400.0).abs() < 1e-6);
        app.builder.use_page = true;
        let inside = app.builder_part_at(on_page).expect("its part on the page");
        assert!((area(&inside) - 200.0).abs() < 1e-6, "{}", area(&inside));
        app.selection.clear();
        let page = app.builder_part_at(r.center()).expect("the page");
        assert!((area(&page) - r.area()).abs() < 1e-3);
        let page_id = app.page;
        app.run(Command::AddGuide {
            page: page_id,
            guide: GuideLine::Vertical { x: r.center().x }.into(),
        });
        app.builder.use_guides = true;
        let half = app
            .builder_part_at(Point::new(r.x0 + 1.0, r.center().y))
            .expect("half the page");
        assert!((area(&half) - r.area() / 2.0).abs() < 1e-3, "{}", area(&half));
    }

    /// #6472: with Use Page on and only open curves selected, closing in
    /// a band inside the page, a click on the page round the band makes
    /// the room the tool showed, the band left out: the click dropped the
    /// selection as if the room were off it, and made the whole page.
    #[test]
    fn use_page_with_open_curves_makes_the_room_shown() {
        let mut app = App::headless();
        let layer = app.active_layer().unwrap();
        let r = app.page_rect();
        let c = r.center();
        let mut ids = Vec::new();
        // Four lines a little past each other at the corners, as drawn.
        for (a, b) in [
            ((c.x - 32.0, c.y - 30.0), (c.x + 32.0, c.y - 30.0)),
            ((c.x + 30.0, c.y - 32.0), (c.x + 30.0, c.y + 32.0)),
            ((c.x + 32.0, c.y + 30.0), (c.x - 32.0, c.y + 30.0)),
            ((c.x - 30.0, c.y + 32.0), (c.x - 30.0, c.y - 32.0)),
        ] {
            let mut path = BezPath::new();
            path.move_to(a);
            path.line_to(b);
            let id = app.engine.new_shape_id();
            let shape = Shape::new(
                id,
                ShapeKind::Path {
                    path,
                    closed: false,
                },
            );
            app.run(Command::AddShape { layer, shape });
            ids.push(id);
        }
        app.select(ids.clone());
        app.group_selection();
        app.set_tool(Tool::ShapeBuilder);
        app.builder.use_page = true;
        let p = Point::new(r.x0 + 10.0, r.y0 + 10.0);
        let shown = area(&app.builder_part_at(p).expect("the page round the band"));
        assert!((shown - (r.area() - 3600.0)).abs() < 1.0, "{shown}");
        assert!(!app.builder_off_selection(p), "the curves stay picked");
        let top = |app: &App| -> Vec<ShapeId> {
            app.doc()
                .all_layers()
                .flat_map(|l| l.shapes.iter().map(|s| s.id))
                .collect()
        };
        let before = top(&app);
        app.builder.parts.clear();
        app.builder_take(p);
        app.builder_finish(false);
        let made: Vec<_> = top(&app)
            .into_iter()
            .filter(|id| !before.contains(id))
            .filter_map(|id| app.doc().find_shape(id))
            .map(|s| area(&s.page_path()))
            .collect();
        assert_eq!(made.len(), 1, "{made:?}");
        assert!((made[0] - shown).abs() < 0.01 * shown, "{made:?}");
    }

    /// #5037: with Use Page on, the page's edges cut only along the
    /// page: an object off the page, beside its corner, is not cut where
    /// an edge would run on past the page.
    #[test]
    fn use_page_edges_do_not_run_on_past_the_page() {
        let mut app = App::headless();
        let r = app.page_rect();
        // Right of the page, across the line of its top edge.
        let a = square(&mut app, r.x1 + 10.0, r.y1 - 10.0, r.x1 + 30.0, r.y1 + 10.0);
        app.select(vec![a]);
        app.set_tool(Tool::ShapeBuilder);
        app.builder.use_page = true;
        let p = Point::new(r.x1 + 20.0, r.y1 + 5.0);
        let whole = app.builder_part_at(p).expect("the square");
        assert!((area(&whole) - 400.0).abs() < 1e-6, "{}", area(&whole));
        // Running onto the page, it is still cut at the page's edge.
        let b = square(&mut app, r.x1 - 10.0, r.y1 - 30.0, r.x1 + 10.0, r.y1 - 20.0);
        app.select(vec![b]);
        let off = app
            .builder_part_at(Point::new(r.x1 + 5.0, r.y1 - 25.0))
            .expect("its part off the page");
        assert!((area(&off) - 100.0).abs() < 1e-6, "{}", area(&off));
    }

    /// #5038: Use Grid cuts by the grid off the page too, as far as the
    /// window shows: a cell off the page, with nothing selected, is one
    /// cell, also for an isometric grid.
    #[test]
    fn use_grid_makes_whole_cells_off_the_page() {
        use tracedraw_core::document::{GridKind, GridMode};
        let mut app = App::headless();
        app.set_tool(Tool::ShapeBuilder);
        app.builder.use_grid = true;
        app.show_grid = true;
        app.canvas_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 1000.0));
        let page = app.page_rect();
        app.view.fit(page.inflate(page.width(), page.height()), app.canvas_rect);
        let seen = app.view.visible_page_rect(app.canvas_rect);
        assert!(seen.x0 < page.x0 - 50.0, "{seen:?}");
        let g = app.doc().metadata.grid;
        let o = app.grid_origin();
        let q = Point::new(
            o.x + ((page.x0 - 60.0 - o.x) / g.spacing_x).floor() * g.spacing_x + 0.37 * g.spacing_x,
            o.y + ((page.y0 - 60.0 - o.y) / g.spacing_y).floor() * g.spacing_y + 0.41 * g.spacing_y,
        );
        let cell = app.builder_part_at(q).expect("a grid cell off the page");
        assert!((area(&cell) - g.spacing_x * g.spacing_y).abs() < 1e-6, "{}", area(&cell));
        // An isometric grid: a cell off the page is as big as one on it.
        let mut grid = app.doc().metadata.grid;
        grid.mode = GridMode::Advanced;
        grid.kind = GridKind::Isometric;
        grid.third_axis = true;
        let mut meta = app.doc().metadata.clone();
        meta.grid = grid;
        app.run(Command::SetMetadata { metadata: meta });
        let on = app.builder_part_at(page.center()).expect("a cell on the page");
        let off = app
            .builder_part_at(Point::new(page.x0 - 63.3, page.y0 - 61.7))
            .expect("a cell off the page");
        assert!(
            (area(&on) - area(&off)).abs() < 1e-3 * area(&on).max(1.0),
            "{} vs {}",
            area(&on),
            area(&off)
        );
    }

    /// With Use Guidelines on and an object still selected, a room of
    /// the guidelines clear of it is a part at once: no click to drop the
    /// selection first; taking it makes an object of the room (#4223).
    #[test]
    fn guideline_rooms_off_the_selection_are_ready_at_once() {
        use tracedraw_core::document::GuideLine;
        let mut app = App::headless();
        let a = square(&mut app, 0.0, 0.0, 10.0, 10.0);
        let page = app.page;
        for line in [
            GuideLine::Vertical { x: 20.0 },
            GuideLine::Vertical { x: 30.0 },
            GuideLine::Horizontal { y: 20.0 },
            GuideLine::Horizontal { y: 30.0 },
        ] {
            app.run(Command::AddGuide { page, guide: line.into() });
        }
        app.select(vec![a]);
        app.set_tool(Tool::ShapeBuilder);
        let p = Point::new(25.0, 25.0);
        assert!(app.builder_part_at(p).is_none(), "Use Guidelines off");
        app.builder.use_guides = true;
        let room = app.builder_part_at(p).expect("the room is ready");
        assert!((area(&room) - 100.0).abs() < 1e-6, "{}", area(&room));
        assert!(app.builder_off_selection(p));
        assert!(!app.builder_off_selection(Point::new(5.0, 5.0)), "on the object");
        app.selection.clear();
        app.builder_take(p);
        app.builder_finish(false);
        let made = app.selection[0];
        assert_ne!(made, a);
        assert!((page_area(&app, made) - 100.0).abs() < 1e-6);
        assert!((page_area(&app, a) - 100.0).abs() < 1e-6, "the object is untouched");
    }

    /// With Use Guidelines on, two guidelines crossing beside a diamond
    /// close in, with its edge, the corner between them: that corner is a
    /// part, and taking it makes an object of it (#4456).
    #[test]
    fn two_guidelines_and_an_edge_close_in_a_part() {
        use tracedraw_core::document::GuideLine;
        let mut app = App::headless();
        let layer = app.active_layer().unwrap();
        let mut path = BezPath::new();
        path.move_to((10.0, 0.0));
        path.line_to((20.0, 10.0));
        path.line_to((10.0, 20.0));
        path.line_to((0.0, 10.0));
        path.close_path();
        let a = app.engine.new_shape_id();
        app.run(Command::AddShape {
            layer,
            shape: Shape::new(a, ShapeKind::Path { path, closed: true }),
        });
        let page = app.page;
        for line in [GuideLine::Vertical { x: 18.0 }, GuideLine::Horizontal { y: 18.0 }] {
            app.run(Command::AddGuide { page, guide: line.into() });
        }
        app.select(vec![a]);
        app.set_tool(Tool::ShapeBuilder);
        app.builder.use_guides = true;
        let p = Point::new(17.0, 17.0);
        let corner = app.builder_part_at(p).expect("the corner is a part");
        assert!((area(&corner) - 18.0).abs() < 1e-3, "{}", area(&corner));
        assert!(app.builder_part_at(Point::new(30.0, 30.0)).is_none(), "open beyond the crossing");
        assert!(app.builder_part_at(Point::new(17.0, 25.0)).is_none(), "open above the line");
        app.builder_take(p);
        app.builder_finish(false);
        let made = *app.selection.iter().find(|&&id| id != a).expect("a new object");
        assert!((page_area(&app, made) - 18.0).abs() < 1e-3);
        assert!((page_area(&app, a) - 200.0).abs() < 1e-3, "the diamond is untouched");
    }

    /// An Alt drag over lines shows, before it ends, the stretches it
    /// takes away: the same ones that go when it ends (#4223).
    #[test]
    fn alt_drag_shows_the_stretches_it_takes_away() {
        let mut app = App::headless();
        let layer = app.active_layer().unwrap();
        let mut ids = Vec::new();
        for (a, b) in [((0.0, 10.0), (30.0, 10.0)), ((10.0, 0.0), (10.0, 30.0)), ((20.0, 0.0), (20.0, 30.0))] {
            let mut path = BezPath::new();
            path.move_to(a);
            path.line_to(b);
            let id = app.engine.new_shape_id();
            app.run(Command::AddShape {
                layer,
                shape: Shape::new(id, ShapeKind::Path { path, closed: false }),
            });
            ids.push(id);
        }
        app.select(ids.clone());
        app.tool = Tool::ShapeBuilder;
        // Across the horizontal line between the two upright ones.
        let stroke = [Point::new(15.0, 5.0), Point::new(15.0, 15.0)];
        let shown = app.virtual_segments_along(&stroke, Some(&app.selection.clone()));
        assert_eq!(shown.len(), 1, "{shown:?}");
        let b = shown[0].bounding_box();
        assert!((b.x0 - 10.0).abs() < 1e-6 && (b.x1 - 20.0).abs() < 1e-6, "{b:?}");
        // The segment an Alt click would take.
        let one = app.virtual_segment_at(Point::new(25.0, 10.0), Some(&app.selection.clone())).expect("a segment");
        let b = one.bounding_box();
        assert!((b.x0 - 20.0).abs() < 1e-6 && (b.x1 - 30.0).abs() < 1e-6, "{b:?}");
        app.builder.alt = true;
        app.builder_drag_end(&stroke);
        let h = app.doc().find_shape(ids[0]).expect("the line stays in two");
        let hb = h.page_path().bounding_box();
        assert!((hb.x0 - 0.0).abs() < 1e-6 && (hb.x1 - 30.0).abs() < 1e-6);
        assert!(
            app.doc().find_shape(ids[0]).map(|s| s.page_path().segments().count()).unwrap_or(0) == 2,
            "the middle stretch went"
        );
    }

    /// With Use Guidelines on, the page's guidelines cut the objects: a
    /// click splits a square at a guideline, which stays; off, the square
    /// is one part (#3558).
    #[test]
    fn use_guidelines_cuts_the_objects_at_the_guidelines() {
        use tracedraw_core::document::GuideLine;
        let mut app = App::headless();
        let a = square(&mut app, 0.0, 0.0, 20.0, 20.0);
        let page = app.page;
        app.run(Command::AddGuide {
            page,
            guide: GuideLine::Vertical { x: 5.0 }.into(),
        });
        let guides = app.page_guides();
        app.select(vec![a]);
        app.set_tool(Tool::ShapeBuilder);
        let off = app.builder_part_at(Point::new(2.0, 10.0)).unwrap();
        assert!((area(&off) - 400.0).abs() < 1e-6);
        app.builder.use_guides = true;
        let on = app.builder_part_at(Point::new(2.0, 10.0)).unwrap();
        assert!((area(&on) - 100.0).abs() < 1e-6, "{}", area(&on));
        app.builder_take(Point::new(2.0, 10.0));
        app.builder_finish(false);
        assert!((page_area(&app, a) - 300.0).abs() < 1e-6, "{}", page_area(&app, a));
        assert_eq!(app.page_guides(), guides, "the guideline stays");
    }

    /// Smart Fill with Use Guidelines on: a guideline closes the area
    /// off, so a click left of it fills only that part of a square; off,
    /// the whole square (#3863).
    #[test]
    fn smart_fill_use_guidelines_stops_the_area_at_a_guideline() {
        use tracedraw_core::document::GuideLine;
        let mut app = App::headless();
        let a = square(&mut app, 0.0, 0.0, 20.0, 20.0);
        let page = app.page;
        app.run(Command::AddGuide {
            page,
            guide: GuideLine::Vertical { x: 5.0 }.into(),
        });
        app.area_fill_at(Point::new(2.0, 10.0));
        let whole = app.selection[0];
        assert_ne!(whole, a);
        assert!((page_area(&app, whole) - 400.0).abs() < 1e-3, "{}", page_area(&app, whole));
        app.area_fill_guides = true;
        app.area_fill_at(Point::new(2.0, 10.0));
        let part = app.selection[0];
        assert_ne!(part, whole);
        assert!((page_area(&app, part) - 100.0).abs() < 1e-3, "{}", page_area(&app, part));
    }

    fn circle(app: &mut App, r: Rect) -> ShapeId {
        let id = app.engine.new_shape_id();
        let layer = app.active_layer().unwrap();
        let mut s = Shape::new(id, ShapeKind::Ellipse { rect: r, arc: None });
        s.fill = tracedraw_core::Fill::Solid(tracedraw_core::Color::BLACK);
        app.run(Command::AddShape { layer, shape: s });
        id
    }

    fn page_elements(app: &App, id: ShapeId) -> usize {
        app.doc().find_shape(id).unwrap().page_path().elements().len()
    }

    /// #4123: a square and a circle over it, merged whole, make one
    /// object with a node at each crossing and the circle's arcs whole,
    /// not dozens of short pieces along the arc the parts shared; the
    /// circle's part outside the square, merged alone, leaves the rest
    /// of the circle clean too.
    #[test]
    fn a_square_merged_with_a_circle_keeps_its_arcs_whole() {
        let mut app = App::headless();
        let a = square(&mut app, 0.0, 0.0, 20.0, 20.0);
        let b = circle(&mut app, Rect::new(10.0, 0.0, 30.0, 20.0));
        app.select(vec![a, b]);
        app.set_tool(Tool::ShapeBuilder);
        for x in [3.0, 15.0, 28.0] {
            app.builder_take(Point::new(x, 10.0));
        }
        assert_eq!(app.builder.parts.len(), 3);
        app.builder_finish(false);
        assert!(app.doc().find_shape(a).is_none() && app.doc().find_shape(b).is_none());
        let made = app.selection[0];
        assert!(page_elements(&app, made) <= 8, "{}", page_elements(&app, made));
        // The square and the half of the circle outside it.
        let whole = 400.0 + std::f64::consts::PI * 50.0;
        assert!((page_area(&app, made) - whole).abs() < 0.1, "{}", page_area(&app, made));

        let mut app = App::headless();
        let a = square(&mut app, 0.0, 0.0, 20.0, 20.0);
        let b = circle(&mut app, Rect::new(10.0, 0.0, 30.0, 20.0));
        let disc = page_area(&app, b);
        app.select(vec![a, b]);
        app.set_tool(Tool::ShapeBuilder);
        app.builder_take(Point::new(28.0, 10.0));
        app.builder_finish(false);
        assert!(page_elements(&app, b) <= 6, "{}", page_elements(&app, b));
        assert!(page_elements(&app, a) <= 6, "{}", page_elements(&app, a));
        let made = *app.selection.iter().find(|id| **id != a && **id != b).unwrap();
        assert!(page_elements(&app, made) <= 6, "{}", page_elements(&app, made));
        let parts = page_area(&app, b) + page_area(&app, made);
        assert!((parts - disc).abs() < 1e-3, "{parts} {disc}");
    }

    /// #4123: with Remove Leftovers on, Accept deletes what is left of
    /// the objects the merges used, one undo step, and the shapes built
    /// stay selected; an object no merge touched stays; off, the leftovers
    /// stay as before.
    #[test]
    fn remove_leftovers_deletes_what_the_merges_left_on_accept() {
        for on in [false, true] {
            let mut app = App::headless();
            let a = square(&mut app, 0.0, 0.0, 20.0, 20.0);
            let b = square(&mut app, 10.0, 0.0, 30.0, 20.0);
            let far = square(&mut app, 50.0, 0.0, 60.0, 10.0);
            app.select(vec![a, b, far]);
            app.set_tool(Tool::ShapeBuilder);
            app.builder.remove_leftovers = on;
            app.builder_take(Point::new(5.0, 10.0));
            app.builder_take(Point::new(15.0, 10.0));
            app.builder_finish(false);
            let made = *app
                .selection
                .iter()
                .find(|id| ![a, b, far].contains(id))
                .unwrap();
            assert!(app.doc().find_shape(b).is_some(), "the rest of b, before Accept");
            app.builder_accept();
            assert_eq!(app.tool, Tool::Pick);
            assert!(app.doc().find_shape(made).is_some());
            assert!(app.doc().find_shape(far).is_some(), "untouched");
            assert_eq!(app.doc().find_shape(b).is_none(), on, "on: {on}");
            if on {
                assert_eq!(app.selection, vec![made]);
                assert_eq!(app.engine.undo_label(), Some("Shape Builder Leftovers"));
                app.engine.undo().unwrap();
                assert!(app.doc().find_shape(b).is_some());
            }
            assert!(app.builder.session_sources.is_empty() && app.builder.session_made.is_empty());
        }
    }

    /// #4123: with Use Guidelines on and nothing selected, the rooms the
    /// guidelines close in on every side are parts: a click in one makes
    /// a shape of it with the default fill and outline; outside every
    /// room, or with Use Guidelines off, there is none.
    #[test]
    fn guidelines_alone_make_parts() {
        use tracedraw_core::document::GuideLine;
        let mut app = App::headless();
        let page = app.page;
        for g in [
            GuideLine::Vertical { x: 10.0 },
            GuideLine::Vertical { x: 40.0 },
            GuideLine::Horizontal { y: 20.0 },
            GuideLine::Horizontal { y: 30.0 },
        ] {
            app.run(Command::AddGuide { page, guide: g.into() });
        }
        app.select(Vec::new());
        app.set_tool(Tool::ShapeBuilder);
        assert!(app.builder_part_at(Point::new(20.0, 25.0)).is_none(), "off");
        app.builder.use_guides = true;
        let room = app.builder_part_at(Point::new(20.0, 25.0)).expect("the room");
        assert!((area(&room) - 300.0).abs() < 1e-6, "{}", area(&room));
        assert!(app.builder_part_at(Point::new(5.0, 25.0)).is_none(), "open on a side");
        app.builder_take(Point::new(20.0, 25.0));
        app.builder_finish(false);
        let made = app.selection[0];
        assert!((page_area(&app, made) - 300.0).abs() < 1e-6);
        let mut want = Shape::new(made, ShapeKind::Path { path: BezPath::new(), closed: true });
        app.doc().defaults.apply_to(&mut want);
        let got = app.doc().find_shape(made).unwrap();
        assert_eq!(got.fill, want.fill);
        assert_eq!(got.stroke, want.stroke);
    }

    /// A screen line keeps no doubled point and no point where it turns
    /// straight back, which egui draws as long spikes (#4663, #4675).
    #[test]
    fn screen_runs_lose_doubled_points_and_back_turns() {
        use egui::pos2;
        let run = vec![
            pos2(0.0, 0.0),
            pos2(10.0, 0.0),
            pos2(10.1, 0.0),
            pos2(10.0, 10.0),
            pos2(10.0, 30.0),
            pos2(10.0, 10.2),
            pos2(0.0, 10.0),
            pos2(0.0, 0.2),
        ];
        let out = tidy_run(run, true);
        assert_eq!(
            out,
            vec![pos2(0.0, 0.0), pos2(10.0, 0.0), pos2(10.0, 10.0), pos2(0.0, 10.0)]
        );
    }

    /// What a merge leaves of an object along a shared edge, a sliver
    /// thinner than a fiftieth of a millimetre, is dropped; a real piece
    /// stays (#4663).
    #[test]
    fn slivers_are_dropped_from_what_is_left() {
        let mut p = rect(0.0, 0.0, 10.0, 10.0);
        let sliver = rect(20.0, 0.0, 30.0, 0.001);
        for el in sliver.elements() {
            p.push(*el);
        }
        let kept = without_slivers(&p);
        assert!((area(&kept) - 100.0).abs() < 1e-9, "{}", area(&kept));
        assert!(without_slivers(&sliver).elements().is_empty());
    }

    /// The Shape Builder's options come back as they were left at the
    /// next start (#4684).
    #[test]
    fn the_builder_options_are_kept_in_the_tool_settings() {
        let mut app = App::headless();
        app.builder.use_guides = true;
        app.builder.use_page = true;
        app.builder.remove_leftovers = true;
        let prefs = app.tool_prefs();
        let mut next = App::headless();
        assert!(!next.builder.use_guides);
        next.apply_tool_prefs(&prefs);
        assert!(next.builder.use_guides && next.builder.use_page && next.builder.remove_leftovers);
        assert!(!next.builder.use_grid && !next.builder.keep_originals);
    }
}

#[cfg(test)]
mod lines_merge_tests {
    use super::*;

    /// #4681: an open curve shaped like a U with one guideline across it
    /// and Use Guidelines on: the room the curve and the guideline close
    /// in is a part; the rest of the U is not closed in.
    #[test]
    fn an_open_curve_and_a_guideline_close_in_a_part() {
        use tracedraw_core::document::GuideLine;
        let mut app = App::headless();
        let layer = app.active_layer().unwrap();
        let page = app.page;
        app.run(Command::AddGuide {
            page,
            guide: GuideLine::Horizontal { y: 10.0 }.into(),
        });
        let mut path = BezPath::new();
        path.move_to((0.0, 0.0));
        path.line_to((0.0, 20.0));
        path.line_to((20.0, 20.0));
        path.line_to((20.0, 0.0));
        let id = app.engine.new_shape_id();
        let shape = Shape::new(id, ShapeKind::Path { path, closed: false });
        app.run(Command::AddShape { layer, shape });
        app.select(vec![id]);
        app.set_tool(Tool::ShapeBuilder);
        app.builder.use_guides = true;
        let part = app.builder_part_at(Point::new(10.0, 15.0)).expect("a part");
        let a = tracedraw_core::shaping::filled_area(&part, Default::default());
        assert!((a - 200.0).abs() < 0.2, "{a}");
        assert!(app.builder_part_at(Point::new(10.0, 5.0)).is_none());
    }

    /// #4677: with Use Guidelines on, Alt and a click on an outline takes
    /// away its stretch only as far as the guideline across it.
    #[test]
    fn alt_segments_end_at_guidelines() {
        use tracedraw_core::document::GuideLine;
        use tracedraw_core::geometry::ParamCurveArclen as _;
        let mut app = App::headless();
        let layer = app.active_layer().unwrap();
        let page = app.page;
        app.run(Command::AddGuide {
            page,
            guide: GuideLine::Vertical { x: 10.0 }.into(),
        });
        let mut path = BezPath::new();
        path.move_to((0.0, 0.0));
        path.line_to((40.0, 0.0));
        let id = app.engine.new_shape_id();
        let shape = Shape::new(id, ShapeKind::Path { path, closed: false });
        app.run(Command::AddShape { layer, shape });
        app.select(vec![id]);
        app.set_tool(Tool::ShapeBuilder);
        app.builder.use_guides = true;
        assert!(app.builder_segment_delete(|app| app.delete_virtual_segment_at(Point::new(5.0, 0.0))));
        let len: f64 = app
            .doc()
            .find_shape(id)
            .map_or(0.0, |s| s.page_path().segments().map(|s| s.arclen(1e-6)).sum());
        assert!((len - 30.0).abs() < 0.01, "{len}");
    }

    /// Segments only (#4746): two squares overlapping; a drag across the
    /// free bottom edge of the left one makes the stretch of its outline
    /// between the two crossings with the other square a new open line with the left
    /// square's outline, and no area is made or cut; Alt removes it from
    /// the square instead.
    #[test]
    fn segments_only_makes_lines_and_never_areas() {
        use tracedraw_core::geometry::ParamCurveArclen as _;
        let mut app = App::headless();
        let layer = app.active_layer().unwrap();
        let mut ids = Vec::new();
        for (x, y) in [(0.0, 0.0), (10.0, 5.0)] {
            let id = app.engine.new_shape_id();
            let mut shape = Shape::new(
                id,
                ShapeKind::Path {
                    path: tracedraw_core::geometry::Rect::new(x, y, x + 20.0, y + 20.0).to_path(0.1),
                    closed: true,
                },
            );
            shape.stroke = Some(tracedraw_core::style::Stroke {
                width: 2.0,
                ..Default::default()
            });
            app.run(Command::AddShape { layer, shape });
            ids.push(id);
        }
        app.select(ids.clone());
        app.set_tool(Tool::ShapeBuilder);
        app.builder.segment_mode = true;
        let before = app.doc().layer(layer).map_or(0, |l| l.shapes.len());
        let found = app.virtual_segments_with_source_along(
            &[Point::new(5.0, -3.0), Point::new(5.0, 3.0)],
            Some(&ids),
        );
        assert!(!found.is_empty());
        assert!(app.builder_segment_add(found));
        let shapes: Vec<Shape> = app.doc().layer(layer).map(|l| l.shapes.clone()).unwrap_or_default();
        assert_eq!(shapes.len(), before + 1, "one new line");
        let line = shapes.iter().find(|s| !ids.contains(&s.id)).expect("line");
        assert!(matches!(line.kind, ShapeKind::Path { closed: false, .. }));
        assert_eq!(line.fill, tracedraw_core::style::Fill::None);
        assert_eq!(line.stroke.as_ref().map(|s| s.width), Some(2.0));
        let len: f64 = line.page_path().segments().map(|s| s.arclen(1e-6)).sum();
        // From the crossing on the top edge round the free corners to the
        // crossing on the right edge: 10 + 20 + 20 + 5.
        assert!((len - 55.0).abs() < 0.05, "crossing to crossing: {len}");
        // The squares are untouched.
        for id in &ids {
            let s = app.doc().find_shape(*id).expect("square");
            assert!(matches!(s.kind, ShapeKind::Path { closed: true, .. }));
        }
        assert_eq!(app.engine.undo_label(), Some("Shape Builder Segment"));
    }

    /// #4678: four parallel lines and a copy turned across them; three
    /// cells merged make one object with one outline, an L of six nodes:
    /// no slit is left along the lines between the cells (each cell is
    /// cut a hair short of the lines), and the lines lose the stretches
    /// inside it.
    #[test]
    fn cells_of_lines_merge_into_one_outline() {
        let mut app = App::headless();
        let layer = app.active_layer().unwrap();
        let mut ids = Vec::new();
        for turn in [0.0, std::f64::consts::FRAC_PI_2 * 0.9] {
            for i in 0..4 {
                let v = 10.0 * i as f64;
                let mut path = BezPath::new();
                path.move_to((v, -2.0));
                path.line_to((v, 32.0));
                let id = app.engine.new_shape_id();
                let mut shape = Shape::new(id, ShapeKind::Path { path, closed: false });
                shape.transform = Affine::translate((15.0, 15.0))
                    * Affine::rotate(turn)
                    * Affine::translate((-15.0, -15.0));
                app.run(Command::AddShape { layer, shape });
                ids.push(id);
            }
        }
        app.select(ids.clone());
        app.tool = Tool::ShapeBuilder;
        for p in [(15.0, 15.0), (25.0, 15.0), (15.0, 25.0)] {
            app.builder_take(Point::new(p.0, p.1));
        }
        app.builder_finish(false);
        let made = *app.selection.iter().find(|id| !ids.contains(id)).expect("made");
        let path = app.doc().find_shape(made).unwrap().page_path();
        let starts = path
            .elements()
            .iter()
            .filter(|e| matches!(e, tracedraw_core::geometry::PathEl::MoveTo(_)))
            .count();
        assert_eq!(starts, 1, "{:?}", path.elements());
        assert_eq!(path.elements().len(), 7, "{:?}", path.elements());
        let a = tracedraw_core::shaping::filled_area(&path, Default::default());
        assert!(a > 300.0 && a < 306.0, "{a}");
    }
}

#[cfg(test)]
mod open_curve_and_grid_tests {
    use super::*;
    use crate::app::App;
    use crate::tools::Tool;
    use tracedraw_core::command::Command;
    use tracedraw_core::geometry::PathEl;

    /// #5356: a rectangle cut by an open curve; the part taken and what is
    /// left of the rectangle follow the curve as one curve, not the many
    /// short lines of the thin gap round it, and the curve itself stays
    /// whole (it bounds the new object, nothing of it lies inside).
    #[test]
    fn parts_cut_by_an_open_curve_follow_the_curve() {
        let mut app = App::headless();
        let layer = app.active_layer().unwrap();
        let mut sq = BezPath::new();
        sq.move_to((0.0, 0.0));
        sq.line_to((40.0, 0.0));
        sq.line_to((40.0, 30.0));
        sq.line_to((0.0, 30.0));
        sq.close_path();
        let a = app.engine.new_shape_id();
        app.run(Command::AddShape {
            layer,
            shape: Shape::new(a, ShapeKind::Path { path: sq, closed: true }),
        });
        let mut c = BezPath::new();
        c.move_to((-5.0, 10.0));
        c.curve_to((10.0, -10.0), (30.0, 40.0), (45.0, 15.0));
        let b = app.engine.new_shape_id();
        app.run(Command::AddShape {
            layer,
            shape: Shape::new(b, ShapeKind::Path { path: c.clone(), closed: false }),
        });
        app.select(vec![a, b]);
        app.tool = Tool::ShapeBuilder;
        app.builder_take(Point::new(5.0, 25.0));
        app.builder_finish(false);
        let shapes = app.doc().layer(layer).unwrap().shapes.clone();
        assert_eq!(shapes.len(), 3);
        for s in &shapes {
            let p = s.page_path();
            assert!(p.elements().len() <= 6, "{:?}: {:?}", s.id, p.elements());
            if s.id == b {
                assert_eq!(p.elements(), c.elements(), "the curve stays whole");
            } else {
                let curves = p.elements().iter().filter(|e| matches!(e, PathEl::CurveTo(..))).count();
                assert_eq!(curves, 1, "{:?}", p.elements());
            }
        }
    }

    /// #5359: cells of a graph paper merged, along any path through the
    /// grid, make one outline with no line left across it and no step
    /// where two cells met, covering the cells taken.
    #[test]
    fn graph_paper_cells_merge_with_no_inner_lines() {
        for (rx, ry, rw, rh) in [(3.7, 11.3, 99.4, 66.6), (0.0, 0.0, 100.0, 70.0), (-13.31, 7.77, 57.1, 41.3)] {
            for trial in 0..6u32 {
                let mut app = App::headless();
                app.graph_rows = 5;
                app.graph_cols = 7;
                app.create_graph_paper(tracedraw_core::geometry::Rect::new(rx, ry, rx + rw, ry + rh));
                let group = app.selection[0];
                let layer = app.active_layer().unwrap();
                let before: Vec<ShapeId> = app.doc().layer(layer).unwrap().shapes.iter().map(|s| s.id).collect();
                app.select(vec![group]);
                app.tool = Tool::ShapeBuilder;
                let (cw, ch) = (rw / 7.0, rh / 5.0);
                let mut seed = trial * 7919 + 13;
                let (mut c, mut r) = (trial % 7, trial % 5);
                let mut cells = std::collections::HashSet::new();
                for _ in 0..8 {
                    cells.insert((c, r));
                    app.builder_take(Point::new(rx + (f64::from(c) + 0.5) * cw, ry + (f64::from(r) + 0.5) * ch));
                    seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                    match (seed >> 16) % 4 {
                        0 => c = (c + 1).min(6),
                        1 => c = c.saturating_sub(1),
                        2 => r = (r + 1).min(4),
                        _ => r = r.saturating_sub(1),
                    }
                }
                app.builder_finish(false);
                let made: Vec<Shape> = app
                    .doc()
                    .layer(layer)
                    .unwrap()
                    .shapes
                    .iter()
                    .filter(|s| !before.contains(&s.id))
                    .cloned()
                    .collect();
                assert_eq!(made.len(), 1);
                let p = made[0].page_path();
                let moves = p.elements().iter().filter(|e| matches!(e, PathEl::MoveTo(_))).count();
                assert_eq!(moves, 1, "{:?}", p.elements());
                let pts: Vec<Point> = p
                    .elements()
                    .iter()
                    .filter_map(|e| match *e {
                        PathEl::MoveTo(q) | PathEl::LineTo(q) => Some(q),
                        _ => None,
                    })
                    .collect();
                let n = pts.len();
                for i in 0..n {
                    let (a, b, c) = (pts[(i + n - 1) % n], pts[i], pts[(i + 1) % n]);
                    assert!((b - a).cross(c - b).abs() > 1e-6, "step at {b:?}: {:?}", p.elements());
                }
                let want = cells.len() as f64 * cw * ch;
                let got = tracedraw_core::shaping::filled_area(&p, Default::default());
                assert!((got - want).abs() < 1e-3, "{got} vs {want}");
            }
        }
    }

    /// #5365: objects drawn beside the page go to the desktop layer; in
    /// Segments only their segments are found as those on the page are,
    /// an open curve's stretch between the crossings of a square too.
    #[test]
    fn segments_beside_the_page_on_the_desktop_layer() {
        use tracedraw_core::geometry::ParamCurveArclen as _;
        for square_on_desktop in [true, false] {
            let mut app = App::headless();
            let desktop = app.desktop_layer().expect("a desktop layer");
            let page_layer = app.active_layer().unwrap();
            let r = app.page_rect();
            let (x, y) = (r.x1 + 50.0, r.y0 + 20.0);
            let mut sq = BezPath::new();
            sq.move_to((x, y - 10.0));
            sq.line_to((x + 20.0, y - 10.0));
            sq.line_to((x + 20.0, y + 10.0));
            sq.line_to((x, y + 10.0));
            sq.close_path();
            let a = app.engine.new_shape_id();
            app.run(Command::AddShape {
                layer: if square_on_desktop { desktop } else { page_layer },
                shape: Shape::new(a, ShapeKind::Path { path: sq, closed: true }),
            });
            let mut l = BezPath::new();
            l.move_to((x - 10.0, y));
            l.line_to((x + 30.0, y));
            let b = app.engine.new_shape_id();
            app.run(Command::AddShape {
                layer: desktop,
                shape: Shape::new(b, ShapeKind::Path { path: l, closed: false }),
            });
            app.select(vec![a, b]);
            app.set_tool(Tool::ShapeBuilder);
            app.builder.segment_mode = true;
            let p = Point::new(x + 10.0, y);
            let (s, piece) = app
                .virtual_segment_with_source_at(p, Some(&app.selection.clone()))
                .expect("the segment under the pointer");
            assert_eq!(s.id, b);
            let len: f64 = piece.segments().map(|q| q.arclen(1e-6)).sum();
            assert!((len - 20.0).abs() < 1e-6, "crossing to crossing: {len}");
            let along = app.virtual_segments_with_source_along(
                &[Point::new(x + 10.0, y - 3.0), Point::new(x + 10.0, y + 3.0)],
                Some(&app.selection.clone()),
            );
            assert_eq!(along.len(), 1);
            assert!(app.builder_segment_add(along));
        }
    }
}
