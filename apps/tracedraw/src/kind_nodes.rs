//! The nodes the Shape tool shows on rectangles, ellipses and polygons,
//! and what dragging them does: a rectangle's
//! corner nodes round, scallop or chamfer its corners (every corner by the
//! same amount, one corner with Ctrl, or the chosen corners when the node
//! dragged is one of them); an
//! ellipse's node opens a pie when the pointer is inside the ellipse and
//! an arc outside it; a polygon's nodes move with all their mirrored
//! counterparts (vertices together, the points between them together;
//! the points between them can cross the centre into an inverted star).
//! A B-spline shows its control points instead of its nodes: dragging
//! one reshapes the spline, a double-click on the control polygon adds
//! one there and a double-click on a control point removes it.

use tracedraw_core::{
    document::{axis_scale, EllipseArc, Shape, ShapeKind},
    geometry::{self, Affine, Point, Rect, Vec2},
};

/// A node of a rectangle, ellipse or polygon.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum KindNode {
    /// The end of a rectangle corner's cut on the vertical edge
    /// (`vertical`) or on the horizontal one. A square corner has one node.
    Corner { corner: usize, vertical: bool },
    /// The middle of a rectangle's edge (`edge` as in
    /// [`tracedraw_core::Corners::bulge`]): dragging it out bows the
    /// edges (#2188).
    Edge { edge: usize },
    /// The node of a whole ellipse, or the start of a pie or arc.
    EllipseStart,
    /// The end of a pie or arc.
    EllipseEnd,
    /// A polygon's vertex (`outer`) or the point between two vertices.
    Polygon { outer: bool, index: usize },
    /// A B-spline's control point (its index in [`Shape::spline`]).
    Spline { index: usize },
    /// An adjustment handle of a shape of the Common Shapes tool (its
    /// index among the shape's handles, #4045): dragging it draws the
    /// shape again with new settings (head length, slant, thickness...).
    Adjust { index: usize },
}

/// The nodes of `s` in page space; empty for other kinds of objects.
pub fn nodes(s: &Shape) -> Vec<(KindNode, Point)> {
    let t = s.transform;
    let mut out = Vec::new();
    if let Some(pts) = &s.spline {
        return pts
            .iter()
            .enumerate()
            .map(|(index, p)| (KindNode::Spline { index }, t * *p))
            .collect();
    }
    // A common shape shows its adjustment handles, not its nodes (#4045).
    if let Some((shape, rect, values)) = s
        .common_shape
        .is_some()
        .then(|| crate::common_shapes::live(s))
        .flatten()
    {
        return shape
            .handles(rect, &values)
            .into_iter()
            .enumerate()
            .map(|(index, p)| (KindNode::Adjust { index }, t * p))
            .collect();
    }
    match &s.kind {
        ShapeKind::Rect { .. } => {
            let Some((rect, c)) = s.kind.rect_corners() else {
                return out;
            };
            out = rect_nodes(rect, &c, t);
        }
        ShapeKind::Ellipse { rect, arc } => {
            let at = |deg: f64| t * on_ellipse(*rect, deg);
            match arc {
                None => out.push((KindNode::EllipseStart, at(90.0))),
                Some(a) => {
                    out.push((KindNode::EllipseStart, at(a.start_deg)));
                    out.push((KindNode::EllipseEnd, at(a.end_deg)));
                }
            }
        }
        ShapeKind::Polygon {
            rect,
            points,
            sharpness,
            complex,
            twist,
            bend: _,
        } => {
            let n = (*points).max(3) as usize;
            let inner = inner_ratio(n, *sharpness);
            let c = rect.center();
            let (rx, ry) = (rect.width() / 2.0, rect.height() / 2.0);
            for i in 0..n {
                let a = vertex_angle(n, i);
                let b = a - std::f64::consts::PI / n as f64 + clamp_twist(*twist);
                out.push((
                    KindNode::Polygon {
                        outer: true,
                        index: i,
                    },
                    t * Point::new(c.x + rx * a.cos(), c.y + ry * a.sin()),
                ));
                // A complex star has its vertices only.
                if complex.is_some() {
                    continue;
                }
                out.push((
                    KindNode::Polygon {
                        outer: false,
                        index: i,
                    },
                    t * Point::new(c.x + rx * inner * b.cos(), c.y + ry * inner * b.sin()),
                ));
            }
        }
        _ => {}
    }
    out
}

/// The corner nodes of a rectangle in page space: one on a square
/// corner, two (the ends of its cut) on a cut one. A node that falls on
/// another is left out (#1851): a corner rounded as far as its
/// neighbours leave it room ends on their nodes, and two nodes stacked
/// there could not be told apart. The end of the cut stays and the
/// square corner's node goes, so the rounding can still be dragged back;
/// of two ends that meet, the first stays.
fn rect_nodes(rect: Rect, c: &tracedraw_core::Corners, t: Affine) -> Vec<(KindNode, Point)> {
    // Closer than this (local units) is the same place.
    const SAME: f64 = 1e-9;
    let ends = c.ends(rect, axis_scale(t));
    let cut: Vec<bool> = ends
        .iter()
        .map(|(p, v, h)| (*v - *p).hypot() >= 1e-12 || (*h - *p).hypot() >= 1e-12)
        .collect();
    let mut local: Vec<(KindNode, Point)> = Vec::new();
    for (corner, (_, v, h)) in ends.into_iter().enumerate() {
        if cut[corner] {
            for (vertical, q) in [(true, v), (false, h)] {
                if !local.iter().any(|(_, o)| (*o - q).hypot() < SAME) {
                    local.push((KindNode::Corner { corner, vertical }, q));
                }
            }
        }
    }
    let mut out = Vec::new();
    for (corner, (p, _, _)) in ends.into_iter().enumerate() {
        let node = if cut[corner] {
            local
                .iter()
                .filter(|(n, _)| matches!(n, KindNode::Corner { corner: c, .. } if *c == corner))
                .copied()
                .collect()
        } else if local.iter().any(|(_, o)| (*o - p).hypot() < SAME) {
            Vec::new()
        } else {
            vec![(
                KindNode::Corner {
                    corner,
                    vertical: true,
                },
                p,
            )]
        };
        out.extend(node.into_iter().map(|(n, q)| (n, t * q)));
    }
    out
}

/// The nodes of `s` and, on a rectangle, the handle in the middle of
/// each edge that bows it (#2188), in page space.
pub fn handles(s: &Shape) -> Vec<(KindNode, Point)> {
    let mut out = nodes(s);
    out.extend(edge_handles(s));
    out
}

/// A rectangle's edge handles (#2188): the middle of each edge as it is
/// drawn, in page space; none for other objects.
pub fn edge_handles(s: &Shape) -> Vec<(KindNode, Point)> {
    if s.spline.is_some() || !matches!(s.kind, ShapeKind::Rect { .. }) {
        return Vec::new();
    }
    let Some((rect, c)) = s.kind.rect_corners() else {
        return Vec::new();
    };
    (0..4)
        .map(|edge| {
            let (mid, _) = c.edge_middle(edge, rect);
            (KindNode::Edge { edge }, s.transform * mid)
        })
        .collect()
}

/// How far outside its edge a rectangle's edge handle shows, as a share
/// of the pick distance (#2978): its arc sits beside the edge, where it
/// is seen and pressed, not on the outline.
pub const EDGE_HANDLE_OUT: f64 = 1.8;

/// The outward direction, in page space, of edge `edge` of `s` at its
/// middle (a unit vector); `None` for an object with no edge handles.
pub fn edge_out(s: &Shape, edge: usize) -> Option<tracedraw_core::geometry::Vec2> {
    if s.spline.is_some() || !matches!(s.kind, ShapeKind::Rect { .. }) {
        return None;
    }
    let (rect, c) = s.kind.rect_corners()?;
    let (mid, n) = c.edge_middle(edge, rect);
    let d = s.transform * (mid + n) - s.transform * mid;
    let len = d.hypot();
    (len > 1e-12).then(|| d / len)
}

