//! Second wave of tools: Contour, Crop, Knife, Spiral, Common Shapes,
//! Brush Strokes (calligraphic), Parallel Dimension, Connector, Table,
//! and Convert Outline To Object. These produce static results; see
//! docs/features.md.

use crate::app::{App, Drag};
use crate::tools::Tool;
use egui::{Modifiers, PointerButton, Response};
use tracedraw_core::{
    document::{Shape, ShapeKind},
    geometry::{BezPath, Point, Rect, Shape as _, Vec2},
    Command, Fill, ShapeId, Stroke,
};

pub use crate::common_shapes::CommonShape;

/// Archimedean or logarithmic spiral inscribed in `rect`. A logarithmic
/// spiral widens by `expansion` (1 to 100, Options > Tools > Spiral,
/// #1436): its radius grows as `(e^(k t) - 1) / (e^k - 1)` with
/// `k = expansion / 25`, so 100 widens as it always did and 1 is almost an
/// even spiral.
pub fn spiral_path(rect: Rect, revolutions: u32, logarithmic: bool, expansion: u32) -> BezPath {
    let k = f64::from(expansion.clamp(1, 100)) / 25.0;
    let c = rect.center();
    let (rx, ry) = (rect.width() / 2.0, rect.height() / 2.0);
    let turns = revolutions.max(1) as f64;
    let steps = (turns * 48.0) as usize;
    let mut pts = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let t = i as f64 / steps as f64;
        let a = t * turns * std::f64::consts::TAU;
        let r = if logarithmic {
            ((t * k).exp() - 1.0) / (k.exp() - 1.0)
        } else {
            t
        };
        pts.push(Point::new(c.x + rx * r * a.cos(), c.y + ry * r * a.sin()));
    }
    tracedraw_core::geometry::smooth_path(&pts, false)
}

/// The drawn points of a stroke evened out (#4068): each moved to the
/// Gaussian-weighted mean of its neighbours along the stroke, `sigma` the
/// spread in the stroke's length units; the first and last points stay
/// where they were drawn. The hand's tremor goes, the shape stays.
pub fn smooth_stroke(points: &[Point], sigma: f64) -> Vec<Point> {
    let n = points.len();
    if n < 3 || !(sigma.is_finite() && sigma > 1e-9) {
        return points.to_vec();
    }
    let mut at = Vec::with_capacity(n);
    let mut s = 0.0;
    for (i, p) in points.iter().enumerate() {
        if i > 0 {
            s += (*p - points[i - 1]).hypot();
        }
        at.push(s);
    }
    let reach = 3.0 * sigma;
    let mut out = Vec::with_capacity(n);
    out.push(points[0]);
    let mut lo = 0;
    for i in 1..n - 1 {
        while at[i] - at[lo] > reach {
            lo += 1;
        }
        // The window narrows near the ends, so they are not pulled in.
        let room = (at[i] - at[0]).min(at[n - 1] - at[i]);
        let sig = sigma.min(room / 3.0).max(1e-9);
        let (mut wx, mut wy, mut wsum) = (0.0, 0.0, 0.0);
        let mut j = lo;
        while j < n && at[j] - at[i] <= reach {
            let d = (at[j] - at[i]) / sig;
            let w = (-0.5 * d * d).exp();
            wx += w * points[j].x;
            wy += w * points[j].y;
            wsum += w;
            j += 1;
        }
        out.push(if wsum > 0.0 {
            Point::new(wx / wsum, wy / wsum)
        } else {
            points[i]
        });
    }
    out.push(points[n - 1]);
    out
}

/// A freehand stroke drawn through `raw` as few nodes as stay within
/// `tol` (mm, from the Smoothing setting): the points are thinned to
/// within `tol`, drawn as a curve through them by [`fit_freehand`] (with
/// its corners and straight stretches) and that curve is fitted again
/// with long cubic curves, so a gentle bend takes one or two nodes
/// rather than one every few millimetres (#2887). `None` for a stroke of
/// one point.
pub fn freehand_path(
    raw: &[Point],
    tol: f64,
    corner_deg: Option<f64>,
    straight: Option<(f64, f64)>,
) -> Option<BezPath> {
    let tol = if tol.is_finite() { tol.max(0.02) } else { 0.02 };
    let pts = tracedraw_core::geometry::simplify(raw, tol);
    if pts.len() < 2 {
        return None;
    }
    let path = fit_freehand(raw, &pts, corner_deg, straight);
    if pts.len() < 4 {
        return Some(path);
    }
    let fitted = tracedraw_core::fit::fit_path(&path, tol);
    use tracedraw_core::geometry::PathEl;
    let nodes = |p: &BezPath| p.elements().len();
    let sane = fitted.elements().len() >= 2
        && fitted.elements().iter().all(|e| match *e {
            PathEl::MoveTo(p) | PathEl::LineTo(p) => p.is_finite(),
            PathEl::QuadTo(a, p) => a.is_finite() && p.is_finite(),
            PathEl::CurveTo(a, b, p) => a.is_finite() && b.is_finite() && p.is_finite(),
            PathEl::ClosePath => false,
        });
    Some(if sane && nodes(&fitted) < nodes(&path) {
        fitted
    } else {
        path
    })
}

/// A freehand stroke as a curve through its simplified points `pts`
/// (taken from `raw`, the points as drawn): smooth as
/// `geometry::smooth_path` makes it, except at the nodes where the stroke
/// turns by more than `corner_deg` (cusps, each handle pointing at its
/// neighbour) and on the stretches at least `straight.1` long whose raw
/// points stay within `straight.0` of the line between their ends
/// (straight segments). Options > Tools > Curves (#1436).
pub fn fit_freehand(
    raw: &[Point],
    pts: &[Point],
    corner_deg: Option<f64>,
    straight: Option<(f64, f64)>,
) -> BezPath {
    let n = pts.len();
    if n < 3 || (corner_deg.is_none() && straight.is_none()) {
        return tracedraw_core::geometry::smooth_path(pts, false);
    }
    // Where each kept point lies in the raw stroke.
    let mut at = Vec::with_capacity(n);
    let mut from = 0;
    for p in pts {
        let i = raw[from..]
            .iter()
            .position(|q| (*q - *p).hypot() < 1e-9)
            .map_or(from, |k| from + k);
        at.push(i);
        from = i;
    }
    let corner: Vec<bool> = (0..n)
        .map(|i| {
            if i == 0 || i + 1 == n {
                return false;
            }
            let (a, b) = (pts[i] - pts[i - 1], pts[i + 1] - pts[i]);
            let (la, lb) = (a.hypot(), b.hypot());
            if la < 1e-12 || lb < 1e-12 {
                return false;
            }
            let turn = (a.dot(b) / (la * lb)).clamp(-1.0, 1.0).acos().to_degrees();
            corner_deg.is_some_and(|d| turn > d)
        })
        .collect();
    let line: Vec<bool> = (0..n - 1)
        .map(|i| {
            let Some((tol, min_len)) = straight else {
                return false;
            };
            let (a, b) = (pts[i], pts[i + 1]);
            let len = (b - a).hypot();
            if len < min_len {
                return false;
            }
            let dir = (b - a) / len;
            raw[at[i]..=at[i + 1].max(at[i])]
                .iter()
                .all(|q| (dir.cross(*q - a)).abs() <= tol)
        })
        .collect();
    let get = |i: isize| pts[i.clamp(0, n as isize - 1) as usize];
    let handle = |from: Point, along: Vec2, len: f64| -> Point {
        let l = along.hypot();
        if l < 1e-12 {
            from
        } else {
            from + along * (len / (3.0 * l))
        }
    };
    let mut path = BezPath::new();
    path.move_to(pts[0]);
    for i in 0..n - 1 {
        let (p1, p2) = (pts[i], pts[i + 1]);
        if line[i] {
            path.line_to(p2);
            continue;
        }
        let len = (p2 - p1).hypot();
        // A node beside a straight segment or at a corner takes the
        // direction of this segment alone, as a cusp does.
        let sharp_start = corner[i] || (i > 0 && line[i - 1]);
        let sharp_end = corner[i + 1] || (i + 2 < n && line[i + 1]);
        let c1 = if sharp_start {
            handle(p1, p2 - p1, len)
        } else {
            handle(p1, p2 - get(i as isize - 1), len)
        };
        let c2 = if sharp_end {
            handle(p2, p1 - p2, len)
        } else {
            handle(p2, p1 - get(i as isize + 2), len)
        };
        path.curve_to(c1, c2, p2);
    }
    path
}

/// Where the Knife's straight cut from `start` ends with the pointer at
/// `p`: there, or with the constrain key held on the nearest line in
/// steps of the constrain angle.
pub(crate) fn knife_end(start: Point, p: Point, held: bool, step_deg: f64) -> Point {
    if held {
        crate::interaction::constrain_from(start, p, step_deg)
    } else {
        p
    }
}

/// A grid of `rows` x `cols` cells covering `rect`: the outer frame and
/// the inner lines (previews of Graph Paper and Table).
pub fn grid_path(rect: Rect, rows: u32, cols: u32) -> BezPath {
    let mut p = rect.to_path(0.01);
    let (rows, cols) = (rows.max(1), cols.max(1));
    for c in 1..cols {
        let x = rect.x0 + rect.width() * c as f64 / cols as f64;
        p.move_to((x, rect.y0));
        p.line_to((x, rect.y1));
    }
    for r in 1..rows {
        let y = rect.y0 + rect.height() * r as f64 / rows as f64;
        p.move_to((rect.x0, y));
        p.line_to((rect.x1, y));
    }
    p
}

/// The rings of a radial grid in `rect`, outermost first: `rings`
/// ellipses evenly spaced from the middle out to the box's edge.
pub fn radial_rings(rect: Rect, rings: u32) -> Vec<Rect> {
    let n = rings.max(1);
    let c = rect.center();
    (0..n)
        .map(|i| {
            let k = (n - i) as f64 / n as f64;
            let (rx, ry) = (rect.width() / 2.0 * k, rect.height() / 2.0 * k);
            Rect::new(c.x - rx, c.y - ry, c.x + rx, c.y + ry)
        })
        .collect()
}

/// The spokes of a radial grid in `rect`: `spokes` lines from the middle
/// to the outer ring, evenly round, the first pointing up.
pub fn radial_spokes(rect: Rect, spokes: u32) -> Vec<(Point, Point)> {
    let c = rect.center();
    let (rx, ry) = (rect.width() / 2.0, rect.height() / 2.0);
    (0..spokes)
        .map(|i| {
            let a = std::f64::consts::FRAC_PI_2 + std::f64::consts::TAU * i as f64 / spokes as f64;
            (c, Point::new(c.x + rx * a.cos(), c.y + ry * a.sin()))
        })
        .collect()
}

/// A radial grid's outline, for the preview: its rings and spokes.
pub fn radial_grid_path(rect: Rect, rings: u32, spokes: u32) -> BezPath {
    let mut p = BezPath::new();
    for r in radial_rings(rect, rings) {
        p.extend(kurbo::Ellipse::from_rect(r).path_elements(0.01));
    }
    for (a, b) in radial_spokes(rect, spokes) {
        p.move_to(a);
        p.line_to(b);
    }
    p
}

/// The most outlines one Outline Offset makes of an object.
pub const OUTLINE_OFFSET_STEPS: u32 = 50;

