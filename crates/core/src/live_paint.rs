//! Live paint (the Smart Fill tool with Live ticked): the areas the lines
//! of a group close off, filled where the user clicked and kept live.
//! Each fill is a point in the group's own space with its colour; the
//! group draws, under its objects, the area its outlines close around each
//! point as they are now, so moving a line moves the edge of every fill
//! it bounds. A point that ends up outside every closed area (the lines
//! opened up) draws nothing until the lines close round it again. Drawn
//! by the live effect [`crate::live::Effect::LivePaint`].

use crate::document::{Shape, ShapeKind};
use crate::geometry::{Affine, BezPath, Point};
use crate::shaping::{enclosed_visible_area, Enclosed};
use crate::style::{Fill, Stroke};
use crate::Color;

/// The most fills one group keeps.
pub const MAX_FILLS: usize = 500;

/// The outlines of the objects in `children` (in the group's space),
/// inside groups too, each as a wall only (fills hide nothing). With
/// `edges`, each outline's band too, as an opaque object over its middle
/// line, so the areas stop at the band's inner edge (#4298); the bands
/// are kept in `bands`. `group_scale` is the scale of the group's own
/// transform: a band is as wide in the group's space as the outline is
/// drawn on the page once the group is scaled (#5238: scaling a group up
/// widened the bands with it while its outlines kept their width, so a
/// gap opened between the fills and the lines).
fn walls(
    children: &[Shape],
    parent: Affine,
    group_scale: f64,
    edges: bool,
    out: &mut Vec<(BezPath, bool)>,
    bands: &mut Vec<BezPath>,
) {
    for c in children {
        let t = parent * c.transform;
        match &c.kind {
            ShapeKind::Group { children } => walls(children, t, group_scale, edges, out, bands),
            ShapeKind::Bitmap { .. } => {}
            _ => {
                let path = t * c.local_path();
                let band = c
                    .stroke
                    .as_ref()
                    .filter(|st| edges && st.width > crate::style::Stroke::HAIRLINE + 1e-9)
                    .map(|st| {
                        let mut st = st.clone();
                        st.width = if st.scale_with_object {
                            st.width * scale_of(t)
                        } else {
                            st.width / group_scale
                        };
                        crate::shaping::stroke_area(&path, &st)
                    })
                    .filter(|b| !b.elements().is_empty());
                out.push((path, false));
                if let Some(b) = band {
                    out.push((b.clone(), true));
                    bands.push(b);
                }
            }
        }
    }
}

/// The area the walls close round `p`, none when `p` lies on a band.
fn area_in(parts: &[(BezPath, bool)], bands: &[BezPath], p: Point) -> Option<BezPath> {
    if bands.iter().any(|b| kurbo::Shape::winding(b, p) != 0) {
        return None;
    }
    match enclosed_visible_area(parts, p) {
        Enclosed::Area(a) if !a.elements().is_empty() => Some(a),
        _ => None,
    }
}

/// The area a fill kept at `p` paints. As [`area_in`]; but when a line
/// has been moved over the point (a wide outline covers it, or a thin
/// one runs through it), the area nearest beside it, so the fill stays
/// while its lines still close it (#5165: moving a wide line over the
/// point the area was clicked at dropped the fill though the area was
/// still closed). A point in an open area still paints nothing.
fn seed_area(parts: &[(BezPath, bool)], bands: &[BezPath], p: Point) -> Option<BezPath> {
    let on_band = bands.iter().any(|b| kurbo::Shape::winding(b, p) != 0);
    if !on_band {
        match enclosed_visible_area(parts, p) {
            Enclosed::Area(a) if !a.elements().is_empty() => return Some(a),
            Enclosed::OnOutline => {}
            _ => return None,
        }
    }
    const DIRECTIONS: usize = 12;
    let mut r = 0.25;
    while r <= 128.0 {
        for k in 0..DIRECTIONS {
            let a = std::f64::consts::TAU * k as f64 / DIRECTIONS as f64;
            let q = p + kurbo::Vec2::new(a.cos(), a.sin()) * r;
            let Some(area) = area_in(parts, bands, q) else {
                continue;
            };
            // Not the inside of a band itself (a point just on its edge).
            let in_band = point_inside(&area)
                .is_none_or(|c| bands.iter().any(|b| kurbo::Shape::winding(b, c) != 0));
            if !in_band {
                return Some(area);
            }
        }
        r *= 2.0;
    }
    None
}