/// The node of `s` within `tol` (page mm) of `p`. An edge handle takes a
/// press on the edge's middle and on its arc outside the edge (#2978).
pub fn node_at(s: &Shape, p: Point, tol: f64) -> Option<KindNode> {
    handles(s)
        .into_iter()
        .map(|(n, q)| {
            let mut d = (q - p).hypot();
            if let KindNode::Edge { edge } = n {
                if let Some(out) = edge_out(s, edge) {
                    d = d.min((q + out * (tol * EDGE_HANDLE_OUT) - p).hypot());
                }
            }
            (n, d)
        })
        .filter(|(n, d)| *d <= tol * reach(*n))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(n, _)| n)
}

/// How far past the pick distance a node takes a press, as a share of
/// it. A rectangle's corner and edge nodes sit on its outline with
/// nothing else to press near them, and a press beside one missed it
/// (#3354): they reach half as far again. The nearest node still wins,
/// so two close corner nodes keep apart.
fn reach(n: KindNode) -> f64 {
    match n {
        KindNode::Corner { .. } | KindNode::Edge { .. } | KindNode::Adjust { .. } => {
            CORNER_REACH
        }
        _ => 1.0,
    }
}

/// The share of the pick distance a rectangle's corner or edge node
/// reaches (#3354).
pub const CORNER_REACH: f64 = 1.5;

/// Point of the ellipse inscribed in `rect` at a parametric angle.
fn on_ellipse(rect: Rect, deg: f64) -> Point {
    let c = rect.center();
    let a = deg.to_radians();
    Point::new(
        c.x + rect.width() / 2.0 * a.cos(),
        c.y + rect.height() / 2.0 * a.sin(),
    )
}

/// Angle of vertex `i` of an `n`-sided polygon: the first at the top, then
/// clockwise (as `geometry::polygon_path` draws them).
fn vertex_angle(n: usize, i: usize) -> f64 {
    std::f64::consts::FRAC_PI_2 - i as f64 * std::f64::consts::TAU / n as f64
}

/// Distance of the points between vertices from the centre, as a part of
/// the vertices' distance: the star's inner points, or the middle of a
/// polygon's sides. Negative past the centre: an inverted star.
fn inner_ratio(n: usize, sharpness: f64) -> f64 {
    if geometry::is_star_sharpness(sharpness) {
        geometry::star_inner_ratio(sharpness)
    } else {
        (std::f64::consts::PI / n as f64).cos()
    }
}

/// A twist as the polygon path draws it: within half a turn.
fn clamp_twist(twist: f64) -> f64 {
    if twist.is_finite() {
        twist.clamp(-std::f64::consts::PI, std::f64::consts::PI)
    } else {
        0.0
    }
}

/// Wrap degrees into (-180, 180].
fn wrap(deg: f64) -> f64 {
    let d = deg.rem_euclid(360.0);
    if d > 180.0 {
        d - 360.0
    } else {
        d
    }
}

/// The kind of `start` after dragging `node` to `p` (page space). `single`
/// changes one rectangle corner only; otherwise, when the corner dragged
/// is one of `chosen`, the chosen corners change by the same amount, else
/// all four do. `turn` carries the angle (degrees)
/// a whole ellipse's node has turned through since the drag began, which
/// tells clockwise from counter-clockwise.
#[cfg(test)]
pub fn drag(
    start: &Shape,
    node: KindNode,
    p: Point,
    single: bool,
    chosen: [bool; 4],
    turn: &mut f64,
) -> Option<ShapeKind> {
    drag_constrained(start, node, p, single, chosen, turn, 15.0)
}