impl App {
    pub fn tools2_input(&mut self, response: &Response, p: Point, mods: Modifiers) {
        match self.tool {
            Tool::Knife if self.knife.mode == crate::knife::KnifeMode::Freehand => {
                if response.drag_started_by(PointerButton::Primary) {
                    self.drag = Drag::Freehand { points: vec![p] };
                }
                if response.dragged_by(PointerButton::Primary) {
                    if let Drag::Freehand { points } = &mut self.drag {
                        if points
                            .last()
                            .map(|l| (*l - p).hypot() > 0.2)
                            .unwrap_or(true)
                        {
                            points.push(p);
                        }
                    }
                }
            }
            Tool::Knife => {
                let p = self.snap_point(p);
                if response.drag_started_by(PointerButton::Primary) {
                    self.drag = Drag::Box {
                        start: p,
                        current: p,
                        from_center: false,
                    };
                }
                if response.dragged_by(PointerButton::Primary) {
                    // The constrain key, or Shift, keeps the cut to steps
                    // of the constrain angle: level, upright (#5748).
                    let held = self.constrain_held(&mods) || mods.shift;
                    let step = self.settings.constrain_angle;
                    if let Drag::Box { start, current, .. } = &mut self.drag {
                        *current = knife_end(*start, p, held, step);
                    }
                }
            }
            // Cells, lines and edge pointers of a table; elsewhere a drag
            // draws a new table (`table_tool.rs`).
            Tool::Table => self.table_tool_input(response, p, mods),
            Tool::Spiral | Tool::CommonShapes => self.box_like_input(response, p, mods),
            Tool::BrushStrokes | Tool::PainterlyBrush => {
                if self.tool == Tool::PainterlyBrush && response.clicked_by(PointerButton::Primary)
                {
                    // A click picks the object to paint with the bar.
                    match self.hit_test(p) {
                        Some(id) => self.select(vec![id]),
                        None => self.selection.clear(),
                    }
                }
                if response.drag_started_by(PointerButton::Primary) {
                    self.drag = Drag::Freehand { points: vec![p] };
                    self.pen_stroke = crate::pen::PenStroke::start(self.pen_pressure);
                }
                if response.dragged_by(PointerButton::Primary) {
                    if let Drag::Freehand { points } = &mut self.drag {
                        if points
                            .last()
                            .map(|l| (*l - p).hypot() > 0.3)
                            .unwrap_or(true)
                        {
                            points.push(p);
                            let n = points.len();
                            self.pen_stroke.record(n, self.pen_pressure);
                        }
                    }
                }
            }
            Tool::ParallelDimension => self.dimension_input(response, p),
            Tool::Connector => {
                if response.drag_started_by(PointerButton::Primary) {
                    if let Some(id) = self.hit_test_inside(p) {
                        self.drag = Drag::Connector {
                            from: id,
                            start: p,
                            current: p,
                        };
                    }
                }
                if response.dragged_by(PointerButton::Primary) {
                    if let Drag::Connector { current, .. } = &mut self.drag {
                        *current = p;
                    }
                }
            }
            _ => {}
        }
    }

    pub(crate) fn box_like_input(&mut self, response: &Response, p: Point, mods: Modifiers) {
        // The Common Shapes tool drags the handles of the selected shape
        // it drew, as the Shape tool does, so a shape is adjusted right
        // after it is drawn (#4045).
        if self.tool == Tool::CommonShapes {
            if response.drag_started_by(PointerButton::Primary) {
                if let Some((s, node @ crate::kind_nodes::KindNode::Adjust { .. })) =
                    self.kind_node_at(p)
                {
                    self.drag = Drag::KindNode {
                        shape: s.id,
                        node,
                        start: Box::new(s),
                        single: false,
                        chosen: [false; 4],
                        others: Vec::new(),
                        begun: false,
                        turn: 0.0,
                    };
                    return;
                }
            }
            if matches!(self.drag, Drag::KindNode { .. }) {
                if response.dragged_by(PointerButton::Primary) {
                    self.kind_node_drag_step(p, mods);
                }
                return;
            }
        }
        let p = self.snap_point(p);
        if response.drag_started_by(PointerButton::Primary) {
            self.drag = Drag::Box {
                start: p,
                current: p,
                from_center: mods.shift,
            };
            self.box_regular = false;
        }
        if response.dragged_by(PointerButton::Primary) {
            self.box_regular = mods.ctrl;
            // Ctrl keeps a shape of My shapes in its own proportions.
            let aspect = match self.tool {
                Tool::CommonShapes => self.picked_my_shape().map(|m| m.aspect),
                _ => None,
            };
            if let Drag::Box {
                start,
                current,
                from_center,
            } = &mut self.drag
            {
                let mut q = p;
                if let Some(a) = aspect.filter(|_| mods.ctrl) {
                    q = crate::my_shapes::keep_proportions(a, *start, q);
                } else if mods.ctrl {
                    let d = q - *start;
                    let m = d.x.abs().max(d.y.abs());
                    q = *start + Vec2::new(m * d.x.signum(), m * d.y.signum());
                }
                *from_center = mods.shift;
                *current = q;
            }
        }
    }

    /// The object a box drag with the current tool would create, as page
    /// space outlines, so the shape itself follows the pointer while
    /// dragging (shape tools never show an empty box). `None` when the drag does not create an object outline
    /// (crop, zoom, text frames).
    pub fn creation_preview(
        &self,
        start: Point,
        current: Point,
        from_center: bool,
    ) -> Option<BezPath> {
        use tracedraw_core::geometry::{ellipse_arc_path, ellipse_path, polygon_path};
        if self.draws_arcs() {
            return Some(self.arc_of_drag(start, current));
        }
        let r = App::box_rect(start, current, from_center);
        let path = match self.tool {
            Tool::Rectangle => self.rect_corners.path(r, (1.0, 1.0)),
            Tool::Ellipse => match &self.ellipse_arc {
                None => ellipse_path(r),
                Some(a) if a.pie && a.inner > 0.0 => {
                    tracedraw_core::geometry::ellipse_ring_path(r, a.start_deg, a.end_deg, a.inner)
                }
                Some(a) => ellipse_arc_path(r, a.start_deg, a.end_deg, a.pie),
            },
            Tool::Polygon => polygon_path(
                self.polygon_model_rect(r, self.polygon_points, 0.0),
                self.polygon_points,
                0.0,
            ),
            Tool::Star if self.star_complex => tracedraw_core::geometry::complex_star_path(
                self.polygon_model_rect(r, self.complex_points, 0.0),
                self.complex_points,
                self.complex_sharpness,
            ),
            Tool::Star => polygon_path(
                self.polygon_model_rect(r, self.polygon_points, self.star_sharpness),
                self.polygon_points,
                self.star_sharpness,
            ),
            Tool::Spiral => spiral_path(
                r,
                self.spiral_revolutions,
                self.spiral_logarithmic,
                self.settings.spiral_expansion,
            ),
            Tool::CommonShapes => match self.picked_my_shape() {
                Some(mine) => mine.path(r),
                None => self.common_shape.path(r),
            },
            Tool::GraphPaper if self.graph_radial => {
                radial_grid_path(r, self.graph_rings, self.graph_spokes)
            }
            Tool::GraphPaper => grid_path(r, self.graph_rows, self.graph_cols),
            Tool::ShapeGenerator => self.shape_gen_tool_preview(r),
            Tool::ActionLines => self.action_lines.path(r),
            Tool::Balloon => crate::balloons::Balloon::new(
                r,
                self.balloon_style,
                self.balloon_width,
                self.balloon_bend,
            )
            .path(),
            Tool::Table => grid_path(r, self.table_rows, self.table_cols),
            Tool::Knife => {
                let mut p = BezPath::new();
                p.move_to(start);
                p.line_to(current);
                p
            }
            _ => return None,
        };
        Some(path)
    }

    /// Box drags for the second-wave tools, called from `end_drag`.
    pub fn finish_tools2_box(&mut self, start: Point, current: Point) -> bool {
        let rect = Rect::from_points(start, current);
        match self.tool {
            Tool::Spiral => {
                if rect.width() > 0.1 && rect.height() > 0.1 {
                    let path = spiral_path(
                        rect,
                        self.spiral_revolutions,
                        self.spiral_logarithmic,
                        self.settings.spiral_expansion,
                    );
                    if let Some(id) = self.new_shape(ShapeKind::Path {
                        path,
                        closed: false,
                    }) {
                        self.select(vec![id]);
                    }
                }
                true
            }
            Tool::CommonShapes => {
                if rect.width() > 0.1 && rect.height() > 0.1 {
                    // A shape of My shapes is filled when its outline was
                    // closed, as the objects it was made from.
                    let mine = self.picked_my_shape();
                    let (path, closed) = match &mine {
                        Some(mine) => (mine.path(rect), mine.closed),
                        None => (self.common_shape.path(rect), true),
                    };
                    // A common shape keeps what it is and its settings, so
                    // the Shape tool shows its handles (#4045).
                    let params = mine.is_none().then(|| {
                        let shape = self.common_shape;
                        Box::new(crate::common_shapes::params(shape, rect, &shape.defaults()))
                    });
                    let kind = ShapeKind::Path { path, closed };
                    if let Some(id) = self.new_shape_styled(kind, |s| s.common_shape = params) {
                        self.select(vec![id]);
                    }
                }
                true
            }
            Tool::Table => {
                if rect.width() > 1.0 && rect.height() > 1.0 {
                    self.create_table(rect);
                }
                true
            }
            Tool::Knife => {
                if (current - start).hypot() > 0.5 {
                    self.knife(start, current);
                }
                true
            }
            Tool::SegmentDelete => {
                // A click whose pointer slipped a few pixels is still a
                // click: when its little box reaches nothing, the outline
                // near the press goes as a click would take it.
                let zoom = self.view.zoom.max(1e-6) as f64;
                let small = rect.width() * zoom < 8.0 && rect.height() * zoom < 8.0;
                if std::mem::take(&mut self.segment_join_box) {
                    self.join_ends_in(rect);
                } else if !self.delete_virtual_segments_in(rect) && small {
                    self.delete_virtual_segment_at(start);
                }
                true
            }
            _ => false,
        }
    }

    /// The Connector tool's drop: a straight connector to the object under
    /// the drop.
    pub fn finish_connector(&mut self, from: ShapeId, start: Point, at: Point) {
        if let Some(to) = self.hit_test_inside(at).filter(|id| *id != from) {
            self.connect(
                from,
                start,
                to,
                at,
                crate::connectors::ConnectorKind::Straight,
            );
        }
    }

    pub fn create_table(&mut self, rect: Rect) {
        let (rows, cols) = (self.table_rows.max(1), self.table_cols.max(1));
        let mut table = tracedraw_core::Table::new(rect, rows, cols, self.table_border.clone());
        table.cell_fill = self.table_fill.clone();
        if let Some(id) = self.new_shape(ShapeKind::Table(table)) {
            self.select(vec![id]);
        }
    }

    /// Object > Outline Offset (#2622): beside each selected object, a new
    /// curve its outline offset by `distance_mm` outside it (or inside, with
    /// `outside` false), with sharp corners and the object's fill and
    /// outline, one undo step. The new curves are selected; one outside
    /// goes behind its object and one inside in front, so both show. An
    /// open line gets the band round both of its sides; an inner offset
    /// larger than the object leaves nothing for it.
    pub fn outline_offset(&mut self, distance_mm: f64, outside: bool) {
        self.outline_offset_with(
            distance_mm,
            outside,
            tracedraw_core::shaping::Join::Miter,
            1,
        );
    }