/// The walls of a group's lines with whether each hides what lies
/// beneath it, and the bands of its outlines.
type Walls = (Vec<(BezPath, bool)>, Vec<BezPath>);

fn walls_of(group: &Shape, edges: bool) -> Option<Walls> {
    let ShapeKind::Group { children } = &group.kind else {
        return None;
    };
    let (mut parts, mut bands) = (Vec::new(), Vec::new());
    let group_scale = scale_of(group.transform);
    walls(children, Affine::IDENTITY, group_scale, edges, &mut parts, &mut bands);
    Some((parts, bands))
}

/// How much `t` scales lengths (the square root of its area scale), as
/// the outlines' widths are scaled when drawn.
fn scale_of(t: Affine) -> f64 {
    let c = t.as_coeffs();
    (c[0] * c[3] - c[1] * c[2]).abs().sqrt().max(1e-6)
}

/// The area the lines of `group` close around `p` (both in the group's
/// own space), if they close one.
pub fn region_at(group: &Shape, p: Point) -> Option<BezPath> {
    region_at_with(group, p, false)
}

/// [`region_at`], with `edges`: the lines count as wide as they are
/// drawn (#4298).
pub fn region_at_with(group: &Shape, p: Point, edges: bool) -> Option<BezPath> {
    let (parts, bands) = walls_of(group, edges)?;
    area_in(&parts, &bands, p)
}

/// The area the fill kept at `p` (group space) paints now, as the effect
/// draws it: also when a line has been moved over `p` (#5165).
pub fn fill_region_with(group: &Shape, p: Point, edges: bool) -> Option<BezPath> {
    let (parts, bands) = walls_of(group, edges)?;
    seed_area(&parts, &bands, p)
}

/// The filled areas the effect draws under `group`'s objects: one for
/// each fill whose point the lines close round, in the fills' order.
pub fn paint_shapes(group: &Shape, fills: &[(f64, f64, Color)]) -> Vec<Shape> {
    paint_shapes_with(group, fills, None, false)
}

/// [`paint_shapes`], each area drawn with `outline`, and with `edges`
/// stopping at the inner edges of the lines (#4298).
pub fn paint_shapes_with(
    group: &Shape,
    fills: &[(f64, f64, Color)],
    outline: Option<&Stroke>,
    edges: bool,
) -> Vec<Shape> {
    let Some((parts, bands)) = walls_of(group, edges) else {
        return Vec::new();
    };
    fills
        .iter()
        .take(MAX_FILLS)
        .filter_map(|&(x, y, color)| {
            let path = seed_area(&parts, &bands, Point::new(x, y))?;
            let mut s = Shape::new(group.id, ShapeKind::Path { path, closed: true });
            s.transform = group.transform;
            s.fill = Fill::Solid(color);
            s.stroke = outline.cloned();
            s.name = Some("Live Paint".into());
            Some(s)
        })
        .collect()
}

/// `fills` with a click at `p` (group space) in `color`: the fill whose
/// area holds `p` takes the colour (or goes, with `None`), otherwise a
/// new fill is added there. Whether anything changed: a click outside
/// every closed area changes nothing.
pub fn paint_at(
    group: &Shape,
    fills: &mut Vec<(f64, f64, Color)>,
    p: Point,
    color: Option<Color>,
) -> bool {
    paint_at_with(group, fills, p, color, false)
}

/// [`paint_at`] with the lines counted as wide as drawn (`edges`).
pub fn paint_at_with(
    group: &Shape,
    fills: &mut Vec<(f64, f64, Color)>,
    p: Point,
    color: Option<Color>,
    edges: bool,
) -> bool {
    let Some((parts, bands)) = walls_of(group, edges) else {
        return false;
    };
    let Some(area) = area_in(&parts, &bands, p) else {
        return false;
    };
    let same = |&(x, y, _): &(f64, f64, Color)| {
        seed_area(&parts, &bands, Point::new(x, y)).is_some_and(|a| a == area)
    };
    let had = fills.len();
    fills.retain(|f| !same(f));
    match color {
        Some(c) if fills.len() < MAX_FILLS => {
            fills.push((p.x, p.y, c));
            true
        }
        _ => fills.len() != had,
    }
}