/// [`drag`] with Ctrl (`single`) held: one rectangle corner, a polygon's
/// points keeping their turn, and an ellipse's pie or arc angle in steps
/// of `step` degrees (the constrain angle, #1340).
pub fn drag_constrained(
    start: &Shape,
    node: KindNode,
    p: Point,
    single: bool,
    chosen: [bool; 4],
    turn: &mut f64,
    step: f64,
) -> Option<ShapeKind> {
    let snap = |deg: f64| {
        if single && step.is_finite() && step > 0.01 {
            (deg / step).round() * step
        } else {
            deg
        }
    };
    let inv = start.transform.inverse();
    let lp = inv * p;
    match (&start.kind, node) {
        (ShapeKind::Rect { .. }, KindNode::Corner { corner, vertical }) => {
            let (rect, c) = start.kind.rect_corners()?;
            let rect = rect.abs();
            // From the corners as drawn, where the nodes are.
            let page = start.drawn_page_corners()?;
            let (sx, sy) = axis_scale(start.transform);
            let (cp, _, _) = *c.ends(rect, (sx, sy)).get(corner)?;
            // Edge directions from the corner towards the rectangle's middle.
            let mid = rect.center();
            let toward = |a: f64, b: f64| if b >= a { 1.0 } else { -1.0 };
            let up = Vec2::new(0.0, toward(cp.y, mid.y));
            let across = Vec2::new(toward(cp.x, mid.x), 0.0);
            let d = lp - cp;
            // Page millimetres per unit of the drag along each edge.
            let k = sx.min(sy);
            let (fv, fh) = if c.fixed { (sy, sx) } else { (k, k) };
            let along_v = d.dot(up).max(0.0) * fv;
            let along_h = d.dot(across).max(0.0) * fh;
            let square = page.radii.get(corner).is_some_and(|r| *r <= 1e-9);
            let value = if square {
                along_v.max(along_h)
            } else if vertical {
                along_v
            } else {
                along_h
            };
            let mut next = page;
            if single {
                next.radii[corner] = value;
            } else {
                let delta = value - page.radii[corner];
                let all = !chosen.get(corner).copied().unwrap_or(false);
                for (i, r) in next.radii.iter_mut().enumerate() {
                    if all || chosen[i] {
                        *r = (page.radii[i] + delta).max(0.0);
                    }
                }
            }
            let kind = start.with_page_corners(next)?;
            let (_, mut c) = kind.rect_corners()?;
            if single {
                // One corner goes as far as its neighbours leave it room on
                // both its sides, past half the shorter side (#1757); the
                // others keep their size.
                let room = c.room(corner, rect, (sx, sy));
                if let Some(r) = c.radii.get_mut(corner) {
                    *r = r.min(room);
                }
            } else {
                // Corners growing together stop where they fill a side.
                c = c.fitted(rect, (sx, sy));
            }
            Some(ShapeKind::rect_with_corners(rect, c))
        }
        (ShapeKind::Rect { .. }, KindNode::Edge { edge }) => {
            // The edge's middle follows the pointer out from the straight
            // edge: every edge bows by the same amount, the one dragged
            // alone with Ctrl (#2188).
            let (rect, mut c) = start.kind.rect_corners()?;
            let rect = rect.abs();
            let straight = tracedraw_core::Corners {
                bulge: [0.0; 4],
                ..c
            };
            let (base, out) = straight.edge_middle(edge, rect);
            let value = tracedraw_core::Corners::bulge_for(edge, rect, (lp - base).dot(out));
            if single {
                c.bulge[edge] = value;
            } else {
                let delta = value - c.edge_bulge(edge);
                let was = c;
                for (i, b) in c.bulge.iter_mut().enumerate() {
                    *b = (was.edge_bulge(i) + delta).clamp(0.0, 1.0);
                }
                c.bulge[edge] = value;
            }
            Some(ShapeKind::rect_with_corners(rect, c))
        }
        (ShapeKind::Ellipse { rect, arc }, KindNode::EllipseStart | KindNode::EllipseEnd) => {
            let c = rect.center();
            let (rx, ry) = (rect.width() / 2.0, rect.height() / 2.0);
            if rx.abs() < 1e-9 || ry.abs() < 1e-9 {
                return None;
            }
            let (ux, uy) = ((lp.x - c.x) / rx, (lp.y - c.y) / ry);
            let angle = uy.atan2(ux).to_degrees();
            let pie = ux * ux + uy * uy < 1.0;
            let next = match arc {
                None => {
                    // The node starts at the top; the side it turns to
                    // decides which end it becomes.
                    *turn += wrap(angle - (90.0 + *turn));
                    // With Ctrl the node goes in steps from the top.
                    let t = snap(*turn);
                    if t.abs() < 0.5 {
                        return Some(start.kind.clone());
                    }
                    if t < 0.0 {
                        EllipseArc {
                            start_deg: 90.0,
                            end_deg: 90.0 + t,
                            pie,
                            inner: 0.0,
                        }
                    } else {
                        EllipseArc {
                            start_deg: 90.0 + t,
                            end_deg: 90.0,
                            pie,
                            inner: 0.0,
                        }
                    }
                }
                Some(a) => {
                    let mut a = *a;
                    if node == KindNode::EllipseStart {
                        a.start_deg = snap(angle);
                    } else {
                        a.end_deg = snap(angle);
                    }
                    a.pie = pie;
                    a
                }
            };
            let norm = |d: f64| {
                let d = d.rem_euclid(360.0);
                if (d - 360.0).abs() < 1e-9 {
                    0.0
                } else {
                    d
                }
            };
            Some(ShapeKind::Ellipse {
                rect: *rect,
                arc: Some(EllipseArc {
                    start_deg: norm(next.start_deg),
                    end_deg: norm(next.end_deg),
                    pie: next.pie,
                    inner: next.inner,
                }),
            })
        }
        (
            ShapeKind::Polygon {
                rect,
                points,
                sharpness,
                complex,
                twist,
                bend,
            },
            KindNode::Polygon { outer, index },
        ) => {
            let n = (*points).max(3) as usize;
            let c = rect.center();
            let (rx, ry) = (rect.width() / 2.0, rect.height() / 2.0);
            if rx.abs() < 1e-9 || ry.abs() < 1e-9 {
                return None;
            }
            // Distance from the centre as a part of the vertices' distance.
            let rho = ((lp.x - c.x) / rx).hypot((lp.y - c.y) / ry);
            let inner = inner_ratio(n, *sharpness);
            if outer {
                let rho = rho.max(0.01);
                if (rho - 1.0).abs() < 1e-6 {
                    return Some(start.kind.clone());
                }
                let grown = Rect::new(
                    c.x - rx * rho,
                    c.y - ry * rho,
                    c.x + rx * rho,
                    c.y + ry * rho,
                );
                if complex.is_some() {
                    // A complex star grows or shrinks about its centre.
                    return Some(ShapeKind::Polygon {
                        rect: grown,
                        points: *points,
                        sharpness: *sharpness,
                        complex: *complex,
                        twist: *twist,
                        bend: *bend,
                    });
                }
                // The vertices move, the points between them stay (and
                // keep their turn).
                let k = inner / rho;
                Some(ShapeKind::Polygon {
                    rect: grown,
                    points: *points,
                    sharpness: geometry::star_sharpness_for_ratio(k),
                    complex: None,
                    twist: *twist,
                    bend: *bend,
                })
            } else if complex.is_some() {
                None
            } else {
                // In or out sharpens the star, and through the centre
                // inverts it: the points come out on the far side (a
                // negative sharpness, #1331). Around the centre turns the
                // points between the vertices (a twisted star), unless
                // Ctrl keeps the turn they have.
                let untwisted = vertex_angle(n, index) - std::f64::consts::PI / n as f64;
                let at = ((lp.y - c.y) / ry).atan2((lp.x - c.x) / rx);
                let was = clamp_twist(*twist);
                let (ratio, twist) = if single {
                    // Which side of the centre, along the points' turn.
                    let along = (at - untwisted - was).cos();
                    (if along < 0.0 { -rho } else { rho }, *twist)
                } else {
                    // The pointer's turn read on this side of the centre
                    // or, inverted, on the far side: whichever is nearer
                    // the turn the points had, so a drag through the
                    // centre inverts the star rather than turning it
                    // half a turn.
                    let turn = wrap((at - untwisted).to_degrees()).to_radians();
                    let far = wrap((at - untwisted).to_degrees() + 180.0).to_radians();
                    let off = |t: f64| wrap((t - was).to_degrees()).abs();
                    let (ratio, turn) = if off(far) < off(turn) {
                        (-rho, far)
                    } else {
                        (rho, turn)
                    };
                    // A drag straight in or out stays untwisted.
                    if turn.abs() < 1f64.to_radians() {
                        (ratio, 0.0)
                    } else {
                        (ratio, clamp_twist(turn))
                    }
                };
                Some(ShapeKind::Polygon {
                    rect: *rect,
                    points: *points,
                    sharpness: geometry::star_sharpness_for_ratio(ratio),
                    complex: None,
                    twist,
                    bend: *bend,
                })
            }
        }
        _ => None,
    }
}

/// A polygon or star (`start`, not a complex star) with every side bent
/// alike (#2451) by a drag across one of them from `from` to `to`, both
/// in the shape's own space: the side nearest `from` bows out or in with
/// the pointer, its middle following it, and every other side takes the
/// same curve, so the shape keeps its symmetry. `None` for other shapes.
pub fn polygon_bent(start: &ShapeKind, from: Point, to: Point) -> Option<ShapeKind> {
    let ShapeKind::Polygon {
        rect,
        points,
        sharpness,
        complex: None,
        twist,
        bend,
    } = start
    else {
        return None;
    };
    let c = rect.center();
    let (rx, ry) = (rect.width() / 2.0, rect.height() / 2.0);
    if rx.abs() < 1e-9 || ry.abs() < 1e-9 {
        return None;
    }
    let unit = |p: Point| ((p.x - c.x) / rx, (p.y - c.y) / ry);
    let pts = geometry::polygon_unit_points(*points, *sharpness, *twist);
    let n = pts.len();
    if n < 3 {
        return None;
    }
    let (ax, ay) = unit(from);
    let (bx, by) = unit(to);
    // The side nearest the press.
    let side = (0..n)
        .min_by(|&i, &j| {
            let d = |k: usize| {
                let (p, q) = (pts[k], pts[(k + 1) % n]);
                let l = kurbo::Line::new((p.0, p.1), (q.0, q.1));
                kurbo::ParamCurveNearest::nearest(&l, (ax, ay).into(), 1e-9).distance_sq
            };
            d(i).total_cmp(&d(j))
        })
        .unwrap_or(0);
    let (p, q) = (pts[side], pts[(side + 1) % n]);
    let (dx, dy) = (q.0 - p.0, q.1 - p.1);
    let len = dx.hypot(dy);
    if len < 1e-9 {
        return None;
    }
    // Out of the outline, the way geometry::bent_polygon_path bends.
    let area: f64 = (0..n)
        .map(|i| {
            let (a, b) = (pts[i], pts[(i + 1) % n]);
            a.0 * b.1 - b.0 * a.1
        })
        .sum();
    let s = if area < 0.0 { -1.0 } else { 1.0 };
    let (nx, ny) = (s * dy / len, -s * dx / len);
    let across = (bx - ax) * nx + (by - ay) * ny;
    // A cubic's middle stands off its chord by 3/4 of its control points.
    let bend = (bend + across / (0.75 * len))
        .clamp(-geometry::MAX_POLYGON_BEND, geometry::MAX_POLYGON_BEND);
    // Near straight it is straight again.
    let bend = if bend.abs() < 0.005 { 0.0 } else { bend };
    Some(ShapeKind::Polygon {
        rect: *rect,
        points: *points,
        sharpness: *sharpness,
        complex: None,
        twist: *twist,
        bend,
    })
}