    /// The curves Outline Offset makes of the selection: for each object
    /// that gets any, the object and its outline offset `steps` times,
    /// the first by `distance_mm`, the next by twice that and so on,
    /// outside it or inside, the corners turned as `join` says (page
    /// space). An open line gets the band round both of its sides; an
    /// inner offset larger than the object leaves nothing for it.
    pub fn outline_offset_paths(
        &self,
        distance_mm: f64,
        outside: bool,
        join: tracedraw_core::shaping::Join,
        steps: u32,
    ) -> Vec<(Shape, Vec<BezPath>)> {
        let d = distance_mm.abs();
        if !d.is_finite() || d < 1e-6 {
            return Vec::new();
        }
        let mut out = Vec::new();
        for s in self.selected_shapes() {
            let base = s.transform * s.local_path();
            if base.elements().is_empty() {
                continue;
            }
            let open = matches!(s.kind, ShapeKind::Path { closed: false, .. });
            let mut paths = Vec::new();
            for k in 1..=steps.clamp(1, OUTLINE_OFFSET_STEPS) {
                let dk = d * f64::from(k);
                let path = if open {
                    tracedraw_core::shaping::open_offset_band(&base, dk, join)
                } else {
                    let signed = if outside { dk } else { -dk };
                    tracedraw_core::shaping::offset_filled(&base, signed, join, s.fill_rule)
                };
                if path.elements().is_empty() {
                    // Further in there is nothing left either.
                    break;
                }
                paths.push(path);
            }
            if !paths.is_empty() {
                out.push((s, paths));
            }
        }
        out
    }

    /// Outline Offset with every option of its dialog: the corners and
    /// how many outlines, each `distance_mm` beyond the one before. The
    /// new curves take the object's fill and outline and are selected;
    /// those outside go behind their object, the farthest at the back,
    /// and those inside in front, the innermost on top, so all show. One
    /// undo step.
    pub fn outline_offset_with(
        &mut self,
        distance_mm: f64,
        outside: bool,
        join: tracedraw_core::shaping::Join,
        steps: u32,
    ) {
        let Some(layer) = self.active_layer() else {
            return;
        };
        let mut cmds = Vec::new();
        let mut ids = Vec::new();
        for (s, paths) in self.outline_offset_paths(distance_mm, outside, join, steps) {
            let placed = self.doc().locate(s.id).ok();
            // Each new curve goes right behind (outside) or right in
            // front of (inside) the one before it.
            let mut reference = s.id;
            for path in paths {
                let id = self.engine.new_shape_id();
                let mut o = Shape::new(id, ShapeKind::Path { path, closed: true });
                o.fill = s.fill.clone();
                o.stroke = s.stroke.clone();
                if matches!(o.fill, Fill::None) && o.stroke.is_none() {
                    o.stroke = Some(Stroke::new(tracedraw_core::Color::BLACK, Stroke::HAIRLINE));
                }
                o.name = Some("Offset".into());
                cmds.push(Command::AddShape {
                    layer: placed.map(|(l, _)| l).unwrap_or(layer),
                    shape: o,
                });
                if placed.is_some() {
                    cmds.push(Command::OrderRelative {
                        shapes: vec![id],
                        reference,
                        in_front: !outside,
                    });
                }
                reference = id;
                ids.push(id);
            }
        }
        if !cmds.is_empty() {
            let _ = self.engine.run_batch("Outline Offset", &cmds);
            self.select(ids);
        }
    }

    /// Ctrl+Shift+Q: replace an outline by a filled object of its shape.
    pub fn convert_outline_to_object(&mut self) {
        let shapes = self.selected_shapes();
        let Some(layer) = self.active_layer() else {
            return;
        };
        let mut cmds = Vec::new();
        let mut ids = Vec::new();
        let fill_open = self.doc().metadata.fill_open_curves;
        for s in shapes {
            // A group: the outlines of the objects in it, nested groups
            // too, become objects in the group, each right above its
            // object; the group stays selected. It has no outline of its
            // own, so it was passed over and nothing happened.
            if let ShapeKind::Group { children } = &s.kind {
                if let Some(children) = self.outlines_in_group(children, fill_open) {
                    cmds.push(Command::SetShapeKind {
                        shape: s.id,
                        kind: ShapeKind::Group { children },
                    });
                    ids.push(s.id);
                }
                continue;
            }
            let Some(st) = &s.stroke else { continue };
            let Some(out) = outline_object_path(&s) else {
                continue;
            };
            let id = self.engine.new_shape_id();
            let mut o = Shape::new(
                id,
                ShapeKind::Path {
                    path: out,
                    closed: true,
                },
            );
            o.fill = Fill::Solid(st.color);
            o.stroke = None;
            o.name = Some("Outline".into());
            // The new object takes the outline's place: right above its
            // object in that object's layer, so the stacking order stays.
            let placed = self.doc().locate(s.id).ok();
            cmds.push(Command::AddShape {
                layer: placed.map(|(l, _)| l).unwrap_or(layer),
                shape: o,
            });
            if placed.is_some() {
                cmds.push(Command::OrderRelative {
                    shapes: vec![id],
                    reference: s.id,
                    in_front: true,
                });
            }
            // An object whose fill draws nothing (no fill, or an open
            // curve) would stay behind invisible: the outline replaces it
            // (#999).
            if fill_draws(&s, self.doc().metadata.fill_open_curves) {
                cmds.push(Command::SetStroke {
                    shapes: vec![s.id],
                    stroke: None,
                });
            } else {
                cmds.push(Command::DeleteShapes { shapes: vec![s.id] });
            }
            ids.push(id);
        }
        if !cmds.is_empty() {
            let _ = self.engine.run_batch("Convert Outline To Object", &cmds);
            self.select(ids);
        }
    }
}

impl App {
    /// The objects of a group with each outline made an object of its
    /// own right above its object (an object that fills nothing is
    /// replaced by it); `None` when no object in it has an outline.
    fn outlines_in_group(&mut self, children: &[Shape], fill_open: bool) -> Option<Vec<Shape>> {
        let mut out = Vec::with_capacity(children.len());
        let mut changed = false;
        for c in children {
            if let ShapeKind::Group { children: inner } = &c.kind {
                if let Some(inner) = self.outlines_in_group(inner, fill_open) {
                    let mut g = c.clone();
                    g.kind = ShapeKind::Group { children: inner };
                    out.push(g);
                    changed = true;
                } else {
                    out.push(c.clone());
                }
                continue;
            }
            let made = c
                .stroke
                .as_ref()
                .and_then(|st| outline_object_path(c).map(|p| (st.color, p)));
            let Some((color, path)) = made else {
                out.push(c.clone());
                continue;
            };
            // The group's objects are drawn in its space, as `page_path`
            // of an object in it gives its path.
            let mut o = Shape::new(
                self.engine.new_shape_id(),
                ShapeKind::Path { path, closed: true },
            );
            o.fill = Fill::Solid(color);
            o.stroke = None;
            o.name = Some("Outline".into());
            if fill_draws(c, fill_open) {
                let mut kept = c.clone();
                kept.stroke = None;
                out.push(kept);
            }
            out.push(o);
            changed = true;
        }
        changed.then_some(out)
    }
}

/// Whether the fill of `s` draws anything: it has one, and an open curve
/// (or an ellipse made an arc) fills only its closed subpaths unless the
/// document fills open curves
/// (`fill_open`), as the renderer does.
fn fill_draws(s: &Shape, fill_open: bool) -> bool {
    if matches!(s.fill, Fill::None) {
        return false;
    }
    // A curve left open, or an ellipse made an arc.
    fill_open
        || !s.kind.is_open_curve()
        || !tracedraw_render::closed_subpaths(&s.local_path())
            .elements()
            .is_empty()
}

/// How far (mm) the curves of a converted outline may stray from the
/// outline drawn: the offset of each curve is fitted within it, and a
/// band (variable or calligraphic outline) is fitted to it.
const OUTLINE_FIT_TOLERANCE: f64 = 0.01;

/// The filled shape of a constant-width outline `width` mm wide along
/// `path` (page space), with the joins and ends of `st`. Each segment of
/// the path is offset to either side, so a curve stays a curve (fitted
/// within [`OUTLINE_FIT_TOLERANCE`], as few as that takes) and a line a
/// line, and the outline has about as many nodes as the path: it is not
/// flattened. Round ends and round corners are arcs of a circle around
/// the path's end or corner, with nodes where they meet the sides and at
/// each end's tip (#623). The pieces are united, so where the outline
/// overlaps itself it covers once. `None` when it draws nothing.
fn offset_outline(path: &BezPath, width: f64, st: &Stroke) -> Option<BezPath> {
    use tracedraw_core::shaping::{overlay_with, simplify, FillRule, Op};
    use tracedraw_core::{LineCap, LineJoin};
    let path = closed_where_they_meet(path);
    let join = match st.join {
        LineJoin::Miter => kurbo::Join::Miter,
        LineJoin::Round | LineJoin::Bevel => kurbo::Join::Bevel,
    };
    let cap = match st.cap {
        LineCap::Square => kurbo::Cap::Square,
        LineCap::Round | LineCap::Butt => kurbo::Cap::Butt,
    };
    let style = kurbo::Stroke::new(width)
        .with_join(join)
        .with_caps(cap)
        .with_miter_limit(st.miter_ratio());
    let body = kurbo::stroke(
        path.iter(),
        &style,
        &kurbo::StrokeOpts::default(),
        OUTLINE_FIT_TOLERANCE,
    );
    // Round ends and corners: the circle the outline's pen draws there.
    let half = width / 2.0;
    let mut discs = BezPath::new();
    if st.cap == LineCap::Round {
        for (p, t) in open_ends(&path) {
            disc(&mut discs, p, half, t);
        }
    }
    if st.join == LineJoin::Round {
        for (p, u, v) in path_turns(&path) {
            // A node where the arc leaves the side coming in, on the
            // outer side of the turn: the arc to the side going out is
            // one curve for a turn of up to a right angle.
            let from = if u.cross(v) > 0.0 {
                Vec2::new(u.y, -u.x)
            } else {
                Vec2::new(-u.y, u.x)
            };
            disc(&mut discs, p, half, from);
        }
    }
    let out = if discs.elements().is_empty() {
        simplify(&body)
    } else {
        overlay_with(&body, &discs, Op::Weld, FillRule::NonZero)
    };
    (!out.elements().is_empty()).then(|| with_closing_lines(&out))
}

/// `path` with every closed subpath drawn back to its start by a segment
/// of its own before it closes, so its last side is a line like the
/// others (a node at each corner, none left to the close).
fn with_closing_lines(path: &BezPath) -> BezPath {
    use tracedraw_core::geometry::PathEl;
    let mut out = BezPath::new();
    let (mut start, mut last) = (Point::ZERO, Point::ZERO);
    for el in path.elements() {
        match *el {
            PathEl::MoveTo(p) => (start, last) = (p, p),
            PathEl::LineTo(p) | PathEl::QuadTo(_, p) | PathEl::CurveTo(_, _, p) => last = p,
            PathEl::ClosePath => {
                if (last - start).hypot() > 1e-9 {
                    out.line_to(start);
                }
                last = start;
            }
        }
        out.push(*el);
    }
    out
}

/// A circle of radius `r` around `c`, as four quarter curves turning
/// one way, with its nodes where the unit vector `from` points and a
/// quarter, a half and three quarters of a turn on from there.
fn disc(out: &mut BezPath, c: Point, r: f64, from: Vec2) {
    let len = from.hypot();
    if !(r > 1e-9 && len > 1e-12 && r.is_finite()) {
        return;
    }
    // The handle length of a quarter circle drawn as one cubic curve.
    let k = 4.0 / 3.0 * (std::f64::consts::PI / 8.0).tan() * r;
    let turn = |d: Vec2| Vec2::new(-d.y, d.x);
    let mut d = from / len;
    out.move_to(c + d * r);
    for _ in 0..4 {
        let e = turn(d);
        let (p0, p3) = (c + d * r, c + e * r);
        out.curve_to(p0 + turn(d) * k, p3 - turn(e) * k, p3);
        d = e;
    }
    out.close_path();
}