/// The index in `fills` of the fill whose area holds `p` (group space),
/// as the effect draws it: the last such, drawn on top (#4300).
pub fn fill_at(group: &Shape, fills: &[(f64, f64, Color)], p: Point, edges: bool) -> Option<usize> {
    let (parts, bands) = walls_of(group, edges)?;
    let area = area_in(&parts, &bands, p)?;
    fills
        .iter()
        .take(MAX_FILLS)
        .rposition(|&(x, y, _)| seed_area(&parts, &bands, Point::new(x, y)).is_some_and(|a| a == area))
}

/// A point well inside `area`: of a grid over its bounds, the one
/// inside it farthest from its edges.
pub fn point_inside(area: &BezPath) -> Option<Point> {
    points_inside(area).into_iter().next()
}

/// The points of a grid over `area`'s bounds that lie inside it, the
/// farthest from its edges first.
pub fn points_inside(area: &BezPath) -> Vec<Point> {
    use kurbo::{ParamCurveNearest, Shape as _};
    let b = area.bounding_box();
    if !(b.width() > 0.0 && b.height() > 0.0) {
        return Vec::new();
    }
    const N: usize = 24;
    let segs: Vec<_> = area.segments().collect();
    let mut found: Vec<(f64, Point)> = Vec::new();
    for i in 0..N {
        for j in 0..N {
            let q = Point::new(
                b.x0 + b.width() * (i as f64 + 0.5) / N as f64,
                b.y0 + b.height() * (j as f64 + 0.5) / N as f64,
            );
            if area.winding(q) == 0 {
                continue;
            }
            let d = segs
                .iter()
                .map(|s| s.nearest(q, 1e-6).distance_sq)
                .fold(f64::INFINITY, f64::min);
            if d > 1e-8 {
                found.push((d, q));
            }
        }
    }
    found.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    found.into_iter().map(|(_, q)| q).collect()
}

/// Points of `area` to look for what is left of it once lines moved
/// over it: first one in each piece of it no band covers, the largest
/// pieces first, then the grid of [`points_inside`]. The grid alone
/// looks at the middle of the area first, so when a line jumped over
/// that middle and left only a strip at a side closed, the strip was
/// never looked at and the area kept its old shape (#5165).
pub fn uncovered_points(area: &BezPath, bands: &[BezPath]) -> Vec<Point> {
    use crate::shaping::{filled_area, overlay_with, FillRule, Op};
    use kurbo::Shape as _;
    let b = area.bounding_box();
    let mut rest = area.clone();
    for band in bands {
        if band.bounding_box().intersect(b).area() <= 0.0 {
            continue;
        }
        rest = overlay_with(&rest, band, Op::Trim, FillRule::NonZero);
        if rest.elements().is_empty() {
            break;
        }
    }
    let mut pieces: Vec<(f64, Point)> = crate::effects::subpaths(&rest)
        .into_iter()
        .filter_map(|(piece, _)| {
            let size = filled_area(&piece, FillRule::NonZero);
            // A point of the piece that is in what is left (not in a
            // hole of it).
            points_inside(&piece)
                .into_iter()
                .find(|q| rest.winding(*q) % 2 != 0)
                .map(|q| (size, q))
        })
        .collect();
    pieces.sort_by(|a, b| b.0.total_cmp(&a.0));
    pieces
        .into_iter()
        .map(|(_, q)| q)
        .take(16)
        .chain(points_inside(area))
        .collect()
}

/// After the lines of a group changed from `before` to `after` (a line
/// moved, turned or resized), each fill takes, of the areas the lines now
/// close over what it filled, the one covering most of it: a line moved
/// past the point a fill was clicked at left the point in an open area
/// or under the line, and the fill dropped though its area was still
/// closed (#5165). The fill's point moves into that area. Whether a fill
/// moved.
pub fn reseat_fills(
    before: &Shape,
    after: &Shape,
    fills: &mut [(f64, f64, Color)],
    edges: bool,
) -> bool {
    use crate::shaping::{filled_area, overlay, FillRule, Op};
    let (Some((pb, bb)), Some((pa, ba))) = (walls_of(before, edges), walls_of(after, edges)) else {
        return false;
    };
    let shared = |a: &BezPath, b: &BezPath| filled_area(&overlay(a, b, Op::Intersect), FillRule::NonZero);
    let mut moved = false;
    for f in fills.iter_mut().take(MAX_FILLS) {
        let p = Point::new(f.0, f.1);
        let Some(old) = seed_area(&pb, &bb, p) else {
            continue;
        };
        let here = seed_area(&pa, &ba, p);
        let mut best = here.as_ref().map(|a| (shared(a, &old), None));
        let mut seen: Vec<BezPath> = here.into_iter().collect();
        for q in uncovered_points(&old, &ba) {
            if seen.iter().any(|a| kurbo::Shape::winding(a, q) != 0) {
                continue;
            }
            let Some(area) = area_in(&pa, &ba, q) else {
                continue;
            };
            let s = shared(&area, &old);
            if best.as_ref().is_none_or(|(bs, _)| s > *bs * 1.000_001) {
                best = Some((s, Some(q)));
            }
            seen.push(area);
        }
        if let Some((_, Some(q))) = best {
            (f.0, f.1) = (q.x, q.y);
            moved = true;
        }
    }
    moved
}