/// The undo step's name for dragging a node of `s`.
pub fn label_for(s: &Shape, node: Option<KindNode>) -> &'static str {
    if s.spline.is_some() {
        return "Edit B-Spline";
    }
    if matches!(node, Some(KindNode::Edge { .. })) {
        return "Edge Bulge";
    }
    if matches!(node, Some(KindNode::Adjust { .. })) {
        return "Edit Shape";
    }
    match s.kind {
        ShapeKind::Rect { .. } => "Corner Radius",
        ShapeKind::Ellipse { .. } => "Pie / Arc",
        _ => "Edit Polygon",
    }
}

/// The node whose drag changes one corner (or one edge's bow) only: a
/// corner or edge node with Ctrl.
pub fn single_corner(node: KindNode, ctrl: bool) -> bool {
    matches!(node, KindNode::Corner { .. } | KindNode::Edge { .. }) && ctrl
}

/// The corners of the rectangle `s` a drag of `node` changes together:
/// the corners chosen in the Shape tool (`selected`) when the corner
/// dragged is one of them, else none (all four then change).
pub fn chosen_corners(
    selected: &[(tracedraw_core::ShapeId, usize)],
    s: &Shape,
    node: KindNode,
) -> [bool; 4] {
    let mut out = [false; 4];
    let KindNode::Corner { corner, .. } = node else {
        return out;
    };
    if !selected.contains(&(s.id, corner)) {
        return out;
    }
    for &(id, c) in selected {
        if id == s.id && c < 4 {
            out[c] = true;
        }
    }
    out
}

/// The corners of the rectangle `id` among the chosen ones.
pub fn chosen_of(
    selected: &[(tracedraw_core::ShapeId, usize)],
    id: tracedraw_core::ShapeId,
) -> [bool; 4] {
    let mut out = [false; 4];
    for &(sid, c) in selected {
        if sid == id && c < 4 {
            out[c] = true;
        }
    }
    out
}

/// The rectangle `s` with its corners `chosen` grown by `delta` page
/// units (never below square), fitted to its sides as corners dragged
/// together are: a chosen corner dragged on another rectangle changes
/// these by the same amount (#6163).
pub fn corners_grown(s: &Shape, chosen: [bool; 4], delta: f64) -> Option<ShapeKind> {
    if !matches!(s.kind, ShapeKind::Rect { .. }) || !chosen.iter().any(|c| *c) {
        return None;
    }
    let (rect, _) = s.kind.rect_corners()?;
    let rect = rect.abs();
    let page = s.drawn_page_corners()?;
    let mut next = page;
    for (i, r) in next.radii.iter_mut().enumerate() {
        if chosen[i] {
            *r = (page.radii[i] + delta).max(0.0);
        }
    }
    let kind = s.with_page_corners(next)?;
    let (_, c) = kind.rect_corners()?;
    Some(ShapeKind::rect_with_corners(
        rect,
        c.fitted(rect, axis_scale(s.transform)),
    ))
}

/// The corners of the rectangles among `shapes` with a corner node for
/// which `inside` holds (page space), as the Shape tool chooses them.
pub fn corners_where(
    shapes: &[Shape],
    inside: impl Fn(Point) -> bool,
) -> Vec<(tracedraw_core::ShapeId, usize)> {
    let mut out = Vec::new();
    for s in shapes {
        if !matches!(s.kind, ShapeKind::Rect { .. }) || s.spline.is_some() {
            continue;
        }
        for (node, q) in nodes(s) {
            if let KindNode::Corner { corner, .. } = node {
                if inside(q) && !out.contains(&(s.id, corner)) {
                    out.push((s.id, corner));
                }
            }
        }
    }
    out
}

/// The page size of corner `corner` of the rectangle `s`.
#[cfg(test)]
fn page_radius(s: &Shape, corner: usize) -> f64 {
    s.page_corners().map(|c| c.radii[corner]).unwrap_or(0.0)
}

/// The control points of the B-spline `start` with the point `index`
/// moved to `p` (page space): what [`Command::SetSpline`] takes for a
/// dragged control point.
pub fn spline_moved(start: &Shape, index: usize, p: Point) -> Option<Vec<Point>> {
    let mut pts = start.spline.clone()?;
    let lp = start.transform.inverse() * p;
    if !lp.is_finite() {
        return None;
    }
    *pts.get_mut(index)? = lp;
    Some(pts)
}

/// The control points of the B-spline `s` with one more at `p` (page
/// space), when `p` lies within `tol` of its control polygon (the
/// dashed lines between the control points; the closing line of a closed
/// spline too): the new point goes between the two the line joins, at
/// the foot of `p` on it.
pub fn spline_with_point(s: &Shape, p: Point, tol: f64) -> Option<Vec<Point>> {
    let pts = s.spline.as_ref()?;
    let closed = matches!(s.kind, ShapeKind::Path { closed: true, .. });
    let n = pts.len();
    let lines = if closed { n } else { n.saturating_sub(1) };
    let mut best: Option<(usize, Point, f64)> = None;
    for i in 0..lines {
        let a = s.transform * pts[i];
        let b = s.transform * pts[(i + 1) % n];
        let ab = b - a;
        let len2 = ab.hypot2();
        let t = if len2 < 1e-12 {
            0.5
        } else {
            ((p - a).dot(ab) / len2).clamp(0.0, 1.0)
        };
        let foot = a + ab * t;
        let d = (foot - p).hypot();
        if d <= tol && best.is_none_or(|b| d < b.2) {
            best = Some((i, foot, d));
        }
    }
    let (i, foot, _) = best?;
    let lp = s.transform.inverse() * foot;
    if !lp.is_finite() {
        return None;
    }
    let mut out = pts.clone();
    out.insert(i + 1, lp);
    Some(out)
}

/// The control points of the B-spline `start` with the points `indices`
/// moved together, so that the point `grab` lands on `p` (page space):
/// several chosen control points dragged as one.
pub fn spline_moved_many(
    start: &Shape,
    indices: &[usize],
    grab: usize,
    p: Point,
) -> Option<Vec<Point>> {
    let mut pts = start.spline.clone()?;
    let lp = start.transform.inverse() * p;
    if !lp.is_finite() {
        return None;
    }
    let d = lp - *pts.get(grab)?;
    for &i in indices {
        if let Some(q) = pts.get_mut(i) {
            *q += d;
        }
    }
    Some(pts)
}

/// The control points of the B-spline `s` without the points `indices`;
/// `None` when fewer than two would remain.
pub fn spline_without_many(s: &Shape, indices: &[usize]) -> Option<Vec<Point>> {
    let pts = s.spline.as_ref()?;
    let out: Vec<Point> = pts
        .iter()
        .enumerate()
        .filter(|(i, _)| !indices.contains(i))
        .map(|(_, p)| *p)
        .collect();
    (out.len() >= 2).then_some(out)
}

/// The fixed flags for the B-spline `s` given the control points
/// `points`, made from its own by adding or removing points (#1758):
/// each point kept keeps its flag, a new one floats. `None` (keep the
/// flags) when the number of points stays.
pub fn spline_fixed_for(s: &Shape, points: &[Point]) -> Option<Vec<bool>> {
    let old = s.spline.as_ref()?;
    if old.len() == points.len() {
        return None;
    }
    let flag = |j: usize| s.spline_fixed.get(j).copied().unwrap_or(false);
    let mut out = Vec::with_capacity(points.len());
    let mut j = 0;
    for p in points {
        // Points removed from the old list are skipped; a point not in
        // it is new.
        let next = (j..old.len()).find(|&k| old[k] == *p);
        match next {
            Some(k) if old.len() > points.len() || k == j => {
                out.push(flag(k));
                j = k + 1;
            }
            _ => out.push(false),
        }
    }
    Some(out)
}