/// `path` with every subpath that ends where it starts closed: its
/// outline goes round without two ends meeting there (an ellipse drawn
/// open made a notch, #622).
fn closed_where_they_meet(path: &BezPath) -> BezPath {
    use tracedraw_core::geometry::PathEl;
    let mut out = BezPath::new();
    let (mut start, mut last) = (Point::ZERO, Point::ZERO);
    let (mut segments, mut closed) = (0usize, true);
    let finish = |out: &mut BezPath, start: Point, last: Point, segments: usize, closed: bool| {
        if !closed && segments > 1 && (last - start).hypot() < 1e-6 {
            out.close_path();
        }
    };
    for el in path.elements() {
        match *el {
            PathEl::MoveTo(p) => {
                finish(&mut out, start, last, segments, closed);
                (start, last, segments, closed) = (p, p, 0, false);
            }
            PathEl::LineTo(p) | PathEl::QuadTo(_, p) | PathEl::CurveTo(_, _, p) => {
                last = p;
                segments += 1;
            }
            PathEl::ClosePath => closed = true,
        }
        out.push(*el);
    }
    finish(&mut out, start, last, segments, closed);
    out
}

/// The way a segment drawn through `pts` (its start, control points and
/// end) leaves its start and arrives at its end, as unit vectors; `None`
/// for a segment of no length.
fn segment_dirs(pts: &[Point]) -> Option<(Vec2, Vec2)> {
    let (&a, &b) = (pts.first()?, pts.last()?);
    let unit = |v: Vec2| (v.hypot() > 1e-9).then(|| v / v.hypot());
    let first = pts.iter().skip(1).find_map(|p| unit(*p - a))?;
    let end = pts.iter().rev().skip(1).find_map(|p| unit(b - *p))?;
    Some((first, end))
}

/// The ends of the open subpaths of `path`, each with the way its
/// subpath runs there (out of the start, on past the end).
fn open_ends(path: &BezPath) -> Vec<(Point, Vec2)> {
    use tracedraw_core::geometry::PathEl;
    let mut out = Vec::new();
    // The open subpath in hand: its start with the way it leaves it, and
    // its end with the way it arrives.
    let mut first: Option<(Point, Vec2)> = None;
    let mut end: Option<(Point, Vec2)> = None;
    let mut last = Point::ZERO;
    let flush = |out: &mut Vec<(Point, Vec2)>, first: &mut Option<_>, end: &mut Option<_>| {
        if let (Some((a, ta)), Some((b, tb))) = (first.take(), end.take()) {
            let ta: Vec2 = ta;
            out.push((a, -ta));
            out.push((b, tb));
        }
    };
    for el in path.elements() {
        let pts: Vec<Point> = match *el {
            PathEl::MoveTo(p) => {
                flush(&mut out, &mut first, &mut end);
                last = p;
                continue;
            }
            PathEl::ClosePath => {
                // A closed subpath has no ends.
                first = None;
                end = None;
                continue;
            }
            PathEl::LineTo(p) => vec![last, p],
            PathEl::QuadTo(a, p) => vec![last, a, p],
            PathEl::CurveTo(a, b, p) => vec![last, a, b, p],
        };
        if let Some((s, e)) = segment_dirs(&pts) {
            if first.is_none() {
                first = Some((last, s));
            }
            end = Some((pts[pts.len() - 1], e));
        }
        last = pts[pts.len() - 1];
    }
    flush(&mut out, &mut first, &mut end);
    out
}