/// Fill All Areas with Live on (#5068): every area the lines of `group`
/// close off gets a fill in `color` (an area filled already takes the
/// colour), up to [`MAX_FILLS`]. The number of areas painted.
pub fn paint_all(
    group: &Shape,
    fills: &mut Vec<(f64, f64, Color)>,
    color: Color,
    edges: bool,
) -> usize {
    let Some((parts, bands)) = walls_of(group, edges) else {
        return 0;
    };
    let areas = crate::shaping::all_enclosed_visible_areas(&parts, MAX_FILLS);
    let mut have: Vec<Option<BezPath>> = fills
        .iter()
        .map(|&(x, y, _)| seed_area(&parts, &bands, Point::new(x, y)))
        .collect();
    let mut n = 0;
    for a in &areas {
        let Some(q) = point_inside(a) else { continue };
        let Some(area) = area_in(&parts, &bands, q) else {
            continue;
        };
        let mut i = 0;
        while i < fills.len() {
            if have[i].as_ref() == Some(&area) {
                fills.remove(i);
                have.remove(i);
            } else {
                i += 1;
            }
        }
        if fills.len() >= MAX_FILLS {
            break;
        }
        fills.push((q.x, q.y, color));
        have.push(Some(area));
        n += 1;
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(a: (f64, f64), b: (f64, f64)) -> Shape {
        let mut p = BezPath::new();
        p.move_to(a);
        p.line_to(b);
        Shape::new(
            crate::ShapeId(1),
            ShapeKind::Path {
                path: p,
                closed: false,
            },
        )
    }

    /// A noughts-and-crosses grid of four lines in a square: a click in
    /// a cell fills that cell; the fill follows a line that moves; a
    /// second click in the same cell recolours it, None takes it away,
    /// and a click outside the square changes nothing.
    #[test]
    fn live_paint_fills_follow_the_lines() {
        let grid = |x1: f64| {
            let kids = vec![
                line((0.0, 0.0), (30.0, 0.0)),
                line((30.0, 0.0), (30.0, 30.0)),
                line((30.0, 30.0), (0.0, 30.0)),
                line((0.0, 30.0), (0.0, 0.0)),
                line((x1, -5.0), (x1, 35.0)),
                line((-5.0, 10.0), (35.0, 10.0)),
            ];
            Shape::new(crate::ShapeId(9), ShapeKind::Group { children: kids })
        };
        let g = grid(10.0);
        let red = Color::rgb8(255, 0, 0);
        let mut fills = Vec::new();
        assert!(paint_at(&g, &mut fills, Point::new(5.0, 5.0), Some(red)));
        let shapes = paint_shapes(&g, &fills);
        assert_eq!(shapes.len(), 1);
        let b = kurbo::Shape::bounding_box(&shapes[0].local_path());
        assert!(
            (b.x1 - 10.0).abs() < 1e-6 && (b.y1 - 10.0).abs() < 1e-6,
            "{b:?}"
        );
        // The line moves: the fill's edge goes with it.
        let moved = grid(15.0);
        let b = kurbo::Shape::bounding_box(&paint_shapes(&moved, &fills)[0].local_path());
        assert!((b.x1 - 15.0).abs() < 1e-6, "{b:?}");
        // Recolour, then remove.
        let blue = Color::rgb8(0, 0, 255);
        assert!(paint_at(&g, &mut fills, Point::new(2.0, 8.0), Some(blue)));
        assert_eq!(fills.len(), 1);
        assert_eq!(fills[0].2, blue);
        assert!(paint_at(&g, &mut fills, Point::new(3.0, 3.0), None));
        assert!(fills.is_empty());
        assert!(!paint_at(&g, &mut fills, Point::new(50.0, 50.0), Some(red)));
        assert!(paint_shapes(&line((0.0, 0.0), (1.0, 1.0)), &[(0.0, 0.0, red)]).is_empty());
    }

    /// #4298: with the lines counted as wide as drawn, a thicker line
    /// makes the area it bounds smaller; the outline asked for is drawn
    /// round each area; and the fill under a point is found.
    #[test]
    fn live_paint_follows_line_widths_and_keeps_its_outline() {
        let square = |w: f64| {
            let mut kids = vec![
                line((0.0, 0.0), (30.0, 0.0)),
                line((30.0, 0.0), (30.0, 30.0)),
                line((30.0, 30.0), (0.0, 30.0)),
                line((0.0, 30.0), (0.0, 0.0)),
            ];
            for k in &mut kids {
                k.stroke = Some(Stroke::new(Color::BLACK, w));
            }
            Shape::new(crate::ShapeId(9), ShapeKind::Group { children: kids })
        };
        let red = Color::rgb8(255, 0, 0);
        let fills = vec![(15.0, 15.0, red)];
        let width = |g: &Shape, edges: bool| {
            let s = paint_shapes_with(g, &fills, None, edges);
            kurbo::Shape::bounding_box(&s[0].local_path()).width()
        };
        assert!((width(&square(1.0), false) - 30.0).abs() < 1e-6);
        assert!((width(&square(1.0), true) - 29.0).abs() < 0.05);
        assert!((width(&square(4.0), true) - 26.0).abs() < 0.05);
        let pen = Stroke::new(Color::rgb8(0, 0, 255), 0.5);
        let s = paint_shapes_with(&square(1.0), &fills, Some(&pen), true);
        assert_eq!(s[0].stroke.as_ref().map(|st| st.width), Some(0.5));
        assert_eq!(fill_at(&square(1.0), &fills, Point::new(3.0, 3.0), true), Some(0));
        assert_eq!(fill_at(&square(1.0), &fills, Point::new(40.0, 3.0), true), None);
        // A point the widened line now covers draws nothing.
        assert!(region_at_with(&square(4.0), Point::new(1.0, 15.0), true).is_none());
    }

    /// #5238: a group scaled up keeps its outlines as wide on the page
    /// (unless they scale with the object), so the bands in its own
    /// space get narrower and the fills still meet the lines.
    #[test]
    fn a_scaled_group_keeps_the_fills_against_its_lines() {
        let square = |w: f64, scales: bool, k: f64| {
            let mut kids = vec![
                line((0.0, 0.0), (30.0, 0.0)),
                line((30.0, 0.0), (30.0, 30.0)),
                line((30.0, 30.0), (0.0, 30.0)),
                line((0.0, 30.0), (0.0, 0.0)),
            ];
            for c in &mut kids {
                let mut st = Stroke::new(Color::BLACK, w);
                st.scale_with_object = scales;
                c.stroke = Some(st);
            }
            let mut g = Shape::new(crate::ShapeId(9), ShapeKind::Group { children: kids });
            g.transform = Affine::scale(k);
            g
        };
        let fills = vec![(15.0, 15.0, Color::rgb8(255, 0, 0))];
        let width = |g: &Shape| {
            let s = paint_shapes_with(g, &fills, None, true);
            kurbo::Shape::bounding_box(&s[0].local_path()).width()
        };
        // 4 wide on the page is 2 in the space of a group scaled by 2.
        assert!((width(&square(4.0, false, 2.0)) - 28.0).abs() < 0.05);
        // An outline that scales with the object stays 4 in its space.
        assert!((width(&square(4.0, true, 2.0)) - 26.0).abs() < 0.05);
        assert!((width(&square(4.0, false, 1.0)) - 26.0).abs() < 0.05);
    }

    /// #5165: a wide line moved over the point a fill was clicked at
    /// keeps the fill: the area beside the line, still closed, is painted.
    /// Lines opened up still paint nothing.
    #[test]
    fn a_wide_line_moved_over_the_fill_point_keeps_the_fill() {
        let square = |left: f64, top_from: f64| {
            let mut wide = line((left, -5.0), (left, 35.0));
            wide.stroke = Some(Stroke::new(Color::BLACK, 8.0));
            let kids = vec![
                line((top_from, 0.0), (40.0, 0.0)),
                line((40.0, 0.0), (40.0, 30.0)),
                line((40.0, 30.0), (top_from, 30.0)),
                wide,
            ];
            Shape::new(crate::ShapeId(9), ShapeKind::Group { children: kids })
        };
        let red = Color::rgb8(255, 0, 0);
        let fills = vec![(8.0, 15.0, red)];
        let drawn = paint_shapes_with(&square(0.0, -10.0), &fills, None, true);
        let b = kurbo::Shape::bounding_box(&drawn[0].local_path());
        assert!((b.x0 - 4.0).abs() < 0.05, "{b:?}");
        // The wide line now covers the point: the area right of it.
        let moved = square(8.0, -10.0);
        let drawn = paint_shapes_with(&moved, &fills, None, true);
        assert_eq!(drawn.len(), 1, "the fill stays");
        let b = kurbo::Shape::bounding_box(&drawn[0].local_path());
        assert!((b.x0 - 12.0).abs() < 0.05 && (b.x1 - 40.0).abs() < 0.05, "{b:?}");
        assert_eq!(fill_at(&moved, &fills, Point::new(30.0, 15.0), true), Some(0));
        // A click on the line still fills nothing.
        assert!(region_at_with(&moved, Point::new(8.0, 15.0), true).is_none());
        // The top and bottom lines stop short of the wide line: open.
        assert!(paint_shapes_with(&square(8.0, 20.0), &fills, None, true).is_empty());
    }

    /// #5165: a wide line moved past the point of a fill: the fill's
    /// point moves into what is left of its area, so it keeps filling.
    #[test]
    fn a_line_moved_past_the_fill_point_reseats_the_fill() {
        let square = |left: f64| {
            let mut wide = line((left, -5.0), (left, 35.0));
            wide.stroke = Some(Stroke::new(Color::BLACK, 4.0));
            let kids = vec![
                line((-10.0, 0.0), (40.0, 0.0)),
                line((40.0, 0.0), (40.0, 30.0)),
                line((40.0, 30.0), (-10.0, 30.0)),
                wide,
            ];
            Shape::new(crate::ShapeId(9), ShapeKind::Group { children: kids })
        };
        let red = Color::rgb8(255, 0, 0);
        let mut fills = vec![(5.0, 15.0, red)];
        let (before, after) = (square(0.0), square(20.0));
        // Without moving the point, the area left of the line is open.
        assert!(paint_shapes_with(&after, &fills, None, true).is_empty());
        assert!(reseat_fills(&before, &after, &mut fills, true));
        let drawn = paint_shapes_with(&after, &fills, None, true);
        assert_eq!(drawn.len(), 1);
        let b = kurbo::Shape::bounding_box(&drawn[0].local_path());
        assert!((b.x0 - 22.0).abs() < 0.05 && (b.x1 - 40.0).abs() < 0.05, "{b:?}");
        // Nothing to move when the point still paints its area.
        let mut kept = vec![(30.0, 15.0, red)];
        assert!(!reseat_fills(&before, &after, &mut kept, true));
        assert_eq!(kept[0].0, 30.0);
    }

    /// #5068: every closed cell of a grid is painted at once, and a
    /// second run recolours them instead of adding fills.
    #[test]
    fn paint_all_fills_every_cell() {
        let kids = vec![
            line((0.0, 0.0), (30.0, 0.0)),
            line((30.0, 0.0), (30.0, 30.0)),
            line((30.0, 30.0), (0.0, 30.0)),
            line((0.0, 30.0), (0.0, 0.0)),
            line((10.0, -5.0), (10.0, 35.0)),
            line((-5.0, 10.0), (35.0, 10.0)),
        ];
        let g = Shape::new(crate::ShapeId(9), ShapeKind::Group { children: kids });
        let red = Color::rgb8(255, 0, 0);
        let mut fills = Vec::new();
        assert_eq!(paint_all(&g, &mut fills, red, false), 4);
        assert_eq!(paint_shapes(&g, &fills).len(), 4);
        let blue = Color::rgb8(0, 0, 255);
        assert_eq!(paint_all(&g, &mut fills, blue, false), 4);
        assert_eq!(fills.len(), 4);
        assert!(fills.iter().all(|f| f.2 == blue));
    }
}