/// The control points of the B-spline `s` without the point `index`;
/// `None` when two would not remain.
pub fn spline_without(s: &Shape, index: usize) -> Option<Vec<Point>> {
    let pts = s.spline.as_ref()?;
    if pts.len() <= 2 || index >= pts.len() {
        return None;
    }
    let mut out = pts.clone();
    out.remove(index);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::{geometry::Affine, CornerKind, Corners, ShapeId};

    fn rect(corners: Corners) -> Shape {
        Shape::new(
            ShapeId(1),
            ShapeKind::rect_with_corners(Rect::new(0.0, 0.0, 40.0, 20.0), corners),
        )
    }

    /// An edge handle also takes a press on its arc just outside the
    /// edge, which points outward on every side, turned objects too
    /// (#2978).
    #[test]
    fn an_edge_handle_takes_a_press_outside_its_edge() {
        let s = rect(Corners::default());
        let tol = 0.5;
        let out = tol * EDGE_HANDLE_OUT;
        for (edge, p) in [
            (Corners::EDGE_TOP, Point::new(20.0, 20.0 + out)),
            (Corners::EDGE_BOTTOM, Point::new(20.0, -out)),
            (Corners::EDGE_RIGHT, Point::new(40.0 + out, 10.0)),
            (Corners::EDGE_LEFT, Point::new(-out, 10.0)),
        ] {
            assert_eq!(node_at(&s, p, tol), Some(KindNode::Edge { edge }), "{edge}");
        }
        // Inside the rectangle, as far from the edge, is not the handle.
        assert_eq!(node_at(&s, Point::new(20.0, 20.0 - 2.5 * out), tol), None);
        // Turned a quarter: the top edge's arc points left.
        let mut turned = s.clone();
        turned.transform = Affine::rotate(std::f64::consts::FRAC_PI_2);
        let d = edge_out(&turned, Corners::EDGE_TOP).expect("out");
        assert!((d.x + 1.0).abs() < 1e-9 && d.y.abs() < 1e-9, "{d:?}");
    }

    /// The handle in the middle of an edge bows every edge by the same
    /// amount; with Ctrl only the edge dragged (#2188). The handle sits
    /// on the bowed edge, and a drag back inside straightens it.
    #[test]
    fn an_edge_handle_bows_the_edges() {
        let s = rect(Corners::default());
        let top = KindNode::Edge {
            edge: Corners::EDGE_TOP,
        };
        assert!(handles(&s).contains(&(top, Point::new(20.0, 20.0))));
        assert_eq!(node_at(&s, Point::new(20.0, 20.2), 0.5), Some(top));
        // Top edge 40 long: a quarter circle lifts its middle by
        // (sqrt 2 - 1) * 20.
        let full = (std::f64::consts::SQRT_2 - 1.0) * 20.0;
        let mut turn = 0.0;
        let p = Point::new(20.0, 20.0 + full / 2.0);
        let kind = drag(&s, top, p, false, [false; 4], &mut turn).unwrap();
        let (_, c) = kind.rect_corners().unwrap();
        assert!(c.bulge.iter().all(|b| (b - 0.5).abs() < 1e-9), "{c:?}");
        let kind = drag(&s, top, p, true, [false; 4], &mut turn).unwrap();
        let (_, c) = kind.rect_corners().unwrap();
        assert!((c.bulge[Corners::EDGE_TOP] - 0.5).abs() < 1e-9);
        assert_eq!(c.bulge[Corners::EDGE_BOTTOM], 0.0);
        let bowed = Shape::new(ShapeId(1), kind);
        let (_, at) = edge_handles(&bowed)[Corners::EDGE_TOP];
        assert!((at.y - p.y).abs() < 1e-9, "{at:?}");
        let kind = drag(
            &bowed,
            top,
            Point::new(20.0, 15.0),
            true,
            [false; 4],
            &mut turn,
        )
        .unwrap();
        let (_, c) = kind.rect_corners().unwrap();
        assert_eq!(c.bulge, [0.0; 4]);
        assert_eq!(label_for(&bowed, Some(top)), "Edge Bulge");
    }

    #[test]
    fn square_corners_have_one_node_rounded_ones_two() {
        let s = rect(Corners::default());
        assert_eq!(nodes(&s).len(), 4);
        let mut c = Corners::uniform(0.0, CornerKind::Round);
        c.radii[Corners::TOP_LEFT] = 5.0;
        let s = rect(c);
        let n = nodes(&s);
        assert_eq!(n.len(), 5);
        assert!(n.contains(&(
            KindNode::Corner {
                corner: Corners::TOP_LEFT,
                vertical: true
            },
            Point::new(0.0, 15.0)
        )));
        assert!(n.contains(&(
            KindNode::Corner {
                corner: Corners::TOP_LEFT,
                vertical: false
            },
            Point::new(5.0, 20.0)
        )));
    }

    /// A corner rounded as far as its neighbours leave it room ends on
    /// their nodes: those are left out rather than stacked under the ends
    /// (#1851). A square with its top right corner at the most shows 3
    /// nodes, not 5; the ends of the arc stay, so the rounding can be
    /// dragged back. Two rounded corners meeting in the middle of a side
    /// share one node there.
    #[test]
    fn a_corner_rounded_to_the_most_leaves_no_stacked_nodes() {
        let distinct = |n: &[(KindNode, Point)]| {
            for (i, (_, a)) in n.iter().enumerate() {
                for (_, b) in &n[i + 1..] {
                    assert!((*a - *b).hypot() > 1e-6, "stacked at {a:?}: {n:?}");
                }
            }
        };
        let square = |c: Corners| {
            Shape::new(
                ShapeId(1),
                ShapeKind::rect_with_corners(Rect::new(0.0, 0.0, 20.0, 20.0), c),
            )
        };
        // Through the property bar: the corner set to the room it has.
        let mut c = Corners::uniform(0.0, CornerKind::Round);
        let room = c.room(
            Corners::TOP_RIGHT,
            Rect::new(0.0, 0.0, 20.0, 20.0),
            (1.0, 1.0),
        );
        assert!((room - 20.0).abs() < 1e-9);
        c.radii[Corners::TOP_RIGHT] = room;
        let s = square(c);
        let n = nodes(&s);
        assert_eq!(n.len(), 3, "{n:?}");
        distinct(&n);
        let at = |p: Point| node_at(&s, p, 0.5).expect("a node");
        // The ends of the arc on the bottom right and top left corners.
        assert_eq!(
            at(Point::new(20.0, 0.0)),
            KindNode::Corner {
                corner: Corners::TOP_RIGHT,
                vertical: true
            }
        );
        assert_eq!(
            at(Point::new(0.0, 20.0)),
            KindNode::Corner {
                corner: Corners::TOP_RIGHT,
                vertical: false
            }
        );
        assert_eq!(
            at(Point::new(0.0, 0.0)),
            KindNode::Corner {
                corner: Corners::BOTTOM_LEFT,
                vertical: true
            }
        );
        // The curve it converts to has those 3 nodes too.
        let path = s.local_path();
        assert_eq!(tracedraw_core::nodes::nodes(&path).len(), 3, "{path:?}");
        // By dragging, with Ctrl, past the far corner: the same.
        let mut turn = 0.0;
        let node = KindNode::Corner {
            corner: Corners::TOP_RIGHT,
            vertical: true,
        };
        let plain = square(Corners::uniform(0.0, CornerKind::Round));
        let mut dragged = plain.clone();
        dragged.kind = drag(
            &plain,
            node,
            Point::new(20.0, -30.0),
            true,
            [false; 4],
            &mut turn,
        )
        .expect("rounds");
        assert!((page_radius(&dragged, Corners::TOP_RIGHT) - 20.0).abs() < 1e-9);
        let n = nodes(&dragged);
        assert_eq!(n.len(), 3, "{n:?}");
        distinct(&n);
        // A wider rectangle: one side taken whole, 4 nodes.
        let mut c = Corners::uniform(0.0, CornerKind::Round);
        c.radii[Corners::TOP_RIGHT] = 20.0;
        let n = nodes(&rect(c));
        assert_eq!(n.len(), 4, "{n:?}");
        distinct(&n);
        // Two corners meeting in the middle of the top: 3 nodes.
        c.radii[Corners::TOP_LEFT] = 20.0;
        let n = nodes(&rect(c));
        assert_eq!(n.len(), 3, "{n:?}");
        distinct(&n);
        // Short of the most, every corner keeps its nodes.
        let mut c = Corners::uniform(0.0, CornerKind::Round);
        c.radii[Corners::TOP_RIGHT] = 19.0;
        assert_eq!(nodes(&square(c)).len(), 5);
    }

    #[test]
    fn dragging_a_corner_rounds_all_corners_or_one() {
        let s = rect(Corners::default());
        let node = node_at(&s, Point::new(40.3, 19.8), 1.0).expect("top right node");
        assert_eq!(
            node,
            KindNode::Corner {
                corner: Corners::TOP_RIGHT,
                vertical: true
            }
        );
        let mut turn = 0.0;
        // Along the top edge towards the middle: 6 mm.
        let k = drag(
            &s,
            node,
            Point::new(34.0, 20.0),
            false,
            [false; 4],
            &mut turn,
        )
        .unwrap();
        let mut moved = s.clone();
        moved.kind = k;
        for i in 0..4 {
            assert!((page_radius(&moved, i) - 6.0).abs() < 1e-9);
        }
        // Ctrl: that corner only; others keep theirs.
        let k = drag(
            &s,
            node,
            Point::new(40.0, 13.0),
            true,
            [false; 4],
            &mut turn,
        )
        .unwrap();
        moved.kind = k;
        assert!((page_radius(&moved, Corners::TOP_RIGHT) - 7.0).abs() < 1e-9);
        assert_eq!(page_radius(&moved, Corners::BOTTOM_LEFT), 0.0);
        // Never past half the shorter side, never below zero.
        let k = drag(
            &s,
            node,
            Point::new(0.0, 20.0),
            false,
            [false; 4],
            &mut turn,
        )
        .unwrap();
        moved.kind = k;
        assert!((page_radius(&moved, 0) - 10.0).abs() < 1e-9);
        let k = drag(
            &s,
            node,
            Point::new(60.0, 30.0),
            false,
            [false; 4],
            &mut turn,
        )
        .unwrap();
        moved.kind = k;
        assert_eq!(page_radius(&moved, 0), 0.0);
    }

    /// With Ctrl one corner goes past half the shorter side as far as its
    /// neighbours leave it room; the others keep their size (#1757).
    #[test]
    fn one_corner_dragged_takes_what_its_neighbours_leave() {
        let mut c = Corners::uniform(0.0, CornerKind::Round);
        c.radii[Corners::TOP_RIGHT] = 5.0;
        c.radii[Corners::TOP_LEFT] = 4.0;
        let s = rect(c);
        let node = KindNode::Corner {
            corner: Corners::TOP_RIGHT,
            vertical: true,
        };
        let mut turn = 0.0;
        let dragged = |c: &Shape, y: f64, turn: &mut f64| {
            let mut moved = c.clone();
            moved.kind = drag(c, node, Point::new(40.0, y), true, [false; 4], turn).unwrap();
            moved
        };
        // Down the right side to 16 mm from the top: more than half the
        // 20 mm side.
        let moved = dragged(&s, 4.0, &mut turn);
        assert!((page_radius(&moved, Corners::TOP_RIGHT) - 16.0).abs() < 1e-9);
        assert_eq!(page_radius(&moved, Corners::TOP_LEFT), 4.0);
        // Past the bottom: the whole side, and no further.
        let moved = dragged(&s, -10.0, &mut turn);
        assert!((page_radius(&moved, Corners::TOP_RIGHT) - 20.0).abs() < 1e-9);
        assert_eq!(page_radius(&moved, Corners::TOP_LEFT), 4.0);
        // A bottom right corner of 6 leaves it 14.
        let mut c2 = c;
        c2.radii[Corners::BOTTOM_RIGHT] = 6.0;
        let moved = dragged(&rect(c2), -10.0, &mut turn);
        assert!((page_radius(&moved, Corners::TOP_RIGHT) - 14.0).abs() < 1e-9);
        assert_eq!(page_radius(&moved, Corners::BOTTOM_RIGHT), 6.0);
    }

    #[test]
    fn rounded_corners_grow_by_the_same_amount() {
        let mut c = Corners::uniform(2.0, CornerKind::Scallop);
        c.radii[Corners::BOTTOM_RIGHT] = 4.0;
        let s = rect(c);
        let node = KindNode::Corner {
            corner: Corners::TOP_LEFT,
            vertical: false,
        };
        let mut turn = 0.0;
        // The top left end on the top edge moves from x = 2 to x = 5.
        let k = drag(
            &s,
            node,
            Point::new(5.0, 21.0),
            false,
            [false; 4],
            &mut turn,
        )
        .unwrap();
        let (_, got) = k.rect_corners().unwrap();
        assert_eq!(got.kind, CornerKind::Scallop);
        assert_eq!(got.radii, [5.0, 5.0, 5.0, 7.0]);
    }

    #[test]
    fn corners_drag_in_page_units_on_scaled_rectangles() {
        let mut s = rect(Corners::default());
        s.transform = Affine::scale(2.0);
        let node = KindNode::Corner {
            corner: Corners::BOTTOM_LEFT,
            vertical: true,
        };
        let mut turn = 0.0;
        // 8 mm up the left edge on the page.
        let k = drag(&s, node, Point::new(0.0, 8.0), false, [false; 4], &mut turn).unwrap();
        s.kind = k;
        assert!((page_radius(&s, Corners::BOTTOM_LEFT) - 8.0).abs() < 1e-9);
        assert!(
            matches!(s.kind, ShapeKind::Rect { radius, corners: None, .. } if (radius - 4.0).abs() < 1e-9)
        );
    }

    #[test]
    fn the_ellipse_node_opens_a_pie_inside_and_an_arc_outside() {
        let s = Shape::new(
            ShapeId(1),
            ShapeKind::Ellipse {
                rect: Rect::new(-10.0, -10.0, 10.0, 10.0),
                arc: None,
            },
        );
        let n = nodes(&s);
        assert_eq!(n.len(), 1);
        assert_eq!(n[0].0, KindNode::EllipseStart);
        assert!((n[0].1 - Point::new(0.0, 10.0)).hypot() < 1e-9);
        // Clockwise to 0 degrees, inside: a pie from 90 round to 0.
        let mut turn = 0.0;
        for deg in [80.0f64, 45.0, 0.0] {
            let p = Point::new(5.0 * deg.to_radians().cos(), 5.0 * deg.to_radians().sin());
            let k = drag(&s, KindNode::EllipseStart, p, false, [false; 4], &mut turn).unwrap();
            if deg == 0.0 {
                assert_eq!(
                    k,
                    ShapeKind::Ellipse {
                        rect: Rect::new(-10.0, -10.0, 10.0, 10.0),
                        arc: Some(EllipseArc {
                            start_deg: 90.0,
                            end_deg: 0.0,
                            pie: true,
                            inner: 0.0,
                        })
                    }
                );
            }
        }
        // Counter-clockwise past the left, outside: an arc from 200 to 90.
        let mut turn = 0.0;
        for deg in [120.0f64, 160.0, 200.0] {
            let p = Point::new(15.0 * deg.to_radians().cos(), 15.0 * deg.to_radians().sin());
            let k = drag(&s, KindNode::EllipseStart, p, false, [false; 4], &mut turn).unwrap();
            if deg == 200.0 {
                let ShapeKind::Ellipse { arc: Some(a), .. } = k else {
                    panic!("{k:?}");
                };
                assert!(!a.pie);
                assert!(
                    (a.start_deg - 200.0).abs() < 1e-9 && a.end_deg == 90.0,
                    "{a:?}"
                );
            }
        }
        // An arc's end node moves its end.
        let mut arc = s.clone();
        arc.kind = ShapeKind::Ellipse {
            rect: Rect::new(-10.0, -10.0, 10.0, 10.0),
            arc: Some(EllipseArc {
                start_deg: 0.0,
                end_deg: 270.0,
                pie: true,
                inner: 0.4,
            }),
        };
        assert_eq!(nodes(&arc).len(), 2);
        let k = drag(
            &arc,
            KindNode::EllipseEnd,
            Point::new(0.0, 3.0),
            false,
            [false; 4],
            &mut turn,
        )
        .unwrap();
        assert!(
            matches!(k, ShapeKind::Ellipse { arc: Some(a), .. } if (a.end_deg - 90.0).abs() < 1e-9 && a.pie)
        );
        // A ring keeps its thickness.
        assert!(
            matches!(k, ShapeKind::Ellipse { arc: Some(a), .. } if a.inner == 0.4),
            "{k:?}"
        );
    }

    /// A live test of 0.41: an ellipse whose node was dragged outward with
    /// the Shape tool became an arc that kept its fill. An arc is an open
    /// curve: with Fill open curves off it draws no fill and is picked on
    /// its outline only; a pie keeps its fill.
    #[test]
    fn an_ellipse_made_an_arc_draws_no_fill_unless_open_curves_are_filled() {
        use tracedraw_core::{Color, Command, Fill};
        let mut app = crate::app::App::headless();
        app.settings.treat_all_filled = false;
        let id = app
            .new_shape(ShapeKind::Ellipse {
                rect: Rect::new(80.0, 80.0, 120.0, 120.0),
                arc: None,
            })
            .expect("ellipse");
        app.select(vec![id]);
        app.apply_fill(Fill::Solid(Color::rgb8(255, 0, 0)));
        assert!(!app.doc().metadata.fill_open_curves);
        let centre = Point::new(100.0, 100.0);
        assert_eq!(app.hit_test(centre), Some(id));
        // The node dragged outward, counter-clockwise round to the left.
        let s = app.doc().find_shape(id).cloned().expect("shape");
        let mut turn = 0.0;
        let mut kind = None;
        for deg in [120.0f64, 160.0, 200.0] {
            let p =
                centre + Vec2::new(30.0 * deg.to_radians().cos(), 30.0 * deg.to_radians().sin());
            kind = drag(&s, KindNode::EllipseStart, p, false, [false; 4], &mut turn);
        }
        let kind = kind.expect("an arc");
        assert!(kind.is_open_curve(), "{kind:?}");
        app.run(Command::SetShapeKind { shape: id, kind });
        let red_at = |app: &crate::app::App, p: Point| {
            let pm = tracedraw_render::render_page_image(app.doc(), app.page, 25.4).expect("page");
            let h = pm.height() as f64;
            let px = pm
                .pixel(p.x.round() as u32, (h - p.y).round() as u32)
                .expect("pixel")
                .demultiply();
            px.alpha() > 0 && px.red() > 200 && px.green() < 60
        };
        // Neither drawn filled nor picked inside.
        assert!(!red_at(&app, centre));
        assert_eq!(app.hit_test(centre), None);
        // A document that fills open curves fills the arc.
        let fill_open = |app: &mut crate::app::App, on: bool| {
            let mut metadata = app.doc().metadata.clone();
            metadata.fill_open_curves = on;
            app.run(Command::SetMetadata { metadata });
        };
        fill_open(&mut app, true);
        assert!(red_at(&app, centre));
        assert_eq!(app.hit_test(centre), Some(id));
        fill_open(&mut app, false);
        // A pie is closed: filled.
        let ShapeKind::Ellipse {
            rect,
            arc: Some(mut a),
        } = app.doc().find_shape(id).expect("shape").kind.clone()
        else {
            panic!("an arc");
        };
        a.pie = true;
        app.run(Command::SetShapeKind {
            shape: id,
            kind: ShapeKind::Ellipse { rect, arc: Some(a) },
        });
        assert!(red_at(&app, centre + Vec2::new(5.0, -8.0)));
        assert_eq!(app.hit_test(centre + Vec2::new(5.0, -8.0)), Some(id));
    }

    #[test]
    fn polygon_nodes_move_together() {
        let s = Shape::new(
            ShapeId(1),
            ShapeKind::Polygon {
                rect: Rect::new(-10.0, -10.0, 10.0, 10.0),
                points: 5,
                sharpness: 0.0,
                complex: None,
                twist: 0.0,
                bend: 0.0,
            },
        );
        let n = nodes(&s);
        assert_eq!(n.len(), 10);
        assert_eq!(
            n[0].0,
            KindNode::Polygon {
                outer: true,
                index: 0
            }
        );
        assert!((n[0].1 - Point::new(0.0, 10.0)).hypot() < 1e-9);
        let mut turn = 0.0;
        // A point between two vertices pulled halfway in: a star.
        let between = KindNode::Polygon {
            outer: false,
            index: 2,
        };
        let k = drag(
            &s,
            between,
            Point::new(0.0, -5.0),
            false,
            [false; 4],
            &mut turn,
        )
        .unwrap();
        assert!(
            matches!(k, ShapeKind::Polygon { points: 5, sharpness, .. } if (sharpness - 0.5).abs() < 1e-9)
        );
        // A vertex pulled out: the vertices move, the points between stay.
        let top = KindNode::Polygon {
            outer: true,
            index: 0,
        };
        let k = drag(&s, top, Point::new(0.0, 20.0), false, [false; 4], &mut turn).unwrap();
        let ShapeKind::Polygon {
            rect, sharpness, ..
        } = k
        else {
            panic!("{k:?}");
        };
        assert!((rect.width() - 40.0).abs() < 1e-9);
        let inner = (std::f64::consts::PI / 5.0).cos() * 10.0;
        assert!(((1.0 - sharpness) * 20.0 - inner).abs() < 1e-9);
    }

    #[test]
    fn points_between_the_vertices_twist_the_star() {
        let s = Shape::new(
            ShapeId(1),
            ShapeKind::Polygon {
                rect: Rect::new(-10.0, -10.0, 10.0, 10.0),
                points: 5,
                sharpness: 0.5,
                complex: None,
                twist: 0.0,
                bend: 0.0,
            },
        );
        let mut turn = 0.0;
        let between = KindNode::Polygon {
            outer: false,
            index: 0,
        };
        // The node between the first two vertices sits 36 degrees right of
        // the top; pulled to 20 degrees right of the top, half way out.
        let untwisted = std::f64::consts::FRAC_PI_2 - std::f64::consts::PI / 5.0;
        let at = std::f64::consts::FRAC_PI_2 - 20f64.to_radians();
        let p = Point::new(5.0 * at.cos(), 5.0 * at.sin());
        let k = drag(&s, between, p, false, [false; 4], &mut turn).expect("dragged");
        let ShapeKind::Polygon {
            sharpness, twist, ..
        } = k
        else {
            panic!("{k:?}");
        };
        assert!((sharpness - 0.5).abs() < 1e-9);
        assert!((twist - (at - untwisted)).abs() < 1e-9, "{twist}");
        // The nodes show where the points are now.
        let twisted = Shape {
            kind: k.clone(),
            ..s.clone()
        };
        let shown = nodes(&twisted)
            .into_iter()
            .find(|(n, _)| *n == between)
            .map(|(_, q)| q)
            .expect("node");
        assert!((shown - p).hypot() < 1e-9);
        // Ctrl keeps the turn; straight in or out stays untwisted.
        let k = drag(
            &twisted,
            between,
            Point::new(0.0, 3.0),
            true,
            [false; 4],
            &mut turn,
        )
        .expect("ctrl");
        assert!(
            matches!(k, ShapeKind::Polygon { twist, .. } if (twist - (at - untwisted)).abs() < 1e-9)
        );
        let radial = Point::new(4.0 * untwisted.cos(), 4.0 * untwisted.sin());
        let k = drag(&s, between, radial, false, [false; 4], &mut turn).expect("radial");
        assert!(matches!(k, ShapeKind::Polygon { twist, .. } if twist == 0.0));
        // A vertex pulled out keeps the twist.
        let top = KindNode::Polygon {
            outer: true,
            index: 0,
        };
        let k = drag(
            &twisted,
            top,
            Point::new(0.0, 15.0),
            false,
            [false; 4],
            &mut turn,
        )
        .expect("vertex");
        assert!(
            matches!(k, ShapeKind::Polygon { twist, .. } if (twist - (at - untwisted)).abs() < 1e-9)
        );
    }

    /// #1331: an inner node dragged through the centre comes out on the
    /// other side: an inverted star (negative sharpness), not a star
    /// turned half a turn, and not stopped at the centre.
    #[test]
    fn inner_nodes_cross_the_centre_into_an_inverted_star() {
        let s = Shape::new(
            ShapeId(1),
            ShapeKind::Polygon {
                rect: Rect::new(-10.0, -10.0, 10.0, 10.0),
                points: 5,
                sharpness: 0.5,
                complex: None,
                twist: 0.0,
                bend: 0.0,
            },
        );
        let between = KindNode::Polygon {
            outer: false,
            index: 0,
        };
        let untwisted = std::f64::consts::FRAC_PI_2 - std::f64::consts::PI / 5.0;
        // Through the centre to 3 mm on the other side, with and without
        // Ctrl.
        let p = Point::new(-3.0 * untwisted.cos(), -3.0 * untwisted.sin());
        for ctrl in [false, true] {
            let mut turn = 0.0;
            let k = drag(&s, between, p, ctrl, [false; 4], &mut turn).expect("dragged");
            let ShapeKind::Polygon {
                sharpness, twist, ..
            } = k
            else {
                panic!("{k:?}");
            };
            assert!((sharpness + 0.7).abs() < 1e-9, "ctrl {ctrl}: {sharpness}");
            assert_eq!(twist, 0.0, "ctrl {ctrl}");
            let inverted = Shape {
                kind: k.clone(),
                ..s.clone()
            };
            // Every inner node sits on the far side of the centre, the
            // dragged one under the pointer; the outer ones stay put.
            for (node, q) in nodes(&inverted) {
                let KindNode::Polygon { outer, index } = node else {
                    panic!("{node:?}");
                };
                let a = vertex_angle(5, index);
                let want = if outer {
                    Point::new(10.0 * a.cos(), 10.0 * a.sin())
                } else {
                    let b = a - std::f64::consts::PI / 5.0;
                    Point::new(-3.0 * b.cos(), -3.0 * b.sin())
                };
                assert!((q - want).hypot() < 1e-9, "{node:?}: {q:?} {want:?}");
            }
            assert!((nodes(&inverted)[1].1 - p).hypot() < 1e-9);
            // The outline draws the same points.
            let path = inverted.page_path();
            let drawn: Vec<Point> = path
                .elements()
                .iter()
                .filter_map(|e| e.end_point())
                .collect();
            for (_, q) in nodes(&inverted) {
                assert!(drawn.iter().any(|d| (*d - q).hypot() < 1e-9), "{q:?}");
            }
            // Dragged back through the centre: a plain star again.
            let back = Point::new(4.0 * untwisted.cos(), 4.0 * untwisted.sin());
            let k = drag(&inverted, between, back, ctrl, [false; 4], &mut turn).expect("back");
            assert!(
                matches!(k, ShapeKind::Polygon { sharpness, twist, .. } if (sharpness - 0.6).abs() < 1e-9 && twist == 0.0),
                "{k:?}"
            );
        }
        // A vertex pulled out keeps the inverted inner points where they are.
        let inverted = Shape {
            kind: ShapeKind::Polygon {
                rect: Rect::new(-10.0, -10.0, 10.0, 10.0),
                points: 5,
                sharpness: -0.7,
                complex: None,
                twist: 0.0,
                bend: 0.0,
            },
            ..s.clone()
        };
        let top = KindNode::Polygon {
            outer: true,
            index: 0,
        };
        let mut turn = 0.0;
        let k = drag(
            &inverted,
            top,
            Point::new(0.0, 20.0),
            false,
            [false; 4],
            &mut turn,
        )
        .unwrap();
        assert!(
            matches!(k, ShapeKind::Polygon { sharpness, .. } if (sharpness + 0.85).abs() < 1e-9),
            "{k:?}"
        );
    }

    #[test]
    fn single_corner_needs_ctrl_and_chosen_corners_go_together() {
        let s = rect(Corners::default());
        let node = KindNode::Corner {
            corner: 1,
            vertical: true,
        };
        assert!(single_corner(node, true));
        assert!(!single_corner(node, false));
        assert!(!single_corner(KindNode::EllipseStart, true));
        // The chosen corners, when the corner dragged is one of them.
        let chosen = [(s.id, 0), (s.id, 1), (ShapeId(999), 2)];
        assert_eq!(
            chosen_corners(&chosen, &s, node),
            [true, true, false, false]
        );
        let other = KindNode::Corner {
            corner: 3,
            vertical: false,
        };
        assert_eq!(chosen_corners(&chosen, &s, other), [false; 4]);
    }

    /// Two chosen corners round together by the same amount and the
    /// others stay square (#671).
    #[test]
    fn chosen_corners_round_together() {
        let s = rect(Corners::default());
        let node = node_at(&s, Point::new(40.3, 19.8), 1.0).expect("top right node");
        let KindNode::Corner { corner, .. } = node else {
            panic!("a corner");
        };
        let mut chosen = [false; 4];
        chosen[corner] = true;
        chosen[Corners::TOP_LEFT] = true;
        let mut turn = 0.0;
        let k = drag(&s, node, Point::new(34.0, 20.0), false, chosen, &mut turn).unwrap();
        let mut moved = s.clone();
        moved.kind = k;
        for i in 0..4 {
            let want = if chosen[i] { 6.0 } else { 0.0 };
            assert!((page_radius(&moved, i) - want).abs() < 1e-9, "{i}");
        }
        // Corners found inside a region.
        let all = corners_where(std::slice::from_ref(&s), |_| true);
        assert_eq!(all.len(), 4);
        let top = corners_where(std::slice::from_ref(&s), |q| q.y > 10.0);
        let mut got: Vec<usize> = top.iter().map(|k| k.1).collect();
        got.sort();
        let mut want = vec![Corners::TOP_LEFT, Corners::TOP_RIGHT];
        want.sort();
        assert_eq!(got, want);
    }
}