/// The nodes of `path` where its direction turns: the end of one segment
/// leaves at another angle than the next one starts; with the way the
/// path comes in and goes on there (unit vectors).
fn path_turns(path: &BezPath) -> Vec<(Point, Vec2, Vec2)> {
    use tracedraw_core::geometry::PathEl;
    // Each segment's start and end with the directions there.
    let mut segs: Vec<(Point, Vec2, Point, Vec2)> = Vec::new();
    let mut subs: Vec<(usize, usize, bool)> = Vec::new();
    let (mut start, mut last) = (Point::ZERO, Point::ZERO);
    let push = |segs: &mut Vec<(Point, Vec2, Point, Vec2)>, pts: &[Point]| {
        if let (Some((f, e)), Some(&a), Some(&b)) = (segment_dirs(pts), pts.first(), pts.last()) {
            segs.push((a, f, b, e));
        }
    };
    for el in path.elements() {
        match *el {
            PathEl::MoveTo(p) => {
                subs.push((segs.len(), segs.len(), false));
                (start, last) = (p, p);
            }
            PathEl::LineTo(p) => {
                push(&mut segs, &[last, p]);
                last = p;
            }
            PathEl::QuadTo(a, p) => {
                push(&mut segs, &[last, a, p]);
                last = p;
            }
            PathEl::CurveTo(a, b, p) => {
                push(&mut segs, &[last, a, b, p]);
                last = p;
            }
            PathEl::ClosePath => {
                push(&mut segs, &[last, start]);
                last = start;
                if let Some(sub) = subs.last_mut() {
                    sub.2 = true;
                }
            }
        }
        if let Some(sub) = subs.last_mut() {
            sub.1 = segs.len();
        }
    }
    let turns = |a: &(Point, Vec2, Point, Vec2), b: &(Point, Vec2, Point, Vec2)| {
        a.3.cross(b.1).atan2(a.3.dot(b.1)).abs() > 0.02
    };
    let mut out = Vec::new();
    for (from, to, closed) in subs {
        let Some(sub) = segs.get(from..to) else {
            continue;
        };
        out.extend(
            sub.windows(2)
                .filter(|w| turns(&w[0], &w[1]))
                .map(|w| (w[0].2, w[0].3, w[1].1)),
        );
        if let (Some(first), Some(end)) = (sub.first(), sub.last()) {
            let meets = closed || (first.0 - end.2).hypot() < 1e-6;
            if meets && turns(end, first) {
                out.push((first.0, end.3, first.1));
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Effects tools: Blend, Extrude, Distort; brush tools: Smooth, Smear, Twirl;
// Freehand Pick lasso.
// ---------------------------------------------------------------------------

impl App {
    pub fn effects_input(&mut self, response: &Response, p: Point, mods: Modifiers) {
        match self.tool {
            Tool::Blend => {
                if response.drag_started_by(PointerButton::Primary) {
                    // The press point, not where the drag was noticed.
                    let press = response
                        .ctx
                        .input(|i| i.pointer.press_origin())
                        .map(|o| self.view.to_page(o))
                        .unwrap_or(p);
                    self.blend_handle_drag = None;
                    if self.begin_blend_handle(press) {
                        // A slider of the selected blend: no new blend.
                    } else if let Some(id) = self.hit_test_inside(p) {
                        self.drag = Drag::Connector {
                            from: id,
                            start: p,
                            current: p,
                        };
                    }
                }
                if response.dragged_by(PointerButton::Primary) {
                    if let Some(h) = self.blend_handle_drag {
                        self.drag_blend_handle_to(h, p, mods.ctrl || mods.command);
                    } else if let Drag::Connector { current, .. } = &mut self.drag {
                        *current = p;
                    }
                }
                if response.drag_stopped() {
                    self.finish_blend_end_drag(p);
                    self.blend_handle_drag = None;
                }
            }
            Tool::Smooth | Tool::Smear | Tool::Twirl => self.brush_input(response, p, mods),
            _ => {}
        }
    }
}

/// Even-odd point-in-polygon on a flattened path.
pub fn point_in_path(path: &BezPath, p: Point) -> bool {
    let pts = tracedraw_core::effects::resample(path, 256);
    let mut inside = false;
    let n = pts.len();
    if n < 3 {
        return false;
    }
    let mut j = n - 1;
    for i in 0..n {
        let (a, b) = (pts[i], pts[j]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y + 1e-12) + a.x
        {
            inside = !inside;
        }
        j = i;
    }
    inside
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds(p: &BezPath) -> Rect {
        p.bounding_box()
    }

    /// Graph Paper set to radial draws one group of rings, outermost at
    /// the back and filling the box, and spokes from the middle to the
    /// outer ring, the first pointing up; one undo takes it away.
    #[test]
    fn graph_paper_draws_a_radial_grid() {
        use kurbo::ParamCurve as _;
        let mut app = App::headless();
        app.tool = Tool::GraphPaper;
        app.graph_radial = true;
        app.graph_rings = 3;
        app.graph_spokes = 6;
        app.create_box_shape(Point::new(20.0, 20.0), Point::new(80.0, 60.0));
        let g = app.doc().shape(app.selection[0]).expect("grid").1.clone();
        let ShapeKind::Group { children } = &g.kind else {
            panic!("a group: {:?}", g.kind);
        };
        let rings: Vec<Rect> = children
            .iter()
            .filter_map(|c| match &c.kind {
                ShapeKind::Ellipse { rect, .. } => Some(c.transform.transform_rect_bbox(*rect)),
                _ => None,
            })
            .collect();
        assert_eq!(rings.len(), 3);
        assert!((rings[0].width() - 60.0).abs() < 1e-9 && (rings[0].height() - 40.0).abs() < 1e-9);
        assert!((rings[2].width() - 20.0).abs() < 1e-9, "{rings:?}");
        let spokes: Vec<BezPath> = children
            .iter()
            .filter_map(|c| match &c.kind {
                ShapeKind::Path {
                    path,
                    closed: false,
                } => Some(c.transform * path.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(spokes.len(), 6);
        let ends: Vec<Point> = spokes
            .iter()
            .filter_map(|p| p.segments().next().map(|s| s.end()))
            .collect();
        let top = ends[0];
        assert!(
            (top.x - 50.0).abs() < 1e-9 && (top.y - 20.0).abs().min((top.y - 60.0).abs()) < 1e-9,
            "{top:?}"
        );
        assert!(spokes
            .iter()
            .all(|p| p.segments().next().map(|s| s.start()) == Some(Point::new(50.0, 40.0))));
        // Cells again with the toggle off; one undo per grid.
        app.undo();
        assert!(app.doc().find_shape(g.id).is_none());
        // The preview shows the rings and spokes.
        let r = Rect::new(0.0, 0.0, 10.0, 10.0);
        let b = radial_grid_path(r, 2, 4).bounding_box();
        assert!(
            (b.x0 - r.x0).abs() + (b.y0 - r.y0).abs() + (b.x1 - r.x1).abs() + (b.y1 - r.y1).abs()
                < 1e-9
        );
    }

    /// Convert Outline to Object on a dashed line keeps the dashes: each
    /// becomes a closed shape and the gaps stay empty (#490).
    #[test]
    fn a_dashed_outline_becomes_one_shape_per_dash() {
        let mut app = App::headless();
        let mut line = BezPath::new();
        line.move_to((10.0, 10.0));
        line.line_to((70.0, 10.0));
        let id = app
            .new_shape(ShapeKind::Path {
                path: line,
                closed: false,
            })
            .expect("line");
        let mut st = Stroke::new(tracedraw_core::Color::BLACK, 1.0);
        // 4 on, 2 off, in widths: 10 dashes over 60 mm.
        st.dash = vec![4.0, 2.0];
        st.cap = tracedraw_core::LineCap::Butt;
        app.select(vec![id]);
        app.run(Command::SetStroke {
            shapes: vec![id],
            stroke: Some(st),
        });
        app.convert_outline_to_object();
        let out = app
            .doc()
            .find_shape(app.selection[0])
            .cloned()
            .expect("object");
        let ShapeKind::Path { path, .. } = &out.kind else {
            panic!("a curve");
        };
        let moves = path
            .elements()
            .iter()
            .filter(|e| matches!(e, kurbo::PathEl::MoveTo(_)))
            .count();
        assert_eq!(moves, 10, "one closed shape per dash");
        // The gap between the first two dashes (4 to 6 mm in) is empty.
        let pp = out.page_path();
        assert!(!kurbo::Shape::contains(&pp, Point::new(15.0, 10.0)));
        assert!(kurbo::Shape::contains(&pp, Point::new(12.0, 10.0)));
    }

    /// A thick line's end goes under its arrowhead when it becomes an
    /// object, as it is drawn: the head's tip stays a point. The whole
    /// line was welded to the head, so its square end stood out past the
    /// narrow tip (#3604).
    #[test]
    fn convert_outline_to_object_keeps_the_arrow_tip() {
        let mut app = App::headless();
        let mut line = BezPath::new();
        line.move_to((10.0, 10.0));
        line.line_to((110.0, 10.0));
        let id = app
            .new_shape(ShapeKind::Path {
                path: line,
                closed: false,
            })
            .expect("line");
        let mut st = Stroke::new(tracedraw_core::Color::BLACK, 4.0);
        st.end_arrow = tracedraw_core::style::Arrowhead::Arrow;
        app.select(vec![id]);
        app.run(Command::SetStroke {
            shapes: vec![id],
            stroke: Some(st.clone()),
        });
        let shape = app.doc().find_shape(id).cloned().expect("line");
        let heads = tracedraw_core::style::arrowhead_paths(&shape.page_path(), &st);
        let head = heads.first().expect("a head").clone();
        let tip = kurbo::Shape::bounding_box(&head).x1;
        // Just short of the tip, at the line's edge: outside the head.
        let edge = Point::new(tip - 0.3, 10.0 + 1.8);
        assert!(!kurbo::Shape::contains(&head, edge));
        app.convert_outline_to_object();
        let out = app
            .doc()
            .find_shape(app.selection[0])
            .cloned()
            .expect("object");
        let pp = out.page_path();
        assert!(!kurbo::Shape::contains(&pp, edge), "the line's end shows");
        assert!(kurbo::Shape::contains(&pp, Point::new(tip - 0.3, 10.0)));
        assert!(kurbo::Shape::contains(&pp, Point::new(40.0, 11.8)));
    }

    /// An open line's arrowheads come with its outline when it becomes an
    /// object: the head beside the line is filled, as it was drawn
    /// (#2983).
    #[test]
    fn convert_outline_to_object_keeps_the_arrowheads() {
        let mut app = App::headless();
        let mut line = BezPath::new();
        line.move_to((10.0, 10.0));
        line.line_to((70.0, 10.0));
        let id = app
            .new_shape(ShapeKind::Path {
                path: line,
                closed: false,
            })
            .expect("line");
        let mut st = Stroke::new(tracedraw_core::Color::BLACK, 1.0);
        st.end_arrow = tracedraw_core::style::Arrowhead::Arrow;
        st.start_arrow = tracedraw_core::style::Arrowhead::Diamond;
        app.select(vec![id]);
        app.run(Command::SetStroke {
            shapes: vec![id],
            stroke: Some(st.clone()),
        });
        let shape = app.doc().find_shape(id).cloned().expect("line");
        let heads = tracedraw_core::style::arrowhead_paths(&shape.page_path(), &st);
        assert_eq!(heads.len(), 2);
        // A point of each head away from the line's own band.
        let beside: Vec<Point> = heads
            .iter()
            .map(|h| {
                let b = kurbo::Shape::bounding_box(h);
                (0..=40)
                    .flat_map(|i| (0..=40).map(move |j| (i, j)))
                    .map(|(i, j)| {
                        Point::new(
                            b.x0 + b.width() * i as f64 / 40.0,
                            b.y0 + b.height() * j as f64 / 40.0,
                        )
                    })
                    // Well inside the head, not on its edge.
                    .find(|p| {
                        (p.y - 10.0).abs() > 0.8
                            && [
                                (0.0, 0.0),
                                (0.05, 0.05),
                                (-0.05, -0.05),
                                (0.05, -0.05),
                                (-0.05, 0.05),
                            ]
                            .iter()
                            .all(|(dx, dy)| {
                                kurbo::Shape::contains(h, Point::new(p.x + dx, p.y + dy))
                            })
                    })
                    .expect("a point of the head beside the line")
            })
            .collect();
        app.convert_outline_to_object();
        let out = app
            .doc()
            .find_shape(app.selection[0])
            .cloned()
            .expect("object");
        let pp = out.page_path();
        for p in beside {
            assert!(kurbo::Shape::contains(&pp, p), "{p:?} filled");
        }
        // The line between the heads is still there, and nothing else.
        assert!(kurbo::Shape::contains(&pp, Point::new(40.0, 10.0)));
        assert!(!kurbo::Shape::contains(&pp, Point::new(40.0, 12.0)));
    }

    /// A combined curve of two crossing open lines (an "f": a stem and a
    /// cross bar) becomes one shape covering both strokes, the crossing
    /// filled under the even-odd rule curves are filled with, as it was
    /// drawn before (#997).
    #[test]
    fn crossing_subpaths_become_one_filled_shape() {
        let mut path = BezPath::new();
        path.move_to((20.0, 50.0));
        path.curve_to((30.0, 50.0), (28.0, 10.0), (40.0, 10.0));
        path.move_to((15.0, 30.0));
        path.line_to((45.0, 30.0));
        let kind = ShapeKind::Path {
            path,
            closed: false,
        };
        let (_, out) = outline_object(kind, 4.0, |st| {
            st.cap = tracedraw_core::LineCap::Round;
            st.join = tracedraw_core::LineJoin::Round;
        });
        let moves = out
            .elements()
            .iter()
            .filter(|e| matches!(e, kurbo::PathEl::MoveTo(_)))
            .count();
        assert_eq!(moves, 1, "one merged outline");
        let even_odd = |p: Point| out.winding(p) % 2 != 0;
        // Where the stem crosses the bar, and on each stroke away from it.
        let stem_at_bar = (0..=200)
            .map(|i| i as f64 / 200.0)
            .map(|t| {
                kurbo::ParamCurve::eval(
                    &kurbo::CubicBez::new((20.0, 50.0), (30.0, 50.0), (28.0, 10.0), (40.0, 10.0)),
                    t,
                )
            })
            .min_by(|a, b| (a.y - 30.0).abs().total_cmp(&(b.y - 30.0).abs()))
            .expect("point");
        assert!(even_odd(stem_at_bar), "the crossing is filled");
        assert!(even_odd(Point::new(17.0, 30.0)));
        assert!(even_odd(Point::new(43.0, 30.0)));
        assert!(even_odd(Point::new(21.0, 50.0)));
        assert!(!even_odd(Point::new(40.0, 40.0)));
    }

    /// Three rectangles stacked, the middle one with a 2 mm outline and
    /// `fill`: the app, the layer's ids bottom to top and the middle id.
    fn stacked_with_outline(fill: Fill) -> (App, Vec<ShapeId>, ShapeId) {
        let mut app = App::headless();
        let mut ids = Vec::new();
        for i in 0..3 {
            let x = 10.0 + 10.0 * i as f64;
            let id = app
                .new_shape(ShapeKind::Rect {
                    rect: Rect::new(x, 10.0, x + 30.0, 40.0),
                    radius: 0.0,
                    corners: None,
                })
                .expect("rect");
            ids.push(id);
        }
        let mid = ids[1];
        app.run(Command::SetFill {
            shapes: vec![mid],
            fill,
        });
        app.run(Command::SetStroke {
            shapes: vec![mid],
            stroke: Some(Stroke::new(tracedraw_core::Color::BLACK, 2.0)),
        });
        app.select(vec![mid]);
        (app, ids, mid)
    }

    fn layer_ids(app: &App) -> Vec<ShapeId> {
        let layer = app.active_layer().expect("layer");
        app.doc()
            .layer(layer)
            .expect("layer")
            .shapes
            .iter()
            .map(|s| s.id)
            .collect()
    }

    /// An object without a fill is replaced by its outline: one object,
    /// where the original was in the stacking order, one undo step
    /// (#999).
    #[test]
    fn an_unfilled_object_is_replaced_by_its_outline() {
        let (mut app, ids, mid) = stacked_with_outline(Fill::None);
        app.convert_outline_to_object();
        let new = app.selection[0];
        assert_eq!(layer_ids(&app), vec![ids[0], new, ids[2]]);
        assert!(
            app.doc().find_shape(mid).is_none(),
            "no invisible object left"
        );
        app.undo();
        assert_eq!(layer_ids(&app), ids);
        let back = app.doc().find_shape(mid).expect("original back");
        assert!(back.stroke.is_some());
    }

    /// An open curve draws no fill: it is replaced as well (#999).
    #[test]
    fn an_open_curve_is_replaced_by_its_outline() {
        let mut app = App::headless();
        let mut line = BezPath::new();
        line.move_to((10.0, 10.0));
        line.curve_to((20.0, 0.0), (30.0, 20.0), (40.0, 10.0));
        let id = app
            .new_shape(ShapeKind::Path {
                path: line,
                closed: false,
            })
            .expect("line");
        app.run(Command::SetFill {
            shapes: vec![id],
            fill: Fill::Solid(tracedraw_core::Color::BLACK),
        });
        app.run(Command::SetStroke {
            shapes: vec![id],
            stroke: Some(Stroke::new(tracedraw_core::Color::BLACK, 2.0)),
        });
        app.select(vec![id]);
        app.convert_outline_to_object();
        assert_eq!(layer_ids(&app), app.selection);
        assert!(app.doc().find_shape(id).is_none());
    }

    /// A filled object keeps its fill, and the outline lies right above
    /// it, not on top of everything else.
    #[test]
    fn a_filled_object_keeps_its_fill_under_its_outline() {
        let fill = Fill::Solid(tracedraw_core::Color::BLACK);
        let (mut app, ids, mid) = stacked_with_outline(fill.clone());
        app.convert_outline_to_object();
        let new = app.selection[0];
        assert_eq!(layer_ids(&app), vec![ids[0], mid, new, ids[2]]);
        let kept = app.doc().find_shape(mid).expect("original");
        assert!(kept.stroke.is_none());
        assert_eq!(kept.fill, fill);
    }

    /// Ctrl+Shift+Q on an object of `kind` with a `width` mm black
    /// outline set up by `style`: the new object's path.
    fn outline_object(kind: ShapeKind, width: f64, style: impl Fn(&mut Stroke)) -> (App, BezPath) {
        let mut app = App::headless();
        let id = app.new_shape(kind).expect("shape");
        let mut st = Stroke::new(tracedraw_core::Color::BLACK, width);
        style(&mut st);
        app.select(vec![id]);
        app.run(Command::SetStroke {
            shapes: vec![id],
            stroke: Some(st),
        });
        app.convert_outline_to_object();
        let out = app
            .doc()
            .find_shape(app.selection[0])
            .map(|s| s.page_path())
            .expect("object");
        (app, out)
    }

    /// Convert Outline to Object on a selected group did nothing: the
    /// group has no outline of its own, and its objects were never looked
    /// at. Now each object's outline becomes an object right above it in
    /// the group, where the group is on the page; one undo step.
    #[test]
    fn a_group_s_outlines_become_objects_in_the_group() {
        let mut app = App::headless();
        let mut ids = Vec::new();
        for x in [10.0, 50.0] {
            let id = app
                .new_shape(ShapeKind::Rect {
                    rect: Rect::new(x, 10.0, x + 20.0, 30.0),
                    radius: 0.0,
                    corners: None,
                })
                .expect("rect");
            app.run(Command::SetFill {
                shapes: vec![id],
                fill: Fill::Solid(tracedraw_core::Color::rgb8(200, 30, 30)),
            });
            app.run(Command::SetStroke {
                shapes: vec![id],
                stroke: Some(Stroke::new(tracedraw_core::Color::BLACK, 2.0)),
            });
            ids.push(id);
        }
        app.select(ids.clone());
        app.group_selection();
        let group = app.selection[0];
        assert!(matches!(
            app.doc().find_shape(group).map(|s| &s.kind),
            Some(ShapeKind::Group { .. })
        ));
        app.run(Command::TransformShapes {
            shapes: vec![group],
            transform: tracedraw_core::Affine::translate((100.0, 40.0)),
        });
        app.convert_outline_to_object();
        assert_eq!(app.selection, vec![group], "the group stays selected");
        let g = app.doc().find_shape(group).cloned().expect("group");
        let ShapeKind::Group { children } = &g.kind else {
            panic!("still a group");
        };
        assert_eq!(children.len(), 4, "each rectangle and its outline");
        for (i, rect_id) in ids.iter().enumerate() {
            let at = children
                .iter()
                .position(|c| c.id == *rect_id)
                .expect("kept");
            let kept = &children[at];
            assert!(
                kept.stroke.is_none(),
                "the outline is gone from the rectangle"
            );
            let o = &children[at + 1];
            assert!(
                matches!(o.kind, ShapeKind::Path { closed: true, .. }),
                "outline above it"
            );
            assert_eq!(o.fill, Fill::Solid(tracedraw_core::Color::BLACK));
            // Where the rectangle's outline is on the page: its edge, 1 mm
            // either side, moved with the group.
            let place = app.doc().parent_transform(o.id).expect("in the group");
            let b = (place * o.page_path()).bounding_box();
            let x = [10.0, 50.0][i] + 100.0;
            assert!((b.x0 - (x - 1.0)).abs() < 0.05, "{b:?}");
            assert!((b.x1 - (x + 21.0)).abs() < 0.05, "{b:?}");
            assert!(
                (b.y0 - 49.0).abs() < 0.05 && (b.y1 - 71.0).abs() < 0.05,
                "{b:?}"
            );
        }
        app.undo();
        let g = app.doc().find_shape(group).cloned().expect("group");
        let ShapeKind::Group { children } = &g.kind else {
            panic!("a group");
        };
        assert_eq!(children.len(), 2, "one undo step");
        assert!(children.iter().all(|c| c.stroke.is_some()));
    }

    /// Lines and curves of a path.
    fn segments(path: &BezPath) -> (usize, usize) {
        let els = path.elements();
        let lines = els
            .iter()
            .filter(|e| matches!(e, kurbo::PathEl::LineTo(_)))
            .count();
        let curves = els
            .iter()
            .filter(|e| matches!(e, kurbo::PathEl::CurveTo(..)))
            .count();
        (lines, curves)
    }

    /// Convert Outline to Object on an ellipse keeps it round: two rings
    /// of a few curves each, not hundreds of short lines (#622).
    #[test]
    fn an_ellipse_outline_becomes_a_few_curves() {
        let ring = ShapeKind::Ellipse {
            rect: Rect::new(10.0, 10.0, 70.0, 50.0),
            arc: None,
        };
        let (_, out) = outline_object(ring, 4.0, |_| {});
        let (lines, curves) = segments(&out);
        assert_eq!(lines, 0, "{:?}", out.elements());
        assert!((8..=16).contains(&curves), "{curves} curves");
        // The ring is 4 mm wide around the ellipse.
        assert!(kurbo::Shape::contains(&out, Point::new(11.0, 30.0)));
        assert!(!kurbo::Shape::contains(&out, Point::new(13.5, 30.0)));
        assert!(!kurbo::Shape::contains(&out, Point::new(7.5, 30.0)));
        let b = out.bounding_box();
        assert!(
            (b.width() - 64.0).abs() < 0.05 && (b.height() - 44.0).abs() < 0.05,
            "{b:?}"
        );
    }

    /// A straight line with butt ends becomes the rectangle of its
    /// outline: four straight sides, four nodes (#622).
    #[test]
    fn a_straight_outline_becomes_a_rectangle() {
        let mut line = BezPath::new();
        line.move_to((10.0, 10.0));
        line.line_to((70.0, 10.0));
        let line = ShapeKind::Path {
            path: line,
            closed: false,
        };
        let (_, out) = outline_object(line, 2.0, |st| {
            st.cap = tracedraw_core::LineCap::Butt;
        });
        assert_eq!(segments(&out), (4, 0), "{:?}", out.elements());
    }

    /// A curved open path with a thick butt-ended outline, as in the
    /// report (an arc 87 mm across and 15 mm high, a 5.8 mm outline):
    /// four cusp nodes at the butt corners, each long side one curve and
    /// each end straight (#622).
    #[test]
    fn a_thick_butt_ended_arc_becomes_four_nodes_and_two_curves() {
        let mut arc = BezPath::new();
        arc.move_to((10.0, 30.0));
        arc.curve_to((35.0, 10.0), (72.0, 10.0), (97.0, 30.0));
        let arc = ShapeKind::Path {
            path: arc,
            closed: false,
        };
        let (_, out) = outline_object(arc, 5.8, |st| {
            st.cap = tracedraw_core::LineCap::Butt;
        });
        let (lines, curves) = segments(&out);
        assert_eq!(curves, 2, "{:?}", out.elements());
        assert!(lines <= 2, "{:?}", out.elements());
        let nodes = tracedraw_core::nodes::nodes(&out);
        assert_eq!(nodes.len(), 4, "{nodes:?}");
        for n in &nodes {
            assert_eq!(
                tracedraw_core::nodes::node_type_of_with(n, &Default::default()),
                tracedraw_core::nodes::NodeType::Cusp,
                "{n:?}"
            );
        }
        // The butt corners: 2.9 mm either side of each end, across it.
        for (p, t) in [
            (Point::new(10.0, 30.0), Vec2::new(25.0, -20.0)),
            (Point::new(97.0, 30.0), Vec2::new(25.0, 20.0)),
        ] {
            let t = t / t.hypot();
            let n = Vec2::new(-t.y, t.x) * 2.9;
            for q in [p + n, p - n] {
                assert!(
                    nodes.iter().any(|v| (v.pos - q).hypot() < 0.05),
                    "no node at {q:?}: {nodes:?}"
                );
            }
        }
    }

    /// Round ends and a round corner become real curves: each end two
    /// curves with a node at its tip, the corner one curve, the sides
    /// straight lines, eleven segments in all (#623).
    #[test]
    fn round_ends_and_corners_become_few_curves() {
        let mut line = BezPath::new();
        line.move_to((10.0, 10.0));
        line.line_to((40.0, 10.0));
        line.line_to((60.0, 30.0));
        let line = ShapeKind::Path {
            path: line,
            closed: false,
        };
        let (_, out) = outline_object(line, 4.0, |st| {
            st.cap = tracedraw_core::LineCap::Round;
            st.join = tracedraw_core::LineJoin::Round;
        });
        // Four sides, two curves per end, one round corner; the inner
        // corner is a plain corner.
        assert_eq!(segments(&out), (4, 5), "{:?}", out.elements());
        let nodes: Vec<Point> = out
            .elements()
            .iter()
            .filter_map(|e| e.end_point())
            .collect();
        let near = |q: Point| nodes.iter().any(|p| (*p - q).hypot() < 0.02);
        // The tips of the ends and where they meet the sides.
        let tip = Point::new(60.0, 30.0) + Vec2::new(2.0, 2.0) / 2f64.sqrt();
        for q in [
            Point::new(8.0, 10.0),
            tip,
            Point::new(10.0, 12.0),
            Point::new(10.0, 8.0),
        ] {
            assert!(near(q), "no node at {q:?}: {nodes:?}");
        }
    }

    /// A wide round end gets a node at its tip, right on it (#623).
    #[test]
    fn wide_round_ends_have_a_node_at_each_tip() {
        for width in [10.0, 17.0] {
            let (a, b) = (Point::new(20.0, 30.0), Point::new(130.0, 71.0));
            let mut line = BezPath::new();
            line.move_to(a);
            line.line_to(b);
            let line = ShapeKind::Path {
                path: line,
                closed: false,
            };
            let (_, out) = outline_object(line, width, |st| {
                st.cap = tracedraw_core::LineCap::Round;
            });
            let nodes: Vec<Point> = out
                .elements()
                .iter()
                .filter_map(|e| e.end_point())
                .collect();
            let t = (b - a) / (b - a).hypot();
            let half = width / 2.0;
            // The end is an arc of the pen's circle with a node at its tip.
            let within = 1e-3;
            for tip in [a - t * half, b + t * half] {
                let d = nodes
                    .iter()
                    .map(|p| (*p - tip).hypot())
                    .fold(f64::MAX, f64::min);
                assert!(d < within, "{width} mm: {d} from {tip:?}");
            }
            // Each end two curves, the sides straight.
            assert_eq!(segments(&out), (2, 4), "{width} mm: {:?}", out.elements());
        }
    }

    /// On a curved path too, each round end is two curves meeting at its
    /// tip, with nodes where it meets the sides (#623).
    #[test]
    fn round_ends_of_a_curve_meet_its_sides_at_nodes() {
        let mut arc = BezPath::new();
        arc.move_to((10.0, 10.0));
        arc.curve_to((20.0, 40.0), (50.0, 40.0), (60.0, 10.0));
        let arc = ShapeKind::Path {
            path: arc,
            closed: false,
        };
        let (_, out) = outline_object(arc, 4.0, |st| {
            st.cap = tracedraw_core::LineCap::Round;
        });
        let (lines, curves) = segments(&out);
        assert!(lines + curves <= 16, "{:?}", out.elements());
        let nodes: Vec<Point> = out
            .elements()
            .iter()
            .filter_map(|e| e.end_point())
            .collect();
        // The start runs along (1, 3): its end meets the sides 2 mm to
        // either side and has its tip 2 mm back.
        let t = Vec2::new(1.0, 3.0) / 10f64.sqrt();
        let n = Vec2::new(-t.y, t.x);
        let p = Point::new(10.0, 10.0);
        for q in [p + n * 2.0, p - n * 2.0, p - t * 2.0] {
            assert!(
                nodes.iter().any(|v| (*v - q).hypot() < 0.1),
                "no node at {q:?}: {nodes:?}"
            );
        }
    }

    /// A smooth curve of three Bezier segments (four nodes) with a 2 mm
    /// outline: Convert Outline to Object keeps it in curves, each side
    /// one curve per segment of the path, so the object has about twice
    /// the path's nodes, not dozens; with the same area as the outline
    /// drawn. A circle's ring is two circles of four nodes.
    #[test]
    fn a_curved_outline_keeps_about_as_many_nodes_as_its_path() {
        let mut smooth = BezPath::new();
        smooth.move_to((10.0, 10.0));
        smooth.curve_to((30.0, 60.0), (60.0, 60.0), (80.0, 30.0));
        smooth.curve_to((100.0, 0.0), (130.0, 0.0), (150.0, 30.0));
        smooth.curve_to((170.0, 60.0), (190.0, 60.0), (200.0, 40.0));
        let kind = ShapeKind::Path {
            path: smooth.clone(),
            closed: false,
        };
        let (_, out) = outline_object(kind.clone(), 2.0, |st| {
            st.cap = tracedraw_core::LineCap::Butt;
        });
        let nodes = tracedraw_core::nodes::nodes(&out).len();
        assert!(nodes <= 10, "{nodes} nodes: {:?}", out.elements());
        let (lines, curves) = segments(&out);
        assert_eq!(lines, 2, "the butt ends: {:?}", out.elements());
        assert!(curves >= 6, "{curves} curves");
        let mut st = Stroke::new(tracedraw_core::Color::BLACK, 2.0);
        st.cap = tracedraw_core::LineCap::Butt;
        let drawn = tracedraw_core::shaping::stroke_area(&smooth, &st);
        let (a, d) = (area(&out), area(&drawn));
        assert!((a - d).abs() < d * 0.002, "{a} vs {d}");
        // Round ends: two curves each.
        let (_, out) = outline_object(kind, 2.0, |st| {
            st.cap = tracedraw_core::LineCap::Round;
        });
        let nodes = tracedraw_core::nodes::nodes(&out).len();
        assert!(nodes <= 12, "{nodes} nodes: {:?}", out.elements());
        // A circle of four curves.
        let mut circle = BezPath::new();
        for el in kurbo::Shape::path_elements(&kurbo::Circle::new((100.0, 100.0), 40.0), 0.01) {
            circle.push(el);
        }
        assert_eq!(tracedraw_core::nodes::nodes(&circle).len(), 4);
        let ring = ShapeKind::Path {
            path: circle,
            closed: true,
        };
        let (_, out) = outline_object(ring, 2.0, |_| {});
        assert_eq!(segments(&out), (0, 8), "{:?}", out.elements());
        assert!(kurbo::Shape::contains(&out, Point::new(140.5, 100.0)));
        assert!(!kurbo::Shape::contains(&out, Point::new(138.5, 100.0)));
        assert!(!kurbo::Shape::contains(&out, Point::new(141.5, 100.0)));
    }

    /// The Shape tool on a converted outline shows corner widgets only
    /// where the outline has corners that round (the four butt corners
    /// of a smooth curve's outline), none on its smooth nodes; and on any
    /// curve no widget where rounding would change nothing that shows (a
    /// node where it barely turns).
    #[test]
    fn corner_widgets_show_only_where_they_round_something() {
        let mut smooth = BezPath::new();
        smooth.move_to((10.0, 10.0));
        smooth.curve_to((30.0, 60.0), (60.0, 60.0), (80.0, 30.0));
        smooth.curve_to((100.0, 0.0), (130.0, 0.0), (150.0, 30.0));
        let kind = ShapeKind::Path {
            path: smooth,
            closed: false,
        };
        let (mut app, _) = outline_object(kind, 3.0, |st| {
            st.cap = tracedraw_core::LineCap::Butt;
        });
        app.canvas_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let page = app.page_rect();
        app.view.fit(page, app.canvas_rect);
        app.set_tool(Tool::Shape);
        app.settings.nodes.corner_widgets = true;
        assert_eq!(app.corner_widgets().len(), 4, "the butt corners");
        // A right angle, and a node where the line turns half a degree.
        let mut line = BezPath::new();
        line.move_to((20.0, 150.0));
        line.line_to((60.0, 150.0));
        let a = 0.5f64.to_radians();
        line.line_to((60.0 + 40.0 * a.cos(), 150.0 + 40.0 * a.sin()));
        line.line_to((100.0, 190.0));
        let id = app
            .new_shape(ShapeKind::Path {
                path: line,
                closed: false,
            })
            .expect("line");
        app.select(vec![id]);
        let widgets = app.corner_widgets();
        assert_eq!(widgets.len(), 1, "{widgets:?}");
        assert!(widgets[0].corner.at.x > 90.0, "the right angle's");
    }

    /// Area of a closed path, by its flattened polygon.
    fn area(path: &BezPath) -> f64 {
        let mut pts = Vec::new();
        let mut sum = 0.0;
        let mut close = |pts: &mut Vec<Point>| {
            for (a, b) in pts.iter().zip(pts.iter().cycle().skip(1)) {
                sum += a.x * b.y - b.x * a.y;
            }
            pts.clear();
        };
        tracedraw_core::geometry::flatten(path, 0.001, &mut |el| match el {
            kurbo::PathEl::MoveTo(p) => {
                close(&mut pts);
                pts.push(p);
            }
            kurbo::PathEl::LineTo(p) => pts.push(p),
            _ => {}
        });
        close(&mut pts);
        sum.abs() / 2.0
    }

    /// A thin outline (a hairline counts as 0.25 mm) with round ends and
    /// a round corner keeps its whole area and reach: the fine fans of
    /// its round parts are not merged away.
    #[test]
    fn a_thin_round_outline_keeps_its_shape() {
        let mut line = BezPath::new();
        line.move_to((10.0, 10.0));
        line.line_to((40.0, 10.0));
        line.line_to((60.0, 30.0));
        let line = ShapeKind::Path {
            path: line,
            closed: false,
        };
        let (_, out) = outline_object(line, 0.25, |st| {
            st.cap = tracedraw_core::LineCap::Round;
            st.join = tracedraw_core::LineJoin::Round;
        });
        let r = 0.125;
        let b = out.bounding_box();
        let want = Rect::new(10.0 - r, 10.0 - r, 60.0 + r, 30.0 + r);
        for (got, want) in [
            (b.x0, want.x0),
            (b.y0, want.y0),
            (b.x1, want.x1),
            (b.y1, want.y1),
        ] {
            assert!((got - want).abs() < 0.01, "{b:?} vs {want:?}");
        }
        // Two strokes meeting at 45 degrees: the rectangles, less their
        // overlap inside the corner, the round corner and the two ends.
        let turn = std::f64::consts::FRAC_PI_4;
        let len = 30.0 + 20.0 * 2f64.sqrt();
        let stroke = 2.0 * r * len - r * r * (turn / 2.0).tan()
            + r * r * turn / 2.0
            + std::f64::consts::PI * r * r;
        let a = area(&out);
        assert!((a - stroke).abs() < stroke * 0.005, "{a} vs {stroke}");
        // A straight hairline with round ends: not a flat sliver.
        let mut line = BezPath::new();
        line.move_to((10.0, 10.0));
        line.line_to((40.0, 10.0));
        let line = ShapeKind::Path {
            path: line,
            closed: false,
        };
        let (_, out) = outline_object(line, 0.0, |st| {
            st.cap = tracedraw_core::LineCap::Round;
        });
        let stroke = 2.0 * r * 30.0 + std::f64::consts::PI * r * r;
        let a = area(&out);
        assert!((a - stroke).abs() < stroke * 0.005, "{a} vs {stroke}");
    }

    /// A Variable Length outline converted to an object is a clean band:
    /// the eased width runs in a few curves, the butt ends are lines, not
    /// hundreds of short lines (#627).
    #[test]
    fn a_variable_outline_becomes_a_band_of_few_curves() {
        let width = |st: &mut Stroke| {
            st.widths = vec![tracedraw_core::WidthNode::symmetric(0.5, 10.0)];
        };
        let mut line = BezPath::new();
        line.move_to((10.0, 10.0));
        line.line_to((110.0, 10.0));
        let line = ShapeKind::Path {
            path: line,
            closed: false,
        };
        let (_, out) = outline_object(line, 2.0, width);
        // Each side two curves, eased from 1 mm to 5 mm and back; the
        // ends straight.
        assert_eq!(segments(&out), (2, 4), "{:?}", out.elements());
        let b = out.bounding_box();
        assert!((b.height() - 10.0).abs() < 0.01, "{b:?}");
        // Along an arch too, the same area as the band drawn.
        let mut arch = BezPath::new();
        arch.move_to((10.0, 10.0));
        arch.curve_to((30.0, 60.0), (80.0, 60.0), (110.0, 10.0));
        let mut st = Stroke::new(tracedraw_core::Color::BLACK, 2.0);
        width(&mut st);
        let drawn = tracedraw_core::shaping::outline_band(&arch, &st, 1.0).expect("band");
        let arch = ShapeKind::Path {
            path: arch,
            closed: false,
        };
        let (_, out) = outline_object(arch, 2.0, width);
        let (lines, curves) = segments(&out);
        assert!(lines == 2 && curves <= 16, "{lines} lines, {curves} curves");
        let (a, d) = (area(&out), area(&drawn));
        assert!((a - d).abs() < d * 0.002, "{a} vs {d}");
    }

    /// Every shape tool previews the object it is about to create, sized
    /// to the dragged box, while the drag is still in progress.
    #[test]
    fn shape_tools_preview_the_shape_being_drawn() {
        let mut app = App::headless();
        let (a, b) = (Point::new(10.0, 20.0), Point::new(60.0, 50.0));
        let full = Rect::from_points(a, b);
        for tool in [
            Tool::Rectangle,
            Tool::Ellipse,
            Tool::Polygon,
            Tool::Star,
            Tool::CommonShapes,
            Tool::GraphPaper,
            Tool::Table,
        ] {
            app.tool = tool;
            let p = app
                .creation_preview(a, b, false)
                .unwrap_or_else(|| panic!("{tool:?} has a preview"));
            let r = bounds(&p);
            assert!(
                (r.width() - full.width()).abs() < 0.5 && (r.height() - full.height()).abs() < 0.5,
                "{tool:?}: {r:?}"
            );
        }
        // The spiral fills the box but ends inside its corners.
        app.tool = Tool::Spiral;
        let r = bounds(&app.creation_preview(a, b, false).expect("spiral"));
        assert!(full.inflate(0.01, 0.01).contains_rect(r) && r.width() > full.width() * 0.8);
        // Shift: the box grows from the start point as its centre.
        app.tool = Tool::Rectangle;
        let r = bounds(&app.creation_preview(a, b, true).expect("rect"));
        assert!((r.center() - a).hypot() < 1e-6);
        // Crop and zoom boxes are not objects.
        app.tool = Tool::Crop;
        assert!(app.creation_preview(a, b, false).is_none());
    }

    /// #5748: with the constrain key or Shift held the cut keeps to steps
    /// of the constrain angle from where it began; without, it ends at
    /// the pointer.
    #[test]
    fn a_held_key_keeps_the_knife_line_level_or_upright() {
        let a = Point::new(10.0, 10.0);
        let p = Point::new(60.0, 13.0);
        assert_eq!(knife_end(a, p, false, 15.0), p);
        let q = knife_end(a, p, true, 15.0);
        assert!((q.y - a.y).abs() < 1e-9 && q.x > 50.0, "{q:?}");
        let q = knife_end(a, Point::new(12.0, 70.0), true, 15.0);
        assert!((q.x - a.x).abs() < 1e-9 && q.y > 60.0, "{q:?}");
    }

    #[test]
    fn knife_preview_follows_the_drag_direction() {
        let mut app = App::headless();
        app.tool = Tool::Knife;
        let (a, b) = (Point::new(10.0, 50.0), Point::new(60.0, 20.0));
        let p = app.creation_preview(a, b, false).expect("knife line");
        let els = p.elements();
        assert!(matches!(els[0], kurbo::PathEl::MoveTo(q) if q == a));
        assert!(matches!(els[1], kurbo::PathEl::LineTo(q) if q == b));
    }

    #[test]
    fn action_lines_preview_matches_the_created_object() {
        let r = Rect::new(0.0, 0.0, 80.0, 40.0);
        let lines = crate::action_lines::ActionLines::default();
        assert_eq!(lines.path(r), lines.path(r));
        let radial = crate::action_lines::ActionLines {
            radial: true,
            ..lines
        };
        assert_eq!(radial.path(r).elements().len(), 24);
        let g = grid_path(r, 4, 3);
        // Frame (5 elements) plus 2 vertical and 3 horizontal lines.
        assert_eq!(g.elements().len(), 5 + 2 * 2 + 3 * 2);
    }

    /// #4068: at the top of the smoothing scale a shaky stroke (two
    /// pixels of tremor) comes out as a few long smooth curves close to
    /// the line the hand meant, with fewer nodes than at the default 50,
    /// its ends where it was drawn; up to 50 nothing changes.
    #[test]
    fn full_smoothing_evens_out_a_shaky_stroke() {
        use tracedraw_core::geometry::{ParamCurve, ParamCurveNearest};
        let zoom = 4.0;
        let meant = |x: f64| 15.0 * (x / 120.0 * std::f64::consts::TAU).sin();
        let mut raw = Vec::new();
        let mut seed = 11u32;
        for i in 0..=320 {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let j = (f64::from(seed >> 16 & 0xff) / 255.0 - 0.5) * 4.0 / zoom;
            let x = f64::from(i) * 0.375;
            raw.push(Point::new(x, meant(x) + j));
        }
        let prefs = |s: u32| crate::prefs::CurvePrefs {
            smoothing: s,
            ..Default::default()
        };
        assert!(prefs(50).freehand_presmooth_px().is_none());
        assert!((prefs(50).freehand_tolerance_px() - 1.3).abs() < 1e-9);
        assert!((prefs(20).freehand_tolerance_px() - (0.2 + 0.2 * 2.2)).abs() < 1e-9);
        let draw = |s: u32| {
            let c = prefs(s);
            let pts = c
                .freehand_presmooth_px()
                .map_or(raw.clone(), |sig| smooth_stroke(&raw, sig / zoom));
            freehand_path(&pts, c.freehand_tolerance_px() / zoom, None, None).unwrap()
        };
        let (mid, top) = (draw(50), draw(100));
        assert!(
            top.elements().len() < mid.elements().len(),
            "{} vs {}",
            top.elements().len(),
            mid.elements().len()
        );
        // Close to the line meant: within the fit tolerance (1 mm at
        // this zoom), most of it much closer.
        let segs: Vec<_> = top.segments().collect();
        for k in 1..60 {
            let x = f64::from(k) * 2.0;
            let d = segs
                .iter()
                .map(|s| s.nearest(Point::new(x, meant(x)), 1e-6).distance_sq.sqrt())
                .fold(f64::MAX, f64::min);
            assert!(d < 1.0, "{x}: {d} mm off");
        }
        assert_eq!(top.elements()[0], tracedraw_core::geometry::PathEl::MoveTo(raw[0]));
        assert!((segs.last().unwrap().end() - raw[raw.len() - 1]).hypot() < 1e-9);
    }

    /// A wavy stroke drawn by hand (jittered mouse points every few
    /// pixels) takes a handful of nodes, not one every few millimetres,
    /// and stays near what was drawn (#2887).
    #[test]
    fn freehand_stroke_takes_few_nodes() {
        use tracedraw_core::geometry::{ParamCurve, ParamCurveNearest};
        // 120 mm of two gentle waves, 4 px per mm, a point every ~3 px
        // with up to half a pixel of hand jitter.
        let zoom = 4.0;
        let mut raw = Vec::new();
        let mut seed = 7u32;
        for i in 0..=160 {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let j = (f64::from(seed >> 16 & 0xff) / 255.0 - 0.5) / zoom;
            let x = f64::from(i) * 0.75;
            let y = 15.0 * (x / 120.0 * std::f64::consts::TAU * 2.0).sin() + j;
            raw.push(Point::new(x, y));
        }
        let tol = 1.3 / zoom; // Smoothing 50
        let old = fit_freehand(
            &raw,
            &tracedraw_core::geometry::simplify(&raw, tol),
            None,
            None,
        );
        let path = freehand_path(&raw, tol, None, None).unwrap();
        let n = path.elements().len();
        assert!(n <= 12, "{n} nodes (was {})", old.elements().len());
        assert!(
            n * 2 <= old.elements().len(),
            "{n} vs {}",
            old.elements().len()
        );
        // Every drawn point within a few tolerances of the curve.
        let segs: Vec<_> = path.segments().collect();
        for p in &raw {
            let d = segs
                .iter()
                .map(|s| s.nearest(*p, 1e-6).distance_sq.sqrt())
                .fold(f64::MAX, f64::min);
            assert!(d < tol * 3.0, "{p:?} is {d} mm off");
        }
        // Ends stay where the stroke began and ended.
        assert_eq!(
            path.elements()[0],
            tracedraw_core::geometry::PathEl::MoveTo(raw[0])
        );
        let end = path.segments().last().unwrap().end();
        assert!((end - raw[raw.len() - 1]).hypot() < 1e-9);
    }

    /// Options > Tools > Curves: with a corner threshold a freehand stroke
    /// that turns sharply keeps a cusp there; with a straight line
    /// threshold a stretch drawn straight becomes a line (#1436).
    #[test]
    fn freehand_thresholds_keep_corners_and_lines() {
        use tracedraw_core::geometry::PathEl;
        // An L drawn by hand: down 40 mm, then right 40 mm.
        let mut raw = Vec::new();
        for i in 0..=40 {
            raw.push(Point::new(0.0, f64::from(i)));
        }
        for i in 1..=40 {
            raw.push(Point::new(f64::from(i), 40.0));
        }
        let pts = vec![raw[0], raw[20], raw[40], raw[60], raw[80]];
        let smooth = fit_freehand(&raw, &pts, None, None);
        let cusp = fit_freehand(&raw, &pts, Some(60.0), None);
        // Smooth: the handles at the corner node lean across it.
        let handles_at_corner = |p: &BezPath| match (p.elements()[2], p.elements()[3]) {
            (PathEl::CurveTo(_, c2, _), PathEl::CurveTo(c1, _, _)) => (c2, c1),
            other => panic!("{other:?}"),
        };
        let (s2, s1) = handles_at_corner(&smooth);
        assert!(s2.x.abs() > 1e-6 || s1.y < 40.0 - 1e-6, "{s2:?} {s1:?}");
        let (c2, c1) = handles_at_corner(&cusp);
        assert!(c2.x.abs() < 1e-9, "the way in stays vertical: {c2:?}");
        assert!((c1.y - 40.0).abs() < 1e-9, "the way out level: {c1:?}");
        // Straight lines: every segment drawn straight is a line.
        let lines = fit_freehand(&raw, &pts, None, Some((0.5, 10.0)));
        assert!(
            lines.elements()[1..]
                .iter()
                .all(|e| matches!(e, PathEl::LineTo(_))),
            "{:?}",
            lines.elements()
        );
        // A threshold of 0 leaves the stroke as it was.
        assert_eq!(fit_freehand(&raw, &pts, None, None), smooth);
    }

    /// Options > Tools > Spiral, Expansion: a low value makes a
    /// logarithmic spiral nearly even, a high one widens it fast; at 100
    /// it widens about as before (#1436).
    #[test]
    fn spiral_expansion_sets_how_fast_it_widens() {
        use tracedraw_core::geometry::PathEl;
        let r = Rect::new(-50.0, -50.0, 50.0, 50.0);
        // How far from the centre the spiral is halfway along.
        let half = |e: u32| {
            let p = spiral_path(r, 4, true, e);
            let els = p.elements();
            let mid = match els[els.len() / 2] {
                PathEl::MoveTo(p) | PathEl::LineTo(p) | PathEl::CurveTo(_, _, p) => p,
                PathEl::QuadTo(_, p) => p,
                PathEl::ClosePath => panic!("open"),
            };
            mid.to_vec2().hypot()
        };
        let (slow, fast) = (half(1), half(100));
        assert!(slow > 20.0 && slow < 30.0, "almost even: {slow}");
        assert!(fast < 10.0, "widens late: {fast}");
        assert!(half(50) > fast && half(50) < slow);
    }
}

/// The filled shape an object's outline draws, in page space: its band
/// (variable or calligraphic outlines), its dashes, or the stroke of each
/// subpath with its joins and caps, fitted to lines and curves. `None`
/// when the object has no outline or it draws nothing.
pub fn outline_object_path(s: &Shape) -> Option<BezPath> {
    let st = s.stroke.as_ref()?;
    let line = outline_band_path(s, st)?;
    // The arrowheads of an open line are part of what its outline draws,
    // so they come with it, welded to it; they were left out and the
    // object came out a plain band (#2983).
    let heads = tracedraw_core::style::arrowhead_paths(&s.page_path(), st);
    if heads.is_empty() {
        return Some(line);
    }
    use tracedraw_core::shaping::{overlay, overlay_with, FillRule, Op};
    let mut all = BezPath::new();
    for h in &heads {
        all.extend(h.elements().iter().copied());
    }
    let heads = overlay_with(&all, &BezPath::new(), Op::Weld, FillRule::NonZero);
    let out = overlay(&line, &heads, Op::Weld);
    Some(if out.elements().is_empty() {
        line
    } else {
        with_closing_lines(&out)
    })
}

/// [`outline_object_path`] of the line alone, without its arrowheads.
fn outline_band_path(s: &Shape, st: &Stroke) -> Option<BezPath> {
    let width = if st.width <= Stroke::HAIRLINE + 1e-9 {
        0.25
    } else {
        st.width
    };
    let pp = s.page_path();
    // A variable-width or calligraphic outline becomes its band;
    // a variable one from a finer flattening, as it is fitted to
    // curves below (#627).
    let band = if st.widths.is_empty() {
        tracedraw_core::shaping::outline_band(&pp, st, 1.0)
    } else {
        Some(tracedraw_core::shaping::variable_band_joined(
            &pp,
            st.width,
            &st.widths,
            0.005,
            st.cap,
            st.join,
            st.miter_ratio(),
        ))
    };
    if let Some(band) = band {
        if band.elements().is_empty() {
            return None;
        }
        // The band comes as many short lines: fit it to lines and
        // curves with as few nodes as keep its shape (#622).
        return Some(tracedraw_core::fit::fit_path(&band, OUTLINE_FIT_TOLERANCE));
    }
    // The line is cut back under its arrowheads, as it is drawn (#2981):
    // uncut, its square end stood out past the narrow tip of the head
    // once the two were welded (#3604).
    let pp = tracedraw_core::style::arrowhead_stroke_path(&pp, st).unwrap_or(pp);
    // A dashed outline: each dash becomes a closed shape of its
    // own, the gaps kept (#490). The pattern is in widths, as the
    // renderer draws it.
    let pp = if st.dash.is_empty() {
        pp
    } else {
        let mut pattern: Vec<f64> = st.dash.iter().map(|d| (d * width).max(0.01)).collect();
        if pattern.len() % 2 == 1 {
            pattern = [pattern.clone(), pattern].concat();
        }
        kurbo::dash(pp.elements().iter().copied(), 0.0, &pattern).collect()
    };
    // The path's own segments offset to either side, curves kept as
    // curves; where subpaths of a combined curve cross, the pieces are
    // one shape, or the even-odd fill would leave a hole there (#997).
    offset_outline(&pp, width, st)
}
