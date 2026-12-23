//! Drawing the page, objects, selection handles, nodes, rulers and grid with
//! the egui painter. Good enough for alpha; a real renderer comes later.

use crate::app::{App, Drag, Handle};
use crate::theme::Tokens;
use crate::tools::Tool;
use crate::view::View;
use egui::{epaint, Color32, Painter, Pos2, Rect as ERect, Stroke as EStroke};
use kurbo::ParamCurve as _;
use tracedraw_core::{
    document::ShapeKind,
    geometry::{Affine, BezPath, PathEl, Point, Rect},
    Color, Document,
};

pub fn to_color32(c: Color) -> Color32 {
    let [r, g, b] = c.to_rgb8();
    Color32::from_rgb(r, g, b)
}

pub fn flatten(path: &BezPath, view: &View) -> Vec<(Vec<Pos2>, bool)> {
    let mut out: Vec<(Vec<Pos2>, bool)> = Vec::new();
    let mut cur: Vec<Pos2> = Vec::new();
    let mut closed = false;
    let tol = 0.25 / view.zoom.max(0.05) as f64;
    kurbo::flatten(path.elements().iter().copied(), tol, &mut |el| match el {
        PathEl::MoveTo(p) => {
            if !cur.is_empty() {
                out.push((std::mem::take(&mut cur), closed));
            }
            closed = false;
            cur.push(view.to_screen(p));
        }
        PathEl::LineTo(p) => cur.push(view.to_screen(p)),
        PathEl::ClosePath => closed = true,
        _ => {}
    });
    if !cur.is_empty() {
        out.push((cur, closed));
    }
    out
}

/// The box of a segment's control points: the segment lies inside it.
fn seg_hull(seg: &kurbo::PathSeg) -> Rect {
    match *seg {
        kurbo::PathSeg::Line(l) => Rect::from_points(l.p0, l.p1),
        kurbo::PathSeg::Quad(q) => Rect::from_points(q.p0, q.p2)
            .union_pt(q.p1),
        kurbo::PathSeg::Cubic(c) => Rect::from_points(c.p0, c.p3)
            .union_pt(c.p1)
            .union_pt(c.p2),
    }
}

/// Distance from `p` to the rectangle `r` (0 inside it).
fn rect_dist(r: Rect, p: Point) -> f64 {
    let dx = (r.x0 - p.x).max(p.x - r.x1).max(0.0);
    let dy = (r.y0 - p.y).max(p.y - r.y1).max(0.0);
    dx.hypot(dy)
}

/// The pieces of the flattened segment `seg` (at `tol` mm) as pairs of
/// ends. kurbo flattens a path one element at a time, so the pieces are
/// those the whole path flattened gives for this segment.
fn flat_pieces(seg: &kurbo::PathSeg, tol: f64, mut f: impl FnMut(Point, Point)) {
    let mut last = seg.start();
    kurbo::flatten(
        [PathEl::MoveTo(seg.start()), seg.as_path_el()],
        tol,
        &mut |el| {
            if let PathEl::LineTo(q) = el {
                f(last, q);
                last = q;
            }
        },
    );
}

/// The point of a flattened path nearest to `p` and its distance (mm);
/// `None` for a path with no segment.
///
/// Segments whose control box lies farther than the nearest point found
/// so far are passed over without being flattened (#4930); the result is
/// the one the whole path flattened gives (the first nearest piece).
pub fn nearest_on_path(path: &BezPath, p: Point) -> Option<(Point, f64)> {
    nearest_on_path_within(path, p, f64::INFINITY)
}

/// [`nearest_on_path`] limited to `limit` mm: `None` when no part of the
/// path is that near (a part exactly `limit` away counts). Segments
/// whose control box lies beyond the limit, or beyond the nearest point
/// found so far, are passed over (#4931).
pub fn nearest_on_path_within(path: &BezPath, p: Point, limit: f64) -> Option<(Point, f64)> {
    let mut best: Option<(Point, f64)> = None;
    for seg in path.segments() {
        let reach = best.map_or(limit, |(_, d)| d);
        let hd = rect_dist(seg_hull(&seg), p);
        if hd > limit || (best.is_some() && hd >= reach) {
            continue;
        }
        flat_pieces(&seg, 0.02, |a, b| {
            let ab = b - a;
            let len2 = ab.hypot2();
            let t = if len2 > 0.0 {
                ((p - a).dot(ab) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let q = a + ab * t;
            let d = (p - q).hypot();
            if d <= limit && best.is_none_or(|(_, bd)| d < bd) {
                best = Some((q, d));
            }
        });
    }
    best
}

/// Distance from a point to the nearest segment of a flattened path (mm).
/// Segments whose control box lies farther than the nearest piece found
/// so far are not flattened (#4930).
pub fn distance_to_path(path: &BezPath, p: Point) -> f64 {
    let mut best = f64::MAX;
    for seg in path.segments() {
        if rect_dist(seg_hull(&seg), p) >= best {
            continue;
        }
        flat_pieces(&seg, 0.05, |a, b| best = best.min(seg_dist(a, b, p)));
    }
    best
}

/// `distance_to_path(path, p) <= radius`, stopping at the first piece
/// that near and flattening only the segments whose control box comes
/// within `radius` of `p` (#4930): a click inside the box of a long curve
/// but far from its outline flattens nothing.
pub fn path_within(path: &BezPath, p: Point, radius: f64) -> bool {
    for seg in path.segments() {
        if rect_dist(seg_hull(&seg), p) > radius {
            continue;
        }
        let mut hit = false;
        flat_pieces(&seg, 0.05, |a, b| {
            if !hit && seg_dist(a, b, p) <= radius {
                hit = true;
            }
        });
        if hit {
            return true;
        }
    }
    false
}

fn seg_dist(a: Point, b: Point, p: Point) -> f64 {
    let ab = b - a;
    let l2 = ab.hypot2();
    if l2 < 1e-12 {
        return (p - a).hypot();
    }
    let t = ((p - a).dot(ab) / l2).clamp(0.0, 1.0);
    (p - (a + ab * t)).hypot()
}

/// The page on screen, snapped to whole pixels.
pub fn page_screen_rect(app: &App) -> ERect {
    let r = app.view.rect_to_screen(app.page_rect());
    ERect::from_min_max(r.min.round(), r.max.round())
}

/// Where the page's shadow lies under a paper on screen, as Options set
/// it (#3078): the paper moved by the shadow's offset.
pub fn page_shadow_rect(app: &App, paper: ERect) -> ERect {
    let [x, y] = app.settings.page_look.sanitized().shadow_offset;
    paper.expand(1.0).translate(egui::vec2(x, y))
}

/// The page's shadow under `paper`, in the colour, offset and softness
/// Options set (#3078); the theme's flat grey shadow as it always was
/// when nothing is set.
pub fn paint_page_shadow(app: &App, painter: &Painter, paper: ERect) {
    let look = app.settings.page_look.sanitized();
    let color = look
        .shadow_color
        .map(|[r, g, b, a]| Color32::from_rgba_unmultiplied(r, g, b, a))
        .unwrap_or_else(Tokens::page_shadow);
    let at = page_shadow_rect(app, paper);
    if look.shadow_softness < 0.5 {
        painter.rect_filled(at, 0.0, color);
        return;
    }
    let [x, y] = look.shadow_offset;
    let shadow = epaint::Shadow {
        offset: [x.round() as i8, y.round() as i8],
        blur: look.shadow_softness.round() as u8,
        spread: 1,
        color,
    };
    painter.add(shadow.as_shape(paper, 0.0));
}

/// The page border's stroke as Options set it (#3078): the theme's grey
/// one-pixel line when nothing is set.
pub fn page_border_stroke(app: &App) -> EStroke {
    let look = app.settings.page_look.sanitized();
    let color = look
        .border_color
        .map(|[r, g, b, a]| Color32::from_rgba_unmultiplied(r, g, b, a))
        .unwrap_or_else(Tokens::page_border);
    EStroke::new(look.border_width, color)
}

/// `r` with its sides on whole pixels of the screen: with the display
/// scaled (125 %, 150 %), whole points fall between pixels, so the page's
/// sides were smeared over two pixels, some more than others (#4883).
pub fn snap_to_pixels(painter: &Painter, r: ERect) -> ERect {
    let ppp = painter.ctx().pixels_per_point().max(0.01);
    let snap = |v: f32| (v * ppp).round() / ppp;
    ERect::from_min_max(
        Pos2::new(snap(r.min.x), snap(r.min.y)),
        Pos2::new(snap(r.max.x), snap(r.max.y)),
    )
}

/// The page border around `paper` (on whole pixels): four bands of
/// whole pixels outside it, so each side shows the same thickness at
/// every zoom and place (#4883); a stroked line of one point covered one
/// pixel or two depending on where it fell.
pub fn page_frame(painter: &Painter, paper: ERect, stroke: EStroke) {
    if stroke.width <= 0.0 || stroke.color == Color32::TRANSPARENT {
        return;
    }
    let ppp = painter.ctx().pixels_per_point().max(0.01);
    let w = (stroke.width * ppp).round().max(1.0) / ppp;
    for band in page_frame_bands(paper, w) {
        painter.rect_filled(band, 0.0, stroke.color);
    }
}

fn page_frame_bands(paper: ERect, w: f32) -> [ERect; 4] {
    let (a, b) = (paper.min, paper.max);
    let band = |x0, y0, x1, y1| ERect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1));
    [
        band(a.x - w, a.y - w, b.x + w, a.y),
        band(a.x - w, b.y, b.x + w, b.y + w),
        band(a.x - w, a.y, a.x, b.y),
        band(b.x, a.y, b.x + w, b.y),
    ]
}

/// Uncovered spans of the top, bottom, left and right page edges in page
/// space. Only rebuilt when the document or page rectangle changes.
#[derive(Default)]
pub(crate) struct ZoomPageBorder {
    key: Option<(u64, u64, tracedraw_core::PageId, Rect)>,
    spans: [Vec<(f64, f64)>; 4],
}

fn uncovered_page_edges(page: Rect, artwork: impl Iterator<Item = Rect>) -> [Vec<(f64, f64)>; 4] {
    let mut covered: [Vec<(f64, f64)>; 4] = Default::default();
    for b in artwork.filter(|b| b.is_finite()) {
        for (edge, y) in [(0, page.y1), (1, page.y0)] {
            if b.y0 <= y && y <= b.y1 {
                covered[edge].push((b.x0, b.x1));
            }
        }
        for (edge, x) in [(2, page.x0), (3, page.x1)] {
            if b.x0 <= x && x <= b.x1 {
                covered[edge].push((b.y0, b.y1));
            }
        }
    }
    let limits = [
        (page.x0, page.x1),
        (page.x0, page.x1),
        (page.y0, page.y1),
        (page.y0, page.y1),
    ];
    std::array::from_fn(|edge| {
        let (mut at, end) = limits[edge];
        let spans = &mut covered[edge];
        spans.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let mut uncovered = Vec::new();
        for &(start, stop) in spans.iter() {
            let start = start.min(end);
            if start > at {
                uncovered.push((at, start));
            }
            at = at.max(stop);
            if at >= end {
                return uncovered;
            }
        }
        if at < end {
            uncovered.push((at, end));
        }
        uncovered
    })
}

fn paint_zoom_page_border(
    app: &App,
    doc: &Document,
    revision: u64,
    painter: &Painter,
    page: Rect,
    paper: ERect,
) {
    let stroke = page_border_stroke(app);
    if stroke.width <= 0.0 || stroke.color == Color32::TRANSPARENT {
        return;
    }
    let mut border = app.zoom_page_border.borrow_mut();
    let key = (app.engine.instance(), revision, app.page, page);
    if border.key != Some(key) {
        let layers = doc.layers_for_page(app.page).unwrap_or_default();
        let artwork = layers
            .iter()
            .filter(|layer| layer.visible)
            .flat_map(|layer| &layer.shapes)
            .filter(|shape| shape.visible && shape.opacity > 0.0)
            .map(|shape| {
                let bounds = app.visual_bounds(shape);
                shape
                    .shadow
                    .filter(|shadow| shadow.opacity > 0.0)
                    .map_or(bounds, |shadow| {
                        bounds.union(shadow.bounds(shape.shadow_box()))
                    })
            });
        border.spans = uncovered_page_edges(page, artwork);
        border.key = Some(key);
    }
    let ppp = painter.ctx().pixels_per_point().max(0.01);
    let w = (stroke.width * ppp).round().max(1.0) / ppp;
    for (edge, (band, spans)) in page_frame_bands(paper, w)
        .into_iter()
        .zip(&border.spans)
        .enumerate()
    {
        for &(start, end) in spans {
            let a = app.view.to_screen(Point::new(start, end));
            let b = app.view.to_screen(Point::new(end, start));
            let mut part = band;
            if edge < 2 {
                // The horizontal bands own the corners.
                let left = if start == page.x0 { band.left() } else { a.x };
                let right = if end == page.x1 { band.right() } else { b.x };
                part.min.x = left;
                part.max.x = right;
            } else {
                part.min.y = a.y;
                part.max.y = b.y;
            }
            part = snap_to_pixels(painter, part.intersect(band));
            if part.is_positive() {
                painter.rect_filled(part, 0.0, stroke.color);
            }
        }
    }
}

/// True when a screen point is on the page border (within 3 px) or on
/// its shadow: double-clicking there opens the page size options.
pub fn on_page_frame(app: &App, s: Pos2) -> bool {
    let paper = page_screen_rect(app);
    let near_border = paper.expand(3.0).contains(s) && !paper.shrink(3.0).contains(s);
    let shadow = page_shadow_rect(app, paper);
    near_border || (shadow.contains(s) && !paper.contains(s))
}

/// How far (points) the main canvas's picture reaches past the canvas on
/// every side (#4291).
const CANVAS_MARGIN_POINTS: f32 = 24.0;

pub fn draw_canvas(app: &App, painter: &Painter, rect: ERect) {
    let view = &app.view;
    let preview = match &app.drag {
        Drag::Move { total, .. } if total.hypot() > 0.0 => Some(Affine::translate(*total)),
        d @ (Drag::Scale { .. } | Drag::Rotate { .. } | Drag::Skew { .. }) => {
            app.preview_transform_of(d)
        }
        _ => None,
    };
    // While the selection is moved, scaled, turned or slanted, the
    // objects stay where they are and their outline shows where they
    // would go; the handles wait for the release. With Show objects
    // while transforming on (Options > Display, #3569), the objects
    // themselves are drawn there too.
    let live = preview.filter(|_| app.settings.live_transform_preview);
    // Without the objects drawn where they go, the move still tells the
    // picture what it is, to show the objects at their new place at once
    // on release (#5757).
    app.raster.borrow_mut().move_hint = preview
        .filter(|_| live.is_none())
        .map(|t| (app.selection.to_vec(), t));
    LIVE_PREVIEW_SHOWN.with(|c| c.set(false));
    draw_page(app, painter, rect, live);
    crate::pixel_edit_app::draw(app, painter);
    let doc: &Document = app.doc();
    draw_text_frames(app, painter, preview);
    draw_typed_measure(app, painter);

    // The objects drawn where the drag takes them: a dashed frame stays
    // at the selection's box as it was, to judge the change by (#3949).
    if live.is_some() {
        draw_start_frame(app, painter);
    }
    // Selection.
    match preview {
        Some(_) if !shows_transform_outline(app, LIVE_PREVIEW_SHOWN.with(|c| c.get())) => {}
        Some(t) => draw_transform_outline(app, painter, t),
        None => draw_selection(app, painter, None),
    }
    draw_table_cells(app, painter);
    draw_chosen_live_fill(app, painter);
    crate::table_tool::draw_table_drag(app, painter);
    crate::table_parts::draw_table_links(app, painter);
    crate::page_batch::draw_page_picks(app, painter);
    draw_shown_export_area(app, painter);
    crate::variable_outline::draw_width_nodes(app, painter);
    crate::join_tool::draw_join_ends(app, painter);
    crate::shape_builder::draw(app, painter);
    crate::comments::draw_comments(app, painter);
    crate::perspective_draw::draw_grid(app, painter, rect);
    draw_frame_links(app, painter);
    draw_content_links(app, painter);
    crate::tab_ruler::draw(app, painter);
    if app.pending_text_link.is_some() {
        let pointer = painter.ctx().pointer_hover_pos();
        draw_pending_text_link(app, painter, pointer);
    }
    draw_drop_frame(app, painter);
    draw_drop_colour(app, painter);
    draw_symmetry_lines(app, painter, rect);
    draw_grid_handles(app, painter);
    draw_grid_axis_controls(app, painter);
    draw_anchors(app, painter);
    draw_fountain_handles(app, painter);
    draw_transparency_slider(app, painter);
    draw_pattern_handles(app, painter);
    draw_shadow_handles(app, painter);
    draw_shadow_edge_hint(app, painter);
    draw_contour_handles(app, painter);
    draw_offset_shadow_handle(app, painter);
    draw_blend_controls(app, painter);
    draw_live_fit_handles(app, painter);

    // Rotate by Two Lines: the lines clicked so far, the last to the
    // pointer (#2870).
    if let Some(pts) = &app.pending_rotate_lines {
        let mut pts = pts.clone();
        if let Some(p) = app.pointer_page {
            let constrain = painter.ctx().input(|i| app.constrain_held(&i.modifiers));
            pts.push(app.rotate_lines_point(app.snap_point(p), constrain));
        }
        for line in pts.chunks(2) {
            let screen: Vec<Pos2> = line.iter().map(|q| view.to_screen(*q)).collect();
            if screen.len() == 2 {
                haloed_polyline(painter, &screen, false, Tokens::SELECTION);
            }
            for q in &screen {
                painter.circle_filled(*q, 3.0, Tokens::SELECTION);
            }
        }
    }
    // Fit Text to Path waiting for its path: the text on the one near.
    if app.pending_text_path {
        if let Some(p) = app.pointer_page {
            draw_text_path_preview(app, painter, p);
        }
    }
    // The Text tool over a path's outline: the path lights up, as a
    // click there starts a text along it (#3255).
    if app.tool == Tool::Text && !app.pending_text_path && matches!(app.drag, Drag::None) {
        if let Some(p) = app.pointer_page {
            draw_text_tool_path_hover(app, painter, p);
        }
    }
    // 3-Point Curve by clicks (#6287): the chord from its first click to
    // the pointer, until the second click.
    if let (Some(a), Some(b), Drag::None) = (app.three_point_first, app.pointer_page, &app.drag) {
        haloed_polyline(
            painter,
            &[view.to_screen(a), view.to_screen(b)],
            false,
            Color32::BLACK,
        );
    }
    // 3-point tools: base segment waiting for the third click, previewed to the pointer.
    if let (Some((a, b)), Some(c)) = (app.three_point_base, app.pointer_page) {
        // On a white line, as while it was dragged (#672).
        haloed_polyline(
            painter,
            &[view.to_screen(a), view.to_screen(b)],
            false,
            Color32::BLACK,
        );
        let mods = painter.ctx().input(|i| i.modifiers);
        let arc = match app.tool {
            // The constrain key or Ctrl at the third point: a bow (#6242).
            Tool::ThreePointCurve => app.constrain_held(&mods) || mods.ctrl || mods.command,
            // Ctrl at the third point: the circle on the base (#4086).
            Tool::ThreePointEllipse => mods.ctrl || mods.command,
            _ => false,
        };
        let preview =
            three_point_preview(app.tool, a, b, c, arc, app.settings.curves.three_point_round);
        for (pts, closed) in flatten(&preview, view) {
            if pts.len() > 1 {
                haloed_polyline(painter, &pts, closed, Color32::BLACK);
            }
        }
    }

    // The box a drag sizes File > Import's file to (#1936).
    if let Some(r) = app.import_placement_box() {
        haloed_rect(painter, view.rect_to_screen(r), Tokens::SELECTION);
        // Several files: the cells they go to.
        let cells = app.import_placement_cells();
        if cells.len() > 1 {
            for c in cells {
                painter.rect_stroke(
                    view.rect_to_screen(c),
                    0.0,
                    EStroke::new(1.0, Tokens::SELECTION),
                    egui::StrokeKind::Inside,
                );
            }
        }
    }
    draw_import_tag(app, painter);
    // Rubber bands and in-progress tools.
    match &app.drag {
        Drag::Box {
            start,
            current,
            from_center,
        } => {
            match app.creation_preview(*start, *current, *from_center) {
                // Shape tools: the shape itself follows the pointer.
                Some(path) => draw_creation_preview(app, painter, &path),
                None => {
                    let page_rect = App::box_rect(*start, *current, *from_center);
                    let r = view.rect_to_screen(page_rect);
                    haloed_rect(painter, r, Tokens::SELECTION);
                }
            }
            // The size being drawn, under the box (#4701).
            if app.settings.live_draw_size {
                let page_rect = App::box_rect(*start, *current, *from_center);
                let r = view.rect_to_screen(page_rect);
                let at = egui::pos2(r.center().x, r.bottom() + 6.0);
                size_tag(painter, at, live_size_text(app, page_rect));
            }
        }
        Drag::Marquee { start, current, .. } => {
            // A dashed blue frame.
            let r = view.rect_to_screen(Rect::from_points(*start, *current));
            let pts = [
                r.left_top(),
                r.right_top(),
                r.right_bottom(),
                r.left_bottom(),
                r.left_top(),
            ];
            dashed_selection_line(painter, &pts);
        }
        Drag::Lasso { points, .. } => {
            let mut pts: Vec<Pos2> = points.iter().map(|p| view.to_screen(*p)).collect();
            if let Some(first) = pts.first().copied() {
                pts.push(first);
            }
            if pts.len() > 2 {
                dashed_selection_line(painter, &pts);
            }
        }
        Drag::AlongPath { start, current } => {
            draw_along_path(app, painter, *start, *current);
        }
        Drag::ZoomBox { start, current } => {
            let r = view.rect_to_screen(Rect::from_points(*start, *current));
            haloed_rect(painter, r, Tokens::SELECTION);
        }
        Drag::ThreePointBase { start, current } => {
            haloed_polyline(
                painter,
                &[view.to_screen(*start), view.to_screen(*current)],
                false,
                Color32::BLACK,
            );
            // With Ctrl, the circle the line is the radius of (#2550).
            if app.three_point_circle && app.tool == Tool::ThreePointEllipse {
                let r = (*current - *start).hypot() * view.zoom as f64;
                painter.circle_stroke(
                    view.to_screen(*start),
                    r as f32,
                    EStroke::new(1.0, Color32::BLACK),
                );
            }
        }
        Drag::Connector {
            from,
            start,
            current,
        } => {
            let origin = if app.tool == Tool::Blend {
                doc.shape(*from).ok().map(|(_, s)| s.bounds().center())
            } else {
                app.nearest_anchor(*from, *start)
            };
            if let Some(o) = origin {
                haloed_polyline(
                    painter,
                    &[view.to_screen(o), view.to_screen(*current)],
                    false,
                    Tokens::SELECTION,
                );
            }
        }
        Drag::TextFrame { start, current } => {
            let r = view.rect_to_screen(Rect::from_points(*start, *current));
            haloed_rect(painter, r, Color32::BLACK);
        }
        Drag::Freehand { points } => {
            // A black line on a white one, so the stroke shows over any
            // colour, a black fill too (#672).
            let pts: Vec<Pos2> = points.iter().map(|p| view.to_screen(*p)).collect();
            if pts.len() > 1 {
                haloed_polyline(painter, &pts, false, Color32::BLACK);
            }
        }
        Drag::FillGradient { start, current, .. } => {
            painter.line_segment(
                [view.to_screen(*start), view.to_screen(*current)],
                EStroke::new(1.0, Tokens::SELECTION),
            );
            painter.rect_filled(
                ERect::from_center_size(view.to_screen(*start), egui::vec2(8.0, 8.0)),
                0.0,
                Color32::BLACK,
            );
            painter.rect_filled(
                ERect::from_center_size(view.to_screen(*current), egui::vec2(8.0, 8.0)),
                0.0,
                Color32::WHITE,
            );
        }
        _ => {}
    }
    if let Some(c) = app.curve.as_ref().filter(|c| c.smooth && !c.bspline) {
        // Pen and Bezier: the segments placed in the outline the curve
        // will get, the Pen's dashed preview to the pointer, the nodes
        // and the last node's handles (see `pen_look`).
        let ctrl = painter.ctx().input(|i| app.constrain_held(&i.modifiers));
        // Snapped only when the preview draws to it (#4776).
        let pointer = app
            .pointer_page
            .filter(|_| app.pen_preview_follows_pointer())
            .map(|p| app.curve_point(app.snap_point(p), ctrl));
        let preview = app.tool == crate::tools::Tool::Pen && app.settings.curves.pen_preview;
        let outline = app.default_stroke().map(|s| to_color32(s.color));
        let look = crate::pen_look::curve_look(c, pointer, preview, outline);
        // The placed segments in their outline's colour, on a white line
        // so a black outline shows over a black fill (#672).
        for (pts, _) in flatten(&look.placed, view) {
            if pts.len() > 1 {
                haloed_polyline(painter, &pts, false, look.placed_color);
            }
        }
        if let Some(seg) = &look.preview {
            // A solid line: white, and the preview colour on top at half
            // its width, so it shows over any colour (#489, #670); the
            // dashes are the control handles' look. Plain segments: a
            // path shape here cost a third of the Pen's frame and the
            // preview lagged behind the pointer (#560).
            for (pts, _) in flatten(seg, view) {
                for w in pts.windows(2) {
                    painter.line_segment([w[0], w[1]], EStroke::new(HALO_WIDTH, Color32::WHITE));
                }
                for w in pts.windows(2) {
                    painter
                        .line_segment([w[0], w[1]], EStroke::new(HALO_INNER, look.preview_color));
                }
            }
        }
        for (node, h) in &look.handles {
            draw_control_handle(
                painter,
                view.to_screen(*node),
                view.to_screen(*h),
                look.preview_color,
                app.settings.nodes.control_head(),
            );
        }
        for (p, mark) in &look.nodes {
            let r = ERect::from_center_size(view.to_screen(*p), egui::vec2(5.0, 5.0));
            match mark {
                crate::pen_look::NodeLook::Current => {
                    painter.rect_filled(r.expand(0.5), 0.0, look.preview_color);
                }
                crate::pen_look::NodeLook::Placed => {
                    painter.rect_filled(r, 0.0, Color32::WHITE);
                    painter.rect_stroke(
                        r,
                        0.0,
                        EStroke::new(1.0, look.placed_color),
                        epaint::StrokeKind::Middle,
                    );
                }
            }
        }
    } else if let Some(c) = &app.curve {
        // The pointer as the next node would take it (the constrain key:
        // in steps of the constrain angle).
        let ctrl = painter.ctx().input(|i| app.constrain_held(&i.modifiers));
        let preview = app.curve_preview_point(ctrl);
        let path = c.path(preview);
        if c.bspline && !c.curvature {
            // The control polygon, dashed, as the curve is drawn.
            let poly: Vec<egui::Pos2> = c
                .bspline_controls(preview)
                .into_iter()
                .map(|p| view.to_screen(p))
                .collect();
            for w in poly.windows(2) {
                painter.extend(egui::Shape::dashed_line(
                    &[w[0], w[1]],
                    EStroke::new(1.0, Tokens::SELECTION),
                    4.0,
                    3.0,
                ));
            }
        }
        // A black line on a white one, as for the shapes being drawn, so
        // it shows over any colour (#672).
        for (pts, closed) in flatten(&path, view) {
            if pts.len() > 1 {
                haloed_polyline(painter, &pts, closed, Color32::BLACK);
            }
        }
        for (p, out) in &c.nodes {
            let sp = view.to_screen(*p);
            if let Some(o) = out {
                let so = view.to_screen(*o);
                let mirrored = sp - (so - sp);
                let head = app.settings.nodes.control_head();
                draw_control_handle(painter, sp, so, Tokens::SELECTION, head);
                draw_control_handle(painter, sp, mirrored, Tokens::SELECTION, head);
            }
            // A white edge round the hollow square, so it shows on a
            // black fill too (#672).
            let r = ERect::from_center_size(sp, egui::vec2(6.0, 6.0));
            painter.rect_stroke(
                r,
                0.0,
                EStroke::new(1.0, Color32::WHITE),
                epaint::StrokeKind::Outside,
            );
            painter.rect_stroke(
                r,
                0.0,
                EStroke::new(1.0, Tokens::text()),
                epaint::StrokeKind::Middle,
            );
        }
    }
    for p in &app.dimension_points {
        let sp = view.to_screen(*p);
        painter.circle_stroke(sp, 4.0, EStroke::new(1.0, Tokens::SELECTION));
    }
    // Misspelled words of every text on the page (#5822).
    draw_misspelled(painter, view, &app.page_misspelled_marks());
    // Text selection and caret.
    if app.text_edit.is_some() {
        draw_non_printing(painter, view, &app.non_printing_marks());
        if let Some((top, bottom, quads)) = app.text_caret_geometry() {
            for q in quads {
                let pts: Vec<Pos2> = q.iter().map(|p| view.to_screen(*p)).collect();
                painter.add(egui::Shape::convex_polygon(
                    pts,
                    TEXT_SELECTION,
                    EStroke::NONE,
                ));
            }
            draw_misspelled(painter, view, &app.misspelled_marks());
            draw_text_caret(painter, view.to_screen(top), view.to_screen(bottom));
            ime_at_caret(app, painter, view.to_screen(top), view.to_screen(bottom));
        }
    }
}

/// The red wavy underline under the words the dictionaries do not know,
/// in the text being typed (Options > Text > Spelling > Underline
/// misspelled words, #4539): plain line segments, a zigzag whose step
/// follows the line's height on screen.
fn draw_misspelled(painter: &Painter, view: &View, marks: &[(Point, Point, f64)]) {
    const RED: Color32 = Color32::from_rgb(220, 30, 30);
    // How far the zigzag has gone along a run of marks that join end to
    // start (a word on a path is laid along it in short pieces, #6717),
    // so the wave goes on without a break.
    let mut carry = 0.0f32;
    let mut last_end: Option<egui::Pos2> = None;
    for (from, to, height) in marks {
        let a = view.to_screen(*from);
        let b = view.to_screen(*to);
        let d = b - a;
        let len = d.length();
        if last_end.is_none_or(|e| (e - a).length() > 0.5) {
            carry = 0.0;
        }
        if len < 1e-3 {
            continue;
        }
        let dir = d / len;
        let n = egui::vec2(-dir.y, dir.x);
        let h = (*height as f32 * view.zoom).max(4.0);
        let amp = (h * 0.04).clamp(1.0, 2.5);
        let step = amp * 2.0;
        // The wave's side at the distance `s` along the run: -amp at even
        // steps, amp at odd ones, straight between.
        let side = |s: f32| {
            let k = (s / step).floor();
            let f = s / step - k;
            let even = (k as i64) % 2 == 0;
            let (p, q) = if even { (-amp, amp) } else { (amp, -amp) };
            p + (q - p) * f
        };
        let at = |t: f32| a + dir * t + n * side(carry + t);
        let mut pts = vec![at(0.0)];
        let first = (carry / step).floor() as i64 + 1;
        let mut k = first;
        while (k as f32) * step - carry < len && pts.len() < 2000 {
            pts.push(at(k as f32 * step - carry));
            k += 1;
        }
        pts.push(at(len));
        for w in pts.windows(2) {
            painter.line_segment([w[0], w[1]], EStroke::new(1.0, RED));
        }
        carry += len;
        last_end = Some(b);
    }
}

/// The marks of the spaces, tabs, paragraph ends and line breaks of the
/// text being edited (Text > Show Non-Printing Characters, #3271): a dot,
/// an arrow, a pilcrow and a bent arrow, blue on a white edge so they
/// show on any fill.
fn draw_non_printing(
    painter: &Painter,
    view: &View,
    marks: &[crate::text_editing::NonPrintingMark],
) {
    use crate::text_editing::NonPrinting;
    const MARK: Color32 = Color32::from_rgb(40, 110, 220);
    for m in marks {
        let a = view.to_screen(m.from);
        let b = view.to_screen(m.to);
        // The line's height on screen sizes the marks.
        let h = (m.height as f32 * view.zoom).max(4.0);
        let w = (h * 0.06).clamp(1.0, 2.5);
        let halo = EStroke::new(w + 2.0, Color32::WHITE);
        let line = EStroke::new(w, MARK);
        let both = |p: &Painter, pts: [Pos2; 2]| {
            p.line_segment(pts, halo);
            p.line_segment(pts, line);
        };
        match m.kind {
            NonPrinting::Space => {
                let c = a + (b - a) * 0.5;
                painter.circle_filled(c, w + 1.0, Color32::WHITE);
                painter.circle_filled(c, w, MARK);
            }
            NonPrinting::Tab => {
                let d = b - a;
                let len = d.length();
                if len < 2.0 {
                    continue;
                }
                let dir = d / len;
                let n = egui::vec2(-dir.y, dir.x);
                let head = (h * 0.15).min(len * 0.5);
                let tip = b - dir * (w * 0.5);
                both(painter, [a + dir * (len * 0.1), tip]);
                both(painter, [tip, tip - dir * head + n * head * 0.6]);
                both(painter, [tip, tip - dir * head - n * head * 0.6]);
            }
            NonPrinting::Paragraph => {
                let font = egui::FontId::proportional(h * 0.7);
                let at = a + egui::vec2(h * 0.08, 0.0);
                painter.text(
                    at + egui::vec2(1.0, 1.0),
                    egui::Align2::LEFT_CENTER,
                    "\u{b6}",
                    font.clone(),
                    Color32::WHITE,
                );
                painter.text(at, egui::Align2::LEFT_CENTER, "\u{b6}", font, MARK);
            }
            NonPrinting::LineBreak => {
                // Down from the top right, then left with a head.
                let s = h * 0.3;
                let x0 = a.x + h * 0.1;
                let top = egui::pos2(x0 + s, a.y - s * 0.6);
                let corner = egui::pos2(x0 + s, a.y + s * 0.4);
                let tip = egui::pos2(x0, a.y + s * 0.4);
                both(painter, [top, corner]);
                both(painter, [corner, tip]);
                let hd = s * 0.4;
                both(painter, [tip, tip + egui::vec2(hd, -hd)]);
                both(painter, [tip, tip + egui::vec2(hd, hd)]);
            }
        }
    }
}

/// The caret of text being edited: black on a white edge, so it shows on
/// the white page and on dark fills alike (the interface's text colour
/// is light in the dark themes, #632).
///
/// It blinks while it rests, as a caret does everywhere else, and shows
/// steady while it moves: typing, the arrow keys and a click start the
/// blink again with the caret shown (#5616).
pub(crate) fn draw_text_caret(painter: &Painter, top: Pos2, bottom: Pos2) {
    let ctx = painter.ctx();
    let id = egui::Id::new("text_caret_blink");
    let now = ctx.input(|i| i.time);
    let mut blink = ctx.data(|d| d.get_temp::<CaretBlink>(id)).unwrap_or_default();
    let (shown, wait) = blink.shown([top, bottom], now);
    ctx.data_mut(|d| d.insert_temp(id, blink));
    // The pictures the tests compare are taken at no set time.
    if cfg!(test) {
        return paint_text_caret(painter, top, bottom);
    }
    ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait));
    if shown {
        paint_text_caret(painter, top, bottom);
    }
}

fn paint_text_caret(painter: &Painter, top: Pos2, bottom: Pos2) {
    for stroke in TEXT_CARET {
        painter.line_segment([top, bottom], stroke);
    }
}

/// How long the resting caret shows, and then hides, seconds.
const CARET_BLINK: f64 = 0.53;

/// Where the caret stood last frame and since when it rests there.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct CaretBlink {
    at: Option<[Pos2; 2]>,
    since: f64,
}

impl CaretBlink {
    /// The caret at `at` shows at the time `now`, and for how long that
    /// answer holds, seconds. A caret that moved shows, and its blink
    /// starts over.
    pub(crate) fn shown(&mut self, at: [Pos2; 2], now: f64) -> (bool, f64) {
        let same = self.at.is_some_and(|was| {
            was[0].distance(at[0]) < 0.25 && was[1].distance(at[1]) < 0.25
        });
        if !same || now < self.since {
            self.at = Some(at);
            self.since = now;
        }
        let phase = (now - self.since) % (2.0 * CARET_BLINK);
        if phase < CARET_BLINK {
            (true, CARET_BLINK - phase)
        } else {
            (false, 2.0 * CARET_BLINK - phase)
        }
    }
}

#[cfg(test)]
mod caret_blink_tests {
    use super::*;

    /// #5616: a resting caret blinks; one that moved shows at once.
    #[test]
    fn the_resting_caret_blinks_and_a_moved_one_shows() {
        let a = [Pos2::new(10.0, 10.0), Pos2::new(10.0, 30.0)];
        let b = [Pos2::new(18.0, 10.0), Pos2::new(18.0, 30.0)];
        let mut blink = CaretBlink::default();
        assert!(blink.shown(a, 5.0).0, "a caret just placed shows");
        assert!(blink.shown(a, 5.4).0);
        let (shown, wait) = blink.shown(a, 5.6);
        assert!(!shown, "then it hides");
        assert!((wait - 0.46).abs() < 1e-6, "until the next half second");
        assert!(blink.shown(a, 5.0 + 2.0 * CARET_BLINK + 0.1).0, "and shows");
        assert!(!blink.shown(a, 5.6 + 4.0 * CARET_BLINK).0);
        // Typed a letter while hidden: the caret moved, so it shows.
        let t = 5.6 + 4.0 * CARET_BLINK + 0.01;
        assert!(blink.shown(b, t).0);
        assert!(!blink.shown(b, t + 0.6).0);
    }
}

/// While text is typed on the canvas: let the system's input method
/// compose there (its candidate window follows the caret) and show the
/// text being composed, underlined, at the caret.
pub(crate) fn ime_at_caret(app: &App, painter: &Painter, top: Pos2, bottom: Pos2) {
    let ctx = painter.ctx();
    // A focused field of a docker or bar has the keyboard (and its own
    // input method position).
    if ctx.memory(|m| m.focused().is_some()) {
        return;
    }
    let caret = ERect::from_two_pos(top, bottom).expand2(egui::vec2(1.0, 0.0));
    ctx.output_mut(|o| {
        o.ime = Some(egui::output::IMEOutput {
            purpose: egui::IMEPurpose::Normal,
            // The windowing layer places the input method's candidate
            // window beside this area: the caret, not the whole canvas
            // (whose corner put it far from the letters typed).
            rect: caret,
            cursor_rect: caret,
            should_interrupt_composition: false,
        })
    });
    if app.ime_preedit.is_empty() {
        return;
    }
    let size = ((bottom.y - top.y).abs() * 0.8).clamp(10.0, 72.0);
    let galley = painter.layout_no_wrap(
        app.ime_preedit.clone(),
        egui::FontId::proportional(size),
        Tokens::text(),
    );
    let at = Pos2::new(caret.max.x + 1.0, caret.max.y - galley.size().y);
    let r = ERect::from_min_size(at, galley.size());
    painter.rect_filled(r.expand(1.0), 0.0, Color32::from_white_alpha(230));
    painter.galley(at, galley, Tokens::text());
    painter.line_segment(
        [Pos2::new(r.min.x, r.max.y), Pos2::new(r.max.x, r.max.y)],
        EStroke::new(1.0, Tokens::text()),
    );
}

/// The printable part of the page `shown` (page space, y up): inside
/// the printer's hard margins (see [`App::printable_margins`]).
pub fn printable_rect(
    app: &App,
    shown: tracedraw_core::geometry::Rect,
) -> tracedraw_core::geometry::Rect {
    let (m, _) = app.printable_margins(shown.width(), shown.height());
    tracedraw_core::geometry::Rect::new(
        shown.x0 + m.left,
        shown.y0 + m.bottom,
        (shown.x1 - m.right).max(shown.x0 + m.left),
        (shown.y1 - m.top).max(shown.y0 + m.bottom),
    )
}

/// The poster's tiles set in the Print dialog over the page (#4562):
/// each tile's printed part, dashed, with its name in its top left
/// corner, at the print scale `k`.
fn paint_print_tiles(
    painter: &Painter,
    view: &crate::view::View,
    t: &crate::imposition::Tiling,
    k: f64,
    shown: tracedraw_core::geometry::Rect,
) {
    let k = if k.is_finite() && k > 1e-6 { k } else { 1.0 };
    let size = tracedraw_core::geometry::Size::new(shown.width() * k, shown.height() * k);
    let parts = crate::imposition::tile_parts(t, size);
    // A single tile holds the whole page: nothing to show.
    if parts.len() < 2 {
        return;
    }
    for (part, name) in parts {
        let r = tracedraw_core::geometry::Rect::new(
            shown.x0 + part.x0 / k,
            shown.y0 + part.y0 / k,
            shown.x0 + part.x1 / k,
            shown.y0 + part.y1 / k,
        );
        let r = view.rect_to_screen(r);
        dashed_rect(painter, r, Tokens::ACCENT);
        painter.text(
            r.left_top() + egui::vec2(4.0, 3.0),
            egui::Align2::LEFT_TOP,
            name,
            egui::FontId::proportional(11.0),
            Tokens::ACCENT,
        );
    }
}

/// A rectangle drawn in dashes of 4 points, one pixel wide.
fn dashed_rect(painter: &Painter, r: ERect, color: Color32) {
    let dash = 4.0;
    for (a, b) in [
        (r.left_top(), r.right_top()),
        (r.right_top(), r.right_bottom()),
        (r.right_bottom(), r.left_bottom()),
        (r.left_bottom(), r.left_top()),
    ] {
        let len = (b - a).length();
        let n = (len / (dash * 2.0)).floor() as usize;
        for k in 0..n {
            let t0 = (k as f32 * dash * 2.0) / len;
            let t1 = ((k as f32 * dash * 2.0) + dash) / len;
            painter.line_segment(
                [a + (b - a) * t0, a + (b - a) * t1],
                EStroke::new(1.0, color),
            );
        }
    }
}

/// The colour of the page margins' frame (#1660).
pub const PAGE_MARGIN_COLOR: Color32 = Color32::from_rgb(0xC0, 0x3C, 0xC8);

/// The boxes inside the page margins of the pages on the desktop, in the
/// current page's coordinates (#1660): with facing pages the inside
/// margin at the spine of each page of the spread.
pub fn page_margin_boxes(app: &App) -> Vec<tracedraw_core::geometry::Rect> {
    let doc = app.doc();
    if doc.metadata.margins.is_none() {
        return Vec::new();
    }
    app.shown_pages()
        .into_iter()
        .filter_map(|(id, r)| {
            let index = doc.pages.iter().position(|p| p.id == id)?;
            doc.margin_box(index, r)
        })
        .collect()
}

/// The page margins (Document Setup > Layout, #1660): a dashed frame on
/// each page shown, over the drawing like the guides.
fn draw_page_margins(app: &App, painter: &Painter) {
    for b in page_margin_boxes(app) {
        let r = app.view.rect_to_screen(b);
        dashed_rect(
            painter,
            ERect::from_min_max(r.min.round(), r.max.round()),
            PAGE_MARGIN_COLOR,
        );
    }
}

/// The page border and the bleed line: those drawn under the drawing
/// (`above` false), or those Options asks over it (`above` true, #4527).
fn paint_border_and_bleed(app: &App, painter: &Painter, paper: ERect, shown: Rect, above: bool) {
    if app.show_page_border && app.settings.page_border_above == above {
        page_frame(painter, paper, page_border_stroke(app));
        // Over the drawing, the other pages shown (a spread, the
        // Multipage View) get theirs again too: the drawing across the
        // spine covered them.
        if above && app.shows_other_pages() {
            for (id, r) in app.shown_pages() {
                if id == app.page {
                    continue;
                }
                let r = snap_to_pixels(painter, app.view.rect_to_screen(r));
                page_frame(painter, r, page_border_stroke(app));
            }
        }
    }
    if app.show_bleed && app.settings.bleed_above == above {
        let b = app.doc().metadata.bleed.max(0.0);
        if b > 0.0 {
            // Around the whole spread with facing pages, not at the
            // spine (#1660).
            let around = if app.doc().facing().is_some() {
                app.shown_spread_rect(app.page)
                    .map(|r| r.union(shown))
                    .unwrap_or(shown)
            } else {
                shown
            };
            let r = app.view.rect_to_screen(around.inflate(b, b));
            painter.rect_stroke(
                r,
                0.0,
                EStroke::new(1.0, Tokens::page_border()),
                epaint::StrokeKind::Outside,
            );
        }
    }
}

pub(crate) struct SplinePreviewBackground {
    key: (u64, u64, tracedraw_core::ShapeId),
    doc: std::sync::Arc<Document>,
}

/// Keep the saved B-spline out of the background while the drawing overlay
/// shows its full control polygon and changing outline.
pub(crate) fn continued_spline_background(
    app: &App,
    doc: &Document,
    revision: u64,
) -> Option<std::sync::Arc<Document>> {
    let mut cached = app.spline_preview_background.borrow_mut();
    let Some(id) = app.curve.as_ref().and_then(|curve| curve.continues) else {
        cached.take();
        return None;
    };
    let key = (app.engine.instance(), revision, id);
    if let Some(background) = cached.as_ref().filter(|background| background.key == key) {
        return Some(background.doc.clone());
    }
    let mut background = doc.clone();
    background.find_shape_mut(id)?.visible = false;
    let background = std::sync::Arc::new(background);
    *cached = Some(SplinePreviewBackground {
        key,
        doc: background.clone(),
    });
    // Two curves can be resumed at the same document revision if the
    // first edit was cancelled. Discard pictures for the previous curve.
    app.raster.borrow_mut().invalidate();
    Some(background)
}

/// The window's background, the page with its shadow and border, bleed
/// and printable area, the grids, and the objects rendered (`preview`
/// moves the selection while it is dragged).
fn draw_page(app: &App, painter: &Painter, rect: ERect, preview: Option<Affine>) {
    let view = &app.view;
    let clean_sheet = app.symbol_clean_sheet();
    painter.rect_filled(
        rect,
        0.0,
        if clean_sheet {
            Tokens::PAGE
        } else {
            app.desktop_color()
        },
    );
    // Objects, rasterized with tiny-skia into a texture; the live drag preview
    // is applied to the selection during the render. Rendered before the
    // other pages of the Multipage View so their renders know the time
    // this one took (#903); painted after the page and its grids.
    let started = web_time::Instant::now();
    let renders_before = app.raster.borrow().render_count();
    // Editing a symmetry with Show full preview off: drawn without its
    // copies (the canvas outlines them in red); a revision of its own so
    // the picture is not taken for the full one.
    let without_copies = app.symmetry_without_copies();
    // A picture edited in place: the page without it, its pixels drawn
    // over the page as they are edited.
    let without_picture = app.pixel_edit_doc();
    // View > Separations: the page as one ink prints it.
    let one_ink = app.separation_view_doc();
    // A symbol edited in place: its other instances follow each change
    // (#5088).
    let symbol_live = app.symbol_in_place_doc();
    // A warped text edited straight (Options > Text, #3010).
    let straight_text = app.straight_text_doc();
    // Text being typed in place (#3904): the page beneath it stays at its
    // clean revision while the edited text shape draws as a small overlay.
    let text_bg = if without_picture.is_none()
        && without_copies.is_none()
        && one_ink.is_none()
        && symbol_live.is_none()
        && straight_text.is_none()
        && preview.is_none()
        && app.node_drag_revision().is_none()
    {
        app.prepare_edited_text_bg(painter.ctx(), rect)
    } else {
        app.text_edit_overlay.borrow_mut().suspend();
        None
    };
    let doc: &Document = text_bg
        .as_ref()
        .and_then(|(d, _)| d.as_deref())
        .or(without_picture.as_deref())
        .or(without_copies.as_deref())
        .or(one_ink.as_deref())
        .or(symbol_live.as_deref())
        .or(straight_text.as_deref())
        .unwrap_or(app.doc());
    // Nodes being dragged: the drawing as it was before the drag, its
    // picture already made, until the button is released (#1259).
    let revision = text_bg
        .as_ref()
        .map(|(_, r)| *r)
        .or_else(|| app.node_drag_revision())
        .unwrap_or_else(|| app.engine.revision())
        ^ if without_copies.is_some() {
            1u64 << 62
        } else {
            0
        }
        ^ if without_picture.is_some() {
            1u64 << 61
        } else {
            0
        }
        ^ if symbol_live.is_some() {
            1u64 << 59
        } else {
            0
        }
        ^ if straight_text.is_some() {
            1u64 << 58
        } else {
            0
        }
        ^ match (one_ink.is_some(), app.view_plate) {
            (true, Some(p)) => (1u64 << 60) ^ ((p as u64 + 1) << 48),
            _ => 0,
        };
    let spline_background = continued_spline_background(app, doc, revision);
    let (doc, revision) = match &spline_background {
        Some(background) => (background.as_ref(), revision ^ (1u64 << 57)),
        None => (doc, revision),
    };
    // Paragraph text being resized keeps its letters while the frame
    // follows the drag (the drag outline shows the text flowed anew); a
    // text fitted to a path stays on it, its letters scaled on release
    // (#2962).
    let preview_ids = preview.map(|t| {
        let ids: Vec<_> = app
            .selection
            .iter()
            .copied()
            .filter(|id| {
                !app.resizes_text_frame(*id, t) && !app.resizes_fitted_text(*id, t, &app.selection)
            })
            .collect();
        (ids, t)
    });
    // A render on its thread shares the copy of the drawing the pages
    // beside take in the Multipage View, and they share its copy: the
    // drawing is copied once a change, not once a render (a zoom renders
    // at once, every few frames).
    #[cfg(not(target_arch = "wasm32"))]
    let shares = app.shows_other_pages() && revision == app.engine.revision();
    #[cfg(not(target_arch = "wasm32"))]
    if shares {
        if let Some((r, d)) = app.page_snapshot.borrow().as_ref() {
            if *r == revision {
                app.raster.borrow_mut().snapshot = Some(d.clone());
            }
        }
    }
    // The drawing as it stands is shared with the render for nothing:
    // no copy of it on the window's thread at each change (#3440).
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(background) = &spline_background {
        app.raster.borrow_mut().snapshot = Some(background.clone());
    } else if let Some((Some(hidden), _)) = &text_bg {
        app.raster.borrow_mut().snapshot = Some(hidden.clone());
    } else if revision == app.engine.revision() && std::ptr::eq(doc, app.engine.document()) {
        app.raster.borrow_mut().snapshot = Some(app.engine.shared_document());
    }
    // Shadows blurred on the graphics card when Options asks (the same
    // pixels as on the CPU, so nothing drawn needs drawing again).
    #[cfg(not(target_arch = "wasm32"))]
    crate::gpu_fx::set_enabled(app.settings.gpu_effects);
    // Pictures shown smaller sharpened when Options asks (#4923): the
    // quick pictures are drawn anew once when it changes, those drawn at
    // full quality kept (#5913).
    if tracedraw_render::sharpen_reduced() != app.settings.sharpen_reduced {
        tracedraw_render::set_sharpen_reduced(app.settings.sharpen_reduced);
        app.raster.borrow_mut().draft_options_changed();
    }
    // Enlarged pictures smoothed or with square pixels (#4989).
    if tracedraw_render::smooth_bitmaps() != app.settings.smooth_bitmaps {
        tracedraw_render::set_smooth_bitmaps(app.settings.smooth_bitmaps);
        app.raster.borrow_mut().invalidate();
    }
    // Final renders and exports: fine picture resampling (#5924) and
    // supersampling (#5925); the drawing window draws as before.
    tracedraw_render::set_fine_resampling(app.settings.fine_resampling);
    tracedraw_render::set_export_supersample(u32::from(app.settings.export_supersample));
    // Tiny text drawn as lines while the view moves (#4949).
    if tracedraw_render::tiny_text_strips() != app.settings.tiny_text_strips {
        tracedraw_render::set_tiny_text_strips(app.settings.tiny_text_strips);
        app.raster.borrow_mut().draft_options_changed();
    }
    // Wireframe in the layers' own colours (#5799).
    if tracedraw_render::wire_layer_colors() != app.settings.wire_layer_colors {
        tracedraw_render::set_wire_layer_colors(app.settings.wire_layer_colors);
        app.raster.borrow_mut().invalidate();
    }
    // Wireframe without the steps of blends and contours (#6180).
    if tracedraw_render::simple_wireframe() != app.settings.simple_wireframe {
        tracedraw_render::set_simple_wireframe(app.settings.simple_wireframe);
        app.raster.borrow_mut().invalidate();
    }
    // Long curves drawn simplified while the view moves (#4925).
    if tracedraw_render::quick_curves() != app.settings.quick_curves {
        tracedraw_render::set_quick_curves(app.settings.quick_curves);
        app.raster.borrow_mut().draft_options_changed();
    }
    {
        let mut raster = app.raster.borrow_mut();
        raster.light_zoom = app.settings.light_zoom;
        raster.pan_reuse = app.settings.pan_reuse;
        raster.pan_prefetch = app.settings.pan_prefetch;
        // The picture reaches a little past the canvas: the edge a short
        // pan uncovers is sharp at once, not the small backdrop (#4291).
        raster.margin = (CANVAS_MARGIN_POINTS * painter.ctx().pixels_per_point()).round() as u32;
        // A fill or an outline colour dragged in a colour picker: the
        // part of the page the selection covers, so each move renders
        // only it anew, not the whole page (#3559).
        let was = raster.live_region.is_some();
        raster.live_region = live_colour_region(app, preview);
        // The drag is over: the fast path patched only what it could
        // prove the colour changes. Forget the key, keep the picture,
        // so the next frame renders the whole page once and nothing the
        // patch could have missed stays stale (#3559).
        if was && raster.live_region.is_none() {
            raster.end_live_colour_drag();
        }
        // While the wheel's glide is on its way, the picture is drawn for the
        // view it lands at: the turn's render is not spent on a zoom the
        // glide has already passed, and when the glide ends the view is put
        // at the same view the picture was drawn for.
        raster.zoom_target = app.zoom_glide.target_view();
    }
    let asked = preview_ids.clone();
    let main = app.raster.borrow_mut().texture(
        painter.ctx(),
        doc,
        app.page,
        view,
        rect,
        preview_ids,
        revision,
        app.wireframe,
        app.simulate_overprints,
        app.rasterize_complex_effects,
        app.proof_colors,
        app.render_focus(),
        (app.view_mode == crate::app::ViewMode::Pixels).then(|| app.document_dpi()),
    );
    let main_rendered = app.raster.borrow().render_count() != renders_before;
    LIVE_PREVIEW_SHOWN.with(|c| {
        c.set(asked.is_some_and(|(ids, t)| {
            app.raster
                .borrow()
                .shows_preview(app.page, revision, &ids, t)
        }))
    });
    // The whole page drawn small, with what is drawn beside it (#2354),
    // for where the picture does not reach while the view moves (#2048).
    // Not while something is previewed or only part of the drawing
    // shows: the backdrop is the drawing as it stands. Asked for while
    // the canvas shows resident tiles too, so it is drawn for the zoom
    // out or the pan that follows (#6523: a large drawing at rest showed
    // its tiles every frame and never got one).
    #[cfg(not(target_arch = "wasm32"))]
    let backdrop = if preview.is_none()
        && !app.raster.borrow().waiting_for_cold_tiles()
        && app.render_focus().is_none()
        && app.view_mode != crate::app::ViewMode::Pixels
    {
        app.raster.borrow_mut().backdrop(
            painter.ctx(),
            doc,
            app.page,
            app.backdrop_area(revision),
            view,
            rect,
            revision,
            app.wireframe,
            app.simulate_overprints,
            app.rasterize_complex_effects,
            app.proof_colors,
        )
    } else {
        None
    };
    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut raster = app.raster.borrow_mut();
        raster.snapshot = None;
        if shares {
            if let Some((r, d)) = raster.kept_copy().filter(|(r, _)| *r == revision) {
                let mut snap = app.page_snapshot.borrow_mut();
                if snap.as_ref().is_none_or(|(s, _)| *s != r) {
                    *snap = Some((r, d));
                }
            }
        }
    }
    // The pages beside the current one (the Multipage View, a spread of
    // facing pages): their shadows and paper now, their objects over
    // the current page's paper below, so what they hold across the
    // spine shows on it (#1972).
    let others = !clean_sheet && app.shows_other_pages();

    // Page: a flat grey shadow offset right and down, the white page, a
    // one-pixel grey border (pixel-aligned so it stays crisp). While
    // Autofit Page's popup is open the page shows at the size it would
    // take, around the drawing (#594, #604). While a symbol is edited on
    // its clean sheet, the whole window is paper with a light mark at
    // the symbol's origin.
    let shown = app
        .autofit_preview_rect(painter.ctx().cumulative_frame_nr())
        .unwrap_or_else(|| app.page_rect());
    let paper = snap_to_pixels(painter, view.rect_to_screen(shown));
    if !clean_sheet {
        if app.show_page_shadow {
            paint_page_shadow(app, painter, paper);
        }
        if others {
            crate::multipage::draw_other_papers(app, painter, rect);
        }
        painter.rect_filled(paper, 0.0, Tokens::PAGE);
        paint_border_and_bleed(app, painter, paper, shown, false);
    } else if let Some(origin) = app.symbol_edit_origin() {
        let o = view.to_screen(origin).round();
        let mark = EStroke::new(1.0, Tokens::page_border());
        painter.line_segment([o + egui::vec2(-6.0, 0.0), o + egui::vec2(6.0, 0.0)], mark);
        painter.line_segment([o + egui::vec2(0.0, -6.0), o + egui::vec2(0.0, 6.0)], mark);
    }

    // The page's picture holds white paper under the objects (#4787)
    // and any page background (#4914), which covered a grid drawn
    // beneath it inside the page: the grid goes over the picture, so it
    // shows on the page as round it (#5030).
    let grid_over = !clean_sheet;
    if app.show_grid && !grid_over {
        draw_grid(app, painter, rect);
    }
    if !clean_sheet && app.show_baseline_grid {
        draw_baseline_grid(app, painter, rect, paper);
    }
    let over_page = if others {
        crate::multipage::draw_other_pages(app, painter, rect, started, main_rendered)
    } else {
        Vec::new()
    };

    #[cfg(not(target_arch = "wasm32"))]
    let resident_drawn = {
        let raster = app.raster.borrow();
        let parts = raster.resident_tiles();
        let uv = ERect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        for &(texture, at, clip) in parts {
            painter.with_clip_rect(clip).image(texture, at, uv, Color32::WHITE);
        }
        !parts.is_empty()
    };
    #[cfg(target_arch = "wasm32")]
    let resident_drawn = false;
    if resident_drawn {
        crate::multipage::paint_over_current_page(painter, paper, &over_page);
        app.paint_edited_text_overlay(painter, rect);
    }
    // The temporary picture's paper can cover the page border when it
    // is scaled (#5346). Repaint only the exposed spans so artwork that
    // crosses the page edge still covers it during the zoom.
    if let Some((tex, at)) = main.filter(|_| !resident_drawn) {
        #[cfg_attr(target_arch = "wasm32", allow(unused_mut))]
        let mut cover_border = !app.raster.borrow().picture_at_zoom(view.zoom);
        // The bands of the new picture done so far, sharp over the last
        // one while it is shown scaled after a zoom (#2389). Under them
        // the last picture is left out: both are see-through, and a
        // see-through object showed twice as dark there until the whole
        // picture came (#3639).
        #[cfg(not(target_arch = "wasm32"))]
        let incoming = app.raster.borrow().incoming(view, painter.ctx().pixels_per_point());
        #[cfg(not(target_arch = "wasm32"))]
        let covered: &[ERect] = incoming.as_ref().map_or(&[], |i| &i.2);
        #[cfg(target_arch = "wasm32")]
        let covered: &[ERect] = &[];
        let full = ERect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        // Where the picture does not reach (it is shown scaled or shifted
        // into place while the view moves): the whole page drawn small,
        // instead of blank paper until the new picture comes (#2048).
        #[cfg(not(target_arch = "wasm32"))]
        if let Some((back, back_at)) = backdrop {
            for part in backdrop_parts(rect, at, back_at) {
                cover_border = true;
                for part in outside(part, covered) {
                    painter
                        .with_clip_rect(part)
                        .image(back, back_at, full, Color32::WHITE);
                }
            }
        }
        let uv = app.raster.borrow().picture_uv(tex);
        if covered.is_empty() {
            painter.image(tex, at, uv, Color32::WHITE);
        } else {
            for part in outside(at.intersect(rect), covered) {
                painter
                    .with_clip_rect(part)
                    .image(tex, at, uv, Color32::WHITE);
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some((bands, bands_at, _)) = incoming {
            painter.image(bands, bands_at, full, Color32::WHITE);
        }
        crate::multipage::paint_over_current_page(painter, paper, &over_page);
        if cover_border && !clean_sheet && app.show_page_border && !app.settings.page_border_above {
            paint_zoom_page_border(app, doc, revision, painter, shown, paper);
        }
        app.paint_edited_text_overlay(painter, rect);
    }
    #[cfg(not(target_arch = "wasm32"))]
    if main.is_none() {
        if let Some((texture, at, _)) =
            app.raster.borrow().incoming(view, painter.ctx().pixels_per_point())
        {
            let uv = ERect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            painter.with_clip_rect(rect).image(texture, at, uv, Color32::WHITE);
        }
    }
    // A contour or shadow being dragged: the object alone, small, until
    // the page's picture shows the drag's latest state (D#4226).
    let shown_rev = app.raster.borrow().shown_revision();
    crate::effect_drag_preview::paint(app, painter, revision, shown_rev);
    if app.show_grid && grid_over {
        draw_grid(app, painter, rect);
    }

    if !clean_sheet {
        // The printable area and the print tiles over the page's picture:
        // its white paper hid them beneath it (#5016).
        if app.show_printable_area {
            // Printable area: the page minus the printer's hard margins, as
            // the system reports them, else a typical 5 mm (#1924).
            let r = view.rect_to_screen(printable_rect(app, shown));
            dashed_rect(painter, r, Tokens::text_dim());
        }
        if let Some((t, k)) = &app.print_tiles {
            paint_print_tiles(painter, view, t, *k, shown);
        }
        // The page border and the bleed over the drawing, when Options
        // asks (#4527).
        paint_border_and_bleed(app, painter, paper, shown, true);
        draw_page_margins(app, painter);
        if app.mask_outside_page {
            mask_outside_pages(app, painter, rect, paper);
        }
    }
    draw_pixel_grid(app, painter, rect);
    draw_empty_clip_frames(app, painter);
    draw_edited_clip_frame(app, painter);
    draw_symbol_in_place_box(app, painter);
    crate::cut_tools::paint_grid_preview(app, painter);
    crate::dialog_preview::paint(app, painter);
}

/// The part of the page a fill or an outline colour dragged in a colour
/// picker can change (page mm): the selection's boxes, widened by its
/// outlines, mitered corners, shadows and a hair for the antialiased
/// edges. `None` while nothing is dragged so (or a drag preview moves
/// the selection), and for a selection the fast path cannot bound: one
/// with live effects (their copies and warped outlines reach far past
/// the object's box, and a symmetry being edited draws them in the full
/// preview while its bounds keep the object's own) or holding a symbol
/// instance (what it draws is its definition, whose effects the
/// instance's box does not know). The raster renders only this part
/// anew at every move of the pointer (#3559).
fn live_colour_region(app: &App, preview: Option<Affine>) -> Option<Rect> {
    if preview.is_some() || (app.live_fill.is_none() && app.live_stroke.is_none()) {
        return None;
    }
    let shapes = app.selected_rc();
    if shapes.is_empty() {
        return None;
    }
    // Two pixels against the antialiased edge of the region's box.
    let mut pad = 2.0 / app.view.zoom.max(0.01) as f64;
    let mut region: Option<Rect> = None;
    for s in shapes.iter() {
        if s.has_live_effects() || s.raster_fx.is_some() || holds_a_symbol(s) {
            return None;
        }
        let b = app.visual_bounds(s);
        if b.is_finite() {
            region = Some(region.map_or(b, |r| r.union(b)));
        }
        if let Some(st) = &s.stroke {
            // A mitered corner spikes past the outline by the stroke's
            // miter ratio times its half width (#3559).
            pad = pad.max(st.width * st.miter_ratio() / 2.0);
        }
        if let Some(sh) = &s.shadow {
            pad = pad.max(sh.offset.hypot() + 4.0 * sh.blur.max(0.0));
        }
    }
    let mut region = region?.inflate(pad, pad);
    // A lens over the region draws what lies under it again, displaced
    // (a magnifying lens shows it larger): the whole lens is drawn anew,
    // or the colour seen through it stayed as it was (#4765).
    for l in app.page_layers().iter().filter(|l| l.visible) {
        for s in l.shapes.iter().filter(|s| holds_a_lens(s)) {
            let b = app.visual_bounds(s);
            if b.is_finite() && b.intersect(region).area() > 0.0 {
                region = region.union(b);
            }
        }
    }
    Some(region)
}

/// Whether `s` is a lens or holds one in its groups and clip frames
/// (#4765).
fn holds_a_lens(s: &tracedraw_core::Shape) -> bool {
    if !s.visible {
        return false;
    }
    if s.effects
        .iter()
        .any(|e| matches!(e, tracedraw_core::live::Effect::Lens(_)))
    {
        return true;
    }
    match &s.kind {
        ShapeKind::Group { children } => children.iter().any(holds_a_lens),
        ShapeKind::ClipFrame { contents, .. } => contents.iter().any(holds_a_lens),
        _ => false,
    }
}

/// The object, or one held in its groups and clip frames, is a symbol
/// instance (#3559).
fn holds_a_symbol(s: &tracedraw_core::Shape) -> bool {
    if matches!(s.kind, ShapeKind::SymbolInstance { .. }) {
        return true;
    }
    match &s.kind {
        ShapeKind::Group { children } => children.iter().any(holds_a_symbol),
        ShapeKind::ClipFrame { frame, contents } => {
            holds_a_symbol(frame) || contents.iter().any(holds_a_symbol)
        }
        _ => false,
    }
}

/// The colour Mask Outside Page paints when the desktop is white or
/// nearly (the default in the light theme): a near-black that makes the
/// page stand out, as the reference program shows it (#615).
pub(crate) const OUTSIDE_PAGE_DARK: Color32 = Color32::from_gray(0x22);

/// The colour of Mask Outside Page: the desktop colour, or
/// [`OUTSIDE_PAGE_DARK`] when the desktop is as light as the paper, so
/// the page never melts into what surrounds it.
pub(crate) fn outside_page_mask_color(app: &App) -> Color32 {
    let d = app.desktop_color();
    if d.r() >= 0xE0 && d.g() >= 0xE0 && d.b() >= 0xE0 {
        OUTSIDE_PAGE_DARK
    } else {
        d.to_opaque()
    }
}

/// Mask Outside Page (#615): an opaque colour over the window outside
/// the page (every page in Multipage View), the page border over the
/// objects, and the selected objects' outlines in the selection blue over
/// the mask, so parts off the page can still be found and picked. A few
/// rectangles a frame and the outlines flattened once per change.
fn mask_outside_pages(app: &App, painter: &Painter, rect: ERect, paper: ERect) {
    let mut pages = vec![paper];
    if app.shows_other_pages() {
        pages.extend(
            app.shown_pages()
                .iter()
                .filter(|(id, _)| *id != app.page)
                .map(|(_, r)| {
                    let r = app.view.rect_to_screen(*r);
                    ERect::from_min_max(r.min.round(), r.max.round())
                })
                .filter(|r| r.intersects(rect)),
        );
    }
    let mask = outside_page_mask_color(app);
    for r in outside(rect, &pages) {
        painter.rect_filled(r, 0.0, mask);
    }
    // The page border as View > Page Border and Options set it: it was
    // drawn here always, so turning it off left it on over the mask
    // (#5346).
    if app.show_page_border {
        for p in &pages {
            page_frame(painter, *p, page_border_stroke(app));
        }
    }
    let stroke = EStroke::new(1.0, Tokens::SELECTION);
    let view = &app.view;
    let seen = rect.expand(2.0);
    for line in app.selected_outlines().iter() {
        let pts: Vec<Pos2> = line.iter().map(|p| view.to_screen(*p)).collect();
        for w in pts.windows(2) {
            if seen.contains(w[0]) || seen.contains(w[1]) {
                painter.line_segment([w[0], w[1]], stroke);
            }
        }
    }
}

/// The parts of the canvas `rect` where the backdrop (on screen at
/// `back_at`) shows: those the page's picture (at `at`) does not cover.
/// None while the picture covers the canvas, as it does at rest. The
/// two are never drawn over one another: see-through objects would show
/// twice as dense there.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub(crate) fn backdrop_parts(rect: ERect, at: ERect, back_at: ERect) -> Vec<ERect> {
    let area = rect.intersect(back_at);
    if !(area.width() > 0.0 && area.height() > 0.0) {
        return Vec::new();
    }
    // The backdrop meets the picture edge to edge: a hole a half pixel
    // wider than the picture left a thin line of bare paper around it
    // while the view zoomed out (#2899). A picture a hair short of the
    // canvas's edge still covers it.
    let mut hole = at;
    if hole.left() - area.left() < 0.5 {
        hole.min.x = hole.min.x.min(area.left());
    }
    if hole.top() - area.top() < 0.5 {
        hole.min.y = hole.min.y.min(area.top());
    }
    if area.right() - hole.right() < 0.5 {
        hole.max.x = hole.max.x.max(area.right());
    }
    if area.bottom() - hole.bottom() < 0.5 {
        hole.max.y = hole.max.y.max(area.bottom());
    }
    outside(area, &[hole])
}

/// The parts of `area` no rectangle of `holes` covers, as rectangles:
/// bands between the holes' top and bottom edges, each cut at the holes
/// crossing it.
pub(crate) fn outside(area: ERect, holes: &[ERect]) -> Vec<ERect> {
    let holes: Vec<ERect> = holes
        .iter()
        .map(|h| h.intersect(area))
        .filter(|h| h.width() > 0.0 && h.height() > 0.0)
        .collect();
    let mut ys: Vec<f32> = vec![area.top(), area.bottom()];
    for h in &holes {
        ys.push(h.top());
        ys.push(h.bottom());
    }
    ys.sort_by(f32::total_cmp);
    ys.dedup();
    let mut out = Vec::new();
    for band in ys.windows(2) {
        let (y0, y1) = (band[0], band[1]);
        if y1 <= y0 {
            continue;
        }
        let mut cuts: Vec<(f32, f32)> = holes
            .iter()
            .filter(|h| h.top() < y1 && h.bottom() > y0)
            .map(|h| (h.left(), h.right()))
            .collect();
        cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut x = area.left();
        for (l, r) in cuts {
            if l > x {
                out.push(ERect::from_min_max(Pos2::new(x, y0), Pos2::new(l, y1)));
            }
            x = x.max(r);
        }
        if x < area.right() {
            out.push(ERect::from_min_max(
                Pos2::new(x, y0),
                Pos2::new(area.right(), y1),
            ));
        }
    }
    out
}

/// The drawing of a window that is not the active one (Window > Cascade
/// or Tile): its page, grids and objects as its view shows them, and its
/// guidelines; nothing of the editing going on in the active window.
pub fn draw_parked(app: &App, painter: &Painter, rect: ERect) {
    draw_page(app, painter, rect, None);
    draw_text_frames(app, painter, None);
    draw_guides(app, painter, rect);
}

/// Liang-Barsky clip of a screen segment against a rectangle.
fn clip_segment(a: Pos2, b: Pos2, r: ERect) -> Option<(Pos2, Pos2)> {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let mut t0 = 0.0f32;
    let mut t1 = 1.0f32;
    for (p, q) in [
        (-dx, a.x - r.left()),
        (dx, r.right() - a.x),
        (-dy, a.y - r.top()),
        (dy, r.bottom() - a.y),
    ] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
            continue;
        }
        let t = q / p;
        if p < 0.0 {
            if t > t1 {
                return None;
            }
            t0 = t0.max(t);
        } else {
            if t < t0 {
                return None;
            }
            t1 = t1.min(t);
        }
    }
    Some((
        Pos2::new(a.x + dx * t0, a.y + dy * t0),
        Pos2::new(a.x + dx * t1, a.y + dy * t1),
    ))
}

/// The marquee's and the lasso's line: blue dashes on a white line so it
/// shows on any drawing.
fn dashed_selection_line(painter: &Painter, pts: &[Pos2]) {
    painter.add(epaint::PathShape::line(
        pts.to_vec(),
        EStroke::new(1.0, Color32::from_white_alpha(200)),
    ));
    painter.extend(egui::Shape::dashed_line(
        pts,
        EStroke::new(1.0, Tokens::SELECTION),
        4.0,
        3.0,
    ));
}

/// Outline of the shape a 3-point tool would create for base `a -> b` and third point `c`.
/// The outline of the object being drawn, in the colour and width of the
/// default outline (at least one pixel wide; the selection colour when new
/// objects get no outline), so the preview looks like the result.
/// Over it, a black line on a white one, so the shape's edge shows on
/// any outline and any colour under it (#670). In Wireframe the outline
/// is one pixel wide, as the shape will show once drawn (#6516).
fn draw_creation_preview(app: &App, painter: &Painter, path: &BezPath) {
    let view = &app.view;
    let stroke = match &app.default_stroke() {
        // Wireframe draws every outline one pixel wide: the shape being
        // drawn too, not at its outline's width (#6516).
        Some(s) if app.wireframe => EStroke::new(1.0, to_color32(s.color)),
        Some(s) => EStroke::new((s.width as f32 * view.zoom).max(1.0), to_color32(s.color)),
        None => EStroke::new(1.0, Tokens::SELECTION),
    };
    for (pts, closed) in flatten(path, view) {
        if pts.len() < 2 {
            continue;
        }
        if closed {
            painter.add(epaint::PathShape::closed_line(pts.clone(), stroke));
        } else {
            painter.add(epaint::PathShape::line(pts.clone(), stroke));
        }
        haloed_polyline(painter, &pts, closed, Color32::BLACK);
    }
}

/// The frame `r` as a [`haloed_polyline`] in `inner`.
fn haloed_rect(painter: &Painter, r: ERect, inner: Color32) {
    let pts = [
        r.left_top(),
        r.right_top(),
        r.right_bottom(),
        r.left_bottom(),
    ];
    haloed_polyline(painter, &pts, true, inner);
}

/// The width of the white line under an overlay's coloured one, and of
/// the coloured one: half of it, as the reference program draws its
/// overlays (#670).
pub(crate) const HALO_WIDTH: f32 = 2.0;
pub(crate) const HALO_INNER: f32 = 1.0;

/// An overlay line that shows on any colour: `inner` on a white line
/// twice as wide. A short line is plain segments, which cost less than a
/// path shape in an overlay redrawn every frame (#560); a long one (a
/// freehand stroke, many placed segments) two path shapes, which cost
/// less than twice its segments (`frame_times_of_the_pen_preview`, #672).
/// Either way one call to the painter.
pub(crate) fn haloed_polyline(painter: &Painter, pts: &[Pos2], closed: bool, inner: Color32) {
    let segs = || {
        pts.windows(2).map(|w| [w[0], w[1]]).chain(
            closed
                .then(|| [pts[pts.len() - 1], pts[0]])
                .filter(|_| pts.len() > 2),
        )
    };
    if pts.len() > 8 {
        let shape = |stroke: EStroke| {
            if closed {
                epaint::PathShape::closed_line(pts.to_vec(), stroke)
            } else {
                epaint::PathShape::line(pts.to_vec(), stroke)
            }
        };
        painter.extend([
            egui::Shape::Path(shape(EStroke::new(HALO_WIDTH, Color32::WHITE))),
            egui::Shape::Path(shape(EStroke::new(HALO_INNER, inner))),
        ]);
        return;
    }
    // One call for every segment, the white ones first.
    let white = EStroke::new(HALO_WIDTH, Color32::WHITE);
    let line = EStroke::new(HALO_INNER, inner);
    painter.extend(
        segs()
            .map(|points| egui::Shape::LineSegment {
                points,
                stroke: white,
            })
            .chain(segs().map(|points| egui::Shape::LineSegment {
                points,
                stroke: line,
            })),
    );
}

fn three_point_preview(
    tool: Tool,
    a: Point,
    b: Point,
    c: Point,
    arc: bool,
    round: bool,
) -> tracedraw_core::geometry::BezPath {
    use tracedraw_core::geometry::Vec2;
    let base = b - a;
    let len = base.hypot().max(1e-6);
    let dir = base / len;
    let normal = Vec2::new(-dir.y, dir.x);
    let mut height = (c - a).dot(normal);
    if tool == Tool::ThreePointEllipse && arc {
        height = crate::app::circle_on_base_height(len, height);
    }
    match tool {
        Tool::ThreePointCurve => crate::app::three_point_curve(a, b, c, arc, round),
        _ => {
            let local = crate::app::three_point_box(tool, len, height);
            let t = Affine::translate(a.to_vec2()) * Affine::rotate(base.atan2());
            let p = if tool == Tool::ThreePointEllipse {
                tracedraw_core::geometry::ellipse_path(local)
            } else {
                tracedraw_core::geometry::rect_path(local, 0.0)
            };
            t * p
        }
    }
}

/// Dashed screen-space line (guides, mirror lines).
fn dash(painter: &Painter, a: Pos2, b: Pos2, color: Color32) {
    let len = a.distance(b);
    let n = (len / 6.0).ceil().max(1.0) as usize;
    for i in (0..n).step_by(2) {
        let t0 = i as f32 / n as f32;
        let t1 = ((i + 1) as f32 / n as f32).min(1.0);
        painter.line_segment(
            [a + (b - a) * t0, a + (b - a) * t1],
            EStroke::new(1.0, color),
        );
    }
}

/// Mirror lines of selected objects with a Symmetry effect (dashed, with a
/// centre handle), shown in symmetry mode.
/// The clip frame the selection is being moved over: its outline filled
/// in the selection colour, and under the pointer what a drop does (as
/// it is, or with W or K held).
fn draw_drop_frame(app: &App, painter: &Painter) {
    let Some(frame) = app.drop_frame else {
        return;
    };
    let Some(s) = app.doc().find_shape(frame) else {
        return;
    };
    let accent = Tokens::ACCENT;
    for (pts, closed) in flatten(&s.page_path(), &app.view) {
        if pts.len() < 2 {
            continue;
        }
        if closed {
            painter.add(egui::Shape::convex_polygon(
                pts.clone(),
                accent.gamma_multiply(0.25),
                EStroke::NONE,
            ));
        }
        painter.add(egui::Shape::line(pts, EStroke::new(1.5, accent)));
    }
    let Some(p) = app.pointer_page else {
        return;
    };
    let at = app.view.to_screen(p) + egui::vec2(18.0, 24.0);
    let lines = if matches!(s.kind, ShapeKind::ClipFrame { .. }) {
        drop_frame_hints(app.drop_keys, app.clip_frame_is_empty(frame))
    } else {
        // A closed object W was held over: a new clip frame (#4227).
        vec![("hint.drop_frame_new", true)]
    };
    let font = egui::FontId::proportional(12.0);
    let galleys: Vec<_> = lines
        .iter()
        .map(|(key, on)| {
            let col = if *on {
                Tokens::text()
            } else {
                Tokens::text_dim()
            };
            painter.layout_no_wrap(
                format!("\u{2022} {}", crate::i18n::tr(key)),
                font.clone(),
                col,
            )
        })
        .collect();
    let width = galleys.iter().map(|g| g.size().x).fold(0.0f32, f32::max);
    let height: f32 = galleys.iter().map(|g| g.size().y + 2.0).sum();
    let bg = ERect::from_min_size(at, egui::vec2(width + 12.0, height + 8.0));
    painter.rect(
        bg,
        2.0,
        Tokens::panel(),
        EStroke::new(1.0, Tokens::border()),
        egui::StrokeKind::Inside,
    );
    let mut y = bg.top() + 4.0;
    for g in galleys {
        let h = g.size().y;
        painter.galley(egui::pos2(bg.left() + 6.0, y), g, Tokens::text());
        y += h + 2.0;
    }
}

/// The lines under the pointer while the selection is over a clip frame,
/// each with whether it is what a release does now (W, K held). An empty
/// frame takes the objects as they are, and has no contents for K to
/// replace, so it offers just that (#2703).
pub(crate) fn drop_frame_hints(keys: (bool, bool), empty: bool) -> Vec<(&'static str, bool)> {
    if empty {
        return vec![("hint.drop_frame_into", true)];
    }
    let (w, k) = keys;
    vec![
        ("hint.drop_frame_place", !w && !k),
        ("hint.drop_frame_add", w && !k),
        ("hint.drop_frame_replace", k),
    ]
}

/// Beside the pointer while File > Import's file waits for its place:
/// the file's name and what a click, a drag, Space and Esc do. Only the
/// status line said so, and a picture that did not come in at once read
/// as an import that failed (#2167, #2301).
fn draw_import_tag(app: &App, painter: &Painter) {
    let Some(text) = app.import_placement_tag() else {
        return;
    };
    let Some(p) = app.pointer_page else {
        return;
    };
    let at = app.view.to_screen(p) + egui::vec2(18.0, 24.0);
    let galley = painter.layout(
        text,
        egui::FontId::proportional(12.0),
        Tokens::text(),
        280.0,
    );
    let bg = ERect::from_min_size(at, galley.size() + egui::vec2(12.0, 8.0));
    painter.rect(
        bg,
        2.0,
        Tokens::panel(),
        EStroke::new(1.0, Tokens::border()),
        egui::StrokeKind::Inside,
    );
    painter.galley(bg.min + egui::vec2(6.0, 4.0), galley, Tokens::text());
}

/// The object a move let go with Alt (Alt+Shift) would copy the fill
/// (outline) onto: its outline in the selection colour, and under the
/// pointer what the drop does (discussion #2066).
fn draw_drop_colour(app: &App, painter: &Painter) {
    use crate::drop_menu::DropAction;
    if !matches!(app.drag, crate::app::Drag::Move { .. }) {
        return;
    }
    let (Some(action), Some(target)) = (app.drop_colour, app.drop_colour_target) else {
        return;
    };
    // Alt alone over a clip frame puts the selection into it instead.
    if action == DropAction::CopyFill && app.drop_frame.is_some() {
        return;
    }
    draw_drop_target(app, painter, action, target);
}

/// Outline the drop target and show the available action by the pointer.
pub(crate) fn draw_drop_target(
    app: &App,
    painter: &Painter,
    action: crate::drop_menu::DropAction,
    target: tracedraw_core::ShapeId,
) {
    let Some(s) = app.doc().find_shape(target) else {
        return;
    };
    let mut path = s.page_path();
    let fit_text = action == crate::drop_menu::DropAction::FitTextToPath;
    let width = if fit_text {
        // An outline being edited inside a container is drawn in page space.
        if let Some(parent) = app.doc().parent_transform(target) {
            path.apply_affine(parent);
        }
        2.0
    } else {
        1.5
    };
    let stroke = EStroke::new(width, Tokens::ACCENT);
    for (mut pts, closed) in flatten(&path, &app.view) {
        if pts.len() >= 2 {
            if let Some(first) = pts.first().copied().filter(|_| fit_text && closed) {
                pts.push(first);
            }
            painter.add(egui::Shape::line(pts, stroke));
        }
    }
    let Some(p) = app.pointer_page else {
        return;
    };
    let at = app.view.to_screen(p) + egui::vec2(18.0, 24.0);
    let g = painter.layout_no_wrap(
        crate::i18n::tr(action.key()),
        egui::FontId::proportional(12.0),
        Tokens::text(),
    );
    let bg = ERect::from_min_size(at, g.size() + egui::vec2(12.0, 8.0));
    painter.rect(
        bg,
        2.0,
        Tokens::panel(),
        EStroke::new(1.0, Tokens::border()),
        egui::StrokeKind::Inside,
    );
    painter.galley(bg.min + egui::vec2(6.0, 4.0), g, Tokens::text());
}

fn draw_symmetry_lines(app: &App, painter: &Painter, rect: ERect) {
    let view = &app.view;
    let blue = Color32::from_rgb(40, 110, 220);
    let red = Color32::from_rgb(0xE0, 0x10, 0x10);
    // Editing a symmetry: its copies as red outlines while Show full
    // preview is off (the renderer leaves them out then).
    for c in app.symmetry_copies_outlined() {
        for (pts, closed) in flatten(&c.page_path(), view) {
            if pts.len() < 2 {
                continue;
            }
            let mut pts = pts;
            if closed {
                if let Some(first) = pts.first().copied() {
                    pts.push(first);
                }
            }
            painter.add(egui::Shape::line(pts, EStroke::new(1.0, red)));
        }
    }
    // The lines of the symmetry being edited, whatever is selected; a
    // symmetry merely selected shows none, so after Finish it reads as one
    // object, as in the reference program.
    let mut shown: Vec<(Point, f64, u8)> = Vec::new();
    if let Some((_, center, angle, lines)) = app.edited_symmetry() {
        if app.settings.symmetry_show_lines {
            shown.push((center, angle, lines));
        }
    }
    for (center, angle, lines) in shown {
        let n = lines.clamp(1, tracedraw_core::live::SYMMETRY_MAX_LINES) as usize;
        let far = 100_000.0 / view.zoom.max(0.01) as f64;
        for k in 0..n {
            let a = (angle + 180.0 * k as f64 / n as f64).to_radians();
            let d = tracedraw_core::geometry::Vec2::new(a.cos(), a.sin());
            let s0 = view.to_screen(center - d * far);
            let s1 = view.to_screen(center + d * far);
            if let Some((c0, c1)) = clip_segment(s0, s1, rect) {
                dash(painter, c0, c1, blue);
            }
        }
        let c = view.to_screen(center);
        painter.circle_stroke(c, 5.0, EStroke::new(1.5, blue));
    }
    // The turning handles, after a click on a line.
    for h in app.symmetry_handles() {
        let q = view.to_screen(h);
        painter.circle_filled(q, 4.5, Color32::WHITE);
        painter.circle_stroke(q, 4.5, EStroke::new(1.5, blue));
    }
}

/// Interactive Fill on a pattern fill (#3379): the first tile's outline
/// dashed, its corner as a square and the ends of its bottom and left
/// sides as round nodes on lines from the corner.
fn draw_pattern_handles(app: &App, painter: &Painter) {
    if app.tool != Tool::InteractiveFill {
        return;
    }
    let Some((_, p, object)) = app.selected_pattern() else {
        return;
    };
    let view = &app.view;
    let line = EStroke::new(1.0, Tokens::SELECTION);
    let mut outline: Vec<egui::Pos2> = crate::pattern_fill_tool::pattern_tile_outline(&p, object)
        .iter()
        .map(|q| view.to_screen(*q))
        .collect();
    if outline.iter().any(|q| !q.x.is_finite() || !q.y.is_finite()) {
        return;
    }
    outline.push(outline[0]);
    dashed_polyline(painter, &outline, line, 4.0, 3.0);
    let hs = crate::pattern_fill_tool::pattern_handles(&p, object);
    let [o, w, h] = hs.map(|(_, q)| view.to_screen(q));
    painter.line_segment([o, w], line);
    painter.line_segment([o, h], line);
    let rect = ERect::from_center_size(o, egui::vec2(9.0, 9.0));
    painter.rect_filled(rect, 0.0, Color32::WHITE);
    painter.rect_stroke(rect, 0.0, line, egui::StrokeKind::Outside);
    for q in [w, h] {
        painter.circle_filled(q, 4.5, Color32::WHITE);
        painter.circle_stroke(q, 4.5, line);
    }
}

/// The on-page transparency slider under the selection (an option,
/// #6412): a track that fills from the left as the amount grows, a round
/// knob at the amount, and the amount in percent beside it.
fn draw_transparency_slider(app: &App, painter: &Painter) {
    let Some((a, b, amount)) = app.transparency_slider() else {
        return;
    };
    let line = EStroke::new(1.0, Tokens::SELECTION);
    let track = egui::Rect::from_min_max(a - egui::vec2(0.0, 2.5), b + egui::vec2(0.0, 2.5));
    painter.rect_filled(track, 2.0, Color32::WHITE);
    let knob = egui::pos2(a.x + (b.x - a.x) * (amount / 100.0) as f32, a.y);
    painter.rect_filled(
        egui::Rect::from_min_max(track.min, egui::pos2(knob.x, track.max.y)),
        2.0,
        Color32::from_gray(90),
    );
    painter.rect_stroke(track, 2.0, line, egui::StrokeKind::Outside);
    painter.circle(knob, 6.0, Color32::WHITE, line);
    painter.text(
        egui::pos2(b.x + 10.0, b.y),
        egui::Align2::LEFT_CENTER,
        format!("{amount:.0}%"),
        egui::FontId::proportional(12.0),
        Tokens::SELECTION,
    );
}

/// Interactive Fill: the fill's nodes as the reference shows them (#330):
/// the line from the start to the end (an arrow at the end), a thin line
/// to the round skew handle, the start and end nodes as squares in the
/// first and last colours, and for an elliptical or square fill its
/// outline dashed (the frame's unit circle or square).
fn draw_fountain_handles(app: &App, painter: &Painter) {
    // The Transparency tool shows its mask's nodes the same way (#448).
    if app.tool != Tool::InteractiveFill && app.tool != Tool::Transparency {
        return;
    }
    let Some((_, f, b)) = app.selected_fountain() else {
        return;
    };
    let view = &app.view;
    let handles = crate::fill_tool::fountain_handles(&f, b);
    let [(_, s), (_, e), (_, k)] = handles.as_slice() else {
        return;
    };
    let (ss, se, sk) = (view.to_screen(*s), view.to_screen(*e), view.to_screen(*k));
    let line = EStroke::new(1.0, Tokens::SELECTION);
    // The outline of an elliptical or square fill, dashed.
    if matches!(
        f.kind,
        tracedraw_core::FountainKind::Radial
            | tracedraw_core::FountainKind::Square
            | tracedraw_core::FountainKind::Diamond
    ) {
        let (ev, kv) = (*e - *s, *k - *s);
        let at = |u: f64, v: f64| view.to_screen(*s + ev * u + kv * v);
        let pts: Vec<egui::Pos2> = if f.kind == tracedraw_core::FountainKind::Radial {
            (0..=64)
                .map(|i| {
                    let a = i as f64 / 64.0 * std::f64::consts::TAU;
                    at(a.cos(), a.sin())
                })
                .collect()
        } else if f.kind == tracedraw_core::FountainKind::Diamond {
            vec![at(1.0, 0.0), at(0.0, 1.0), at(-1.0, 0.0), at(0.0, -1.0), at(1.0, 0.0)]
        } else {
            vec![
                at(1.0, 1.0),
                at(-1.0, 1.0),
                at(-1.0, -1.0),
                at(1.0, -1.0),
                at(1.0, 1.0),
            ]
        };
        dashed_polyline(painter, &pts, line, 4.0, 3.0);
    }
    // The axis, an arrow at the end.
    painter.line_segment([ss, se], line);
    let d = se - ss;
    if d.length() > 12.0 {
        let u = d.normalized();
        let n = egui::vec2(-u.y, u.x);
        let tip = se - u * 6.0;
        painter.add(epaint::PathShape::convex_polygon(
            vec![tip, tip - u * 8.0 + n * 4.0, tip - u * 8.0 - n * 4.0],
            Tokens::SELECTION,
            EStroke::NONE,
        ));
    }
    // The skew handle on its thin line.
    painter.line_segment(
        [ss, sk],
        EStroke::new(1.0, Tokens::SELECTION.gamma_multiply(0.6)),
    );
    painter.circle_filled(sk, 4.5, Color32::WHITE);
    painter.circle_stroke(sk, 4.5, line);
    // The midpoint sliders: a short bar across the line between each
    // pair of nodes.
    let d = se - ss;
    if d.length() > 24.0 {
        let n = egui::vec2(-d.y, d.x).normalized() * 5.0;
        for (_, t) in crate::fill_tool::midpoint_params(&f) {
            let m = ss + d * t as f32;
            painter.line_segment([m - n, m + n], EStroke::new(2.0, Tokens::SELECTION));
        }
    }
    // The colour nodes in their colours, the start and the end bigger;
    // the picked one drawn with a thick outline.
    let last = f.stops.len().saturating_sub(1);
    for (i, st) in f.stops.iter().enumerate() {
        let p = if i == 0 {
            ss
        } else if i == last {
            se
        } else {
            ss + d * st.pos as f32
        };
        let size = if i == 0 || i == last { 9.0 } else { 7.0 };
        let [r, g, bl] = st.color.to_rgb8();
        let rect = ERect::from_center_size(p, egui::vec2(size, size));
        painter.rect_filled(rect, 0.0, Color32::from_rgb(r, g, bl));
        let picked = app.fill_node == Some(i);
        let stroke = if picked {
            EStroke::new(2.0, Tokens::SELECTION)
        } else {
            line
        };
        painter.rect_stroke(rect, 0.0, stroke, egui::StrokeKind::Outside);
    }
}

/// Drop Shadow tool: the selected shadow's start handle (white), end
/// handle (the shadow colour) and the dashed line between them, with the
/// opacity slider beside it on one side and the feathering slider on the
/// other. The slider under the pointer or held is filled in the
/// selection colour and labelled with its value.
fn draw_shadow_handles(app: &App, painter: &Painter) {
    use crate::shadow_tool::ShadowHandle;
    let Some((_, sh, _)) = app.selected_shadow() else {
        return;
    };
    let Some(hs) = app.shown_shadow_handles() else {
        return;
    };
    let view = &app.view;
    let pos = |h: ShadowHandle| {
        hs.iter()
            .find(|(k, _)| *k == h)
            .map(|(_, p)| view.to_screen(*p))
    };
    let (Some(a), Some(z), Some(o), Some(f)) = (
        pos(ShadowHandle::Start),
        pos(ShadowHandle::End),
        pos(ShadowHandle::Opacity),
        pos(ShadowHandle::Feather),
    ) else {
        return;
    };
    // The slider being dragged, else the one under the pointer.
    let lit = match &app.drag {
        Drag::ShadowHandle { handle, .. } => Some(*handle),
        Drag::None => app.pointer_page.and_then(|p| app.shadow_handle_at(p)),
        _ => None,
    }
    .filter(|h| matches!(h, ShadowHandle::Opacity | ShadowHandle::Feather));
    let d = z - a;
    let len = d.length();
    if len > 1e-3 {
        let step = 6.0;
        let mut t = 0.0;
        while t < len {
            let t1 = (t + step * 0.6).min(len);
            painter.line_segment(
                [a + d * (t / len), a + d * (t1 / len)],
                EStroke::new(1.0, Tokens::SELECTION),
            );
            t += step;
        }
    }
    // The sliders: a tab on each side of the line, touching it, the
    // opacity one with the shadow colour at the shadow's opacity, the
    // feathering one with a soft stripe.
    let along = if len > 1e-3 {
        d / len
    } else {
        egui::vec2(1.0, 0.0)
    };
    let [r, g, bl] = sh.color.to_rgb8();
    for (h, c) in [(ShadowHandle::Opacity, o), (ShadowHandle::Feather, f)] {
        let off = crate::shadow_tool::slider_offset(h, a, z);
        let out = off.normalized();
        // The tab runs from the line (its inner end) out to 2 * offset.
        let inner = c - off;
        let outer = c + off;
        let half = along * 4.5;
        let pts = vec![inner - half, inner + half, outer + half, outer - half];
        let fill = if lit == Some(h) {
            Tokens::SELECTION
        } else {
            Color32::WHITE
        };
        painter.add(egui::Shape::convex_polygon(
            pts,
            fill,
            EStroke::new(1.0, Tokens::SELECTION),
        ));
        // What the slider sets, drawn inside the outer half of the tab.
        let mark_a = c + out * 1.5;
        let mark_b = outer - out * 1.5;
        match h {
            ShadowHandle::Opacity => {
                let alpha = (sh.opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
                painter.line_segment(
                    [mark_a, mark_b],
                    EStroke::new(
                        4.0,
                        Color32::from_rgba_unmultiplied(r, g, bl, alpha.max(40)),
                    ),
                );
            }
            _ => {
                for (w, alpha) in [(5.0, 50u8), (3.0, 110), (1.2, 220)] {
                    painter.line_segment(
                        [mark_a, mark_b],
                        EStroke::new(w, Color32::from_rgba_unmultiplied(r, g, bl, alpha)),
                    );
                }
            }
        }
        if lit == Some(h) {
            let (key, value) = match h {
                ShadowHandle::Opacity => (
                    "toolbar.opacity",
                    format!("{:.0} %", sh.opacity.clamp(0.0, 1.0) * 100.0),
                ),
                _ => ("toolbar.feathering", format!("{:.1} mm", sh.blur.max(0.0))),
            };
            let at = outer + out * 6.0;
            let anchor = if out.x >= 0.0 {
                egui::Align2::LEFT_CENTER
            } else {
                egui::Align2::RIGHT_CENTER
            };
            let text = format!("{}: {value}", crate::i18n::tr(key));
            let font = egui::FontId::proportional(11.0);
            let galley = painter.layout_no_wrap(text, font, Tokens::text());
            let rect = anchor.anchor_size(at, galley.size()).expand(3.0);
            painter.rect_filled(rect, 2.0, Tokens::panel());
            painter.rect_stroke(
                rect,
                2.0,
                EStroke::new(1.0, Tokens::SELECTION),
                egui::StrokeKind::Inside,
            );
            painter.galley(rect.min + egui::vec2(3.0, 3.0), galley, Tokens::text());
        }
    }
    for (c, fill) in [(a, Color32::WHITE), (z, Color32::from_rgb(r, g, bl))] {
        let side = crate::shadow_tool::HANDLE_SIDE_PX;
        let rect = ERect::from_center_size(c, egui::vec2(side, side));
        painter.rect_filled(rect, 0.0, fill);
        painter.rect_stroke(
            rect,
            0.0,
            EStroke::new(1.0, Tokens::SELECTION),
            egui::StrokeKind::Outside,
        );
    }
}

/// Drop Shadow tool, nothing held: the edge of the object under the
/// pointer (or just outside it) that a drag from there stands a
/// perspective shadow on, marked with a thick bar along that edge, so a
/// shadow from the bottom, top, left or right is easy to find. Nothing
/// shows in the middle of an object, where a drag lies the shadow flat.
fn draw_shadow_edge_hint(app: &App, painter: &Painter) {
    use tracedraw_core::shadow::ShadowEdge;
    if app.tool != Tool::DropShadow || !matches!(app.drag, Drag::None) {
        return;
    }
    let Some(p) = app.pointer_page else {
        return;
    };
    let Some((b, edge)) = app.shadow_edge_hint(p) else {
        return;
    };
    let (u, v) = match edge {
        ShadowEdge::Bottom => (Point::new(b.x0, b.y0), Point::new(b.x1, b.y0)),
        ShadowEdge::Top => (Point::new(b.x0, b.y1), Point::new(b.x1, b.y1)),
        ShadowEdge::Left => (Point::new(b.x0, b.y0), Point::new(b.x0, b.y1)),
        ShadowEdge::Right => (Point::new(b.x1, b.y0), Point::new(b.x1, b.y1)),
    };
    let (u, v) = (app.view.to_screen(u), app.view.to_screen(v));
    painter.line_segment([u, v], EStroke::new(5.0, Color32::WHITE));
    painter.line_segment([u, v], EStroke::new(3.0, Tokens::SELECTION));
}

/// Contour tool: the selected contour's line from the object's edge, the
/// offset handle (a square) at its end and the steps handle (a bar across
/// it) at the first step; plain segments and small shapes (#1265).
fn draw_contour_handles(app: &App, painter: &Painter) {
    let Some(h) = app.contour_handles() else {
        return;
    };
    let view = &app.view;
    let (a, z) = (view.to_screen(h.anchor), view.to_screen(h.end));
    haloed_polyline(painter, &[a, z], false, Tokens::SELECTION);
    let held =
        |k: crate::contour_tool::ContourHandle| app.contour_handle_drag.map(|(d, _)| d) == Some(k);
    // Large enough to take by touch, larger with a larger node size
    // (#2731).
    let side = crate::contour_tool::HANDLE_SIDE_PX.max(app.settings.nodes.size.px() + 2.0);
    if let Some(q) = h.steps {
        let q = view.to_screen(q);
        let fill = if held(crate::contour_tool::ContourHandle::Steps) {
            Tokens::SELECTION
        } else {
            Color32::WHITE
        };
        let rect = ERect::from_center_size(q, egui::vec2(side * 0.6, side + 4.0));
        painter.rect_filled(rect, 1.0, fill);
        painter.rect_stroke(
            rect,
            1.0,
            EStroke::new(1.0, Tokens::SELECTION),
            egui::StrokeKind::Outside,
        );
    }
    let fill = if held(crate::contour_tool::ContourHandle::Offset) {
        Tokens::SELECTION
    } else {
        Color32::WHITE
    };
    let rect = ERect::from_center_size(z, egui::vec2(side, side));
    painter.rect_filled(rect, 0.0, fill);
    painter.rect_stroke(
        rect,
        0.0,
        EStroke::new(1.0, Tokens::SELECTION),
        egui::StrokeKind::Outside,
    );
}

/// Pick tool, a live Fit Objects to Path selected: a diamond on the
/// second object's point on the path (the spacing) and, under the path's
/// middle, a ring joined to a dot there (the turn of all the objects);
/// while one is dragged, its value in a tag beside the pointer.
fn draw_live_fit_handles(app: &App, painter: &Painter) {
    let Some(h) = app.live_fit_handles() else {
        return;
    };
    let view = &app.view;
    let dragged = match &app.drag {
        Drag::FitPathHandle(d) => Some(d),
        _ => None,
    };
    let stroke = EStroke::new(1.0, Tokens::SELECTION);
    let fill = |on: bool| {
        if on {
            Tokens::SELECTION
        } else {
            Color32::WHITE
        }
    };
    if let Some(p) = h.spacing {
        let c = view.to_screen(p);
        let r = 5.0;
        let on =
            dragged.is_some_and(|d| matches!(d.kind, crate::fit_live::HandleKind::Spacing { .. }));
        painter.add(egui::Shape::convex_polygon(
            vec![
                c + egui::vec2(0.0, -r),
                c + egui::vec2(r, 0.0),
                c + egui::vec2(0.0, r),
                c + egui::vec2(-r, 0.0),
            ],
            fill(on),
            stroke,
        ));
    }
    let mid = view.to_screen(h.centre);
    let turn = view.to_screen(app.live_turn_handle(&h));
    painter.line_segment([mid, turn], stroke);
    painter.circle_filled(mid, 2.0, Tokens::SELECTION);
    let on = dragged.is_some_and(|d| matches!(d.kind, crate::fit_live::HandleKind::Turn { .. }));
    painter.circle(turn, 4.5, fill(on), stroke);
    if let Some(d) = dragged.filter(|d| !d.shown.is_empty()) {
        if let Some(at) = painter.ctx().pointer_latest_pos() {
            crate::corner_widgets::tag(painter, at + egui::vec2(14.0, 14.0), &d.shown);
        }
    }
}

/// Block Shadow and Inner Shadow tools: the selected shadow's line from
/// the object's middle and the square at its end (#1280), filled while it
/// is dragged.
/// The handles of the selected object's Grid effect: round ones for the
/// gaps, a diamond for the row shift, a square one for how many cells.
fn draw_grid_handles(app: &App, painter: &Painter) {
    use crate::grid_handles::GridHandle;
    let view = &app.view;
    let line = EStroke::new(1.5, Tokens::SELECTION);
    for (h, at) in app.grid_handles() {
        let q = view.to_screen(at);
        let held = matches!(&app.drag, Drag::GridHandle { handle, .. } if *handle == h);
        let fill = if held { Tokens::SELECTION } else { Color32::WHITE };
        match h {
            GridHandle::GapX | GridHandle::GapY => {
                painter.circle_filled(q, 4.5, fill);
                painter.circle_stroke(q, 4.5, line);
            }
            // The row shift: a diamond, apart from the gaps (#4624).
            GridHandle::Shift => {
                let pts = vec![
                    q + egui::vec2(0.0, -5.5),
                    q + egui::vec2(5.5, 0.0),
                    q + egui::vec2(0.0, 5.5),
                    q + egui::vec2(-5.5, 0.0),
                ];
                painter.add(egui::Shape::convex_polygon(pts, fill, line));
            }
            GridHandle::Count => {
                let r = ERect::from_center_size(q, egui::vec2(8.0, 8.0));
                painter.rect_filled(r, 0.0, fill);
                painter.rect_stroke(r, 0.0, line, egui::StrokeKind::Outside);
            }
        }
    }
}

/// The document grid's axis controls (#4395): a round handle at the
/// origin, a red arrow along the first axis and a green one along the
/// second, each ending in a square handle; the one held filled.
fn draw_grid_axis_controls(app: &App, painter: &Painter) {
    use crate::grid_axis::AxisPart;
    let handles = app.grid_axis_handles();
    let Some(&(_, origin, _)) = handles.first() else {
        return;
    };
    let view = &app.view;
    let o = view.to_screen(origin);
    let held = |part: AxisPart| matches!(&app.drag, Drag::GridAxis { part: p, .. } if *p == part);
    for &(part, at, _) in &handles[1..] {
        let color = if part == AxisPart::First {
            Color32::from_rgb(0xE0, 0x3C, 0x3C)
        } else {
            Color32::from_rgb(0x2E, 0xA0, 0x44)
        };
        let q = view.to_screen(at);
        let d = q - o;
        let len = d.length();
        if len < 1.0 {
            continue;
        }
        let u = d / len;
        let n = egui::vec2(-u.y, u.x);
        let halo = EStroke::new(3.5, Color32::from_white_alpha(200));
        painter.line_segment([o, q - u * 9.0], halo);
        painter.line_segment([o, q - u * 9.0], EStroke::new(1.6, color));
        let tip = q - u * 5.0;
        painter.add(egui::Shape::convex_polygon(
            vec![tip + u * 1.0, tip - u * 8.0 + n * 4.5, tip - u * 8.0 - n * 4.5],
            color,
            EStroke::new(1.0, Color32::WHITE),
        ));
        let r = ERect::from_center_size(q, egui::vec2(8.0, 8.0));
        let fill = if held(part) { color } else { Color32::WHITE };
        painter.rect_filled(r, 0.0, fill);
        painter.rect_stroke(r, 0.0, EStroke::new(1.5, color), egui::StrokeKind::Outside);
    }
    let fill = if held(AxisPart::Origin) {
        Tokens::SELECTION
    } else {
        Color32::WHITE
    };
    painter.circle_filled(o, 5.5, fill);
    painter.circle_stroke(o, 5.5, EStroke::new(1.5, Tokens::SELECTION));
    painter.circle_filled(o, 1.5, Tokens::SELECTION);
}

fn draw_offset_shadow_handle(app: &App, painter: &Painter) {
    let Some(h) = app.offset_shadow_handle() else {
        return;
    };
    let view = &app.view;
    let (a, z) = (view.to_screen(h.mid), view.to_screen(h.end));
    haloed_polyline(painter, &[a, z], false, Tokens::SELECTION);
    let fill = if matches!(app.drag, Drag::OffsetShadow { .. }) {
        Tokens::SELECTION
    } else {
        Color32::WHITE
    };
    let side = crate::shadow_tool::HANDLE_SIDE_PX - 2.0;
    let rect = ERect::from_center_size(z, egui::vec2(side, side));
    painter.rect_filled(rect, 0.0, fill);
    painter.rect_stroke(
        rect,
        0.0,
        EStroke::new(1.0, Tokens::SELECTION),
        egui::StrokeKind::Outside,
    );
}

/// Blend tool: the selected blend's start and end squares, the line
/// between them and the object (above) and colour (below) acceleration
/// sliders on it, plain segments and small shapes (#965).
fn draw_blend_controls(app: &App, painter: &Painter) {
    use crate::blend_tool::{screen_normal, BlendHandle, SLIDER_OFFSET_PX};
    // Not while a new blend is being dragged out.
    if app.tool != Tool::Blend || matches!(app.drag, Drag::Connector { .. }) {
        return;
    }
    let Some(c) = app.blend_controls() else {
        return;
    };
    let view = &app.view;
    let (a, z) = (view.to_screen(c.start), view.to_screen(c.end));
    let line: Vec<egui::Pos2> = c.line_points().into_iter().map(|q| view.to_screen(q)).collect();
    haloed_polyline(painter, &line, false, Tokens::SELECTION);
    let n = screen_normal(a, z);
    if (z - a).length() >= 14.0 {
        let along = (z - a).normalized();
        for (h, side) in [(BlendHandle::Objects, 1.0), (BlendHandle::Colors, -1.0)] {
            let o = view.to_screen(c.slider_point(h));
            // A triangle pointing at the line from its side.
            let tip = o + n * side * 1.0;
            let base = o + n * side * (SLIDER_OFFSET_PX + 5.0);
            let pts = vec![tip, base + along * 4.5, base - along * 4.5];
            let fill = if app.blend_handle_drag == Some(h) {
                Tokens::SELECTION
            } else {
                Color32::WHITE
            };
            painter.add(egui::Shape::convex_polygon(
                pts,
                fill,
                EStroke::new(1.0, Tokens::SELECTION),
            ));
        }
    }
    // The round bend handle in the middle of the line.
    if c.can_bend && (z - a).length() >= 14.0 {
        let m = view.to_screen(c.bend_point());
        let fill = if app.blend_handle_drag == Some(BlendHandle::Bend) {
            Tokens::SELECTION
        } else {
            Color32::WHITE
        };
        painter.circle(m, 3.5, fill, EStroke::new(1.0, Tokens::SELECTION));
    }
    for (h, p) in [(BlendHandle::Start, a), (BlendHandle::End, z)] {
        let rect = ERect::from_center_size(p, egui::vec2(9.0, 9.0));
        // The square being dragged is filled in the selection colour.
        let fill = if app.blend_handle_drag == Some(h) {
            Tokens::SELECTION
        } else {
            Color32::WHITE
        };
        painter.rect_filled(rect, 0.0, fill);
        painter.rect_stroke(
            rect,
            0.0,
            EStroke::new(1.0, Tokens::SELECTION),
            egui::StrokeKind::Outside,
        );
    }
    // The end square is crossed, as the start one is plain.
    let r = 3.5;
    painter.line_segment(
        [z + egui::vec2(-r, -r), z + egui::vec2(r, r)],
        EStroke::new(1.0, Tokens::SELECTION),
    );
    painter.line_segment(
        [z + egui::vec2(-r, r), z + egui::vec2(r, -r)],
        EStroke::new(1.0, Tokens::SELECTION),
    );
}

fn draw_anchors(app: &App, painter: &Painter) {
    let view = &app.view;
    let mut shown: Vec<(tracedraw_core::ShapeId, bool)> = Vec::new();
    match (&app.tool, &app.drag) {
        (Tool::AnchorEditing, _) => {
            if let Some(id) = app.selection.first() {
                shown.push((*id, true));
            }
        }
        (
            Tool::Connector | Tool::RightAngleConnector | Tool::RoundedConnector,
            Drag::Connector { from, current, .. },
        ) => {
            shown.push((*from, false));
            if let Some(to) = app.hit_test(*current).filter(|t| t != from) {
                shown.push((to, false));
            }
        }
        // Before the drag, the anchors of the object under the pointer, so
        // the connector can start on the one wanted (#3860).
        (Tool::Connector | Tool::RightAngleConnector | Tool::RoundedConnector, Drag::None) => {
            if let Some(id) = app.pointer_page.and_then(|p| app.hit_test(p)) {
                shown.push((id, false));
            }
        }
        // An end of a connector dragged with the Shape tool: the anchors
        // of the object it would join (#3860).
        (Tool::Shape, Drag::Node { .. } | Drag::NodeMove { .. }) => {
            if let Some(id) = app.pointer_page.and_then(|p| app.connector_end_target(p)) {
                shown.push((id, false));
            }
        }
        _ => {}
    }
    for (id, editing) in shown {
        let n_side = crate::anchors::SIDE_ANCHORS.len();
        for (i, p) in app.anchors_of(id).into_iter().enumerate() {
            let c = view.to_screen(p);
            let custom = i >= n_side;
            let r = if custom { 5.0 } else { 4.0 };
            let pts = vec![
                c + egui::vec2(0.0, -r),
                c + egui::vec2(r, 0.0),
                c + egui::vec2(0.0, r),
                c + egui::vec2(-r, 0.0),
            ];
            let selected = editing && custom && app.anchor_sel == Some(i - n_side);
            let fill = if selected {
                Tokens::SELECTION
            } else if custom {
                Color32::WHITE
            } else {
                Color32::from_rgba_unmultiplied(255, 255, 255, 160)
            };
            painter.add(epaint::PathShape::convex_polygon(
                pts,
                fill,
                EStroke::new(1.0, Tokens::SELECTION),
            ));
        }
    }
}

/// Linked paragraph frames: a blue connector from the bottom of a selected
/// frame to the top of the next one.
fn draw_frame_links(app: &App, painter: &Painter) {
    let view = &app.view;
    let stroke = EStroke::new(1.0, Tokens::SELECTION);
    // Only linked paragraph text has a chain (asking for every selected
    // object searched the drawing for each, #367).
    let linked: Vec<tracedraw_core::ShapeId> = app
        .selected_rc()
        .iter()
        .filter(|s| matches!(s.kind, ShapeKind::Text { frame: Some(_), .. }) && !s.data.is_empty())
        .map(|s| s.id)
        .collect();
    // Each chain once, however many of its frames are selected (#4775:
    // its links were drawn again for each selected member).
    let mut drawn: std::collections::HashSet<tracedraw_core::ShapeId> = Default::default();
    // Only the frames of the page shown are joined by a line: frames of
    // other pages share its coordinates, so a chain over ten pages drew
    // ten lines across this one (#4891). A link to or from another page
    // is a short arrow at the frame, with that page's number.
    let doc = app.doc();
    let layers = app.page_layers();
    let on_page = |id| {
        doc.top_level_of(id)
            .is_some_and(|top| layers.iter().any(|l| l.shapes.iter().any(|s| s.id == top)))
    };
    let page_no = |id| {
        let top = doc.top_level_of(id)?;
        doc.pages
            .iter()
            .position(|p| p.layers.iter().any(|l| l.shapes.iter().any(|s| s.id == top)))
            .map(|i| i + 1)
    };
    let arrow = |from: egui::Pos2, to: egui::Pos2| {
        painter.line_segment([from, to], stroke);
        let d = (to - from).normalized();
        let n = egui::vec2(-d.y, d.x);
        painter.add(epaint::PathShape::convex_polygon(
            vec![to, to - d * 8.0 + n * 4.0, to - d * 8.0 - n * 4.0],
            Tokens::SELECTION,
            EStroke::NONE,
        ));
    };
    let label = |at: egui::Pos2, page: Option<usize>, align: egui::Align2| {
        if let Some(n) = page {
            painter.text(
                at,
                align,
                format!("{} {n}", crate::i18n::tr("docker.link_page")),
                egui::FontId::proportional(11.0),
                Tokens::SELECTION,
            );
        }
    };
    for id in &linked {
        if drawn.contains(id) {
            continue;
        }
        let chain = app.chain_of(*id);
        drawn.extend(chain.iter().copied());
        for pair in chain.windows(2) {
            let (Some(a), Some(b)) = (doc.find_shape(pair[0]), doc.find_shape(pair[1])) else {
                continue;
            };
            let (ba, bb) = (a.bounds(), b.bounds());
            let from = view.to_screen(Point::new(ba.x1, ba.y0));
            let to = view.to_screen(Point::new(bb.x0, bb.y1));
            match (on_page(a.id), on_page(b.id)) {
                (true, true) => {
                    arrow(from, to);
                    painter.circle_filled(from, 3.0, Tokens::SELECTION);
                }
                (true, false) => {
                    painter.circle_filled(from, 3.0, Tokens::SELECTION);
                    let end = from + egui::vec2(24.0, 0.0);
                    arrow(from, end);
                    label(end + egui::vec2(4.0, 0.0), page_no(b.id), egui::Align2::LEFT_CENTER);
                }
                (false, true) => {
                    let start = to - egui::vec2(24.0, 0.0);
                    arrow(start, to);
                    label(start - egui::vec2(4.0, 0.0), page_no(a.id), egui::Align2::RIGHT_CENTER);
                }
                (false, false) => {}
            }
        }
    }
}

/// Linked text content (#1568): with a linked text selected or being
/// edited, each text of the page linked with it is outlined with dashes
/// and carries a small chain mark, as the selected ones do.
fn draw_content_links(app: &App, painter: &Painter) {
    if !app.selection_has_content_link() {
        return;
    }
    // Only a linked text is selected from here on: the drawing is
    // searched for its link, never for every selected object.
    let doc = app.doc();
    let layers = app.page_layers();
    let on_page = |id| {
        doc.top_level_of(id)
            .is_some_and(|top| layers.iter().any(|l| l.shapes.iter().any(|s| s.id == top)))
    };
    let view = &app.view;
    let stroke = EStroke::new(1.0, Tokens::SELECTION);
    let chain_at = |r: ERect| {
        // Two links of a chain at the box's top right corner.
        let c = r.right_top() + egui::vec2(8.0, -8.0);
        for dx in [-3.0, 3.0] {
            painter.rect_stroke(
                ERect::from_center_size(c + egui::vec2(dx, 0.0), egui::vec2(8.0, 5.0)),
                2.5,
                EStroke::new(1.5, Tokens::SELECTION),
                epaint::StrokeKind::Middle,
            );
        }
    };
    for id in app.linked_selection_ids() {
        if let Some(s) = doc.shape_on_page(id).filter(|_| on_page(id)) {
            chain_at(view.rect_to_screen(s.bounds()));
        }
    }
    for id in app.content_linked_others() {
        let Some(s) = doc.shape_on_page(id).filter(|_| on_page(id)) else {
            continue;
        };
        let r = view.rect_to_screen(s.bounds()).expand(3.0);
        let pts = [
            r.left_top(),
            r.right_top(),
            r.right_bottom(),
            r.left_bottom(),
            r.left_top(),
        ];
        painter.extend(egui::Shape::dashed_line(&pts, stroke, 4.0, 3.0));
        chain_at(r);
    }
}

/// The live fill chosen with Ctrl+click (#4300): its area outlined.
fn draw_chosen_live_fill(app: &App, painter: &Painter) {
    let Some(path) = app.chosen_live_fill_path() else {
        return;
    };
    let stroke = EStroke::new(1.5, Tokens::SELECTION);
    for (mut pts, closed) in flatten(&path, &app.view) {
        if closed {
            if let Some(first) = pts.first().copied() {
                pts.push(first);
            }
        }
        painter.extend(egui::Shape::dashed_line(&pts, stroke, 5.0, 3.0));
    }
}

/// Active table cells (Table tool): a filled highlight over each selected cell.
fn draw_table_cells(app: &App, painter: &Painter) {
    let Some(e) = &app.table_edit else {
        return;
    };
    let Ok((_, s)) = app.doc().shape(e.shape) else {
        return;
    };
    let tracedraw_core::document::ShapeKind::Table(t) = &s.kind else {
        return;
    };
    let view = &app.view;
    t.selected_cell_rects(&e.cells, |rect| {
        let r = s.transform.transform_rect_bbox(rect);
        let sr = view.rect_to_screen(r);
        painter.rect_filled(sr, 0.0, Tokens::SELECTION.gamma_multiply(0.25));
        painter.rect_stroke(
            sr,
            0.0,
            EStroke::new(1.5, Tokens::SELECTION),
            epaint::StrokeKind::Inside,
        );
    });
    // Caret and selection inside the active cell.
    if let Some((top, bottom, quads)) = app.cell_caret_geometry() {
        for q in quads {
            let pts: Vec<Pos2> = q.iter().map(|p| view.to_screen(*p)).collect();
            painter.add(egui::Shape::convex_polygon(
                pts,
                TEXT_SELECTION,
                EStroke::NONE,
            ));
        }
        draw_text_caret(painter, view.to_screen(top), view.to_screen(bottom));
        ime_at_caret(app, painter, view.to_screen(top), view.to_screen(bottom));
    }
}

/// The selection's outline moved by `t`: a blue line on a white halo, so it
/// reads on any background (two light lines on a dark one).
/// The outlines of the mirrored copies `s` (in page space) and the
/// objects inside it draw with their symmetries, but the one `edited`.
fn symmetry_copy_paths(
    s: &tracedraw_core::Shape,
    edited: Option<tracedraw_core::ShapeId>,
    out: &mut Vec<BezPath>,
) {
    use tracedraw_core::live::Effect;
    if edited != Some(s.id)
        && s.effects
            .iter()
            .any(|e| matches!(e, Effect::Symmetry { .. }))
    {
        let mut only = s.clone();
        only.effects
            .retain(|e| matches!(e, Effect::Symmetry { .. }));
        out.extend(
            tracedraw_core::live::evaluate(&only)
                .above
                .iter()
                .map(|c| c.page_path()),
        );
    }
    if let ShapeKind::Group { children } = &s.kind {
        for c in children {
            let mut c = c.clone();
            c.transform_by(s.transform);
            symmetry_copy_paths(&c, edited, out);
        }
    }
}

/// The selection's box where the transform started (the objects stay
/// there until the release), in dashes: with Show objects while
/// transforming the objects move and the frame stays (#3949).
fn draw_start_frame(app: &App, painter: &Painter) {
    let Some(r) = start_frame(app) else {
        return;
    };
    let r = ERect::from_two_pos(
        app.view.to_screen(r.origin()),
        app.view.to_screen(Point::new(r.x1, r.y1)),
    );
    dashed_rect(painter, r.expand(0.5), Tokens::DRAG_OUTLINE);
}

/// The box [`draw_start_frame`] draws, in page space.
pub(crate) fn start_frame(app: &App) -> Option<Rect> {
    app.selection_bounds()
        .filter(|r| r.width().is_finite() && r.height().is_finite())
}

thread_local! {
    /// The page drawn this frame is a whole render of the live drag
    /// preview as the drag stands now (#4475).
    static LIVE_PREVIEW_SHOWN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether the drag outline shows while the selection is transformed:
/// always, unless the objects are drawn where they go (`live`: the page
/// shown is the render of the drag as it stands, not an earlier
/// position, one on its way or one that failed, #4475) and Options >
/// Display has the outline over them off (#3704).
fn shows_transform_outline(app: &App, live: bool) -> bool {
    !live || app.settings.transform_outline_over_objects
}

pub fn draw_transform_outline(app: &App, painter: &Painter, t: Affine) {
    let halo = EStroke::new(3.0, Color32::from_white_alpha(220));
    let line = EStroke::new(1.0, Tokens::DRAG_OUTLINE);
    for s in app.selected_rc().iter() {
        // What the release will make: rounded corners keep their size,
        // and a paragraph text flows anew in the frame it is given (when
        // that is quick enough to do every frame, #1327).
        for path in &transform_outline_paths(app, s, t) {
            for (mut pts, closed) in flatten(path, &app.view) {
                if closed {
                    if let Some(first) = pts.first().copied() {
                        pts.push(first);
                    }
                }
                painter.add(egui::Shape::line(pts.clone(), halo));
                painter.add(egui::Shape::line(pts, line));
            }
        }
    }
}

/// The outlines of the selected `s` once `t` is applied, as the drag
/// outline draws them. What the release will make: rounded corners keep
/// their size, a paragraph text flows anew in the frame it is given
/// (when that is quick enough to do every frame, #1327), and an object
/// an envelope, a perspective or a distortion reshapes shows that shape,
/// not the one beneath it (#3569). A symmetry out of edit mode goes
/// whole: its copies too, also those of one inside a group.
pub fn transform_outline_paths(app: &App, s: &tracedraw_core::Shape, t: Affine) -> Vec<BezPath> {
    // A symbol instance, alone or inside groups, shows its symbol's
    // objects, not the stand-in square an instance has without its
    // symbol table (#4474).
    let drawn = s
        .holds_symbol_instance()
        .then(|| app.with_symbols_drawn(s))
        .flatten();
    let s = drawn.as_ref().unwrap_or(s);
    let mut moved = s.clone();
    moved.transform_by(t);
    let mut paths = Vec::new();
    match app.live_frame(s.id, t) {
        Some(live) => paths.push(live.outline.clone()),
        // A paragraph text too long to flow anew at each step: the frame
        // follows alone and the text flows on release. Its letters
        // scaled with the frame showed the text squashed or stretched,
        // as the release does not make it (#5828).
        None if app.resizes_text_frame(s.id, t) => match moved.text_frame_corners() {
            Some(c) => paths.push(BezPath::from_vec(vec![
                tracedraw_core::geometry::PathEl::MoveTo(c[0]),
                tracedraw_core::geometry::PathEl::LineTo(c[1]),
                tracedraw_core::geometry::PathEl::LineTo(c[2]),
                tracedraw_core::geometry::PathEl::LineTo(c[3]),
                tracedraw_core::geometry::PathEl::ClosePath,
            ])),
            None => paths.push(s.page_path_after(t)),
        },
        // A text fitted to a path stays on it, its letters scaled on
        // release (#2962): the outline shows them there, not the text and
        // its path scaled away from the curve (#5929).
        None if app.resizes_fitted_text(s.id, t, &app.selection) => {
            match app.fitted_text_after(s.id, t) {
                Some(after) => paths.push(after.page_path()),
                None => paths.push(s.page_path_after(t)),
            }
        }
        None if holds_outline_warp(&moved) => warped_outlines(&moved, &mut paths),
        None => paths.push(s.page_path_after(t)),
    }
    symmetry_copy_paths(&moved, app.symmetry_edit, &mut paths);
    paths
}

/// Whether `s` or an object inside it is reshaped by an outline warp.
fn holds_outline_warp(s: &tracedraw_core::Shape) -> bool {
    s.has_outline_warp()
        || matches!(&s.kind, ShapeKind::Group { children } if children.iter().any(holds_outline_warp))
}

/// The page outlines of `s` (in page space) as its outline warps shape
/// them, object by object inside a group.
fn warped_outlines(s: &tracedraw_core::Shape, out: &mut Vec<BezPath>) {
    if let ShapeKind::Group { children } = &s.kind {
        for c in children {
            let mut c = c.clone();
            c.transform_by(s.transform);
            warped_outlines(&c, out);
        }
        return;
    }
    let warped = s
        .has_outline_warp()
        .then(|| tracedraw_core::live::outline_warp(s))
        .flatten()
        .map(|w| s.transform * w.apply(&s.local_path()));
    out.push(warped.unwrap_or_else(|| s.page_path()));
}

/// A fitted text dragged along its path: its letters where they would go,
/// outlined in blue, the line they would stand on dashed, and the
/// distance from the path and offset along it by the pointer.
fn draw_along_path(app: &App, painter: &Painter, start: Point, current: Point) {
    let Some((letters, line)) = app.along_path_preview(start, current) else {
        return;
    };
    let halo = EStroke::new(3.0, Color32::from_white_alpha(220));
    let stroke = EStroke::new(1.0, Tokens::DRAG_OUTLINE);
    for (mut pts, closed) in flatten(&letters, &app.view) {
        if closed {
            if let Some(first) = pts.first().copied() {
                pts.push(first);
            }
        }
        painter.add(egui::Shape::line(pts.clone(), halo));
        painter.add(egui::Shape::line(pts, stroke));
    }
    for (pts, _) in flatten(&line, &app.view) {
        dashed_polyline(painter, &pts, stroke, 4.0, 3.0);
    }
    // The text's middle held on one of the path's centres (#6488).
    if let Some(mark) = app.along_path_centre_mark(start, current) {
        let at = app.view.to_screen(mark);
        let red = Color32::from_rgb(220, 30, 30);
        painter.circle_stroke(at, 5.0, EStroke::new(3.0, Color32::from_white_alpha(220)));
        painter.circle_stroke(at, 5.0, EStroke::new(1.5, red));
        painter.line_segment(
            [at - egui::vec2(8.0, 0.0), at + egui::vec2(8.0, 0.0)],
            EStroke::new(1.0, red),
        );
        painter.line_segment(
            [at - egui::vec2(0.0, 8.0), at + egui::vec2(0.0, 8.0)],
            EStroke::new(1.0, red),
        );
    }
    if let Some(ft) = app.along_path_settings(start, current) {
        let u = app.units;
        let text = format!(
            "{}: {:.2} {u}   {}: {:.2} {u}",
            crate::i18n::tr("toolbar.path_distance"),
            u.from_mm(ft.on_path.distance),
            crate::i18n::tr("toolbar.path_offset"),
            u.from_mm(ft.on_path.offset),
            u = u.short()
        );
        painter.text(
            app.view.to_screen(current) + egui::vec2(14.0, 14.0),
            egui::Align2::LEFT_TOP,
            text,
            egui::FontId::proportional(11.0),
            Tokens::DRAG_OUTLINE,
        );
    }
}

/// The path the Text tool would start a text on at `p`, outlined in the
/// drag colour, with a word by the pointer saying what a click does.
fn draw_text_tool_path_hover(app: &App, painter: &Painter, p: Point) {
    let Some(id) = app.text_tool_path_at(p) else {
        draw_text_tool_inside_hover(app, painter, p);
        return;
    };
    let Some(s) = app.doc().find_shape(id) else {
        return;
    };
    let path = s.page_path();
    for (pts, closed) in flatten(&path, &app.view) {
        if pts.len() > 1 {
            haloed_polyline(painter, &pts, closed, Tokens::DRAG_OUTLINE);
        }
    }
    painter.text(
        app.view.to_screen(p) + egui::vec2(12.0, 14.0),
        egui::Align2::LEFT_TOP,
        crate::i18n::tr("canvas.type_along_path"),
        egui::FontId::proportional(11.0),
        Tokens::DRAG_OUTLINE,
    );
}

/// The closed shape a Text tool click would type inside (D#3238, with
/// the option on), outlined in the drag colour, with a word by the
/// pointer saying so.
fn draw_text_tool_inside_hover(app: &App, painter: &Painter, p: Point) {
    let Some(id) = app.text_tool_inside_at(p) else {
        return;
    };
    let Some(s) = app.doc().find_shape(id) else {
        return;
    };
    for (pts, closed) in flatten(&s.page_path(), &app.view) {
        if pts.len() > 1 {
            haloed_polyline(painter, &pts, closed, Tokens::DRAG_OUTLINE);
        }
    }
    painter.text(
        app.view.to_screen(p) + egui::vec2(12.0, 14.0),
        egui::Align2::LEFT_TOP,
        crate::i18n::tr("canvas.type_inside_shape"),
        egui::FontId::proportional(11.0),
        Tokens::DRAG_OUTLINE,
    );
}

/// Fit Text to Path waiting for its path, the pointer near one: the
/// selected text where a click puts it, outlined in blue, the line it
/// stands on dashed, a dashed line from the path to the pointer with the
/// distance, and a red mark where the text begins.
fn draw_text_path_preview(app: &App, painter: &Painter, p: Point) {
    let Some(pv) = app.text_path_preview(p) else {
        return;
    };
    let view = &app.view;
    let halo = EStroke::new(3.0, Color32::from_white_alpha(220));
    let stroke = EStroke::new(1.0, Tokens::DRAG_OUTLINE);
    for (mut pts, closed) in flatten(&pv.letters, view) {
        if closed {
            if let Some(first) = pts.first().copied() {
                pts.push(first);
            }
        }
        painter.add(egui::Shape::line(pts.clone(), halo));
        painter.add(egui::Shape::line(pts, stroke));
    }
    for (pts, _) in flatten(&pv.line, view) {
        dashed_polyline(painter, &pts, stroke, 4.0, 3.0);
    }
    let (near, at) = (view.to_screen(pv.nearest), view.to_screen(p));
    dashed_polyline(painter, &[near, at], stroke, 4.0, 3.0);
    let u = app.units;
    painter.text(
        at + egui::vec2(6.0, 4.0),
        egui::Align2::LEFT_TOP,
        format!("{:.2} {}", u.from_mm(pv.distance), u.short()),
        egui::FontId::proportional(11.0),
        Tokens::DRAG_OUTLINE,
    );
    let (sp, dir) = pv.start;
    let c = view.to_screen(sp);
    // Across the line, as long either side.
    let n = egui::vec2(-dir.y as f32, dir.x as f32);
    painter.line_segment(
        [c - n * 9.0, c + n * 9.0],
        EStroke::new(2.0, Color32::from_rgb(0xE0, 0x20, 0x20)),
    );
}

/// One clip frame selected: the outlines of what it holds, a thin dashed
/// line out past the frame too, so where the contents sit inside it can
/// be seen while the frame is placed or its contents edited (#3804).
fn draw_clip_contents_outline(app: &App, painter: &Painter, preview: Option<Affine>) {
    // Options > Display > Dashed outline of clip frame contents.
    if !app.settings.clip_contents_outline {
        return;
    }
    let shapes = app.selected_rc();
    let [s] = shapes.as_slice() else {
        return;
    };
    let ShapeKind::ClipFrame { contents, .. } = &s.kind else {
        return;
    };
    let t = preview.unwrap_or(Affine::IDENTITY) * s.transform;
    let line = EStroke::new(1.0, Tokens::DRAG_OUTLINE.gamma_multiply(0.8));
    for c in contents {
        let mut c = c.clone();
        c.transform_by(t);
        for (mut pts, closed) in flatten(&c.page_path(), &app.view) {
            if closed {
                if let Some(first) = pts.first().copied() {
                    pts.push(first);
                }
            }
            painter.extend(egui::Shape::dashed_line(&pts, line, 4.0, 3.0));
        }
    }
}

/// One clip frame selected, with Options > Display > the frame's own
/// outline on: the frame's shape as a solid line over its contents, so
/// its edge shows over a picture inside it (#3804).
fn draw_clip_frame_outline(app: &App, painter: &Painter, preview: Option<Affine>) {
    if !app.settings.clip_frame_outline {
        return;
    }
    let shapes = app.selected_rc();
    let [s] = shapes.as_slice() else {
        return;
    };
    let ShapeKind::ClipFrame { frame, .. } = &s.kind else {
        return;
    };
    let mut f = (**frame).clone();
    f.transform_by(preview.unwrap_or(Affine::IDENTITY) * s.transform);
    let halo = EStroke::new(3.0, Color32::from_white_alpha(170));
    let line = EStroke::new(1.0, Color32::from_rgb(0, 120, 215));
    for (mut pts, closed) in flatten(&f.page_path(), &app.view) {
        if closed {
            if let Some(first) = pts.first().copied() {
                pts.push(first);
            }
        }
        painter.add(egui::Shape::line(pts.clone(), halo));
        painter.add(egui::Shape::line(pts, line));
    }
}

fn draw_selection(app: &App, painter: &Painter, preview: Option<Affine>) {
    if app
        .curve
        .as_ref()
        .and_then(|curve| curve.continues)
        .is_some()
    {
        return;
    }
    let shapes = app.selected_rc();
    // Objects hidden by their eye and chosen in the Objects docker show
    // no handles on the drawing: nothing there can be dragged (#6826).
    if shapes.is_empty() || app.selection_all_hidden() {
        return;
    }
    let view = &app.view;
    // What the objects draw (live effects included), moved by the
    // transform being previewed.
    let bounds = app
        .selected_bounds()
        .iter()
        .map(|&b| match preview {
            Some(t) => t.transform_rect_bbox(b),
            None => b,
        })
        .reduce(|a, b| a.union(b))
        .unwrap_or(Rect::ZERO);
    let r = view.rect_to_screen(bounds);

    if app.tool == Tool::Shape {
        draw_nodes(app, painter);
        return;
    }
    // The key object (#5033): a second, heavier box just outside it.
    if preview.is_none() && app.tool == Tool::Pick {
        if let Some(s) = app.key_object_in_selection().and_then(|k| app.doc().find_shape(k)) {
            let kr = view.rect_to_screen(app.align_box(s)).expand(3.0);
            painter.rect_stroke(
                kr,
                0.0,
                EStroke::new(2.0, Tokens::SELECTION),
                egui::StrokeKind::Outside,
            );
        }
    }
    // The Common Shapes tool shows the handles of the selected shapes it
    // drew, which it drags as the Shape tool does (#4045).
    if app.tool == Tool::CommonShapes && app.text_edit.is_none() {
        let prefs = app.settings.nodes;
        let [r, g, b] = prefs.main_rgb;
        let main = Color32::from_rgb(r, g, b);
        for s in app.shape_tool_shapes() {
            if crate::shape_tool::shows_handles(&s) {
                draw_adjust_handles(painter, view, &s, prefs.size.px(), main, main);
            }
        }
    }
    // The Mesh Fill tool's box or freehand loop over mesh nodes.
    if matches!(app.tool, Tool::MeshFill | Tool::Envelope) {
        draw_node_marquees(app, painter);
    }
    // While text is typed or edited only the text and its cursor show;
    // the handles come back when editing ends.
    if app.text_edit.is_some() {
        return;
    }
    // The Envelope tool shows the frames instead (`ui::envelope_ui`), the
    // Mesh Fill tool the grids.
    if matches!(app.tool, Tool::Envelope | Tool::MeshFill) {
        return;
    }
    // Options > Display > Hide bounding box for curve tools.
    if app.settings.hide_bbox_curve_tools
        && matches!(
            app.tool,
            Tool::Freehand
                | Tool::TwoPointLine
                | Tool::Bezier
                | Tool::Pen
                | Tool::BSpline
                | Tool::CurvaturePen
                | Tool::Polyline
                | Tool::ThreePointCurve
                | Tool::ShapeRecognition
                | Tool::BrushStrokes
                | Tool::PainterlyBrush
        )
    {
        return;
    }

    // Every tool shows the selection handles and the centre marker right
    // after a shape is drawn; only the Pick tools switch to the rotate and
    // skew arrows.
    let pick = matches!(
        app.tool,
        Tool::Pick | Tool::FreeformPick | Tool::InteractiveFill | Tool::Text
    );
    // A drop shadow chosen on its own: its box, to its feathered edge,
    // and not the object's (#2545). The box has no handles: they did
    // nothing, and a drag on the shadow moves it (#2711).
    if let Some(shadow) = app.picked_shadow_bounds().filter(|_| pick) {
        let r = view.rect_to_screen(shadow);
        painter.rect_stroke(
            r,
            0.0,
            EStroke::new(1.0, Color32::from_rgb(0, 120, 215)),
            epaint::StrokeKind::Middle,
        );
        return;
    }
    if pick {
        draw_clip_contents_outline(app, painter, preview);
        draw_clip_frame_outline(app, painter, preview);
    }
    if app.rotate_mode && pick {
        // Rotation arrows at corners, skew arrows at edges, the centre of
        // rotation (it can be moved).
        let c = app
            .rotation_center()
            .map(|c| app.view.to_screen(c))
            .unwrap_or(r.center());
        // The centre of rotation: a ring with a dot, black on a white
        // edge so it shows on a dark drawing (#1664).
        painter.circle_stroke(c, 8.0, EStroke::new(4.0, Color32::WHITE));
        painter.circle_filled(c, 3.0, Color32::WHITE);
        painter.circle_stroke(c, 8.0, EStroke::new(2.0, Color32::BLACK));
        painter.circle_filled(c, 2.0, Color32::BLACK);
        let ink = handle_ink(app, &shapes);
        for (h, p) in app.handle_positions(bounds) {
            draw_rotate_handle(painter, p, h, ink);
        }
    } else {
        // Eight square handles just outside the selection box, which has
        // no frame of its own, so the objects' outlines stay in view.
        // Objects chosen inside a group show round handles.
        let nested = app.selection_nested();
        let size = app.handle_size();
        // Black with a white edge, so they show on a dark drawing (#670).
        let edge = EStroke::new(1.0, Color32::WHITE);
        let ink = handle_ink(app, &shapes);
        for (_, p) in app.handle_positions(bounds) {
            if nested {
                painter.circle(p, size / 2.0 + 0.5, ink, edge);
            } else {
                painter.rect(
                    ERect::from_center_size(p, egui::vec2(size, size)),
                    0.0,
                    ink,
                    edge,
                    epaint::StrokeKind::Outside,
                );
            }
        }
    }
    // Node marks: for one selected shape show every node, so the points
    // that define its outline are visible. For multiple shapes retain the
    // first-node marks used to tell the objects apart (#1145).
    if matches!(app.tool, Tool::Pick | Tool::FreeformPick) {
        for p in pick_node_marks(&shapes, app.settings.nodes.mark_every_node) {
            let p = view.to_screen(match preview {
                Some(t) => t * p,
                None => p,
            });
            painter.rect(
                ERect::from_center_size(p, egui::vec2(5.0, 5.0)),
                0.0,
                Color32::WHITE,
                EStroke::new(1.0, Tokens::HANDLE),
                epaint::StrokeKind::Inside,
            );
        }
    }
    // Hint "x" in the centre: the move marker (rotate mode shows the
    // centre of rotation instead).
    if app.rotate_mode && pick {
        return;
    }
    let c = r.center();
    painter.line_segment(
        [c - egui::vec2(4.0, 4.0), c + egui::vec2(4.0, 4.0)],
        EStroke::new(1.0, Tokens::HANDLE),
    );
    painter.line_segment(
        [c - egui::vec2(4.0, -4.0), c + egui::vec2(4.0, -4.0)],
        EStroke::new(1.0, Tokens::HANDLE),
    );
}

/// The most marks the Pick tool shows on a selection: past that they
/// would cover the drawing (and take long to draw), so none show.
const PICK_NODE_MARKS_MAX: usize = 1000;

/// Where the Pick tool marks the selected `shapes` (#1145), in page
/// space: [`pick_node_marks_every`] when Options > Nodes and Handles >
/// "Mark every node of one selected object" is on (#3258), else
/// [`pick_node_marks_first`], as before.
pub(crate) fn pick_node_marks(shapes: &[tracedraw_core::Shape], every: bool) -> Vec<Point> {
    if every {
        pick_node_marks_every(shapes)
    } else {
        pick_node_marks_first(shapes)
    }
}

/// The marks with the option on (#3258). A single object shows all its nodes; a multiple selection shows
/// one first-node mark per object. Bitmaps use their corners and clip
/// frames use their frame's nodes, without marking their contents. Groups,
/// texts and other objects without nodes show none; selections with more
/// than [`PICK_NODE_MARKS_MAX`] marks show none.
pub(crate) fn pick_node_marks_every(shapes: &[tracedraw_core::Shape]) -> Vec<Point> {
    let mut out = Vec::new();
    let limit = if shapes.len() == 1 {
        PICK_NODE_MARKS_MAX + 1
    } else {
        1
    };
    for s in shapes {
        let mut s = s;
        let mut parent = Affine::IDENTITY;
        while let ShapeKind::ClipFrame { frame, .. } = &s.kind {
            parent = parent * s.transform;
            s = frame;
        }
        let transform = parent * s.transform;
        match &s.kind {
            // A formula is set like a text: no marks, the letters' nodes
            // would cover it (#4453).
            ShapeKind::Path { .. } if crate::formula::FormulaSpec::of_shape(s).is_some() => {}
            // One mark an object: the first node, read without listing
            // every node of a long curve (#4928).
            ShapeKind::Path { path, .. } if s.spline.is_none() && limit == 1 => {
                out.extend(tracedraw_core::nodes::first_node_pos(path).map(|p| transform * p));
            }
            ShapeKind::Path { path, .. } if s.spline.is_none() => {
                out.extend(
                    tracedraw_core::nodes::nodes(path)
                        .into_iter()
                        .take(limit)
                        .map(|n| transform * n.pos),
                );
            }
            ShapeKind::Bitmap { rect, .. } => {
                out.extend(
                    [
                        Point::new(rect.x0, rect.y1),
                        Point::new(rect.x1, rect.y1),
                        Point::new(rect.x0, rect.y0),
                        Point::new(rect.x1, rect.y0),
                    ]
                    .into_iter()
                    .take(limit)
                    .map(|p| transform * p),
                );
            }
            _ => {
                out.extend(
                    crate::kind_nodes::nodes(s)
                        .into_iter()
                        .take(limit)
                        .map(|(_, p)| parent * p),
                );
            }
        }
        if out.len() > PICK_NODE_MARKS_MAX {
            return Vec::new();
        }
    }
    out
}

/// The default marks (#1145), in page space: the first node of each subpath of a curve, and the first node
/// of a rectangle (its first corner), an ellipse (its start), a polygon
/// or a B-spline. Groups, texts, pictures and other objects show none;
/// nor does a selection of more than [`PICK_NODE_MARKS_MAX`] subpaths.
pub(crate) fn pick_node_marks_first(shapes: &[tracedraw_core::Shape]) -> Vec<Point> {
    let mut out = Vec::new();
    for s in shapes {
        match &s.kind {
            ShapeKind::Path { path, .. } if s.spline.is_none() => {
                // The subpath starts are the MoveTo points: no list of
                // every node of a long curve is made (#4928).
                out.extend(
                    tracedraw_core::nodes::start_points(path)
                        .take(PICK_NODE_MARKS_MAX + 1 - out.len())
                        .map(|p| s.transform * p),
                );
            }
            _ => out.extend(crate::kind_nodes::nodes(s).first().map(|(_, p)| *p)),
        }
        if out.len() > PICK_NODE_MARKS_MAX {
            return Vec::new();
        }
    }
    out
}

/// A rotate mode handle at `p`: a curved double arrow around each
/// corner, a straight double arrow along each side (sideways at the top
/// and bottom, up and down at the left and right). Black, 2 points thick,
/// with solid heads, over a white edge so it shows on a dark drawing
/// (#1664).
fn draw_rotate_handle(painter: &Painter, p: Pos2, h: Handle, ink: Color32) {
    draw_rotate_arrows(
        painter,
        p,
        h,
        Color32::WHITE,
        4.0,
        EStroke::new(1.5, Color32::WHITE),
    );
    draw_rotate_arrows(painter, p, h, ink, 2.0, EStroke::NONE);
}

/// The blue of the selection handles of symbol instances (#5163).
pub(crate) const SYMBOL_HANDLE: Color32 = Color32::from_rgb(0, 102, 204);

/// The colour of the selection handles: black, or blue when every
/// selected object is a symbol instance and Customization > Appearance asks for
/// it (#5163), so a symbol is told apart from a plain object at a glance.
fn handle_ink(app: &App, shapes: &[tracedraw_core::Shape]) -> Color32 {
    let symbols = app.settings.symbol_handles_blue
        && !shapes.is_empty()
        && shapes
            .iter()
            .all(|s| matches!(s.kind, ShapeKind::SymbolInstance { .. }));
    if symbols {
        SYMBOL_HANDLE
    } else {
        Color32::BLACK
    }
}

/// One pass of [`draw_rotate_handle`]: its arrows in `ink`, `width` thick,
/// the heads with an `edge`.
fn draw_rotate_arrows(
    painter: &Painter,
    p: Pos2,
    h: Handle,
    ink: Color32,
    width: f32,
    edge: EStroke,
) {
    let stroke = EStroke::new(width, ink);
    // A solid head with its tip at `tip`, pointing along `dir`.
    let head = |tip: Pos2, dir: egui::Vec2| {
        let d = dir.normalized();
        let n = egui::vec2(-d.y, d.x);
        epaint::PathShape::convex_polygon(
            vec![tip, tip - d * 4.5 + n * 3.0, tip - d * 4.5 - n * 3.0],
            ink,
            edge,
        )
    };
    if h.is_corner() {
        // Which way the corner points (screen y grows downwards).
        let (sx, sy): (f32, f32) = match h {
            Handle::NE => (1.0, -1.0),
            Handle::NW => (-1.0, -1.0),
            Handle::SE => (1.0, 1.0),
            _ => (-1.0, 1.0),
        };
        // A quarter circle bulging out of the corner, its centre half a
        // radius in from `p` on each axis.
        let radius = 13.0;
        let centre = p - egui::vec2(sx, sy) * (radius / 2.0);
        let base = sy.atan2(sx);
        let (a0, a1) = (
            base - std::f32::consts::FRAC_PI_4,
            base + std::f32::consts::FRAC_PI_4,
        );
        let at = |a: f32| centre + egui::vec2(a.cos(), a.sin()) * radius;
        // The arc stops short of its ends, where the heads take over.
        let trim = 3.5 / radius;
        let arc: Vec<Pos2> = (0..=12)
            .map(|i| at(a0 + trim + (a1 - a0 - 2.0 * trim) * i as f32 / 12.0))
            .collect();
        painter.add(epaint::PathShape::line(arc, stroke));
        // Each head points on along the turn.
        let tangent = |a: f32| egui::vec2(-a.sin(), a.cos());
        painter.add(head(at(a1), tangent(a1)));
        painter.add(head(at(a0), -tangent(a0)));
    } else {
        let d = if matches!(h, Handle::N | Handle::S) {
            egui::vec2(8.0, 0.0)
        } else {
            egui::vec2(0.0, 8.0)
        };
        let u = d.normalized() * 4.0;
        painter.line_segment([p - d + u, p + d - u], stroke);
        painter.add(head(p + d, d));
        painter.add(head(p - d, -d));
    }
}

/// The shade over selected characters of a text being edited: a
/// see-through grey, so coloured letters keep their colour under it, dark
/// enough to stand out on the white page (#632).
pub(crate) const TEXT_SELECTION: Color32 = Color32::from_rgba_premultiplied(40, 40, 40, 150);

/// The caret's strokes, drawn in order: a white edge, then the black bar.
pub(crate) const TEXT_CARET: [EStroke; 2] = [
    EStroke {
        width: 3.5,
        color: Color32::WHITE,
    },
    EStroke {
        width: 1.5,
        color: Color32::BLACK,
    },
];

/// A text that does not fit: its frame is red.
const OVERFLOW_RED: Color32 = Color32::from_rgb(220, 30, 30);

/// The colour of a paragraph frame's dashed line: red when its text does
/// not fit, black while it is being edited, blue while selected, else
/// grey (Text > Show Text Frames).
pub(crate) fn text_frame_color(f: &crate::text_frames::ShownFrame) -> Color32 {
    if f.overflow {
        OVERFLOW_RED
    } else if f.editing {
        Color32::BLACK
    } else if f.chosen {
        Tokens::SELECTION
    } else {
        Color32::from_gray(150)
    }
}

/// The flow tab of a frame whose bottom edge runs from `a` to `b` on
/// screen: hanging under its middle, below the bottom handle of the
/// selection (it sat under that handle, so dragging the frame taller
/// started a text link instead, #503).
/// `handle` is the selection handles' size (`App::handle_size`): the tab
/// hangs 3.5 points below the handle's far edge.
pub fn flow_tab_rect(a: Pos2, b: Pos2, handle: f32) -> ERect {
    let mid = a + (b - a) * 0.5;
    let top = handle + 3.5;
    ERect::from_min_size(mid + egui::vec2(-6.0, top), egui::vec2(12.0, 9.0))
}

/// The top tab of a frame whose top edge runs from `a` to `b` on screen:
/// over its middle, above the top handle of the selection, as the flow
/// tab hangs under the bottom edge. A click on it says which frame's text
/// flows into this one.
pub fn flow_in_tab_rect(a: Pos2, b: Pos2, handle: f32) -> ERect {
    let mid = a + (b - a) * 0.5;
    let gap = handle + 3.5;
    ERect::from_min_size(mid + egui::vec2(-6.0, -gap - 9.0), egui::vec2(12.0, 9.0))
}

/// Two small chain links in the middle of a tab: the frame flows on (or,
/// on a top tab, text flows into it).
fn tab_links(painter: &Painter, tab: ERect, ink: Color32) {
    let c = tab.center();
    for dx in [-2.0, 2.0] {
        painter.rect_stroke(
            ERect::from_center_size(c + egui::vec2(dx, 0.0), egui::vec2(4.0, 3.0)),
            1.0,
            EStroke::new(1.0, ink),
            epaint::StrokeKind::Inside,
        );
    }
}

/// While a link waits for its second click: a dashed line from the tab it
/// came from to the pointer.
fn draw_pending_text_link(app: &App, painter: &Painter, pointer: Option<Pos2>) {
    let (Some(from), Some(to)) = (app.text_link_origin(), pointer) else {
        return;
    };
    painter.extend(egui::Shape::dashed_line(
        &[from, to],
        EStroke::new(1.0, Tokens::SELECTION),
        5.0,
        3.0,
    ));
    painter.circle_filled(from, 2.5, Tokens::SELECTION);
}

/// A measure being typed while drawing (#6290), in a small box beside
/// the pointer, with the drawing's unit when none was typed.
fn draw_typed_measure(app: &App, painter: &Painter) {
    if !app.typing_measure() {
        return;
    }
    let Some(at) = app.pointer_page.map(|p| app.view.to_screen(p)) else {
        return;
    };
    let text = format!("{} ({})", app.typed_measure.replace('\t', "; "), app.units.id());
    let galley = painter.layout_no_wrap(
        text,
        egui::FontId::proportional(12.0),
        Color32::BLACK,
    );
    let pos = at + egui::vec2(16.0, 16.0);
    let r = ERect::from_min_size(pos, galley.size()).expand2(egui::vec2(5.0, 3.0));
    painter.rect(
        r,
        3.0,
        Color32::from_rgb(255, 255, 225),
        EStroke::new(1.0, Color32::from_gray(90)),
        epaint::StrokeKind::Inside,
    );
    painter.galley(pos, galley, Color32::BLACK);
}

/// The hint an empty paragraph text frame shows on screen, in grey in
/// the middle of the frame: what to do with it. Only where the frame is
/// large enough on screen to hold it; never printed or exported, as the
/// frame's dashed line is not (#2524).
fn draw_empty_frame_hint(painter: &Painter, pts: &[Pos2]) {
    let rect = ERect::from_points(pts).shrink(4.0);
    if !rect.is_finite() || rect.width() < 60.0 || rect.height() < 14.0 {
        return;
    }
    let galley = painter.layout(
        crate::i18n::tr("canvas.empty_text_frame_hint"),
        egui::FontId::proportional(12.0),
        Color32::from_gray(140),
        rect.width(),
    );
    if galley.size().y > rect.height() {
        return;
    }
    let at = rect.center() - galley.size() / 2.0;
    painter
        .with_clip_rect(rect.intersect(painter.clip_rect()))
        .galley(at, galley, Color32::from_gray(140));
}

/// Paragraph text frames: dashed lines in the colour `text_frame_color`
/// gives.
fn draw_text_frames(app: &App, painter: &Painter, preview: Option<Affine>) {
    // A text that does not fit: red, with a tab holding a down arrow
    // below the frame's middle.
    let red = OVERFLOW_RED;
    // Only the frames the window shows, with room for their flow tabs
    // and the empty frame's hint (#5466).
    let reach = 3.0 * app.handle_size() + 24.0;
    let seen = app
        .view
        .visible_page_rect(painter.clip_rect().expand(reach));
    for f in app.shown_text_frames_in(preview, Some(seen)) {
        let mut pts: Vec<Pos2> = f.corners.iter().map(|p| app.view.to_screen(*p)).collect();
        pts.push(pts[0]);
        let color = text_frame_color(&f);
        match &f.outline {
            // Along the shape the lines stay inside (#6381).
            Some(parts) => {
                for part in parts {
                    let line: Vec<Pos2> = part.iter().map(|p| app.view.to_screen(*p)).collect();
                    painter.extend(egui::Shape::dashed_line(
                        &line,
                        EStroke::new(1.0, color),
                        4.0,
                        3.0,
                    ));
                }
            }
            None => painter.extend(egui::Shape::dashed_line(
                &pts,
                EStroke::new(1.0, color),
                4.0,
                3.0,
            )),
        }
        if f.empty_hint {
            draw_empty_frame_hint(painter, &pts);
        }
        // The flow tab under the bottom edge's middle: a down arrow when
        // the text does not fit, two links when it flows on, empty on a
        // picked frame; a click on it says where the text flows on.
        if f.overflow || f.chosen {
            let tab = flow_tab_rect(pts[0], pts[1], app.handle_size());
            let ink = if f.overflow { red } else { color };
            painter.rect(
                tab,
                0.0,
                Color32::WHITE,
                EStroke::new(1.0, ink),
                epaint::StrokeKind::Inside,
            );
            let c = tab.center();
            if f.overflow {
                painter.add(epaint::PathShape::convex_polygon(
                    vec![
                        c + egui::vec2(-3.0, -2.0),
                        c + egui::vec2(3.0, -2.0),
                        c + egui::vec2(0.0, 2.5),
                    ],
                    red,
                    EStroke::NONE,
                ));
            } else if f.linked {
                tab_links(painter, tab, ink);
            }
        }
        // The top tab over the top edge's middle on a picked frame: two
        // links when another frame flows into it, else empty; a click on
        // an empty one says which frame flows in.
        if f.chosen {
            let tab = flow_in_tab_rect(pts[3], pts[2], app.handle_size());
            painter.rect(
                tab,
                0.0,
                Color32::WHITE,
                EStroke::new(1.0, color),
                epaint::StrokeKind::Inside,
            );
            if f.receives {
                tab_links(painter, tab, color);
            }
        }
    }
}

/// While a clip frame's contents are edited, its frame's outline shows
/// all the time in its own colour (orange dashes over white), so the
/// contents, mostly larger than it, can be placed where it shows them
/// (#4227).
fn draw_edited_clip_frame(app: &App, painter: &Painter) {
    if !app.editing_clip_contents() {
        return;
    }
    let Some(frame) = app
        .clip_frame_edit
        .as_ref()
        .and_then(|(f, _)| app.doc().shape_on_page(*f))
    else {
        return;
    };
    let orange = Color32::from_rgb(0xFF, 0x7A, 0x00);
    for (pts, closed) in flatten(&frame.page_path(), &app.view) {
        if pts.len() < 2 {
            continue;
        }
        let mut pts = pts;
        if closed {
            pts.push(pts[0]);
        }
        painter.add(egui::Shape::line(pts.clone(), EStroke::new(3.0, Color32::WHITE)));
        painter.extend(egui::Shape::dashed_line(&pts, EStroke::new(1.5, orange), 6.0, 4.0));
    }
}

/// A symbol edited in place: a box around its objects, so the one being
/// edited reads apart from its other instances (#5088).
fn draw_symbol_in_place_box(app: &App, painter: &Painter) {
    if !app.symbol_edit_in_place() {
        return;
    }
    let Some(b) = app
        .clip_edit_contents()
        .iter()
        .filter_map(|id| app.doc().find_shape(*id).map(|s| s.bounds()))
        .reduce(|a, b| a.union(b))
    else {
        return;
    };
    let pad = 6.0 / app.view.zoom.max(0.01) as f64;
    let b = b.inflate(pad, pad);
    let corners = [
        Point::new(b.x0, b.y0),
        Point::new(b.x1, b.y0),
        Point::new(b.x1, b.y1),
        Point::new(b.x0, b.y1),
        Point::new(b.x0, b.y0),
    ];
    let pts: Vec<Pos2> = corners.iter().map(|p| app.view.to_screen(*p)).collect();
    let orange = Color32::from_rgb(0xFF, 0x7A, 0x00);
    painter.add(egui::Shape::line(pts.clone(), EStroke::new(3.0, Color32::WHITE)));
    painter.extend(egui::Shape::dashed_line(&pts, EStroke::new(1.5, orange), 6.0, 4.0));
}

/// Positions in an immutable document revision, not copies of the shapes.
#[derive(Default)]
pub(crate) struct CanvasMarkers {
    key: Option<(u64, u64, tracedraw_core::PageId)>,
    text: Vec<(usize, usize)>,
    clips: Vec<(usize, usize)>,
}

#[cfg(test)]
thread_local! {
    /// How many times a canvas marker index was built on this thread.
    pub(crate) static MARKER_BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl App {
    pub(crate) fn for_canvas_marker(&self, text: bool, mut visit: impl FnMut(&tracedraw_core::Shape)) {
        let Ok(page) = self.doc().page(self.page) else {
            return;
        };
        let key = (self.engine.instance(), self.engine.revision(), self.page);
        let mut index = self.canvas_markers.borrow_mut();
        // Typing in one text, dragging one curve's node or painting one
        // object keeps every object in its slot: the index stands (#6076).
        if let Some((instance, revision, page)) = index.key {
            if instance == key.0 && page == key.2 && self.engine.slots_unchanged_since(revision) {
                index.key = Some(key);
            }
        }
        if index.key != Some(key) {
            index.key = Some(key);
            #[cfg(test)]
            MARKER_BUILDS.with(|n| n.set(n.get() + 1));
            index.text.clear();
            index.clips.clear();
            for (layer, l) in page.layers.iter().enumerate().filter(|(_, l)| l.visible) {
                for (i, s) in l.shapes.iter().enumerate().filter(|(_, s)| s.visible) {
                    match &s.kind {
                        ShapeKind::Text { frame: Some(_), on_path: None, .. } => {
                            index.text.push((layer, i));
                        }
                        ShapeKind::ClipFrame { contents, .. } if contents.is_empty() => {
                            index.clips.push((layer, i));
                        }
                        _ => {}
                    }
                }
            }
        }
        let entries = if text { &index.text } else { &index.clips };
        for &(layer, i) in entries {
            if let Some(shape) = page.layers.get(layer).and_then(|l| l.shapes.get(i)) {
                visit(shape);
            }
        }
    }
}

/// Empty clip frames show two grey diagonals on screen (Options >
/// Clip Frames > Show lines in empty clip frames).
fn draw_empty_clip_frames(app: &App, painter: &Painter) {
    if !app.settings.clip_frame.empty_lines {
        return;
    }
    let stroke = EStroke::new(1.0, Color32::from_gray(160));
    let isolated = app.symbol_clean_sheet();
    app.for_canvas_marker(false, |s| {
        if isolated && app.outside_clip_edit(s.id) {
            return;
        }
        for (a, b) in empty_frame_marks(&s.page_path(), 0.25 / app.view.zoom.max(0.05) as f64) {
            painter.line_segment([app.view.to_screen(a), app.view.to_screen(b)], stroke);
        }
    });
}

/// The two diagonals of an empty clip frame's box, kept to the parts that
/// lie inside its outline (page space, `tol` the flattening tolerance in
/// mm): drawn corner to corner, they ran out of an ellipse, a star or a
/// curve and made the frame look bigger than it is (#2702).
pub(crate) fn empty_frame_marks(path: &BezPath, tol: f64) -> Vec<(Point, Point)> {
    use kurbo::Shape as _;
    let r = path.bounding_box();
    if !(r.width() > 0.0 && r.height() > 0.0) {
        return Vec::new();
    }
    // The outline's straight pieces, closed per subpath.
    let mut segs: Vec<(Point, Point)> = Vec::new();
    let (mut first, mut last) = (None::<Point>, None::<Point>);
    let close = |first: &mut Option<Point>, last: &mut Option<Point>, segs: &mut Vec<_>| {
        if let (Some(f), Some(l)) = (*first, *last) {
            if f != l {
                segs.push((l, f));
            }
        }
        *first = None;
        *last = None;
    };
    kurbo::flatten(
        path.elements().iter().copied(),
        tol.max(1e-4),
        &mut |el| match el {
            PathEl::MoveTo(p) => {
                close(&mut first, &mut last, &mut segs);
                first = Some(p);
                last = Some(p);
            }
            PathEl::LineTo(p) => {
                if let Some(l) = last {
                    segs.push((l, p));
                }
                last = Some(p);
            }
            PathEl::ClosePath => close(&mut first, &mut last, &mut segs),
            _ => {}
        },
    );
    close(&mut first, &mut last, &mut segs);
    let mut out: Vec<(Point, Point)> = Vec::new();
    for (a, b) in [
        (Point::new(r.x0, r.y0), Point::new(r.x1, r.y1)),
        (Point::new(r.x1, r.y0), Point::new(r.x0, r.y1)),
    ] {
        let d = b - a;
        // Where the diagonal crosses the outline, as fractions of it.
        let mut ts = vec![0.0, 1.0];
        for &(p, q) in &segs {
            let e = q - p;
            let den = d.x * e.y - d.y * e.x;
            if den.abs() < 1e-12 {
                continue;
            }
            let w = p - a;
            let t = (w.x * e.y - w.y * e.x) / den;
            let u = (w.x * d.y - w.y * d.x) / den;
            if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u) {
                ts.push(t);
            }
        }
        ts.sort_by(f64::total_cmp);
        ts.dedup_by(|x, y| (*x - *y).abs() < 1e-9);
        for w in ts.windows(2) {
            let (t0, t1) = (w[0], w[1]);
            if t1 - t0 < 1e-9 {
                continue;
            }
            let mid = a + d * ((t0 + t1) / 2.0);
            // Even-odd, so the hole of a ring or a letter O is left out.
            if path.winding(mid) % 2 != 0 {
                let (p, q) = (a + d * t0, a + d * t1);
                // Pieces that join go on as one line.
                match out.last_mut() {
                    Some((_, end)) if (*end - p).hypot() < 1e-9 => *end = q,
                    _ => out.push((p, q)),
                }
            }
        }
    }
    out
}

/// Document grid line colour (lines) and dot colour (dots).
const GRID_LINE: Color32 = Color32::from_gray(0xDC);
const GRID_DOT: Color32 = Color32::from_gray(0x8C);

/// How many grid spacings apart drawn lines are, so they stay at least
/// `min_px` screen pixels apart: 1, 2, 5, 10, 20, 50... spacings.
pub fn grid_thinning(spacing_px: f64, min_px: f64) -> f64 {
    if !(spacing_px.is_finite() && spacing_px > 0.0) {
        return f64::INFINITY;
    }
    for k in 0..12 {
        for m in [1.0, 2.0, 5.0] {
            let f = m * 10f64.powi(k);
            if spacing_px * f >= min_px {
                return f;
            }
        }
    }
    f64::INFINITY
}

/// Grid positions (mm) along one axis between `a` and `b`: multiples of
/// `step` counted from `origin`.
pub fn grid_positions(a: f64, b: f64, origin: f64, step: f64) -> Vec<f64> {
    let (a, b) = (a.min(b), a.max(b));
    if !(step.is_finite() && step > 0.0) {
        return Vec::new();
    }
    let first = ((a - origin) / step).floor() as i64;
    let last = ((b - origin) / step).ceil() as i64;
    if last - first > 5000 {
        return Vec::new();
    }
    (first..=last).map(|i| origin + i as f64 * step).collect()
}

/// The document grid over the whole drawing window, as lines or dots,
/// passing through the grid origin (App::grid_origin). Lines are thinned out when the zoom
/// would crowd them, and fade in as they spread apart, so a dense grid
/// is faint rather than a shimmering pattern (#2313). Each line or dot
/// lands on one whole device pixel, also when the interface is scaled
/// by a fraction (a line one point wide there covers one or two device
/// pixels by turns, which drew the grid as moire). Subdivisions, gutters
/// and angled axes (#4395) go through [`draw_grid_general`].
fn draw_grid(app: &App, painter: &Painter, rect: ERect) {
    let view = &app.view;
    let grid = app.grid_settings();
    let geom = app.grid_geom();
    let origin = geom.origin;
    let zoom = view.zoom as f64;
    let ppp = painter.ctx().pixels_per_point();
    let dots = grid.display == tracedraw_core::document::GridDisplay::Dots;
    let (major, minor) = grid_colors(&grid, dots);
    if !geom.plain() {
        draw_grid_general(app, painter, rect, &geom, dots, major, minor);
        return;
    }
    let min_px = if dots { GRID_MIN_DOTS } else { GRID_MIN_LINES };
    let (spacing_x, spacing_y) = (geom.axes[0].spacing, geom.axes[1].spacing);
    let (fx, fy) = (
        grid_thinning(spacing_x * zoom, min_px),
        grid_thinning(spacing_y * zoom, min_px),
    );
    let sx = spacing_x.max(1e-6) * fx;
    let sy = spacing_y.max(1e-6) * fy;
    let tl = view.to_page(rect.left_top());
    let br = view.to_page(rect.right_bottom());
    let xs: Vec<f32> = grid_positions(tl.x, br.x, origin.x, sx)
        .into_iter()
        .map(|x| device_pixel(view.to_screen(Point::new(x, 0.0)).x, ppp))
        .filter(|x| *x >= rect.left() && *x < rect.right())
        .collect();
    let ys: Vec<f32> = grid_positions(br.y, tl.y, origin.y, sy)
        .into_iter()
        .map(|y| device_pixel(view.to_screen(Point::new(0.0, y)).y, ppp))
        .filter(|y| *y >= rect.top() && *y < rect.bottom())
        .collect();
    let one = 1.0 / ppp;
    let mut px = crate::ui::rulers::Pixels::default();
    if dots {
        if xs.len() * ys.len() > 200_000 {
            return;
        }
        let fade = grid_fade((sx * zoom).min(sy * zoom), min_px);
        let c = major.gamma_multiply(fade);
        painter.add(egui::Shape::Mesh(dots_mesh(&xs, &ys, one, c)));
        return;
    } else {
        let cx = major.gamma_multiply(grid_fade(sx * zoom, min_px));
        let cy = major.gamma_multiply(grid_fade(sy * zoom, min_px));
        for x in &xs {
            px.rect(
                ERect::from_min_max(Pos2::new(*x, rect.top()), Pos2::new(x + one, rect.bottom())),
                cx,
            );
        }
        for y in &ys {
            px.rect(
                ERect::from_min_max(Pos2::new(rect.left(), *y), Pos2::new(rect.right(), y + one)),
                cy,
            );
        }
    }
    px.paint(painter);
}

/// What a plain dots grid was last drawn from: its dots' places, size
/// and colour.
#[derive(PartialEq)]
struct DotsKey {
    xs: Vec<u32>,
    ys: Vec<u32>,
    one: u32,
    color: Color32,
}

thread_local! {
    /// The plain dots grid's mesh, kept for the frames that draw the same
    /// dots: it was built again, one quad a dot, on every repaint, also
    /// when only the pointer moved (#5914).
    static DOTS_MESH: std::cell::RefCell<Option<(DotsKey, std::sync::Arc<epaint::Mesh>)>> =
        const { std::cell::RefCell::new(None) };
}

/// The mesh of a dot `one` point wide in colour `c` at each of `xs` ×
/// `ys` (whole device pixels), the last one again when nothing changed.
fn dots_mesh(xs: &[f32], ys: &[f32], one: f32, c: Color32) -> std::sync::Arc<epaint::Mesh> {
    let key = DotsKey {
        xs: xs.iter().map(|x| x.to_bits()).collect(),
        ys: ys.iter().map(|y| y.to_bits()).collect(),
        one: one.to_bits(),
        color: c,
    };
    DOTS_MESH.with(|slot| {
        let mut slot = slot.borrow_mut();
        if let Some((k, mesh)) = slot.as_ref() {
            if *k == key {
                return mesh.clone();
            }
        }
        let mut mesh = epaint::Mesh::default();
        for x in xs {
            for y in ys {
                mesh.add_colored_rect(
                    ERect::from_min_size(Pos2::new(*x, *y), egui::vec2(one, one)),
                    c,
                );
            }
        }
        let mesh = std::sync::Arc::new(mesh);
        *slot = Some((key, mesh.clone()));
        mesh
    })
}

/// The grid lines' and subdivision lines' colours (#4395): the colours
/// chosen in the Grid panel, the usual grey by default (darker for dots),
/// each with its opacity; subdivisions take the lines' colour while the
/// two are linked.
pub fn grid_colors(
    grid: &tracedraw_core::document::GridSettings,
    dots: bool,
) -> (Color32, Color32) {
    let base = grid
        .line_color
        .map(to_color32)
        .unwrap_or(if dots { GRID_DOT } else { GRID_LINE });
    let sub = if grid.link_colors {
        base
    } else {
        grid.sub_color.map(to_color32).unwrap_or(base)
    };
    let alpha = |v: f64| (if v.is_finite() { v } else { 1.0 }).clamp(0.0, 1.0) as f32;
    (
        base.gamma_multiply(alpha(grid.line_opacity)),
        sub.gamma_multiply(alpha(grid.sub_opacity)),
    )
}

/// Most lines of one family drawn, and most dots.
const GRID_MAX_LINES: usize = 4000;
const GRID_MAX_DOTS: usize = 200_000;
/// Fewest screen points between two subdivision lines drawn.
pub(crate) const GRID_MIN_SUB: f64 = 5.0;

/// A grid with subdivisions, gutters or angled axes (#4395): each family
/// of lines from one edge of the window to the other, thinned out and
/// faded like the plain grid; subdivisions in their own colour once they
/// are far enough apart; an angled grid's third direction when on. Lines
/// along the window's axes land on whole device pixels.
fn draw_grid_general(
    app: &App,
    painter: &Painter,
    rect: ERect,
    geom: &crate::grid_geom::GridGeom,
    dots: bool,
    major: Color32,
    minor: Color32,
) {
    let view = &app.view;
    let zoom = view.zoom as f64;
    let ppp = painter.ctx().pixels_per_point();
    let one = 1.0 / ppp;
    let min_px = if dots { GRID_MIN_DOTS } else { GRID_MIN_LINES };
    let sin = geom.skew_sine();
    // The window's corners in grid coordinates: the ranges to cover.
    let corners: Vec<(f64, f64)> = [
        rect.left_top(),
        rect.right_top(),
        rect.left_bottom(),
        rect.right_bottom(),
    ]
    .into_iter()
    .map(|c| geom.to_uv(view.to_page(c)))
    .collect();
    let lo = |f: fn(&(f64, f64)) -> f64| corners.iter().map(f).fold(f64::INFINITY, f64::min);
    let hi = |f: fn(&(f64, f64)) -> f64| corners.iter().map(f).fold(f64::NEG_INFINITY, f64::max);
    let (u0, u1) = (lo(|c| c.0), hi(|c| c.0));
    let (v0, v1) = (lo(|c| c.1), hi(|c| c.1));
    // Each family: the line coordinates, thinned to the zoom.
    let family = |k: usize| {
        let axis = geom.axes[k];
        let cell_px = axis.pitch() * sin * zoom;
        let every = grid_thinning(cell_px, min_px);
        let sub_px = axis.spacing / f64::from(axis.divisions.max(1)) * sin * zoom;
        let show_sub = every <= 1.0 && axis.divisions > 1 && sub_px >= GRID_MIN_SUB;
        let (a, b) = if k == 0 { (u0, u1) } else { (v0, v1) };
        let lines = axis.lines_between(a, b, every, show_sub, GRID_MAX_LINES);
        let fade = grid_fade(cell_px * every, min_px);
        let sub_fade = grid_fade(sub_px, GRID_MIN_SUB * 2.0);
        (lines, fade, sub_fade)
    };
    let fams = [family(0), family(1)];
    let mut px = crate::ui::rulers::Pixels::default();
    if dots {
        // A dot at each crossing of two cell edges.
        let us: Vec<f64> = fams[0].0.iter().filter(|l| !l.1).map(|l| l.0).collect();
        let vs: Vec<f64> = fams[1].0.iter().filter(|l| !l.1).map(|l| l.0).collect();
        if us.len() * vs.len() > GRID_MAX_DOTS {
            return;
        }
        let c = major.gamma_multiply(fams[0].1.min(fams[1].1));
        for u in &us {
            for v in &vs {
                let q = view.to_screen(geom.from_uv(*u, *v));
                if rect.contains(q) {
                    let q = Pos2::new(device_pixel(q.x, ppp), device_pixel(q.y, ppp));
                    px.rect(ERect::from_min_size(q, egui::vec2(one, one)), c);
                }
            }
        }
        px.paint(painter);
        return;
    }
    let mut seg = |a: Point, b: Point, c: Color32| {
        let (sa, sb) = (view.to_screen(a), view.to_screen(b));
        let Some((sa, sb)) = clip_segment(sa, sb, rect) else {
            return;
        };
        if (sa.x - sb.x).abs() < 0.01 {
            let x = device_pixel(sa.x, ppp);
            px.rect(
                ERect::from_min_max(
                    Pos2::new(x, sa.y.min(sb.y)),
                    Pos2::new(x + one, sa.y.max(sb.y)),
                ),
                c,
            );
        } else if (sa.y - sb.y).abs() < 0.01 {
            let y = device_pixel(sa.y, ppp);
            px.rect(
                ERect::from_min_max(
                    Pos2::new(sa.x.min(sb.x), y),
                    Pos2::new(sa.x.max(sb.x), y + one),
                ),
                c,
            );
        } else {
            painter.line_segment([sa, sb], EStroke::new(one.max(0.8), c));
        }
    };
    // Subdivisions first, under the cell edges.
    for pass_sub in [true, false] {
        for (k, (lines, fade, sub_fade)) in fams.iter().enumerate() {
            let c = if pass_sub {
                minor.gamma_multiply(*sub_fade)
            } else {
                major.gamma_multiply(*fade)
            };
            for (t, sub) in lines {
                if *sub != pass_sub {
                    continue;
                }
                let (a, b) = if k == 0 {
                    (geom.from_uv(*t, v0), geom.from_uv(*t, v1))
                } else {
                    (geom.from_uv(u0, *t), geom.from_uv(u1, *t))
                };
                seg(a, b, c);
            }
        }
    }
    if geom.third {
        // Lines u/s0 - v/s1 = k through the cell corners.
        let (s0, s1) = (geom.axes[0].spacing, geom.axes[1].spacing);
        let ks: Vec<f64> = corners.iter().map(|(u, v)| u / s0 - v / s1).collect();
        let k0 = ks.iter().copied().fold(f64::INFINITY, f64::min).floor();
        let k1 = ks.iter().copied().fold(f64::NEG_INFINITY, f64::max).ceil();
        let dir = geom.axes[0].dir * s0 + geom.axes[1].dir * s1;
        let len = dir.hypot().max(1e-9);
        // Distance between two such lines on screen.
        let gap_px = (s0 * s1 * sin / len) * zoom;
        let every = grid_thinning(gap_px, min_px);
        if every.is_finite() && (k1 - k0) / every < GRID_MAX_LINES as f64 {
            let c = major.gamma_multiply(grid_fade(gap_px * every, min_px));
            let t0 = (v0 / s1).min(u0 / s0) - (k1 - k0).abs() - 1.0;
            let t1 = (v1 / s1).max(u1 / s0) + (k1 - k0).abs() + 1.0;
            let step = every.max(1.0);
            let mut k = (k0 / step).floor() * step;
            while k <= k1 {
                let a = geom.from_uv((k + t0) * s0, t0 * s1);
                let b = geom.from_uv((k + t1) * s0, t1 * s1);
                seg(a, b, c);
                k += step;
            }
        }
    }
    px.paint(painter);
}

/// Fewest screen points between drawn grid lines, and between dots.
const GRID_MIN_LINES: f64 = 8.0;
const GRID_MIN_DOTS: f64 = 10.0;

/// How strongly grid lines `spacing_px` points apart are drawn: faint
/// just past the thinning limit `min_px`, full once they are two and a
/// half times as far apart, so the grid fades in and out with the zoom
/// instead of crowding into a pattern.
pub fn grid_fade(spacing_px: f64, min_px: f64) -> f32 {
    if !(spacing_px.is_finite() && min_px > 0.0) {
        return 1.0;
    }
    let t = ((spacing_px / min_px - 1.0) / 1.5).clamp(0.0, 1.0);
    (0.55 + 0.45 * t) as f32
}

/// The left (top) edge, in points, of the device pixel a one-pixel line
/// at the screen coordinate `v` is drawn in, at `ppp` device pixels per
/// point: `v` rounded to a whole device pixel, as the rulers' ticks are.
pub fn device_pixel(v: f32, ppp: f32) -> f32 {
    let ppp = if ppp.is_finite() && ppp > 0.0 {
        ppp
    } else {
        1.0
    };
    (v * ppp).round() / ppp
}

/// A one-pixel vertical line through the pixel containing `x`, across `r`.
fn vline_rect(x: f32, r: ERect) -> ERect {
    let x = x.floor();
    ERect::from_min_max(Pos2::new(x, r.top()), Pos2::new(x + 1.0, r.bottom()))
}

/// A one-pixel horizontal line through the pixel containing `y`.
fn hline_rect(y: f32, r: ERect) -> ERect {
    let y = y.floor();
    ERect::from_min_max(Pos2::new(r.left(), y), Pos2::new(r.right(), y + 1.0))
}

/// The baseline grid: lines across the page like a ruled notebook, from
/// the "start from top" distance down, in the grid's colour.
fn draw_baseline_grid(app: &App, painter: &Painter, rect: ERect, paper: ERect) {
    let grid = app.doc().metadata.grid;
    if grid.baseline_spacing * (app.view.zoom as f64) < 2.0 {
        return;
    }
    let color = to_color32(grid.baseline_color);
    let mut px = crate::ui::rulers::Pixels::default();
    for y in app.baseline_ys() {
        let sy = app.view.to_screen(Point::new(0.0, y)).y.round() + 0.5;
        if sy >= rect.top() && sy <= rect.bottom() {
            px.rect(hline_rect(sy, paper.intersect(rect)), color);
        }
    }
    px.paint(painter);
}

/// Screen pixels per document pixel at the current zoom.
pub fn screen_px_per_doc_px(app: &App) -> f64 {
    app.view.zoom as f64 * 25.4 / app.document_dpi().max(1.0)
}

/// The pixel grid: one cell per document pixel, aligned with the page's
/// bottom-left corner, in the Pixels view (or with pixel rulers) once a
/// document pixel spans 8 screen pixels.
fn draw_pixel_grid(app: &App, painter: &Painter, rect: ERect) {
    let pixel_mode =
        app.view_mode == crate::app::ViewMode::Pixels || app.units == crate::app::Units::Pixels;
    if !app.show_pixel_grid || !pixel_mode || screen_px_per_doc_px(app) < 7.999 {
        return;
    }
    let grid = app.doc().metadata.grid;
    let [r, g, b] = grid.pixel_color.to_rgb8();
    let alpha = (grid.pixel_opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
    let color = Color32::from_rgba_unmultiplied(r, g, b, alpha);
    if alpha == 0 {
        return;
    }
    let step = 25.4 / app.document_dpi().max(1.0);
    let view = &app.view;
    let tl = view.to_page(rect.left_top());
    let br = view.to_page(rect.right_bottom());
    let mut px = crate::ui::rulers::Pixels::default();
    for x in grid_positions(tl.x, br.x, 0.0, step) {
        let sx = view.to_screen(Point::new(x, 0.0)).x.round() + 0.5;
        if sx >= rect.left() && sx <= rect.right() {
            px.rect(vline_rect(sx, rect), color);
        }
    }
    for y in grid_positions(br.y, tl.y, 0.0, step) {
        let sy = view.to_screen(Point::new(0.0, y)).y.round() + 0.5;
        if sy >= rect.top() && sy <= rect.bottom() {
            px.rect(hline_rect(sy, rect), color);
        }
    }
    px.paint(painter);
}

/// The middle of a control handle's head as `draw_control_handle` draws
/// it: a triangle `head` pixels long, its tip on the handle, drawn back
/// towards the node (and shortened on a handle shorter than that).
fn handle_head_centre(node: Pos2, ctrl: Pos2, head: f32) -> Pos2 {
    let d = ctrl - node;
    let len = d.length();
    if len < 0.5 {
        return ctrl;
    }
    ctrl - d / len * (head.min(len) * 0.5)
}

/// One node marker: `shape` of side `size` around `p`.
/// A node's control handle: a dashed line from the node `node` to the
/// control point `ctrl`, which is a solid arrow head pointing away from
/// the node.
/// The head is `head` long (the node size's, #1643) and as wide.
fn draw_control_handle(painter: &Painter, node: Pos2, ctrl: Pos2, color: Color32, head: f32) {
    let d = ctrl - node;
    let len = d.length();
    if len < 0.5 {
        return;
    }
    let u = d / len;
    let n = egui::vec2(-u.y, u.x);
    let half = head / 2.0;
    let head = head.min(len);
    let base = ctrl - u * head;
    if len > head {
        // Dashes in the colour and white in turn, as wide as the Pen
        // preview's inner line, and a head with a white edge, so the
        // handle shows on any colour (#670).
        painter.line_segment([node, base], EStroke::new(HALO_INNER, Color32::WHITE));
        dashed_polyline(
            painter,
            &[node, base],
            EStroke::new(HALO_INNER, color),
            4.0,
            3.0,
        );
    }
    painter.add(epaint::PathShape::convex_polygon(
        vec![ctrl, base + n * half, base - n * half],
        color,
        EStroke::new(1.0, Color32::WHITE),
    ));
}

/// The arc of a rectangle's edge handle (#2978): a shallow curve across
/// the edge's direction, bowing towards `out`, centred on `at`, about
/// twice a node marker wide.
fn edge_handle_arc(at: Pos2, out: egui::Vec2, size: f32) -> Vec<Pos2> {
    let along = egui::vec2(-out.y, out.x);
    let half = size.max(5.0);
    (0..=8)
        .map(|i| {
            let t = i as f32 / 4.0 - 1.0;
            at + along * (t * half) + out * ((1.0 - t * t) * half * 0.45)
        })
        .collect()
}

/// The colour of a node of type `kind` when Options > Nodes and Handles
/// colours nodes by type (#3000); `None` when it does not.
pub(crate) fn node_type_color(
    prefs: &crate::settings::NodePrefs,
    kind: tracedraw_core::nodes::NodeType,
) -> Option<Color32> {
    use tracedraw_core::nodes::NodeType;
    if !prefs.color_by_type {
        return None;
    }
    let [r, g, b] = match kind {
        NodeType::Cusp => prefs.cusp_rgb,
        NodeType::Smooth => prefs.smooth_rgb,
        NodeType::Symmetrical => prefs.symmetrical_rgb,
    };
    Some(Color32::from_rgb(r, g, b))
}

/// A first or last node showing the curve's direction: a triangle
/// `size` across pointing along `d` (a unit vector on the screen), its
/// middle on the node (#3038).
fn direction_node_marker(
    painter: &Painter,
    p: Pos2,
    size: f32,
    d: egui::Vec2,
    fill: Option<Color32>,
    outline: Color32,
) {
    let pts = direction_triangle(p, size, d);
    painter.add(epaint::PathShape::convex_polygon(
        pts.to_vec(),
        fill.unwrap_or(Color32::TRANSPARENT),
        EStroke::new(1.0, outline),
    ));
}

/// The corners of a direction node's triangle: the tip ahead along `d`,
/// the base behind, `size` across.
pub(crate) fn direction_triangle(p: Pos2, size: f32, d: egui::Vec2) -> [Pos2; 3] {
    let h = size / 2.0;
    let n = egui::vec2(-d.y, d.x);
    [p + d * h * 1.1, p - d * h * 0.8 + n * h, p - d * h * 0.8 - n * h]
}

/// The first node of a subpath: a triangle standing on its base, `size`
/// across.
fn start_node_marker(
    painter: &Painter,
    p: Pos2,
    size: f32,
    fill: Option<Color32>,
    outline: Color32,
) {
    let h = size / 2.0;
    let pts = vec![
        p + egui::vec2(0.0, -h),
        p + egui::vec2(h, h * 0.8),
        p + egui::vec2(-h, h * 0.8),
    ];
    painter.add(epaint::PathShape::convex_polygon(
        pts,
        fill.unwrap_or(Color32::TRANSPARENT),
        EStroke::new(1.0, outline),
    ));
}

fn node_marker(
    painter: &Painter,
    p: Pos2,
    size: f32,
    shape: crate::settings::NodeShape,
    fill: Option<Color32>,
    outline: Color32,
) {
    use crate::settings::NodeShape;
    let h = size / 2.0;
    let stroke = EStroke::new(1.0, outline);
    match shape {
        NodeShape::Square => {
            let r = ERect::from_center_size(p, egui::vec2(size, size));
            if let Some(f) = fill {
                painter.rect_filled(r, 0.0, f);
            }
            painter.rect_stroke(r, 0.0, stroke, epaint::StrokeKind::Inside);
        }
        NodeShape::Circle => {
            if let Some(f) = fill {
                painter.circle_filled(p, h, f);
            }
            painter.circle_stroke(p, h - 0.5, stroke);
        }
        NodeShape::Diamond => {
            let pts = vec![
                p + egui::vec2(0.0, -h - 0.5),
                p + egui::vec2(h + 0.5, 0.0),
                p + egui::vec2(0.0, h + 0.5),
                p + egui::vec2(-h - 0.5, 0.0),
            ];
            painter.add(epaint::PathShape::convex_polygon(
                pts,
                fill.unwrap_or(Color32::TRANSPARENT),
                stroke,
            ));
        }
    }
}

/// A text's Interactive spacing arrow: a line with a head at each end,
/// left and right (character spacing) or up and down (line spacing),
/// centred on `c`, as the spacing goes both ways (#2985).
fn draw_spacing_arrow(painter: &Painter, c: Pos2, horizontal: bool, color: Color32) {
    for shape in spacing_arrow_shapes(c, horizontal, color) {
        painter.add(shape);
    }
}

/// The shapes of [`draw_spacing_arrow`]: its white disc, its line and its
/// two heads.
fn spacing_arrow_shapes(c: Pos2, horizontal: bool, color: Color32) -> Vec<epaint::Shape> {
    let s = EStroke::new(1.5, color);
    let v = |x: f32, y: f32| {
        if horizontal {
            c + egui::vec2(x, y)
        } else {
            c + egui::vec2(y, x)
        }
    };
    vec![
        epaint::Shape::circle_filled(c, 8.5, Color32::from_white_alpha(200)),
        epaint::Shape::line_segment([v(-4.0, 0.0), v(4.0, 0.0)], s),
        epaint::Shape::convex_polygon(
            vec![v(7.5, 0.0), v(3.5, -3.5), v(3.5, 3.5)],
            color,
            EStroke::NONE,
        ),
        epaint::Shape::convex_polygon(
            vec![v(-7.5, 0.0), v(-3.5, 3.5), v(-3.5, -3.5)],
            color,
            EStroke::NONE,
        ),
    ]
}

/// The outline of a rectangle, ellipse or polygon the Shape tool edits,
/// on screen: one line of points for each of its outlines, a closed one
/// ending where it starts. Drawn dashed in the node colour (#670).
/// A common shape's adjustment handles (#4045) over its outline: each a
/// diamond filled in the node colour, told apart from nodes (squares)
/// and from a rectangle's edge handles (white diamonds).
fn draw_adjust_handles(
    painter: &Painter,
    view: &View,
    s: &tracedraw_core::Shape,
    size: f32,
    main: Color32,
    outline: Color32,
) {
    for (pts, _) in flatten(&s.page_path(), view) {
        painter.add(egui::Shape::line(pts, EStroke::new(1.0, outline)));
    }
    let h = size / 2.0 + 1.5;
    for (_, p) in crate::kind_nodes::nodes(s) {
        let c = view.to_screen(p);
        let diamond = vec![
            c + egui::vec2(0.0, -h),
            c + egui::vec2(h, 0.0),
            c + egui::vec2(0.0, h),
            c + egui::vec2(-h, 0.0),
        ];
        painter.add(egui::Shape::convex_polygon(
            diamond,
            main,
            EStroke::new(1.0, Color32::WHITE),
        ));
    }
}

pub(crate) fn kind_outline(s: &tracedraw_core::Shape, view: &View) -> Vec<Vec<Pos2>> {
    flatten(&s.page_path(), view)
        .into_iter()
        .map(|(mut pts, closed)| {
            if closed {
                if let Some(first) = pts.first().copied() {
                    pts.push(first);
                }
            }
            pts
        })
        .filter(|pts| pts.len() >= 2)
        .collect()
}

/// The area an Export docker asset's "Show it in the drawing" link
/// marks (#6860): shaded in the selection's colour for a moment, fading
/// out, on its page.
fn draw_shown_export_area(app: &App, painter: &Painter) {
    let Some((page, rect, at)) = app.export_assets.shown else {
        return;
    };
    if page != app.page {
        return;
    }
    let now = painter.ctx().input(|i| i.time);
    let left = crate::export_assets::SHOWN_AREA_SECS - (now - at);
    if !(0.0..=crate::export_assets::SHOWN_AREA_SECS).contains(&left) {
        return;
    }
    let fade = (left / 0.6).min(1.0) as f32;
    let color = crate::theme::Tokens::SELECTION;
    let s = app.view.rect_to_screen(rect);
    painter.rect_filled(s, 0.0, color.gamma_multiply(0.25 * fade));
    painter.rect_stroke(
        s,
        0.0,
        egui::Stroke::new(2.0, color.gamma_multiply(fade)),
        egui::StrokeKind::Inside,
    );
    painter.ctx().request_repaint();
}

/// The node marquees, rectangular or freehand, of the Shape tool and of
/// the Mesh Fill tool (discussion #2730). They look like the Pick
/// tool's: blue dashes on a white line, so they show on blue artwork too
/// (#1849).
fn draw_node_marquees(app: &App, painter: &Painter) {
    let view = &app.view;
    if let Drag::NodeLasso { points } = &app.drag {
        let pts: Vec<Pos2> = points.iter().map(|p| view.to_screen(*p)).collect();
        if pts.len() > 1 {
            dashed_selection_line(painter, &pts);
        }
    }
    if let Drag::NodeMarquee { start, current } = &app.drag {
        let r = view.rect_to_screen(Rect::from_points(*start, *current));
        let pts = [
            r.left_top(),
            r.right_top(),
            r.right_bottom(),
            r.left_bottom(),
            r.left_top(),
        ];
        dashed_selection_line(painter, &pts);
    }
}

/// Shape tool overlay, as Options > Nodes and Handles sets it: nodes
/// shaped by type (cusp, smooth, symmetrical), the selected ones filled
/// with the main colour, the others white or hollow, the first node of a
/// curve larger, handles of the selected nodes, and the first and last
/// nodes turned along the curve to show its direction (#3038).
fn draw_nodes(app: &App, painter: &Painter) {
    use tracedraw_core::{
        geometry::{ParamCurve, PathSeg},
        nodes,
    };
    let view = &app.view;
    let prefs = app.settings.nodes;
    let [r, g, b] = prefs.main_rgb;
    let main = Color32::from_rgb(r, g, b);
    // The segment chosen by a click: drawn over in the main colour, with
    // its handles.
    let chosen_segment = app.chosen_segment();
    if let Some((id, index)) = chosen_segment {
        if let Some(s) = app.doc().shape_on_page(id) {
            if let ShapeKind::Path { path, .. } = &s.kind {
                if let Some(segment) = nodes::segment_ending_at(path, index) {
                    let sp = |q| view.to_screen(s.transform * q);
                    let pts: Vec<Pos2> = (0..=32)
                        .map(|k| sp(segment.eval(f64::from(k) / 32.0)))
                        .collect();
                    painter.add(egui::Shape::line(pts, EStroke::new(3.0, main)));
                    if let PathSeg::Cubic(cubic) = segment {
                        let head = prefs.control_head();
                        draw_control_handle(painter, sp(cubic.eval(0.0)), sp(cubic.p1), main, head);
                        draw_control_handle(painter, sp(cubic.eval(1.0)), sp(cubic.p2), main, head);
                    }
                }
            }
        }
    }
    // The control handle chosen by a click: a ring round its head, the
    // one the arrow keys move (#2819). The head is a triangle drawn back
    // from the tip towards the node, so the ring is centred half a head
    // back from the tip, not on the tip (#3041).
    if let Some((node, tip)) = app.chosen_handle_ends() {
        let head = prefs.control_head();
        let centre = handle_head_centre(view.to_screen(node), view.to_screen(tip), head);
        let r = head * 0.5 + 3.0;
        painter.circle_stroke(centre, r, EStroke::new(1.5, main));
    }
    // The spot clicked on a segment: a small round mark where Add Node
    // puts the node.
    if let Some((id, index, t)) = app.segment_spot {
        let spot = app.doc().shape_on_page(id).and_then(|s| match &s.kind {
            ShapeKind::Path { path, .. } => {
                nodes::point_on_segment(path, index, t).map(|q| s.transform * q)
            }
            _ => None,
        });
        if let Some(q) = spot {
            let c = view.to_screen(q);
            painter.circle_filled(c, 3.5, Color32::WHITE);
            painter.circle_filled(c, 2.5, main);
        }
    }
    let [r, g, b] = prefs.secondary_rgb;
    let secondary = Color32::from_rgb(r, g, b);
    let size = prefs.size.px();
    // Several objects: the one picked last has its outline in the node
    // colour, the others in the second colour (#1007).
    let key = app.shape_tool_key_curve();
    let outline_of = |id: tracedraw_core::ShapeId| match key {
        Some(k) if k != id => secondary,
        _ => main,
    };
    // A clip frame shows its frame's nodes.
    for s in app.shape_tool_shapes() {
        // A picture shows a node at each corner; dragging one crops it.
        if let Some(corners) = crate::shape_tool::bitmap_corners(&s) {
            for p in corners {
                let fill = prefs.unselected_filled.then_some(Color32::WHITE);
                node_marker(painter, view.to_screen(p), size, prefs.cusp, fill, main);
            }
            continue;
        }
        // Text: a node per character and the two spacing arrows.
        if matches!(s.kind, ShapeKind::Text { .. }) {
            let chars = crate::text_nodes::char_nodes(&s);
            if !chars.is_empty() {
                // Only the markers in the window are drawn, and the chosen
                // characters are looked up in a set: a long text zoomed in
                // drew and searched for every character (#5912).
                let shown = painter.clip_rect().expand(4.0);
                let chosen_chars: std::collections::HashSet<usize> = app
                    .node_selection
                    .iter()
                    .filter(|(id, _)| *id == s.id)
                    .map(|(_, c)| *c)
                    .collect();
                for (c, p) in chars {
                    let at = view.to_screen(p);
                    if !shown.contains(at) {
                        continue;
                    }
                    let chosen = chosen_chars.contains(&c);
                    let r = ERect::from_center_size(at, egui::vec2(6.0, 6.0));
                    painter.rect_filled(r, 0.0, if chosen { main } else { Color32::WHITE });
                    painter.rect_stroke(
                        r,
                        0.0,
                        EStroke::new(1.0, main),
                        epaint::StrokeKind::Inside,
                    );
                }
                let (h, v) = app.spacing_arrow_spots(&s);
                draw_spacing_arrow(painter, h, true, main);
                // Text fitted to a path: the horizontal arrow only, which
                // opens up or closes the letters along the path (#193).
                if !crate::text_nodes::on_path(&s) {
                    draw_spacing_arrow(painter, v, false, main);
                }
                continue;
            }
            // Text fitted to a path: the horizontal arrow only, which
            // opens up or closes the letters along the path (#193).
            if crate::text_nodes::on_path(&s) {
                let (h, _) = app.spacing_arrow_spots(&s);
                draw_spacing_arrow(painter, h, true, main);
            }
        }
        // A B-spline: its outline, the control polygon dashed and the
        // control points as nodes; the curve's own nodes do not show.
        if s.spline.is_some() {
            for (pts, _) in flatten(&s.page_path(), view) {
                painter.add(egui::Shape::line(pts, EStroke::new(1.0, outline_of(s.id))));
            }
            let own = crate::kind_nodes::handles(&s);
            let poly: Vec<Pos2> = own.iter().map(|(_, p)| view.to_screen(*p)).collect();
            let closed = matches!(s.kind, ShapeKind::Path { closed: true, .. });
            let lines = if closed {
                poly.len()
            } else {
                poly.len().saturating_sub(1)
            };
            for i in 0..lines {
                painter.extend(egui::Shape::dashed_line(
                    &[poly[i], poly[(i + 1) % poly.len()]],
                    EStroke::new(1.0, secondary),
                    4.0,
                    3.0,
                ));
            }
            for (index, p) in poly.into_iter().enumerate() {
                // Chosen control points are filled, as chosen nodes are.
                let fill = if app.node_selection.contains(&(s.id, index)) {
                    Some(main)
                } else {
                    prefs.unselected_filled.then_some(Color32::WHITE)
                };
                node_marker(painter, p, size, prefs.cusp, fill, main);
                // A fixed point, which the curve passes through, has a
                // second frame around it (#1758).
                if s.spline_fixed.get(index).copied().unwrap_or(false) {
                    node_marker(painter, p, size + 6.0, prefs.cusp, None, main);
                }
            }
            continue;
        }
        // A common shape: its outline and its adjustment handles; the
        // curve's own nodes do not show (#4045).
        if crate::shape_tool::shows_handles(&s) {
            draw_adjust_handles(painter, view, &s, size, main, outline_of(s.id));
            continue;
        }
        let ShapeKind::Path { path, .. } = &s.kind else {
            // Rectangles, ellipses and polygons show their own nodes.
            let own = crate::kind_nodes::nodes(&s);
            if own.is_empty() {
                // The box of what it draws: a symbol instance's own box
                // is a placeholder square (#3437).
                painter.rect_stroke(
                    view.rect_to_screen(app.visual_bounds(&s)),
                    0.0,
                    EStroke::new(1.0, Tokens::SELECTION),
                    epaint::StrokeKind::Outside,
                );
            }
            // Its outline dashed in the node colour, under the nodes, so
            // the shape being edited reads on any fill (#670).
            if !own.is_empty() {
                for pts in kind_outline(&s, view) {
                    painter.extend(egui::Shape::dashed_line(
                        &pts,
                        EStroke::new(1.0, outline_of(s.id)),
                        4.0,
                        3.0,
                    ));
                }
            }
            // The nodes, then a rectangle's edge handles: the list of
            // nodes alone left the edge handles out, so their diamonds
            // and arcs never showed (#3813).
            let mut own = own;
            own.extend(crate::kind_nodes::edge_handles(&s));
            for (node, p) in own {
                let chosen = matches!(
                    node,
                    crate::kind_nodes::KindNode::Corner { corner, .. }
                        if app.rect_corners_selected.contains(&(s.id, corner))
                );
                let fill = if chosen {
                    Some(main)
                } else if prefs.unselected_filled {
                    Some(Color32::WHITE)
                } else {
                    None
                };
                // An edge's bow handle (#2188): a small diamond on the
                // edge's middle, told apart from the corner nodes, and an
                // arc bowing outward just outside the edge, where it is
                // seen and pressed (#2978).
                if let crate::kind_nodes::KindNode::Edge { edge } = node {
                    let c = view.to_screen(p);
                    let h = size / 2.0;
                    painter.add(egui::Shape::convex_polygon(
                        vec![
                            c + egui::vec2(0.0, -h),
                            c + egui::vec2(h, 0.0),
                            c + egui::vec2(0.0, h),
                            c + egui::vec2(-h, 0.0),
                        ],
                        Color32::WHITE,
                        EStroke::new(1.0, main),
                    ));
                    if let Some(out) = crate::kind_nodes::edge_out(&s, edge) {
                        let tip = view.to_screen(p + out);
                        let dir = (tip - c).normalized();
                        if dir.is_finite() {
                            let at = c + dir * (prefs.pick_px() * crate::kind_nodes::EDGE_HANDLE_OUT) as f32;
                            for (w, col) in [(3.5, Color32::WHITE), (1.5, main)] {
                                painter.add(egui::Shape::line(
                                    edge_handle_arc(at, dir, size),
                                    EStroke::new(w, col),
                                ));
                            }
                        }
                    }
                    continue;
                }
                node_marker(painter, view.to_screen(p), size, prefs.cusp, fill, main);
            }
            continue;
        };
        // The curve being edited shows its outline in the node colour
        // (the second colour for the objects picked before the last one).
        let outline = outline_of(s.id);
        // What shows of the canvas, in page space, a little wider than the
        // window: a long curve's markers and outline pieces outside it are
        // not drawn (#4929).
        let seen = view.visible_page_rect(painter.clip_rect().expand(size + 8.0));
        let page_path = s.page_path();
        if page_path.elements().len() > DENSE_CURVE_ELEMENTS {
            for pts in flatten_seen(&page_path, view, seen) {
                painter.add(egui::Shape::line(pts, EStroke::new(1.0, outline)));
            }
        } else {
            for (mut pts, closed) in flatten(&page_path, view) {
                if closed {
                    if let Some(first) = pts.first().copied() {
                        pts.push(first);
                    }
                }
                painter.add(egui::Shape::line(pts, EStroke::new(1.0, outline)));
            }
        }
        let all = nodes::nodes(path);
        let dense = all.len() > DENSE_CURVE_ELEMENTS;
        // The chosen nodes of this curve, looked up in a set rather than
        // searched in the whole selection at every node (#4929).
        let chosen: std::collections::HashSet<usize> = app
            .node_selection
            .iter()
            .filter(|(id, _)| *id == s.id)
            .map(|(_, i)| *i)
            .collect();
        // The nodes whose handles show (#4337): one chosen node and its
        // neighbours, none while several are chosen.
        let shown = app.handle_nodes();
        // The direction (#3038, #2578): the first node of every subpath is
        // a triangle pointing the way the curve leaves it, and the last
        // node of an open subpath one pointing the way it arrives, so
        // after Break Curve each part shows its direction at both ends.
        // Small arrow heads beside the end nodes showed it before.
        let marks: Vec<(Point, egui::Vec2, bool)> = if prefs.show_direction {
            nodes::direction_marks(path)
                .into_iter()
                .filter_map(|(at, dir, start)| {
                    let a = view.to_screen(s.transform * at);
                    let d = view.to_screen(s.transform * (at + dir)) - a;
                    (d.length() > 1e-6).then(|| (at, d.normalized(), start))
                })
                .collect()
        } else {
            Vec::new()
        };
        let mark_of = |at: Point, start: bool| {
            marks
                .iter()
                .find(|(q, _, st)| *st == start && (*q - at).hypot() < 1e-9)
                .map(|(_, d, _)| *d)
        };
        for n in all {
            let page_pos = s.transform * n.pos;
            // Off the canvas: nothing of a dense curve's node shows, unless
            // its handles do (they can reach into sight).
            if dense && !seen.contains(page_pos) && !shown.contains(&(s.id, n.index)) {
                continue;
            }
            // A chosen segment shows as the segment, not as its end node.
            let selected =
                chosen.contains(&n.index) && chosen_segment != Some((s.id, n.index));
            let p = view.to_screen(page_pos);
            if shown.contains(&(s.id, n.index)) && chosen_segment != Some((s.id, n.index)) {
                for c in [n.ctrl_in, n.ctrl_out].into_iter().flatten() {
                    let cp = view.to_screen(s.transform * c);
                    draw_control_handle(painter, p, cp, main, prefs.control_head());
                }
            }
            let kind = nodes::node_type_of_with(&n, &s.node_types);
            let shape = match kind {
                nodes::NodeType::Cusp => prefs.cusp,
                nodes::NodeType::Smooth => prefs.smooth,
                nodes::NodeType::Symmetrical => prefs.symmetrical,
            };
            // The node's type in its colour too, when asked (#3000).
            let outline = node_type_color(&prefs, kind).unwrap_or(main);
            let fill = if selected {
                Some(main)
            } else if prefs.unselected_filled {
                Some(Color32::WHITE)
            } else {
                None
            };
            if let Some(d) = mark_of(n.pos, n.is_start) {
                // A first or last node turned along the curve (#3038).
                let across = if n.is_start { size + 3.0 } else { size + 2.0 };
                direction_node_marker(painter, p, across, d, fill, outline);
            } else if n.is_start {
                // The first node of a subpath: a triangle a little larger
                // than the other nodes.
                start_node_marker(painter, p, size + 3.0, fill, outline);
            } else {
                node_marker(painter, p, size, shape, fill, outline);
            }
        }
    }
    // Node transform handles around the selected nodes.
    let handles = app.node_transform_handles();
    if let (false, Some(b)) = (handles.is_empty(), app.selected_nodes_bounds()) {
        let r = view.rect_to_screen(b);
        let corners = [
            r.left_top(),
            r.right_top(),
            r.right_bottom(),
            r.left_bottom(),
            r.left_top(),
        ];
        dashed_polyline(
            painter,
            &corners,
            EStroke::new(1.0, Tokens::SELECTION),
            4.0,
            3.0,
        );
        let stroke = EStroke::new(1.0, Tokens::HANDLE);
        for (h, p) in handles {
            let c = view.to_screen(p);
            match app.node_transform {
                crate::node_edit::NodeTransformMode::RotateSkew if h.is_corner() => {
                    painter.circle_filled(c, 3.5, Color32::WHITE);
                    painter.circle_stroke(c, 3.5, stroke);
                }
                crate::node_edit::NodeTransformMode::RotateSkew => {
                    // A double arrow along the side.
                    let d = if matches!(h, Handle::N | Handle::S) {
                        egui::vec2(5.0, 0.0)
                    } else {
                        egui::vec2(0.0, 5.0)
                    };
                    painter.line_segment([c - d, c + d], EStroke::new(1.5, Tokens::HANDLE));
                    painter.circle_filled(c, 1.5, Tokens::HANDLE);
                }
                _ => {
                    let rr = ERect::from_center_size(c, egui::vec2(6.0, 6.0));
                    painter.rect_filled(rr, 0.0, Tokens::HANDLE);
                }
            }
        }
        if app.node_transform == crate::node_edit::NodeTransformMode::RotateSkew {
            let c = view.to_screen(b.center());
            painter.circle_stroke(c, 4.0, stroke);
            painter.circle_filled(c, 1.2, Tokens::HANDLE);
        }
    }
    draw_node_marquees(app, painter);
    crate::corner_widgets::draw(app, painter, main);
}

/// Past this many elements (or nodes) a curve edited with the Shape tool
/// draws only the markers and outline pieces near what shows (#4929).
const DENSE_CURVE_ELEMENTS: usize = 512;

/// The outline of `path` (page space) on screen, as [`flatten`] draws it,
/// but only the segments whose control box meets `seen` (page space): a
/// curve crossing it with both ends outside still shows. Consecutive
/// pieces join into one line (#4929).
fn flatten_seen(path: &BezPath, view: &View, seen: Rect) -> Vec<Vec<Pos2>> {
    let tol = 0.25 / view.zoom.max(0.05) as f64;
    let mut out: Vec<Vec<Pos2>> = Vec::new();
    let mut end: Option<Point> = None;
    for seg in path.segments() {
        let h = seg_hull(&seg);
        if h.x1 < seen.x0 || h.x0 > seen.x1 || h.y1 < seen.y0 || h.y0 > seen.y1 {
            end = None;
            continue;
        }
        let start = seg.start();
        if end.is_none_or(|e| (e - start).hypot() > 1e-12) {
            out.push(vec![view.to_screen(start)]);
        }
        let line = out.last_mut().expect("a line was started");
        flat_pieces(&seg, tol, |_, b| line.push(view.to_screen(b)));
        end = Some(seg.end());
    }
    out
}

/// For straight guidelines at `ppp` screen pixels per interface point:
/// the snap of a coordinate (points) to the screen pixel it falls in, and
/// the line's width in points, a whole number of screen pixels (one at
/// 100 % and 125 %, two from 150 %), the same wherever the line falls.
fn guide_pixel_grid(ppp: f32) -> (impl Fn(f32) -> f32, f32) {
    let ppp = if ppp.is_finite() && ppp > 0.0 { ppp } else { 1.0 };
    let width = ppp.round().max(1.0) / ppp;
    (move |v: f32| (v * ppp).floor() / ppp, width)
}

/// A line of `pattern` (on and off lengths in pixels; empty for solid).
/// Horizontal and vertical lines are drawn on whole pixels.
fn pattern_line(painter: &Painter, a: Pos2, b: Pos2, color: Color32, pattern: &[f32]) {
    let len = a.distance(b);
    let axis = (a.x - b.x).abs() < 0.01 || (a.y - b.y).abs() < 0.01;
    if axis && len > 0.0 {
        let mut px = crate::ui::rulers::Pixels::default();
        // Whole screen pixels, not interface points: at a display scale
        // such as 125 % a point-wide line covered one pixel or two by
        // where it fell, so guidelines changed thickness with the zoom
        // and the scroll (#5123).
        let (snap, width) = guide_pixel_grid(painter.pixels_per_point());
        let dir = (b - a) / len;
        let mut t = 0.0;
        let mut i = 0;
        while t < len && i < 40_000 {
            let l = if pattern.is_empty() {
                len
            } else {
                pattern[i % pattern.len()].max(0.5)
            };
            if i % 2 == 0 {
                let p0 = a + dir * t;
                let p1 = a + dir * (t + l).min(len);
                let r = ERect::from_two_pos(p0, p1);
                let r = if (a.x - b.x).abs() < 0.01 {
                    let x = snap(r.min.x);
                    ERect::from_min_max(Pos2::new(x, r.min.y), Pos2::new(x + width, r.max.y))
                } else {
                    let y = snap(r.min.y);
                    ERect::from_min_max(Pos2::new(r.min.x, y), Pos2::new(r.max.x, y + width))
                };
                px.rect(r, color);
            }
            t += l;
            i += 1;
        }
        px.paint(painter);
        return;
    }
    // A slanted line is smoothed over the pixels it crosses, which drew
    // it wider and darker than the one-pixel straight guidelines: a
    // thinner stroke gives it their weight (#4383).
    let stroke = EStroke::new(0.7, color);
    if pattern.is_empty() || len <= 0.0 {
        painter.line_segment([a, b], stroke);
        return;
    }
    let dir = (b - a) / len;
    let mut t = 0.0;
    let mut i = 0;
    let mut segments = 0;
    while t < len && segments < 20_000 {
        let l = pattern[i % pattern.len()].max(0.5);
        if i % 2 == 0 {
            painter.line_segment([a + dir * t, a + dir * (t + l).min(len)], stroke);
            segments += 1;
        }
        t += l;
        i += 1;
    }
}

/// Selected guidelines are red.
const GUIDE_SELECTED: Color32 = Color32::from_rgb(0xFF, 0x00, 0x00);

/// A guideline what is being dragged snapped to (#3073).
const GUIDE_SNAPPED: Color32 = Color32::from_rgb(0x00, 0x78, 0xD7);

/// A guideline what is being dragged lies on: a solid line two pixels
/// wide across the drawing window.
fn draw_snapped_guide(
    app: &App,
    painter: &Painter,
    rect: ERect,
    line: tracedraw_core::document::GuideLine,
) {
    use tracedraw_core::document::GuideLine;
    let stroke = EStroke::new(2.0, GUIDE_SNAPPED);
    match line {
        GuideLine::Horizontal { y } => {
            let sy = app.view.to_screen(Point::new(0.0, y)).y;
            if sy >= rect.top() && sy <= rect.bottom() {
                painter.line_segment(
                    [Pos2::new(rect.left(), sy), Pos2::new(rect.right(), sy)],
                    stroke,
                );
            }
        }
        GuideLine::Vertical { x } => {
            let sx = app.view.to_screen(Point::new(x, 0.0)).x;
            if sx >= rect.left() && sx <= rect.right() {
                painter.line_segment(
                    [Pos2::new(sx, rect.top()), Pos2::new(sx, rect.bottom())],
                    stroke,
                );
            }
        }
        GuideLine::Angled { .. } => {
            if let Some((a, b)) = angled_guide_on_screen(&app.view, line, rect) {
                painter.line_segment([a, b], stroke);
            }
        }
    }
}

/// The part of a slanted guideline inside `rect` (screen space). The
/// line is drawn out both ways from the point of it nearest the window's
/// middle, past the window's corners: drawn out a fixed length from the
/// point the guideline was made at, it fell short of the window once the
/// view was zoomed in far from that point, and the guideline vanished
/// (#3337, #3342).
fn angled_guide_on_screen(
    view: &crate::view::View,
    line: tracedraw_core::document::GuideLine,
    rect: ERect,
) -> Option<(Pos2, Pos2)> {
    let (o, d) = line.point_and_direction();
    let mid = view.to_page(rect.center());
    let at = o + d * (mid - o).dot(d);
    let reach = (rect.width().hypot(rect.height()) / view.zoom.max(1e-6)) as f64 + 1.0;
    clip_segment(view.to_screen(at - d * reach), view.to_screen(at + d * reach), rect)
}

/// One guideline across the drawing window.
fn draw_guide_line(
    app: &App,
    painter: &Painter,
    rect: ERect,
    line: tracedraw_core::document::GuideLine,
    color: Color32,
    pattern: &[f32],
) {
    use tracedraw_core::document::GuideLine;
    let view = &app.view;
    match line {
        GuideLine::Horizontal { y } => {
            let sy = view.to_screen(Point::new(0.0, y)).y.round() + 0.5;
            if sy >= rect.top() && sy <= rect.bottom() {
                pattern_line(
                    painter,
                    Pos2::new(rect.left(), sy),
                    Pos2::new(rect.right(), sy),
                    color,
                    pattern,
                );
            }
        }
        GuideLine::Vertical { x } => {
            let sx = view.to_screen(Point::new(x, 0.0)).x.round() + 0.5;
            if sx >= rect.left() && sx <= rect.right() {
                pattern_line(
                    painter,
                    Pos2::new(sx, rect.top()),
                    Pos2::new(sx, rect.bottom()),
                    color,
                    pattern,
                );
            }
        }
        GuideLine::Angled { .. } => {
            if let Some((c0, c1)) = angled_guide_on_screen(view, line, rect) {
                pattern_line(painter, c0, c1, color, pattern);
            }
        }
    }
}

/// Guidelines across the drawing window in their colour and style; the
/// selected ones red, one being dragged where it would go, the rotation
/// handles of a guideline in rotate mode.
pub fn draw_guides(app: &App, painter: &Painter, rect: ERect) {
    if !app.show_guides || app.symbol_clean_sheet() {
        return;
    }
    if app.doc().page(app.page).is_err() {
        return;
    }
    // The guidelines not being edited (the master page's, which every
    // page shows, or the page's own, #1928), as they are.
    let others = if app.other_guides_shown() {
        app.other_guides_on_page()
    } else {
        Vec::new()
    };
    for g in others.iter().filter(|g| !g.hidden) {
        let color = to_color32(app.guide_color(g));
        draw_guide_line(app, painter, rect, g.line, color, g.style.pattern());
    }
    // The objects on the guides layers, in the guideline colour (#5810).
    let guide_paths = app.guide_object_paths();
    if !guide_paths.is_empty() {
        let color = to_color32(app.doc().metadata.guides.color);
        for path in &guide_paths {
            for (pts, closed) in flatten(path, &app.view) {
                if pts.len() < 2 {
                    continue;
                }
                let mut pts = pts;
                if closed {
                    pts.push(pts[0]);
                }
                painter.add(egui::Shape::line(pts, EStroke::new(1.0, color)));
            }
        }
    }
    let moving = app.guide_drag_moves();
    // Each set of guidelines has its own eye in the Objects docker (#1775).
    let edited = if app.edited_guides_shown() {
        app.page_guides()
    } else {
        Vec::new()
    };
    for (i, g) in edited.iter().enumerate() {
        // Hidden by its own eye in the Objects docker (#1775).
        if g.hidden {
            continue;
        }
        let moved = moving.iter().find(|(k, _)| *k == i).map(|(_, g)| g);
        let g = match &app.drag {
            Drag::RotateGuide { index, guide, .. } if *index == i => guide,
            // A copy leaves the guideline in place and shows the copy.
            _ if app.drag_copy => g,
            _ => moved.unwrap_or(g),
        };
        let color = if app.selected_guides.contains(&i) {
            GUIDE_SELECTED
        } else {
            to_color32(app.guide_color(g))
        };
        draw_guide_line(app, painter, rect, g.line, color, g.style.pattern());
    }
    // The guidelines what is being dragged snapped to, highlighted
    // (#3073).
    for line in app.snapped_guides() {
        draw_snapped_guide(app, painter, rect, line);
    }
    // The other pages' guidelines in the Multipage View, each within its
    // page (#1448).
    for (g, page_rect) in app.other_page_guides() {
        let paper = app.view.rect_to_screen(page_rect).intersect(rect);
        if paper.width() < 1.0 || paper.height() < 1.0 {
            continue;
        }
        let color = to_color32(app.guide_color(&g));
        draw_guide_line(app, painter, paper, g.line, color, g.style.pattern());
    }
    // The copies a right click during the drag will leave.
    if app.drag_copy {
        for (_, g) in &moving {
            draw_guide_line(
                app,
                painter,
                rect,
                g.line,
                GUIDE_SELECTED,
                g.style.pattern(),
            );
        }
    }
    if let Drag::NewGuide { horizontal, pos } = &app.drag {
        use tracedraw_core::document::GuideLine;
        let line = if *horizontal {
            GuideLine::Horizontal { y: pos.y }
        } else {
            GuideLine::Vertical { x: pos.x }
        };
        let color = to_color32(app.doc().metadata.guides.color);
        draw_guide_line(
            app,
            painter,
            rect,
            line,
            color,
            tracedraw_core::document::GuideStyle::default().pattern(),
        );
    }
    if let Some((_, pivot, handles)) = app.guide_rotate_handles() {
        let c = app.view.to_screen(pivot);
        let s = EStroke::new(1.0, Tokens::HANDLE);
        painter.circle_filled(c, 4.0, Color32::WHITE);
        painter.circle_stroke(c, 4.0, s);
        painter.circle_filled(c, 1.2, Tokens::HANDLE);
        for h in handles {
            let p = app.view.to_screen(h);
            let d = (p - c).normalized();
            let n = egui::vec2(-d.y, d.x);
            // A curved double arrow across the line, as the skew and
            // rotate handles of objects.
            let a = p + n * 6.0 - d * 2.0;
            let b = p - n * 6.0 - d * 2.0;
            painter.add(epaint::PathShape::line(
                vec![a, p + d * 1.5, b],
                EStroke::new(1.5, Tokens::HANDLE),
            ));
            painter.line_segment([a, a + d * 3.0], s);
            painter.line_segment([b, b + d * 3.0], s);
        }
    }
}

/// Outlines a docker previews (the Corners docker's cut): dashed in the
/// selection colour over the drawing.
pub fn draw_docker_preview(app: &App, painter: &Painter) {
    let stroke = EStroke::new(1.0, Tokens::SELECTION);
    for path in &app.docker_preview {
        for (mut pts, closed) in flatten(path, &app.view) {
            if closed {
                if let Some(first) = pts.first().copied() {
                    pts.push(first);
                }
            }
            dashed_polyline(painter, &pts, stroke, 4.0, 3.0);
        }
    }
    // The marked point (the Coordinates docker's origin point): a blue
    // node.
    if let Some(p) = app.docker_preview_point {
        let c = app.view.to_screen(p);
        let r = ERect::from_center_size(c, egui::vec2(7.0, 7.0));
        painter.rect_filled(r, 0.0, Tokens::SELECTION);
        painter.rect_stroke(
            r,
            0.0,
            EStroke::new(1.0, Color32::WHITE),
            egui::StrokeKind::Outside,
        );
    }
}

/// A polyline drawn in dashes of `on` px with `off` px gaps.
pub(crate) fn dashed_polyline(painter: &Painter, pts: &[Pos2], stroke: EStroke, on: f32, off: f32) {
    let period = on + off;
    let mut walked = 0.0f32;
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let len = a.distance(b);
        if len <= 0.0 {
            continue;
        }
        let dir = (b - a) / len;
        let mut t = 0.0f32;
        while t < len {
            let phase = (walked + t) % period;
            if phase < on {
                let end = (t + (on - phase)).min(len);
                painter.line_segment([a + dir * t, a + dir * end], stroke);
                t = end;
            } else {
                t += period - phase;
            }
        }
        walked += len;
    }
}

/// The mark of a snapping mode, about 11 px across, centred on `c`.
pub fn draw_snap_glyph(
    painter: &Painter,
    c: Pos2,
    mode: crate::snap_points::SnapMode,
    color: Color32,
) {
    draw_snap_glyph_width(painter, c, mode, color, 1.5);
}

fn draw_snap_glyph_width(
    painter: &Painter,
    c: Pos2,
    mode: crate::snap_points::SnapMode,
    color: Color32,
    width: f32,
) {
    use crate::snap_points::SnapMode;
    let s = EStroke::new(width, color);
    let h = 5.0;
    let v = egui::vec2;
    match mode {
        SnapMode::Node => {
            painter.rect_stroke(
                ERect::from_center_size(c, v(2.0 * h - 1.0, 2.0 * h - 1.0)),
                0.0,
                s,
                epaint::StrokeKind::Middle,
            );
        }
        SnapMode::Intersection => {
            painter.line_segment([c + v(-h, -h), c + v(h, h)], s);
            painter.line_segment([c + v(-h, h), c + v(h, -h)], s);
        }
        SnapMode::Midpoint => {
            painter.add(epaint::PathShape::closed_line(
                vec![c + v(0.0, -h), c + v(h, h - 1.0), c + v(-h, h - 1.0)],
                s,
            ));
        }
        SnapMode::Quadrant => {
            painter.add(epaint::PathShape::closed_line(
                vec![c + v(0.0, -h), c + v(h, 0.0), c + v(0.0, h), c + v(-h, 0.0)],
                s,
            ));
        }
        SnapMode::Tangent => {
            painter.circle_stroke(c + v(0.0, 1.5), h - 1.5, s);
            painter.line_segment([c + v(-h, -h + 2.0), c + v(h, -h + 2.0)], s);
        }
        SnapMode::Perpendicular => {
            painter.line_segment([c + v(-h, h), c + v(h, h)], s);
            painter.line_segment([c + v(0.0, h), c + v(0.0, -h)], s);
        }
        SnapMode::Edge => {
            // A square with a short tick out of the middle of each side.
            let e = h - 0.5;
            painter.rect_stroke(
                ERect::from_center_size(c, v(2.0 * e, 2.0 * e)),
                0.0,
                s,
                epaint::StrokeKind::Middle,
            );
            for d in [v(1.0, 0.0), v(-1.0, 0.0), v(0.0, 1.0), v(0.0, -1.0)] {
                painter.line_segment([c + d * e, c + d * (e + 2.0)], s);
            }
        }
        SnapMode::Center => {
            // A circle with a cross inside it.
            painter.circle_stroke(c, h + 0.5, s);
            painter.line_segment([c + v(-h, 0.0), c + v(h, 0.0)], s);
            painter.line_segment([c + v(0.0, -h), c + v(0.0, h)], s);
        }
        SnapMode::TextBaseline => {
            // A "T" standing on its baseline.
            painter.line_segment([c + v(-h - 1.0, h), c + v(h + 1.0, h)], s);
            let thin = EStroke::new(1.0, color);
            painter.line_segment([c + v(-h + 1.0, -h), c + v(h - 1.0, -h)], thin);
            painter.line_segment([c + v(0.0, -h), c + v(0.0, h - 2.0)], thin);
        }
        SnapMode::Grid => {
            // Two lines each way, the point where they would cross.
            let thin = EStroke::new(1.0, color);
            for d in [-h / 2.0, h / 2.0] {
                painter.line_segment([c + v(d, -h), c + v(d, h)], thin);
                painter.line_segment([c + v(-h, d), c + v(h, d)], thin);
            }
        }
        SnapMode::Guideline => {
            // A line through the point, broken around it.
            painter.line_segment([c + v(-h - 1.0, 0.0), c + v(-2.0, 0.0)], s);
            painter.line_segment([c + v(2.0, 0.0), c + v(h + 1.0, 0.0)], s);
            painter.circle_filled(c, 1.5, color);
        }
    }
}

/// The point the pointer snapped to: its mode's mark and, with screen
/// tips on, the mode's name beside it (Options > Snapping).
pub fn draw_snap_mark(app: &App, painter: &Painter) {
    let Some(t) = app.snap_mark.get() else {
        return;
    };
    if !app.settings.snap.show_marks {
        return;
    }
    let c = app.view.to_screen(t.point);
    // While dragging or measuring with a dimension tool, the edge snapped
    // to lights up in blue.
    let highlight_edge = !matches!(app.drag, crate::app::Drag::None)
        || app.is_dimension_tool()
        || app.dimension_dragging;
    if let (Some(seg), true) = (t.edge, highlight_edge) {
        let pts: Vec<Pos2> = (0..=24)
            .map(|i| {
                app.view
                    .to_screen(tracedraw_core::geometry::ParamCurve::eval(
                        &seg,
                        i as f64 / 24.0,
                    ))
            })
            .collect();
        painter.add(egui::Shape::line(
            pts,
            EStroke::new(1.5, Tokens::DRAG_OUTLINE),
        ));
    }
    // The mark in black on a white halo, so it reads on any colour.
    draw_snap_glyph_halo(painter, c, t.mode);
    if app.settings.snap.screen_tips {
        // The mode's name in blue beside it, haloed in white.
        let font = egui::FontId::proportional(11.0);
        let text = crate::i18n::tr(t.mode.tip_key());
        let at = c + egui::vec2(12.0, -7.0);
        let halo = painter.layout_no_wrap(text.clone(), font.clone(), Color32::WHITE);
        for (dx, dy) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)] {
            painter.galley(at + egui::vec2(dx, dy), halo.clone(), Color32::WHITE);
        }
        let galley = painter.layout_no_wrap(text, font, Tokens::SELECTION);
        painter.galley(at, galley, Tokens::SELECTION);
    }
}

/// A line in a guide's style.
fn guide_line(
    painter: &Painter,
    a: Pos2,
    b: Pos2,
    stroke: EStroke,
    style: crate::live_guides::GuideStyle,
) {
    use crate::live_guides::GuideStyle as S;
    match style {
        S::Solid => {
            painter.line_segment([a, b], stroke);
        }
        S::Dashed => {
            painter.extend(egui::Shape::dashed_line(&[a, b], stroke, 6.0, 4.0));
        }
        S::Dotted => {
            painter.extend(egui::Shape::dashed_line(&[a, b], stroke, 1.5, 3.0));
        }
    }
}

/// The width and height of `r` (page mm) in the drawing units, as a
/// shape being drawn shows them with Options > Display > the size
/// while drawing on (#4701): "40.00 × 25.50 mm".
pub fn live_size_text(app: &App, r: Rect) -> String {
    let u = app.units;
    format!(
        "{:.2} \u{00D7} {:.2} {}",
        u.world_from_mm(r.width().abs()),
        u.world_from_mm(r.height().abs()),
        u.short()
    )
}

/// The colour of the backing under the size shown while drawing.
const SIZE_TAG_BACK: Color32 = Color32::from_rgba_premultiplied(30, 30, 34, 230);

/// The size shown while drawing (#4701): white text on a dark rounded
/// backing, centred under `top` (the middle of its top edge), so it
/// reads the same over the white page, the dark area around it and
/// coloured objects (#5256). Gives the backing's rectangle.
fn size_tag(painter: &Painter, top: Pos2, text: String) -> ERect {
    let font = egui::FontId::proportional(11.0);
    let galley = painter.layout_no_wrap(text, font, Color32::WHITE);
    let pad = egui::vec2(6.0, 3.0);
    let back = ERect::from_min_size(
        egui::pos2(top.x - galley.size().x / 2.0 - pad.x, top.y),
        galley.size() + pad * 2.0,
    );
    painter.rect_filled(back, 4.0, SIZE_TAG_BACK);
    painter.galley(back.min + pad, galley, Color32::WHITE);
    back
}

/// Text haloed in white, so it reads on any drawing; `at` is its bottom
/// left corner, or its bottom right with `right`.
fn haloed_text(painter: &Painter, at: Pos2, text: String, color: Color32, right: bool) {
    let font = egui::FontId::proportional(11.0);
    let halo = painter.layout_no_wrap(text.clone(), font.clone(), Color32::WHITE);
    let size = halo.size();
    let at = at - egui::vec2(if right { size.x } else { 0.0 }, size.y);
    for (dx, dy) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)] {
        painter.galley(at + egui::vec2(dx, dy), halo.clone(), Color32::WHITE);
    }
    let galley = painter.layout_no_wrap(text, font, color);
    painter.galley(at, galley, color);
}

/// This frame's alignment lines, equal gaps and dynamic guide, one pixel
/// wide in screen space, clipped to the canvas.
pub fn draw_live_guides(app: &App, painter: &Painter, canvas: ERect) {
    let Ok(o) = app.live_guides.try_borrow() else {
        return;
    };
    if o.is_empty() {
        return;
    }
    let painter = painter.with_clip_rect(canvas);
    let a = &app.settings.snap.align;
    let [r, g, b] = a.color;
    let stroke = EStroke::new(1.0, Color32::from_rgb(r, g, b));
    for l in &o.lines {
        let (p, q) = (app.view.to_screen(l.a), app.view.to_screen(l.b));
        // A little past both ends.
        let d = q - p;
        let u = if d.length() > 0.5 {
            d.normalized()
        } else {
            egui::Vec2::ZERO
        };
        guide_line(&painter, p - u * 6.0, q + u * 6.0, stroke, a.style);
    }
    for l in &o.gaps {
        let (p, q) = (app.view.to_screen(l.a), app.view.to_screen(l.b));
        let d = q - p;
        if d.length() < 0.5 {
            continue;
        }
        let n = egui::vec2(-d.y, d.x).normalized() * 4.0;
        painter.line_segment([p, q], stroke);
        painter.line_segment([p - n, p + n], stroke);
        painter.line_segment([q - n, q + n], stroke);
    }
    for l in &o.sizes {
        // Outside the box: below a width, left of a height.
        let (p, q) = (app.view.to_screen(l.a), app.view.to_screen(l.b));
        let d = q - p;
        if d.length() < 0.5 {
            continue;
        }
        let off = if d.x.abs() >= d.y.abs() {
            egui::vec2(0.0, 7.0)
        } else {
            egui::vec2(-7.0, 0.0)
        };
        let (p, q) = (p + off, q + off);
        let u = d.normalized();
        let n = egui::vec2(-u.y, u.x) * 4.0;
        painter.line_segment([p, q], stroke);
        painter.line_segment([p - n, p + n], stroke);
        painter.line_segment([q - n, q + n], stroke);
        // Two strokes across the middle: the same size.
        let m = p + d * 0.5;
        for k in [-1.5, 1.5] {
            let c = m + u * k;
            painter.line_segment([c - n * 0.75, c + n * 0.75], stroke);
        }
    }
    if let Some(h) = o.dynamic {
        let dopt = &app.settings.snap.dynamic;
        let [r, g, b] = dopt.color;
        let color = Color32::from_rgb(r, g, b);
        let stroke = EStroke::new(1.0, color);
        let view = app.view.visible_page_rect(canvas);
        let mut guides = vec![(h.anchor, h.angle)];
        if let Some((c, ang)) = h.cross {
            // The other guide through the crossing.
            guides.push((c, ang));
        }
        for (anchor, angle) in guides {
            if let Some(s) = crate::live_guides::guide_in_view(anchor, angle, view) {
                guide_line(
                    &painter,
                    app.view.to_screen(s.a),
                    app.view.to_screen(s.b),
                    stroke,
                    dopt.style,
                );
            }
        }
        // The anchor: a small cross.
        let c = app.view.to_screen(h.anchor);
        for (dx, dy) in [(-4.0, -4.0), (4.0, -4.0)] {
            painter.line_segment([c + egui::vec2(dx, dy), c - egui::vec2(dx, dy)], stroke);
        }
        let to = app.view.to_screen(h.point);
        if dopt.ticks {
            let along = to - c;
            if along.length() > 0.5 {
                let n = egui::vec2(-along.y, along.x).normalized() * 3.0;
                // Ticks closer than 3 px would be a smear: skip them.
                let step_px = dopt.tick_mm.max(0.01) as f32 * app.view.zoom;
                if step_px >= 3.0 {
                    for t in crate::live_guides::ticks(h.anchor, h.point, dopt.tick_mm, 1000) {
                        let s = app.view.to_screen(t);
                        painter.line_segment([s - n, s + n], stroke);
                    }
                }
            }
        }
        if dopt.tooltip {
            let u = app.units;
            let text = format!(
                "{:.2} {}, {:.1}\u{00B0}",
                u.world_from_mm(h.distance()),
                u.short(),
                h.bearing()
            );
            // Beside the guide, on its upper side, clear of the pointer.
            let a = h.angle.to_radians() as f32;
            let mut n = egui::vec2(a.sin(), a.cos());
            if n.y > 0.0 || (n.y.abs() < 1e-3 && n.x < 0.0) {
                n = -n;
            }
            haloed_text(&painter, to + n * 14.0, text, color, n.x < -0.01);
        }
    }
}

/// A snap mark in black over a wider white copy of itself.
fn draw_snap_glyph_halo(painter: &Painter, c: Pos2, mode: crate::snap_points::SnapMode) {
    // The halo: the same mark, thicker, in white.
    draw_snap_glyph_width(painter, c, mode, Color32::WHITE, 3.5);
    draw_snap_glyph_width(painter, c, mode, Tokens::HANDLE, 1.3);
}

#[derive(Default)]
pub(crate) struct MeshGridCache {
    selection: Option<std::rc::Rc<Vec<tracedraw_core::document::Shape>>>,
    zoom: f32,
    grids: std::collections::HashMap<tracedraw_core::ShapeId, Vec<MeshGridEdge>>,
}

struct MeshGridEdge {
    curve: kurbo::CubicBez,
    points: Vec<Pos2>,
}

impl MeshGridCache {
    fn update(&mut self, shapes: &std::rc::Rc<Vec<tracedraw_core::document::Shape>>, view: &View) {
        let zoom_changed = self.zoom != view.zoom;
        if !zoom_changed
            && self
                .selection
                .as_ref()
                .is_some_and(|previous| std::rc::Rc::ptr_eq(previous, shapes))
        {
            return;
        }
        self.grids.retain(|id, _| {
            shapes
                .iter()
                .any(|s| s.id == *id && matches!(s.fill, tracedraw_core::Fill::Mesh(_)))
        });
        let view = View {
            zoom: view.zoom,
            origin: Pos2::ZERO,
        };
        for shape in shapes.iter() {
            let tracedraw_core::Fill::Mesh(mesh) = &shape.fill else {
                continue;
            };
            if mesh.nodes.is_empty() {
                self.grids.remove(&shape.id);
                continue;
            }
            let edges = self.grids.entry(shape.id).or_default();
            let mut index = 0;
            let mut update_edge = |r, c, across| {
                let Some(curve) = mesh.edge(r, c, across).map(|e| shape.transform * e) else {
                    return;
                };
                if let Some(edge) = edges.get_mut(index) {
                    if zoom_changed || edge.curve != curve {
                        edge.points = mesh_edge_points(curve, &view);
                        edge.curve = curve;
                    }
                } else {
                    edges.push(MeshGridEdge {
                        curve,
                        points: mesh_edge_points(curve, &view),
                    });
                }
                index += 1;
            };
            for r in 0..=mesh.rows {
                for c in 0..mesh.cols {
                    update_edge(r, c, true);
                }
            }
            for c in 0..=mesh.cols {
                for r in 0..mesh.rows {
                    update_edge(r, c, false);
                }
            }
            edges.truncate(index);
        }
        self.zoom = view.zoom;
        self.selection = Some(shapes.clone());
    }

    fn draw(&self, id: tracedraw_core::ShapeId, painter: &Painter, origin: Pos2, color: Color32) {
        let Some(edges) = self.grids.get(&id) else {
            return;
        };
        let offset = origin.to_vec2();
        let stroke = EStroke::new(1.0, color);
        for edge in edges {
            if let [a, b] = edge.points.as_slice() {
                painter.line_segment([*a + offset, *b + offset], stroke);
            } else if !edge.points.is_empty() {
                let points = edge.points.iter().map(|p| *p + offset).collect();
                painter.add(egui::Shape::line(points, stroke));
            }
        }
    }
}

/// A mesh edge flattened to a quarter of a screen point. The edge is
/// already in page space so scaled objects get the same screen accuracy.
fn mesh_edge_points(edge: kurbo::CubicBez, view: &View) -> Vec<Pos2> {
    if !edge.is_finite()
        || !view.zoom.is_finite()
        || view.zoom <= 0.0
        || [edge.p0, edge.p1, edge.p2, edge.p3]
            .into_iter()
            .map(|p| view.to_screen(p))
            .any(|p| !p.x.is_finite() || !p.y.is_finite())
    {
        return Vec::new();
    }
    fn append(
        edge: kurbo::CubicBez,
        view: &View,
        tolerance: f64,
        depth: u8,
        points: &mut Vec<Pos2>,
    ) {
        // A Bezier stays in its control hull, so these distances bound
        // the curve's error from the chord. Straight edges need no split.
        if depth == 0
            || (seg_dist(edge.p0, edge.p3, edge.p1) <= tolerance
                && seg_dist(edge.p0, edge.p3, edge.p2) <= tolerance)
        {
            points.push(view.to_screen(edge.p3));
        } else {
            use kurbo::ParamCurve;
            let (left, right) = edge.subdivide();
            append(left, view, tolerance, depth - 1, points);
            append(right, view, tolerance, depth - 1, points);
        }
    }
    let mut points = Vec::with_capacity(2);
    points.push(view.to_screen(edge.p0));
    // At most 4096 segments, including pathological coordinates from a
    // file; the depth limit also bounds stack usage and work per edge.
    append(
        edge,
        view,
        0.25 / view.zoom.max(0.05) as f64,
        12,
        &mut points,
    );
    points
}

/// Effect nodes (perspective, blur pins, mesh) of the selection with the
/// Shape tool (and the mesh with the Mesh Fill tool): small blue squares
/// joined by a frame, the blur pins round.
pub fn draw_effect_nodes(app: &App, painter: &Painter) {
    if !matches!(
        app.tool,
        crate::tools::Tool::Shape
            | crate::tools::Tool::MeshFill
            | crate::tools::Tool::InteractiveFill
            | crate::tools::Tool::Envelope
    ) {
        if let Ok(mut cache) = app.mesh_grid_cache.try_borrow_mut() {
            *cache = MeshGridCache::default();
        }
        return;
    }
    // The Envelope tool edits only a mesh envelope's grid.
    let envelope_tool = app.tool == crate::tools::Tool::Envelope;
    let shapes = app.selected_rc();
    let Ok(mut mesh_grids) = app.mesh_grid_cache.try_borrow_mut() else {
        return;
    };
    mesh_grids.update(&shapes, &app.view);
    for s in shapes.iter() {
        let mut nodes = crate::interaction2::effect_nodes(s);
        if envelope_tool {
            nodes.retain(|(i, _)| crate::interaction2::is_mesh_envelope_node(*i));
        }
        if nodes.is_empty() {
            continue;
        }
        let blue = egui::Color32::from_rgb(40, 110, 220);
        // The perspective frame (envelopes: `ui::envelope_ui`).
        let persp: Vec<egui::Pos2> = nodes
            .iter()
            .filter(|(i, _)| (100..104).contains(i))
            .map(|(_, p)| app.view.to_screen(*p))
            .collect();
        if persp.len() == 4 && !envelope_tool {
            let mut pts = persp.clone();
            pts.push(persp[0]);
            painter.add(egui::Shape::line(pts, egui::Stroke::new(1.0, blue)));
        }
        // The mesh envelope's grid lines, bent as the mesh bends them.
        let mesh_env = s.effects.iter().enumerate().rev().find_map(|(at, e)| match e {
            tracedraw_core::live::Effect::MeshEnvelope { cols, rows, points } => {
                Some((at, *cols, *rows, points))
            }
            _ => None,
        });
        if let Some((at, cols, rows, points)) = mesh_env {
            use tracedraw_core::geometry::Point;
            let b = tracedraw_core::live::warp_box(s, at);
            let grid = |c: f64, r: f64| {
                Point::new(
                    b.x0 + b.width() * c / cols.max(1) as f64,
                    b.y0 + b.height() * r / rows.max(1) as f64,
                )
            };
            let line = |a: Point, z: Point| {
                let pts: Vec<egui::Pos2> = (0..=8)
                    .map(|i| a.lerp(z, i as f64 / 8.0))
                    .map(|q| tracedraw_core::envelope::mesh_point(points, cols, rows, b, q))
                    .map(|q| app.view.to_screen(s.transform * q))
                    .collect();
                painter.add(egui::Shape::line(pts, egui::Stroke::new(1.0, blue)));
            };
            for r in 0..=rows {
                for c in 0..cols {
                    line(grid(c as f64, r as f64), grid(c as f64 + 1.0, r as f64));
                }
            }
            for c in 0..=cols {
                for r in 0..rows {
                    line(grid(c as f64, r as f64), grid(c as f64, r as f64 + 1.0));
                }
            }
        }
        // Mesh grid lines follow the curves at this zoom; straight edges
        // remain one segment, even when another edge in the mesh bends.
        if !envelope_tool {
            mesh_grids.draw(s.id, painter, app.view.origin, blue);
        }
        // The selected mesh node's handles: one on each grid line leaving
        // it, dragged to bend the line (discussion #2073).
        if let Some((_, i)) = app.selected_mesh_node().filter(|(id, _)| *id == s.id) {
            let base = crate::mesh_tool::MESH_NODE_BASE + i;
            if let Some(node) = crate::interaction2::effect_point(s, base) {
                let from = app.view.to_screen(node);
                for (k, q) in crate::interaction2::mesh_handle_points(s, i) {
                    let to = app.view.to_screen(q);
                    painter.line_segment([from, to], egui::Stroke::new(1.0, blue));
                    let held = app.effect_node_drag == Some((s.id, k));
                    painter.circle(
                        to,
                        3.5,
                        if held { blue } else { egui::Color32::WHITE },
                        egui::Stroke::new(1.0, blue),
                    );
                }
            }
        }
        // The chosen colour point's spread: a ring as far as its colour
        // reaches, with a handle on it to drag (#3947).
        if let Some((_, i)) = app.selected_color_point().filter(|(id, _)| *id == s.id) {
            if let Some((at, r, h)) = crate::color_points::spread_ring(s, i) {
                let c = app.view.to_screen(at);
                let rs = r as f32 * app.view.zoom;
                painter.circle_stroke(c, rs, egui::Stroke::new(1.0, blue));
                let k = crate::color_points::SPREAD_HANDLE_BASE + i;
                let held = app.effect_node_drag == Some((s.id, k));
                painter.circle(
                    app.view.to_screen(h),
                    4.0,
                    if held { blue } else { egui::Color32::WHITE },
                    egui::Stroke::new(1.0, blue),
                );
            }
        }
        // Every chosen mesh node shows filled (discussion #2387).
        let chosen: Vec<usize> = app
            .selected_mesh_nodes()
            .filter(|(id, _)| *id == s.id)
            .map(|(_, v)| v)
            .unwrap_or_default();
        // Blur pins: a round handle each, with a thin ring as wide as
        // its blur radius.
        let pin_radii: Vec<f64> = s
            .effects
            .iter()
            .find_map(|e| match e {
                tracedraw_core::live::Effect::GaussianBlur { pins, .. } => {
                    Some(pins.iter().map(|p| p.radius).collect())
                }
                _ => None,
            })
            .unwrap_or_default();
        for (i, p) in nodes {
            let sp = app.view.to_screen(p);
            if let Some(k) = crate::interaction2::blur_pin_of(i) {
                let held = app.effect_node_drag == Some((s.id, i))
                    || app.selected_effect_node == Some((s.id, i));
                let ring = pin_radii.get(k).copied().unwrap_or(0.0) * app.view.zoom as f64;
                if ring.is_finite() && ring > 5.0 {
                    painter.circle_stroke(
                        sp,
                        ring.min(4000.0) as f32,
                        egui::Stroke::new(1.0, blue.gamma_multiply(0.6)),
                    );
                }
                painter.circle(
                    sp,
                    4.5,
                    if held { blue } else { egui::Color32::WHITE },
                    egui::Stroke::new(1.0, blue),
                );
                continue;
            }
            let r = egui::Rect::from_center_size(sp, egui::vec2(7.0, 7.0));
            let selected = app
                .effect_node_drag
                .map(|(id, k)| id == s.id && k == i)
                .unwrap_or(false)
                || app.selected_effect_node == Some((s.id, i))
                || crate::mesh_tool::mesh_node_of(i).is_some_and(|k| chosen.contains(&k));
            painter.rect_filled(r, 0.0, if selected { blue } else { egui::Color32::WHITE });
            painter.rect_stroke(
                r,
                0.0,
                egui::Stroke::new(1.0, blue),
                egui::StrokeKind::Outside,
            );
        }
    }
}

#[cfg(test)]
mod node_look_tests {
    use super::*;

    /// The size shown while drawing is white text on a dark rounded
    /// backing under the box, the same over the page and the dark area
    /// around it (#5256).
    #[test]
    fn the_size_while_drawing_sits_on_a_dark_backing() {
        let ctx = crate::theme::ui_context();
        let mut back = ERect::NOTHING;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            back = size_tag(ui.painter(), egui::pos2(200.0, 100.0), "40.00 \u{00D7} 25.50 mm".into());
        });
        assert!((back.center().x - 200.0).abs() < 0.5, "{back:?}");
        assert_eq!(back.top(), 100.0);
        let mut filled = None;
        let mut ink = None;
        for c in &out.shapes {
            match &c.shape {
                egui::epaint::Shape::Rect(r) => filled = Some((r.rect, r.fill)),
                egui::epaint::Shape::Text(t) => ink = Some((t.pos, t.fallback_color)),
                _ => {}
            }
        }
        let (rect, fill) = filled.expect("a backing");
        assert_eq!(rect, back);
        let luma = |c: Color32| 0.3 * c.r() as f32 + 0.59 * c.g() as f32 + 0.11 * c.b() as f32;
        assert!(luma(fill) < 60.0 && fill.a() > 200, "dark and nearly solid: {fill:?}");
        let (pos, color) = ink.expect("the text");
        assert_eq!(color, Color32::WHITE);
        assert!(back.contains(pos));
        out.textures_delta.clear();
    }

    /// The size a shape being drawn shows, in the drawing units (#4701).
    #[test]
    fn the_size_while_drawing_reads_in_the_drawing_units() {
        let mut app = App::headless();
        assert!(!app.settings.live_draw_size, "off by default");
        app.units = crate::app::Units::Millimeters;
        let r = Rect::new(10.0, 20.0, 50.0, 45.5);
        assert_eq!(live_size_text(&app, r), "40.00 \u{00D7} 25.50 mm");
    }

    /// Nodes take the colour of their type only when Options > Nodes and
    /// Handles asks for it (#3000).
    #[test]
    fn nodes_are_coloured_by_type_when_asked() {
        use tracedraw_core::nodes::NodeType;
        let mut prefs = crate::settings::NodePrefs::default();
        assert_eq!(node_type_color(&prefs, NodeType::Cusp), None);
        prefs.color_by_type = true;
        let colors: Vec<Option<Color32>> = [NodeType::Cusp, NodeType::Smooth, NodeType::Symmetrical]
            .into_iter()
            .map(|k| node_type_color(&prefs, k))
            .collect();
        let [r, g, b] = prefs.smooth_rgb;
        assert_eq!(colors[1], Some(Color32::from_rgb(r, g, b)));
        assert!(colors[0] != colors[1] && colors[1] != colors[2] && colors[0] != colors[2]);
    }

    /// The text spacing handles show an arrow head at each end, as the
    /// spacing goes both ways (#2985).
    #[test]
    fn spacing_arrows_point_both_ways() {
        let c = Pos2::new(100.0, 50.0);
        for horizontal in [true, false] {
            let heads: Vec<Pos2> = spacing_arrow_shapes(c, horizontal, Color32::BLACK)
                .into_iter()
                .filter_map(|s| match s {
                    epaint::Shape::Path(p) if p.points.len() == 3 => Some(p.points[0]),
                    _ => None,
                })
                .collect();
            assert_eq!(heads.len(), 2);
            let d0 = heads[0] - c;
            let d1 = heads[1] - c;
            assert!((d0 + d1).length() < 1e-3, "{heads:?}");
            if horizontal {
                assert!(d0.y.abs() < 1e-3 && d0.x.abs() > 5.0);
            } else {
                assert!(d0.x.abs() < 1e-3 && d0.y.abs() > 5.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::guide_pixel_grid;

    /// #5914: the plain dots grid keeps its mesh for frames that draw the
    /// same dots, and builds a new one when a dot, its size or its colour
    /// changes; the kept mesh is the one built afresh.
    #[test]
    fn the_dots_grid_keeps_its_mesh_while_nothing_changes() {
        use egui::Color32;
        let xs = [10.0f32, 20.0, 30.4];
        let ys = [5.0f32, 15.0];
        let c = Color32::from_gray(90);
        let a = super::dots_mesh(&xs, &ys, 0.8, c);
        let b = super::dots_mesh(&xs, &ys, 0.8, c);
        assert!(std::sync::Arc::ptr_eq(&a, &b), "kept");
        assert_eq!(a.vertices.len(), 4 * xs.len() * ys.len());
        let moved = super::dots_mesh(&[11.0, 21.0, 31.4], &ys, 0.8, c);
        assert!(!std::sync::Arc::ptr_eq(&a, &moved), "a pan builds anew");
        let other = super::dots_mesh(&[11.0, 21.0, 31.4], &ys, 0.8, Color32::RED);
        assert!(!std::sync::Arc::ptr_eq(&moved, &other), "a colour builds anew");
        let scaled = super::dots_mesh(&[11.0, 21.0, 31.4], &ys, 0.5, Color32::RED);
        assert!(!std::sync::Arc::ptr_eq(&other, &scaled), "a scale builds anew");
        let again = super::dots_mesh(&xs, &ys, 0.8, c);
        assert_eq!(again.vertices, a.vertices);
        assert_eq!(again.indices, a.indices);
    }

    /// #5123: straight guidelines cover the same whole number of screen
    /// pixels wherever they fall, at every display scale.
    #[test]
    fn guidelines_keep_one_thickness_at_any_scale() {
        for ppp in [1.0f32, 1.25, 1.5, 1.75, 2.0, 2.5] {
            let (snap, width) = guide_pixel_grid(ppp);
            let want = ppp.round().max(1.0);
            for k in 0..400 {
                let v = 13.0 + k as f32 * 0.37;
                let x0 = snap(v) * ppp;
                let x1 = (snap(v) + width) * ppp;
                assert!((x0 - x0.round()).abs() < 1e-3, "ppp {ppp}: starts at {x0}");
                assert!((x1 - x0 - want).abs() < 1e-3, "ppp {ppp}: {} px", x1 - x0);
            }
        }
        let (snap, width) = guide_pixel_grid(f32::NAN);
        assert_eq!((snap(3.6), width), (3.0, 1.0));
    }

    use super::*;

    /// The whole-path flattening the outline distance and nearest point
    /// used before #4930, kept to check the pruned ones against.
    fn whole_path_distance(path: &BezPath, p: Point, tol: f64) -> (Option<(Point, f64)>, f64) {
        let mut best: Option<(Point, f64)> = None;
        let mut last: Option<Point> = None;
        let mut start: Option<Point> = None;
        let mut take = |a: Point, b: Point| {
            let ab = b - a;
            let len2 = ab.hypot2();
            let t = if len2 > 0.0 { ((p - a).dot(ab) / len2).clamp(0.0, 1.0) } else { 0.0 };
            let q = a + ab * t;
            let d = (p - q).hypot();
            if best.is_none_or(|(_, bd)| d < bd) {
                best = Some((q, d));
            }
        };
        kurbo::flatten(path.elements().iter().copied(), tol, &mut |el| match el {
            PathEl::MoveTo(q) => {
                last = Some(q);
                start = Some(q);
            }
            PathEl::LineTo(q) => {
                if let Some(a) = last {
                    take(a, q);
                }
                last = Some(q);
            }
            PathEl::ClosePath => {
                if let (Some(a), Some(s)) = (last, start) {
                    take(a, s);
                }
                last = start;
            }
            _ => {}
        });
        (best, best.map_or(f64::MAX, |(_, d)| d))
    }

    /// A long wavy curve of `n` cubic segments across `width` mm, closed
    /// or not.
    fn long_curve(n: usize, width: f64, closed: bool) -> BezPath {
        let mut path = BezPath::new();
        let step = width / n as f64;
        path.move_to(Point::new(0.0, 0.0));
        for i in 0..n {
            let x = i as f64 * step;
            let y = if i % 2 == 0 { 3.0 } else { -3.0 };
            path.curve_to(
                Point::new(x + step * 0.3, y),
                Point::new(x + step * 0.7, -y),
                Point::new(x + step, (i as f64 * 0.37).sin()),
            );
        }
        if closed {
            path.line_to(Point::new(width, 40.0));
            path.line_to(Point::new(0.0, 40.0));
            path.close_path();
        }
        path
    }

    /// #4930, #4931: the pruned outline distance, hit test and nearest
    /// point give what flattening the whole path gave, on a cubic's inside,
    /// the closing edge, exactly at the radius, just outside it, an empty
    /// path and a compound path; a miss inside the box of a curve of
    /// 10,000 segments flattens nothing.
    #[test]
    fn pruned_outline_distance_matches_the_whole_path() {
        let open = long_curve(200, 400.0, false);
        let closed = long_curve(200, 400.0, true);
        let mut compound = closed.clone();
        compound.extend(kurbo::Shape::path_elements(&kurbo::Circle::new((200.0, 20.0), 8.0), 0.01));
        let points = [
            Point::new(101.0, 0.4),
            Point::new(200.0, 39.5),
            Point::new(0.2, 20.0),
            Point::new(250.0, 15.0),
            Point::new(-5.0, -5.0),
            Point::new(208.5, 20.0),
            Point::new(399.0, 30.0),
        ];
        for path in [&open, &closed, &compound] {
            for &p in &points {
                let (near, d) = whole_path_distance(path, p, 0.02);
                assert_eq!(nearest_on_path(path, p), near, "{p:?}");
                let (_, d05) = whole_path_distance(path, p, 0.05);
                assert_eq!(distance_to_path(path, p), d05, "{p:?}");
                for r in [0.5, 2.0, d05, d05 - 1e-9] {
                    assert_eq!(path_within(path, p, r), d05 <= r, "{p:?} r {r}");
                }
                // Inside the limit (an exact limit counts), else none.
                assert_eq!(nearest_on_path_within(path, p, d), near);
                assert_eq!(nearest_on_path_within(path, p, d - 1e-9), None);
            }
        }
        let empty = BezPath::new();
        assert_eq!(nearest_on_path(&empty, Point::ZERO), None);
        assert!(!path_within(&empty, Point::ZERO, 1e9));
        // A miss in the box of a long curve, and a hit near one piece.
        let long = long_curve(10_000, 2_000.0, true);
        let far = Point::new(1_000.0, 25.0);
        // The best of five tries each, so other tests running beside it
        // on a busy machine do not decide the outcome.
        let best = |f: &dyn Fn()| {
            (0..5)
                .map(|_| {
                    let t = std::time::Instant::now();
                    f();
                    t.elapsed()
                })
                .min()
                .unwrap_or_default()
        };
        let pruned = best(&|| {
            for _ in 0..20 {
                assert!(!path_within(&long, far, 1.0));
            }
        });
        let whole = best(&|| {
            for _ in 0..20 {
                assert!(whole_path_distance(&long, far, 0.05).1 > 1.0);
            }
        });
        eprintln!("#4930 miss on 10,000 segments: {pruned:?} pruned, {whole:?} whole path (20 picks)");
        assert!(pruned * 3 < whole, "{pruned:?} vs {whole:?}");
        assert!(path_within(&long, Point::new(1_000.1, 0.5), 2.0));
    }

    /// #4928: the Pick tool's marks on 200 curves of 10,000 nodes are the
    /// same as listing every node gave (each subpath start by default, one
    /// first node an object with the every-node option on a multiple
    /// selection), without listing the nodes.
    #[test]
    fn pick_marks_on_long_curves_need_no_node_lists() {
        let curve = |dx: f64, compound: bool| {
            let mut path = long_curve(10_000, 500.0, false);
            if compound {
                path.move_to(Point::new(0.0, 50.0));
                path.line_to(Point::new(10.0, 50.0));
            }
            let mut s = tracedraw_core::Shape::new(
                tracedraw_core::ShapeId(1),
                ShapeKind::Path { path, closed: false },
            );
            s.transform = Affine::translate((dx, 0.0));
            s
        };
        let few: Vec<_> = (0..3).map(|i| curve(i as f64, i == 1)).collect();
        let starts: Vec<Point> = few
            .iter()
            .flat_map(|s| {
                let ShapeKind::Path { path, .. } = &s.kind else { unreachable!() };
                tracedraw_core::nodes::nodes(path)
                    .into_iter()
                    .filter(|n| n.is_start)
                    .map(|n| s.transform * n.pos)
                    .collect::<Vec<_>>()
            })
            .collect();
        assert_eq!(pick_node_marks_first(&few), starts);
        assert_eq!(starts.len(), 4, "the compound curve marks both starts");
        let firsts: Vec<Point> = few
            .iter()
            .map(|s| {
                let ShapeKind::Path { path, .. } = &s.kind else { unreachable!() };
                s.transform * tracedraw_core::nodes::nodes(path)[0].pos
            })
            .collect();
        assert_eq!(pick_node_marks_every(&few), firsts);
        let many: Vec<_> = (0..200).map(|i| curve(i as f64, false)).collect();
        let t = std::time::Instant::now();
        assert_eq!(pick_node_marks_first(&many).len(), 200);
        assert_eq!(pick_node_marks_every(&many).len(), 200);
        let now = t.elapsed();
        // What listing every node of each curve took, as before.
        let t = std::time::Instant::now();
        for s in &many {
            let ShapeKind::Path { path, .. } = &s.kind else { unreachable!() };
            let list = tracedraw_core::nodes::nodes(path);
            assert!(list.iter().filter(|n| n.is_start).count() == 1 && !list.is_empty());
        }
        let before = t.elapsed();
        eprintln!("#4928 marks for 200 curves of 10,000 nodes: {now:?} (node lists {before:?})");
        assert!(now * 3 < before, "{now:?} vs {before:?}");
    }

    /// The colour drag fast path only takes what it can bound: a
    /// selection with a live effect renders as always, a plain one gives
    /// the selection's box widened by the antialiasing hair (#3559).
    #[test]
    fn a_colour_drag_region_leaves_out_what_the_fast_path_cannot_bound() {
        use tracedraw_core::live::Effect;
        use tracedraw_core::Command;
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(0.0, 0.0, 50.0, 40.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.select(vec![id]);
        app.live_fill = Some((0, Some(Color::rgb8(0, 0, 0))));
        app.view.zoom = 4.0;
        let region = live_colour_region(&app, None).expect("a plain selection is bounded");
        assert!(
            (region.x0 - -0.5).abs() < 1e-6
                && (region.y0 - -0.5).abs() < 1e-6
                && (region.x1 - 50.5).abs() < 1e-6
                && (region.y1 - 40.5).abs() < 1e-6,
            "{region:?}"
        );
        app.run(Command::SetEffects {
            shape: id,
            effects: vec![Effect::Symmetry {
                center: Point::new(25.0, 20.0),
                angle: 45.0,
                lines: 6,
                rotate: false,
            }],
        });
        assert!(
            live_colour_region(&app, None).is_none(),
            "a symmetry's copies reach past the object's box"
        );
    }

    /// #4765: a magnifying lens over the selection is drawn anew with it,
    /// so the colour seen through the lens follows the drag.
    #[test]
    fn a_colour_drag_region_takes_in_a_lens_over_the_selection() {
        use tracedraw_core::live::{Effect, Lens};
        use tracedraw_core::Command;
        let mut app = App::headless();
        let lens = app
            .new_shape(ShapeKind::Ellipse {
                rect: Rect::new(30.0, 30.0, 90.0, 90.0),
                arc: None,
            })
            .expect("lens");
        app.run(Command::SetEffects {
            shape: lens,
            effects: vec![Effect::Lens(Lens::Magnify { amount: 2.0 })],
        });
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(0.0, 0.0, 50.0, 40.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.select(vec![id]);
        app.live_fill = Some((0, Some(Color::rgb8(0, 0, 0))));
        let region = live_colour_region(&app, None).expect("bounded");
        assert!(region.x1 >= 90.0 && region.y1 >= 90.0, "{region:?}");
    }

    /// A symbol instance, alone or held in a group or a clip frame, is
    /// out of the fast path: what it draws is its definition, whose
    /// bounds the instance's box does not carry (#3559).
    #[test]
    fn a_symbol_instance_in_the_selection_leaves_the_fast_path() {
        let sym = tracedraw_core::Shape::new(
            tracedraw_core::ShapeId(1),
            ShapeKind::SymbolInstance { index: 0 },
        );
        let group = tracedraw_core::Shape::new(
            tracedraw_core::ShapeId(2),
            ShapeKind::Group {
                children: vec![sym.clone()],
            },
        );
        let clip = tracedraw_core::Shape::new(
            tracedraw_core::ShapeId(3),
            ShapeKind::ClipFrame {
                frame: Box::new(sym.clone()),
                contents: Vec::new(),
            },
        );
        let plain = tracedraw_core::Shape::new(
            tracedraw_core::ShapeId(4),
            ShapeKind::Rect {
                rect: Rect::new(0.0, 0.0, 10.0, 10.0),
                radius: 0.0,
                corners: None,
            },
        );
        assert!(holds_a_symbol(&sym));
        assert!(holds_a_symbol(&group));
        assert!(holds_a_symbol(&clip));
        assert!(!holds_a_symbol(&plain));
    }

    /// #5163: the handles are black, and blue when the option is on and
    /// every selected object is a symbol instance.
    #[test]
    fn symbol_handles_are_blue_only_with_the_option() {
        use tracedraw_core::{Rect, Shape, ShapeId};
        let mut app = App::headless();
        let inst = Shape::new(ShapeId(1), ShapeKind::SymbolInstance { index: 0 });
        let plain = Shape::new(
            ShapeId(2),
            ShapeKind::Rect {
                rect: Rect::new(0.0, 0.0, 10.0, 10.0),
                radius: 0.0,
                corners: None,
            },
        );
        assert_eq!(handle_ink(&app, std::slice::from_ref(&inst)), Color32::BLACK);
        app.settings.symbol_handles_blue = true;
        assert_eq!(handle_ink(&app, std::slice::from_ref(&inst)), SYMBOL_HANDLE);
        assert_eq!(handle_ink(&app, &[inst, plain.clone()]), Color32::BLACK);
        assert_eq!(handle_ink(&app, &[plain]), Color32::BLACK);
    }

    /// #4474: the drag outline of a symbol instance, alone or nested two
    /// groups deep with offsets, is the symbol's 50 x 30 rectangle where
    /// it will drop, not a 10 x 10 stand-in.
    #[test]
    fn the_drag_outline_of_a_symbol_is_its_objects() {
        use kurbo::Shape as _;
        use tracedraw_core::document::Symbol;
        use tracedraw_core::{Command, Rect, Shape, ShapeId};
        let mut app = App::headless();
        app.run(Command::AddSymbol {
            symbol: Symbol {
                name: "Box".into(),
                shape: Shape::new(
                    ShapeId(900),
                    ShapeKind::Rect {
                        rect: Rect::new(0.0, 0.0, 50.0, 30.0),
                        radius: 0.0,
                        corners: None,
                    },
                ),
            },
        });
        let index = app.doc().symbols.len() - 1;
        let mut inst = Shape::new(ShapeId(901), ShapeKind::SymbolInstance { index });
        inst.transform = Affine::translate((5.0, 0.0));
        let t = Affine::translate((100.0, 10.0));
        let b = transform_outline_paths(&app, &inst, t)[0].bounding_box();
        assert!(
            (b.width() - 50.0).abs() < 1e-6 && (b.height() - 30.0).abs() < 1e-6,
            "{b:?}"
        );
        assert!((b.x0 - 105.0).abs() < 1e-6 && (b.y0 - 10.0).abs() < 1e-6, "{b:?}");
        let mut inner = Shape::new(ShapeId(902), ShapeKind::Group { children: vec![inst] });
        inner.transform = Affine::translate((0.0, 20.0));
        let mut outer = Shape::new(ShapeId(903), ShapeKind::Group { children: vec![inner] });
        outer.transform = Affine::translate((7.0, 0.0));
        let mut b = Rect::ZERO;
        for (i, p) in transform_outline_paths(&app, &outer, t).iter().enumerate() {
            b = if i == 0 { p.bounding_box() } else { b.union(p.bounding_box()) };
        }
        assert!(
            (b.width() - 50.0).abs() < 1e-6 && (b.height() - 30.0).abs() < 1e-6,
            "{b:?}"
        );
        assert!((b.x0 - 112.0).abs() < 1e-6 && (b.y0 - 30.0).abs() < 1e-6, "{b:?}");
    }

    /// The drag outline of an object a perspective (or an envelope)
    /// reshapes shows the reshaped object, not the plain one beneath it
    /// (#3569); without the warp it is the plain outline as before.
    #[test]
    fn the_drag_outline_of_a_warped_object_is_its_warped_shape() {
        use kurbo::Shape as _;
        use tracedraw_core::live::Effect;
        use tracedraw_core::{Command, Point, Rect};
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(0.0, 0.0, 100.0, 100.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        let s = app.doc().find_shape(id).expect("rect").clone();
        let t = Affine::scale(2.0);
        let plain = transform_outline_paths(&app, &s, t);
        assert_eq!(plain.len(), 1);
        let b = plain[0].bounding_box();
        assert!(
            (b.x1 - 200.0).abs() < 1e-6 && (b.y1 - 200.0).abs() < 1e-6,
            "{b:?}"
        );
        // A trapezoid: the bottom edge drawn in by 20 on each side.
        app.run(Command::SetEffects {
            shape: id,
            effects: vec![Effect::Perspective {
                corners: [
                    Point::new(0.0, 0.0),
                    Point::new(100.0, 0.0),
                    Point::new(80.0, 100.0),
                    Point::new(20.0, 100.0),
                ],
            }],
        });
        let s = app.doc().find_shape(id).expect("rect").clone();
        let warped = transform_outline_paths(&app, &s, t);
        assert_eq!(warped.len(), 1);
        let b = warped[0].bounding_box();
        assert!(
            (b.x1 - 200.0).abs() < 1e-6,
            "the top keeps its width: {b:?}"
        );
        let bottom: Vec<f64> = warped[0]
            .elements()
            .iter()
            .filter_map(|e| e.end_point())
            .filter(|p| (p.y - 200.0).abs() < 1e-6)
            .map(|p| p.x)
            .collect();
        assert!(
            bottom
                .iter()
                .all(|x| (40.0 - 1e-6..=160.0 + 1e-6).contains(x))
                && !bottom.is_empty(),
            "the bottom drawn in, scaled: {bottom:?}"
        );
    }

    /// #3704: the drag outline over the objects shown while transforming
    /// is on by default and can be turned off; without the objects shown
    /// the outline always shows.
    #[test]
    fn the_outline_over_objects_while_transforming_can_be_hidden() {
        let mut app = App::headless();
        assert!(app.settings.transform_outline_over_objects);
        assert!(shows_transform_outline(&app, true));
        app.settings.transform_outline_over_objects = false;
        assert!(!shows_transform_outline(&app, true));
        assert!(shows_transform_outline(&app, false));
        let old: crate::settings::Settings = serde_json::from_str("{}").expect("old settings");
        assert!(old.transform_outline_over_objects, "on for settings saved before");
    }

    /// In Wireframe the shape being drawn shows its outline one pixel
    /// wide, as it will once drawn; zoomed in, it showed at the outline's
    /// width (#6516).
    #[test]
    fn the_shape_being_drawn_in_wireframe_has_a_thin_outline() {
        let ctx = egui::Context::default();
        let mut app = App::headless();
        app.view.zoom = 60.0;
        let path = tracedraw_core::geometry::Shape::to_path(&Rect::new(0.0, 0.0, 10.0, 10.0), 0.1);
        let mut widest = |app: &App| {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                draw_creation_preview(app, ui.painter(), &path);
            });
            out.textures_delta.clear();
            out.shapes
                .iter()
                .filter_map(|c| match &c.shape {
                    egui::Shape::Path(p) => Some(p.stroke.width),
                    egui::Shape::LineSegment { stroke, .. } => Some(stroke.width),
                    _ => None,
                })
                .fold(0.0f32, f32::max)
        };
        let w = app.default_stroke().map_or(0.0, |s| s.width as f32 * 60.0);
        assert!(w > 2.0, "wider than a pixel at this zoom: {w}");
        assert!(widest(&app) > 2.0, "the outline's width in the normal view");
        app.wireframe = true;
        assert!(widest(&app) <= HALO_WIDTH, "{}", widest(&app));
    }

    /// Options > Display can hide the dashed outlines a selected clip
    /// frame draws of what it holds; on by default and for settings saved
    /// before the box existed.
    #[test]
    fn the_dashed_outline_of_clip_frame_contents_can_be_hidden() {
        let ctx = egui::Context::default();
        let mut app = App::headless();
        let frame = tracedraw_core::Shape::new(
            tracedraw_core::ShapeId(1),
            ShapeKind::Rect {
                rect: Rect::new(0.0, 0.0, 100.0, 100.0),
                radius: 0.0,
                corners: None,
            },
        );
        let content = tracedraw_core::Shape::new(
            tracedraw_core::ShapeId(2),
            ShapeKind::Rect {
                rect: Rect::new(50.0, 50.0, 150.0, 150.0),
                radius: 0.0,
                corners: None,
            },
        );
        let id = app
            .new_shape(ShapeKind::ClipFrame {
                frame: Box::new(frame),
                contents: vec![content],
            })
            .expect("clip frame");
        app.select(vec![id]);
        let mut drawn = |app: &App| {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                draw_clip_contents_outline(app, ui.painter(), None);
            });
            out.textures_delta.clear();
            out.shapes.len()
        };
        // Hidden at first (#5656), dashes when turned on.
        assert!(!app.settings.clip_contents_outline);
        assert_eq!(drawn(&app), 0, "nothing drawn by default");
        app.settings.clip_contents_outline = true;
        assert!(drawn(&app) > 0, "dashes drawn when on");
        app.settings.clip_contents_outline = false;
        let old: crate::settings::Settings =
            serde_json::from_str(r#"{"upgrades": 12, "clip_contents_outline": true}"#)
                .expect("old settings");
        assert!(!old.upgrade().clip_contents_outline, "off once for settings saved before");
        let kept: crate::settings::Settings =
            serde_json::from_str(r#"{"upgrades": 13, "clip_contents_outline": true}"#)
                .expect("settings");
        assert!(kept.upgrade().clip_contents_outline, "turned on afterwards it stays");
        // The frame's own outline (#3804): off by default, a line when on.
        let frame_drawn = |app: &App| {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                draw_clip_frame_outline(app, ui.painter(), None);
            });
            out.textures_delta.clear();
            out.shapes.len()
        };
        assert!(!app.settings.clip_frame_outline);
        assert_eq!(frame_drawn(&app), 0);
        app.settings.clip_frame_outline = true;
        assert!(frame_drawn(&app) > 0);
    }

    /// With Show objects while transforming, a scale drag draws the
    /// objects at their new size while a dashed frame stays at the box
    /// they started from (#3949): the frame is the selection's box before
    /// the drag, which the objects keep until the release.
    #[test]
    fn a_frame_stays_where_a_live_transform_started() {
        let mut app = App::headless();
        app.settings.live_transform_preview = true;
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 30.0, 20.0),
                radius: 0.0,
                corners: None,
            })
            .expect("a rectangle");
        app.select(vec![id]);
        let before = app.selection_bounds().expect("a box");
        app.drag = Drag::Scale {
            handle: Handle::SE,
            anchor: Point::new(before.x0, before.y0),
            start_bounds: before,
            current: Point::new(before.x1 + 40.0, before.y1 + 30.0),
            grab: tracedraw_core::geometry::Vec2::ZERO,
            mods: Default::default(),
            snapped: (false, false),
            flat: (false, false),
            start_geometry: None,
            frame: None,
        };
        let t = app.preview_transform_of(&app.drag).expect("a preview");
        // The objects go to the new size...
        let corner = t * Point::new(before.x1, before.y1);
        assert!(
            (corner - Point::new(before.x1, before.y1)).hypot() > 10.0,
            "{corner:?}"
        );
        // ...and the frame stays.
        assert_eq!(start_frame(&app), Some(before));
    }

    /// Show objects while transforming is off by default (#3569).
    #[test]
    fn objects_are_not_drawn_while_transforming_by_default() {
        assert!(!crate::settings::Settings::default().live_transform_preview);
    }

    /// The direction shows on the end nodes themselves (#3038): each
    /// first node and each last node of an open part has a direction
    /// mark at its own place, and its triangle points that way, its tip
    /// ahead of the node and its base behind.
    #[test]
    fn the_end_nodes_point_along_the_curve() {
        use tracedraw_core::nodes;
        let mut path = tracedraw_core::geometry::BezPath::new();
        path.move_to((0.0, 0.0));
        path.line_to((10.0, 0.0));
        path.curve_to((15.0, 0.0), (20.0, 5.0), (20.0, 10.0));
        path.move_to((40.0, 0.0));
        path.line_to((40.0, 10.0));
        path.line_to((50.0, 10.0));
        path.close_path();
        let marks = nodes::direction_marks(&path);
        let all = nodes::nodes(&path);
        let starts: Vec<_> = all.iter().filter(|n| n.is_start).collect();
        assert_eq!(starts.len(), 2);
        for n in &starts {
            assert!(
                marks.iter().any(|(q, _, st)| *st && (*q - n.pos).hypot() < 1e-9),
                "a start mark on {:?}",
                n.pos
            );
        }
        // The open part's last node, arriving straight down (y grows).
        let end = marks
            .iter()
            .find(|(_, _, st)| !st)
            .expect("an end mark");
        assert!((end.0 - tracedraw_core::geometry::Point::new(20.0, 10.0)).hypot() < 1e-9);
        assert!(all.iter().any(|n| (n.pos - end.0).hypot() < 1e-9));
        // The triangle: its tip ahead along the way, its base behind.
        let p = egui::pos2(100.0, 100.0);
        let d = egui::vec2(0.0, 1.0);
        let [tip, b1, b2] = direction_triangle(p, 10.0, d);
        assert!(tip.y > p.y + 4.0 && (tip.x - p.x).abs() < 1e-4, "{tip:?}");
        assert!(b1.y < p.y && b2.y < p.y);
        assert!((b1.x - b2.x).abs() > 9.0, "the base is across the way");
    }

    /// Non-finite screen geometry is skipped before subdivision.
    #[test]
    fn malformed_mesh_grid_edges_are_skipped() {
        let view = View::default();
        for edge in [
            kurbo::CubicBez::new((0.0, 0.0), (1e200, 1e200), (0.0, 1.0), (1.0, 1.0)),
            kurbo::CubicBez::new((0.0, 0.0), (f64::NAN, 1.0), (1.0, 1.0), (1.0, 0.0)),
            kurbo::CubicBez::new((0.0, 0.0), (0.0, f64::INFINITY), (1.0, 1.0), (1.0, 0.0)),
        ] {
            assert!(mesh_edge_points(edge, &view).is_empty(), "{edge:?}");
        }
        let edge = kurbo::CubicBez::new((0.0, 0.0), (0.0, 1.0), (1.0, 1.0), (1.0, 0.0));
        for zoom in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert!(mesh_edge_points(edge, &View { zoom, ..view }).is_empty());
        }
    }

    #[test]
    fn an_empty_mesh_does_not_enumerate_missing_edges() {
        use tracedraw_core::{Fill, Mesh, Shape, ShapeId};
        let bounds = Rect::new(0.0, 0.0, 100.0, 100.0);
        let mut mesh = Mesh::new(bounds, 1, 1, Color::WHITE);
        mesh.nodes.clear();
        mesh.rows = u32::MAX;
        mesh.cols = u32::MAX;
        let mut shape = Shape::new(
            ShapeId(1),
            ShapeKind::Rect {
                rect: bounds,
                radius: 0.0,
                corners: None,
            },
        );
        shape.fill = Fill::Mesh(mesh);
        let mut cache = MeshGridCache::default();
        cache.update(&std::rc::Rc::new(vec![shape]), &View::default());
        assert!(cache.grids.is_empty());
    }

    /// Huge finite edges remain bounded, including an exactly quadratic
    /// curve that does not need cubic-to-quadratic subdivision.
    #[test]
    fn extreme_mesh_grid_edges_have_bounded_subdivision() {
        let view = View::default();
        for edge in [
            kurbo::CubicBez::new((0.0, 0.0), (0.0, 1e15), (1e15, 1e15), (3e15, 0.0)),
            kurbo::QuadBez::new((0.0, 0.0), (1e15, 1e15), (2e15, 0.0)).raise(),
        ] {
            let points = mesh_edge_points(edge, &view);
            assert!(
                (2..=4097).contains(&points.len()),
                "{} points",
                points.len()
            );
            assert!(points.iter().all(|p| p.x.is_finite() && p.y.is_finite()));
            assert_eq!(points.first(), Some(&view.to_screen(edge.p0)));
            assert_eq!(points.last(), Some(&view.to_screen(edge.p3)));
        }
    }

    fn mesh_curve_screen_error(edge: kurbo::CubicBez, view: &View, points: &[Pos2]) -> f64 {
        use kurbo::ParamCurve;
        (0..=4096)
            .map(|i| {
                let p = view.to_screen(edge.eval(i as f64 / 4096.0));
                let p = Point::new(p.x as f64, p.y as f64);
                points
                    .windows(2)
                    .map(|w| {
                        seg_dist(
                            Point::new(w[0].x as f64, w[0].y as f64),
                            Point::new(w[1].x as f64, w[1].y as f64),
                            p,
                        )
                    })
                    .fold(f64::INFINITY, f64::min)
            })
            .fold(0.0, f64::max)
    }

    /// Mesh guides follow the actual curve within a quarter of a screen
    /// point, including inflections and scaled, sheared and rotated objects.
    #[test]
    fn mesh_grid_curves_stay_smooth_at_every_zoom() {
        let curves = [
            kurbo::CubicBez::new((0.0, 0.0), (0.0, 100.0), (100.0, 100.0), (100.0, 0.0)),
            kurbo::CubicBez::new((0.0, 0.0), (100.0, 80.0), (-80.0, 160.0), (20.0, 240.0)),
        ];
        let transforms = [
            Affine::IDENTITY,
            Affine::rotate(0.63) * Affine::skew(0.35, -0.2) * Affine::scale_non_uniform(2.7, 0.4),
        ];
        for curve in curves {
            for transform in transforms {
                let edge = transform * curve;
                let mut previous = 0;
                for zoom in [0.05, 3.0, 40.0, 400.0] {
                    let view = View {
                        zoom,
                        origin: egui::pos2(80.0, 900.0),
                    };
                    let points = mesh_edge_points(edge, &view);
                    assert_eq!(points.first(), Some(&view.to_screen(edge.p0)));
                    assert_eq!(points.last(), Some(&view.to_screen(edge.p3)));
                    let error = mesh_curve_screen_error(edge, &view, &points);
                    assert!(error <= 0.27, "{zoom}: {error} screen points, {edge:?}");
                    assert!(points.len() > previous, "zoom {zoom} adds curve detail");
                    previous = points.len();
                }
            }
        }
    }

    /// A slanted guideline crossing the window is drawn at any zoom, far
    /// from the point it was made at too (#3337, #3342).
    #[test]
    fn a_slanted_guideline_shows_at_every_zoom() {
        use tracedraw_core::document::GuideLine;
        let line = GuideLine::Angled {
            x: 0.0,
            y: 0.0,
            angle: 45.0,
        };
        let rect = ERect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 600.0));
        for zoom in [0.05f32, 1.0, 50.0, 2000.0, 20_000.0] {
            for along in [0.0, 300.0, 5000.0] {
                // The window's middle on the line, `along` mm from its point.
                let mid = Point::new(along, along);
                let view = crate::view::View {
                    zoom,
                    origin: Pos2::new(400.0 - mid.x as f32 * zoom, 300.0 + mid.y as f32 * zoom),
                };
                let seg = super::angled_guide_on_screen(&view, line, rect);
                let (a, b) = seg.unwrap_or_else(|| panic!("zoom {zoom}, {along} mm: not drawn"));
                assert!(a.distance(b) > 500.0, "zoom {zoom}, {along} mm: {a:?} {b:?}");
            }
        }
    }

    /// Exercise the actual overlay, not only its sampler: one bent edge
    /// gets more detail while the other eleven edges stay single lines.
    #[test]
    fn mesh_tools_draw_smooth_curves_and_keep_straight_edges_cheap() {
        use tracedraw_core::{Command, Fill, Mesh, MeshHandle};
        let ctx = egui::Context::default();
        let mut app = App::headless();
        let bounds = Rect::new(0.0, 0.0, 100.0, 100.0);
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: bounds,
                radius: 0.0,
                corners: None,
            })
            .expect("rectangle");
        let mut mesh = Mesh::new(bounds, 2, 2, Color::WHITE);
        mesh.nodes[0].set_handle(MeshHandle::Right, Point::new(15.0, 70.0));
        let edge = mesh.edge(0, 0, true).expect("bent edge");
        app.run(Command::SetFill {
            shapes: vec![id],
            fill: Fill::Mesh(mesh),
        });
        let transform = Affine::rotate(0.3) * Affine::scale_non_uniform(2.0, 0.5);
        app.run(Command::TransformShapes {
            shapes: vec![id],
            transform,
        });
        app.select(vec![id]);
        app.selected_effect_node = None;
        app.view = View {
            zoom: 40.0,
            origin: egui::pos2(200.0, 3000.0),
        };
        for tool in [Tool::MeshFill, Tool::Shape, Tool::InteractiveFill] {
            app.tool = tool;
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                draw_effect_nodes(&app, ui.painter());
            });
            out.textures_delta.clear();
            let paths: Vec<_> = out
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Path(p) => Some(p.points.clone()),
                    egui::Shape::LineSegment { points, .. } => Some(points.to_vec()),
                    _ => None,
                })
                .collect();
            assert_eq!(paths.len(), 12, "{tool:?}: every grid edge");
            assert!(paths[0].len() > 9, "the old eight chords are insufficient");
            let placed = app.doc().find_shape(id).expect("rectangle").transform * edge;
            assert!(mesh_curve_screen_error(placed, &app.view, &paths[0]) <= 0.27);
            assert!(
                paths[1..].iter().all(|p| p.len() == 2),
                "{tool:?}: straight edges"
            );
        }
    }

    /// Reused guides still follow panning, zoom, handle edits and object
    /// transforms. Every check reads the real overlay's painted paths.
    #[test]
    fn mesh_grid_overlay_updates_after_view_and_geometry_changes() {
        use tracedraw_core::{Command, Fill, Mesh, MeshHandle};
        let ctx = egui::Context::default();
        let mut app = App::headless();
        app.tool = Tool::MeshFill;
        let bounds = Rect::new(0.0, 0.0, 100.0, 100.0);
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: bounds,
                radius: 0.0,
                corners: None,
            })
            .expect("rectangle");
        let mut mesh = Mesh::new(bounds, 1, 1, Color::WHITE);
        mesh.nodes[0].set_handle(MeshHandle::Right, Point::new(15.0, 90.0));
        app.run(Command::SetFill {
            shapes: vec![id],
            fill: Fill::Mesh(mesh.clone()),
        });
        app.select(vec![id]);
        app.selected_effect_node = None;
        app.view = View {
            zoom: 3.0,
            origin: egui::pos2(200.0, 500.0),
        };
        let drawn = |app: &App| -> Vec<Vec<Pos2>> {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                draw_effect_nodes(app, ui.painter());
            });
            out.textures_delta.clear();
            out.shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Path(p) => Some(p.points.clone()),
                    egui::Shape::LineSegment { points, .. } => Some(points.to_vec()),
                    _ => None,
                })
                .collect()
        };
        let original = drawn(&app);
        let cached_allocations = |app: &App| {
            app.mesh_grid_cache.borrow().grids[&id]
                .iter()
                .map(|e| e.points.as_ptr())
                .collect::<Vec<_>>()
        };
        let allocations = cached_allocations(&app);
        assert_eq!(original, drawn(&app), "unchanged guides are reused");
        assert_eq!(allocations, cached_allocations(&app));
        let pan = egui::vec2(37.0, -29.0);
        app.view.origin += pan;
        let panned = drawn(&app);
        assert_eq!(
            allocations,
            cached_allocations(&app),
            "panning reuses samples"
        );
        for (before, after) in original.iter().zip(&panned) {
            assert_eq!(before.len(), after.len(), "panning keeps curve detail");
            for (a, b) in before.iter().zip(after) {
                assert!((*b - (*a + pan)).length() < 0.001);
            }
        }
        mesh.nodes[0].color = Color::BLACK;
        app.run(Command::SetFill {
            shapes: vec![id],
            fill: Fill::Mesh(mesh.clone()),
        });
        assert_eq!(panned, drawn(&app), "colour does not change guide geometry");
        assert_eq!(
            allocations,
            cached_allocations(&app),
            "colour keeps samples"
        );
        app.view.zoom = 40.0;
        let zoomed = drawn(&app);
        assert!(zoomed[0].len() > panned[0].len(), "zoom refreshes detail");
        let edge = mesh.edge(0, 0, true).expect("edge");
        assert!(mesh_curve_screen_error(edge, &app.view, &zoomed[0]) <= 0.27);
        let zoomed_allocations = cached_allocations(&app);
        mesh.nodes[0].set_handle(MeshHandle::Right, Point::new(80.0, -50.0));
        app.run(Command::SetFill {
            shapes: vec![id],
            fill: Fill::Mesh(mesh.clone()),
        });
        let edited = drawn(&app);
        assert_ne!(edited[0], zoomed[0], "a handle edit refreshes its edge");
        assert_eq!(edited[1..], zoomed[1..], "the other edges stay unchanged");
        assert_eq!(
            zoomed_allocations[1..],
            cached_allocations(&app)[1..],
            "a handle edit reuses the other edges' samples"
        );
        let edge = mesh.edge(0, 0, true).expect("edited edge");
        assert!(mesh_curve_screen_error(edge, &app.view, &edited[0]) <= 0.27);
        app.run(Command::TransformShapes {
            shapes: vec![id],
            transform: Affine::rotate(0.7) * Affine::scale_non_uniform(2.0, 0.5),
        });
        let transformed = drawn(&app);
        assert_ne!(edited, transformed);
        let placed = app.doc().find_shape(id).expect("rectangle").transform * edge;
        assert!(mesh_curve_screen_error(placed, &app.view, &transformed[0]) <= 0.27);
    }

    /// Compare warmed cached drawing with the former fixed-chord overlay,
    /// both at rest and with one handle edited per frame. No fill is timed.
    #[test]
    #[ignore]
    fn frame_times_of_mesh_grid_overlay() {
        use kurbo::ParamCurve;
        use std::rc::Rc;
        use tracedraw_core::{Fill, Mesh, MeshHandle};
        let view = View {
            zoom: 1.0,
            origin: egui::pos2(20.0, 1020.0),
        };
        for scene in ["straight", "locally curved", "all curved"] {
            let mut mesh = Mesh::new(Rect::new(0.0, 0.0, 1000.0, 1000.0), 50, 50, Color::WHITE);
            for (i, node) in mesh.nodes.iter_mut().enumerate() {
                if scene == "all curved" || (scene == "locally curved" && i == 1300) {
                    node.set_handle(MeshHandle::Right, node.pos + kurbo::Vec2::new(7.0, 8.0));
                    node.set_handle(MeshHandle::Down, node.pos + kurbo::Vec2::new(8.0, 7.0));
                }
            }
            let mut app = App::headless();
            let id = app
                .new_shape(ShapeKind::Rect {
                    rect: Rect::new(0.0, 0.0, 1000.0, 1000.0),
                    radius: 0.0,
                    corners: None,
                })
                .expect("rectangle");
            let mut shape = app.doc().find_shape(id).expect("rectangle").clone();
            shape.fill = Fill::Mesh(mesh.clone());
            let initial = Rc::new(vec![shape]);
            for changing_handle in [false, true] {
                // Prepare the same document revisions for both renderers;
                // fixture construction is outside the measured frames.
                let frames: Vec<_> = (0..100)
                    .map(|frame| {
                        if !changing_handle {
                            return initial.clone();
                        }
                        let mut shapes = initial.as_ref().clone();
                        if let Fill::Mesh(m) = &mut shapes[0].fill {
                            let at = m.nodes[1300].pos;
                            m.nodes[1300].set_handle(
                                MeshHandle::Right,
                                at + kurbo::Vec2::new(7.0, 8.0 + frame as f64 * 0.05),
                            );
                        }
                        Rc::new(shapes)
                    })
                    .collect();
                for adaptive in [false, true] {
                    let ctx = egui::Context::default();
                    let mut cache = MeshGridCache::default();
                    let mut frame = |shapes: &Rc<Vec<tracedraw_core::Shape>>| {
                        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                            if adaptive {
                                cache.update(shapes, &view);
                                cache.draw(id, ui.painter(), view.origin, Color32::BLUE);
                            } else {
                                let s = &shapes[0];
                                let Fill::Mesh(m) = &s.fill else {
                                    return;
                                };
                                let pieces = if m.is_curved() { 8 } else { 1 };
                                let line = |r, c, across| {
                                    let edge = m.edge(r, c, across).expect("edge");
                                    let points = (0..=pieces)
                                        .map(|i| {
                                            view.to_screen(
                                                s.transform * edge.eval(i as f64 / pieces as f64),
                                            )
                                        })
                                        .collect();
                                    ui.painter().add(egui::Shape::line(
                                        points,
                                        egui::Stroke::new(1.0, Color32::BLUE),
                                    ));
                                };
                                for r in 0..=m.rows {
                                    for c in 0..m.cols {
                                        line(r, c, true);
                                    }
                                }
                                for c in 0..=m.cols {
                                    for r in 0..m.rows {
                                        line(r, c, false);
                                    }
                                }
                            }
                        });
                        out.textures_delta.clear();
                        std::hint::black_box(out);
                    };
                    frame(&initial);
                    let start = std::time::Instant::now();
                    for shapes in &frames {
                        frame(shapes);
                    }
                    eprintln!(
                        "mesh grid 50x50, {scene}, changing handle {changing_handle}, adaptive {adaptive}: {:.3} ms a frame",
                        start.elapsed().as_secs_f64() * 1000.0 / frames.len() as f64
                    );
                }
            }
        }
    }

    /// Optional visual evidence from the real egui overlay. Set
    /// MESH_OVERLAY_SHOT to a PNG path, then run this ignored test.
    #[test]
    #[ignore]
    fn mesh_grid_smoothing_comparison() {
        use kurbo::ParamCurve;
        use tracedraw_core::{Command, Fill, Mesh, MeshHandle};
        let Some(path) = std::env::var_os("MESH_OVERLAY_SHOT") else {
            return;
        };
        let mut app = App::headless();
        app.tool = Tool::MeshFill;
        let bounds = Rect::new(0.0, 0.0, 700.0, 700.0);
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: bounds,
                radius: 0.0,
                corners: None,
            })
            .expect("rectangle");
        let mut mesh = Mesh::new(bounds, 4, 4, Color::WHITE);
        mesh.nodes[7].set_handle(MeshHandle::Down, Point::new(660.0, 205.0));
        mesh.nodes[12].set_handle(MeshHandle::Up, Point::new(660.0, 350.0));
        mesh.nodes[12].set_handle(MeshHandle::Down, Point::new(510.0, 385.0));
        mesh.nodes[17].set_handle(MeshHandle::Up, Point::new(510.0, 515.0));
        app.run(Command::SetFill {
            shapes: vec![id],
            fill: Fill::Mesh(mesh.clone()),
        });
        app.select(vec![id]);
        app.selected_effect_node = None;
        app.view = View {
            zoom: 1.0,
            origin: egui::pos2(850.0, 780.0),
        };
        let image = crate::help_shots::rasterise(1600, 830, 1.0, |painter| {
            painter.rect_filled(
                ERect::from_min_max(Pos2::ZERO, egui::pos2(1600.0, 830.0)),
                0.0,
                Color32::WHITE,
            );
            let blue = Color32::from_rgb(40, 110, 220);
            let old_view = View {
                zoom: 1.0,
                origin: egui::pos2(50.0, 780.0),
            };
            for (view, label) in [
                (old_view, "Fixed 8 segments"),
                (app.view, "Adaptive curves"),
            ] {
                painter.text(
                    egui::pos2(view.origin.x, 28.0),
                    egui::Align2::LEFT_CENTER,
                    label,
                    egui::FontId::proportional(22.0),
                    Color32::BLACK,
                );
                painter.rect_filled(
                    view.rect_to_screen(bounds),
                    18.0,
                    Color32::from_rgb(255, 242, 0),
                );
            }
            let old_line = |r, c, across| {
                let edge = mesh.edge(r, c, across).expect("grid edge");
                let points = (0..=8)
                    .map(|i| old_view.to_screen(edge.eval(i as f64 / 8.0)))
                    .collect();
                painter.add(egui::Shape::line(points, egui::Stroke::new(1.0, blue)));
            };
            for r in 0..=mesh.rows {
                for c in 0..mesh.cols {
                    old_line(r, c, true);
                }
            }
            for c in 0..=mesh.cols {
                for r in 0..mesh.rows {
                    old_line(r, c, false);
                }
            }
            for node in &mesh.nodes {
                let rect =
                    ERect::from_center_size(old_view.to_screen(node.pos), egui::vec2(7.0, 7.0));
                painter.rect_filled(rect, 0.0, Color32::WHITE);
                painter.rect_stroke(
                    rect,
                    0.0,
                    egui::Stroke::new(1.0, blue),
                    egui::StrokeKind::Outside,
                );
            }
            draw_effect_nodes(&app, painter);
        });
        image.save(std::path::Path::new(&path));
    }

    /// The ring round a chosen control handle sits on the handle's head,
    /// half a head back from its tip towards the node, not on the tip
    /// (#3041); on a handle shorter than a head, halfway along it.
    #[test]
    fn the_handle_ring_sits_on_the_head() {
        let c = handle_head_centre(egui::pos2(0.0, 0.0), egui::pos2(100.0, 0.0), 12.0);
        assert!((c - egui::pos2(94.0, 0.0)).length() < 1e-4, "{c:?}");
        let c = handle_head_centre(egui::pos2(10.0, 10.0), egui::pos2(10.0, 50.0), 12.0);
        assert!((c - egui::pos2(10.0, 44.0)).length() < 1e-4, "{c:?}");
        let c = handle_head_centre(egui::pos2(0.0, 0.0), egui::pos2(8.0, 0.0), 12.0);
        assert!((c - egui::pos2(4.0, 0.0)).length() < 1e-4, "{c:?}");
        let c = handle_head_centre(egui::pos2(5.0, 5.0), egui::pos2(5.0, 5.0), 12.0);
        assert_eq!(c, egui::pos2(5.0, 5.0));
    }

    /// An empty clip frame's crossing lines stay inside its outline: an
    /// ellipse's run corner to corner of its box no more (#2702); a
    /// rectangle's still go corner to corner.
    #[test]
    fn the_empty_frame_lines_stay_inside_the_frame() {
        let ellipse = tracedraw_core::geometry::ellipse_path(Rect::new(0.0, 0.0, 100.0, 50.0));
        let marks = empty_frame_marks(&ellipse, 0.01);
        assert_eq!(marks.len(), 2);
        for (a, b) in &marks {
            for p in [a, b] {
                // On the ellipse (x-50)^2/50^2 + (y-25)^2/25^2 = 1.
                let e = ((p.x - 50.0) / 50.0).powi(2) + ((p.y - 25.0) / 25.0).powi(2);
                assert!((e - 1.0).abs() < 0.01, "{p:?} on the outline");
            }
        }
        let rect = tracedraw_core::geometry::rect_path(Rect::new(0.0, 0.0, 100.0, 50.0), 0.0);
        let marks = empty_frame_marks(&rect, 0.01);
        assert_eq!(marks.len(), 2);
        let (a, b) = marks[0];
        assert!(
            (a - Point::new(0.0, 0.0)).hypot() < 1e-6
                && (b - Point::new(100.0, 50.0)).hypot() < 1e-6
        );
        // A ring: the hole is left out.
        let mut ring = rect.clone();
        ring.extend(tracedraw_core::geometry::rect_path(
            Rect::new(40.0, 20.0, 60.0, 30.0),
            0.0,
        ));
        let marks = empty_frame_marks(&ring, 0.01);
        assert_eq!(marks.len(), 4, "each diagonal in two pieces");
    }

    /// The hint over an empty clip frame offers only putting the objects
    /// in, which a release does as it is; K is not offered (#2703).
    #[test]
    fn an_empty_frame_offers_only_placing_inside() {
        assert_eq!(
            drop_frame_hints((false, false), true),
            vec![("hint.drop_frame_into", true)]
        );
        assert_eq!(drop_frame_hints((false, false), false).len(), 3);
    }

    /// #1145 (default, the option of #3258 off): with the Pick tool a selected object marks the first node
    /// of each of its subpaths (the outer and inner ring of a letter O
    /// each), as the reference program does; an ellipse its start, a
    /// rectangle its first corner; a group nothing.
    #[test]
    fn by_default_the_pick_tool_marks_only_where_outlines_start() {
        use tracedraw_core::ShapeKind;
        let mut app = App::headless();
        let mut path = BezPath::new();
        path.move_to(Point::new(0.0, 0.0));
        path.line_to(Point::new(50.0, 0.0));
        path.line_to(Point::new(50.0, 30.0));
        path.close_path();
        path.move_to(Point::new(10.0, 5.0));
        path.line_to(Point::new(40.0, 5.0));
        path.line_to(Point::new(40.0, 20.0));
        path.close_path();
        let curve = app
            .new_shape(ShapeKind::Path { path, closed: true })
            .expect("curve");
        let ring = app
            .new_shape(ShapeKind::Ellipse {
                rect: Rect::new(100.0, 0.0, 140.0, 40.0),
                arc: None,
            })
            .expect("ellipse");
        let rect = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(200.0, 0.0, 240.0, 40.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        let marks = |app: &App, id| {
            let s = app.doc().find_shape(id).expect("shape").clone();
            pick_node_marks_first(&[s])
        };
        assert_eq!(
            marks(&app, curve),
            vec![Point::new(0.0, 0.0), Point::new(10.0, 5.0)]
        );
        assert_eq!(marks(&app, ring).len(), 1);
        assert_eq!(marks(&app, rect).len(), 1);
        app.select(vec![curve, ring]);
        app.group_selection();
        let group = app.selection[0];
        assert!(marks(&app, group).is_empty());
    }

    /// #1906: View > Page > Page Border and Page Shadow are two options:
    /// each draws its part of the page's edge alone, and both are kept
    /// with the view's preferences.
    /// #1145, #3258: a single selected object marks all its nodes; a
    /// multiple selection marks only each object's first node, even for
    /// compound paths. A group has no marks.
    #[test]
    fn the_pick_tool_marks_where_the_selected_outlines_start() {
        use tracedraw_core::ShapeKind;
        let mut app = App::headless();
        let mut path = BezPath::new();
        path.move_to(Point::new(0.0, 0.0));
        path.line_to(Point::new(50.0, 0.0));
        path.line_to(Point::new(50.0, 30.0));
        path.close_path();
        path.move_to(Point::new(10.0, 5.0));
        path.line_to(Point::new(40.0, 5.0));
        path.line_to(Point::new(40.0, 20.0));
        path.close_path();
        let curve = app
            .new_shape(ShapeKind::Path { path, closed: true })
            .expect("curve");
        let ring = app
            .new_shape(ShapeKind::Ellipse {
                rect: Rect::new(100.0, 0.0, 140.0, 40.0),
                arc: None,
            })
            .expect("ellipse");
        let rect = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(200.0, 0.0, 240.0, 40.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        let marks = |app: &App, id| {
            let s = app.doc().find_shape(id).expect("shape").clone();
            pick_node_marks_every(&[s])
        };
        assert_eq!(
            marks(&app, curve),
            vec![
                Point::new(0.0, 0.0),
                Point::new(50.0, 0.0),
                Point::new(50.0, 30.0),
                Point::new(10.0, 5.0),
                Point::new(40.0, 5.0),
                Point::new(40.0, 20.0),
            ]
        );
        assert_eq!(marks(&app, ring).len(), 1);
        let rect_marks = marks(&app, rect);
        assert_eq!(rect_marks.len(), 4);
        for corner in [
            Point::new(200.0, 0.0),
            Point::new(240.0, 0.0),
            Point::new(240.0, 40.0),
            Point::new(200.0, 40.0),
        ] {
            assert!(rect_marks.contains(&corner), "missing {corner:?}");
        }

        app.select(vec![curve, ring]);
        let selected = app.selected_rc();
        assert_eq!(
            pick_node_marks_every(selected.as_slice()),
            vec![Point::new(0.0, 0.0), Point::new(120.0, 40.0),]
        );
        app.group_selection();
        let group = app.selection[0];
        assert!(marks(&app, group).is_empty());
    }

    /// #3813: with the Shape tool a rectangle shows the arc of each
    /// edge handle just outside its side.
    #[test]
    fn a_rectangle_shows_its_edge_handles_with_the_shape_tool() {
        use tracedraw_core::document::ShapeKind;
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(20.0, 20.0, 80.0, 60.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.select(vec![id]);
        app.tool = crate::tools::Tool::Shape;
        let input = egui::RawInput {
            screen_rect: Some(ERect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 600.0))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            let painter = ui.painter().clone();
            draw_nodes(&app, &painter);
        });
        out.textures_delta.clear();
        // Each edge's arc is a line of nine points, drawn twice (a white
        // edge under the node colour) (#3813).
        fn arcs(s: &egui::Shape) -> usize {
            match s {
                egui::Shape::Vec(v) => v.iter().map(arcs).sum(),
                egui::Shape::Path(p) => usize::from(!p.closed && p.points.len() == 9),
                _ => 0,
            }
        }
        let n: usize = out.shapes.iter().map(|c| arcs(&c.shape)).sum();
        assert_eq!(n, 8, "four edge arcs, each drawn twice");
    }

    #[test]
    fn the_pick_tool_marks_a_transformed_bitmaps_four_corners() {
        use tracedraw_core::{Shape, ShapeId};
        let mut bitmap = Shape::new(
            ShapeId(1),
            ShapeKind::Bitmap {
                rect: Rect::new(10.0, 20.0, 40.0, 60.0),
                width_px: 1,
                height_px: 1,
                png: Vec::new().into(),
                fx: None,
            },
        );
        // Rotate a quarter turn, scale each axis and translate.
        bitmap.transform = Affine::new([0.0, 2.0, -3.0, 0.0, 100.0, 200.0]);
        assert_eq!(
            pick_node_marks_every(std::slice::from_ref(&bitmap)),
            vec![
                Point::new(-80.0, 220.0),
                Point::new(-80.0, 280.0),
                Point::new(40.0, 220.0),
                Point::new(40.0, 280.0),
            ]
        );
        let mut other = bitmap.clone();
        other.id = ShapeId(2);
        other.transform = Affine::translate((8.0, -4.0));
        assert_eq!(
            pick_node_marks_every(&[bitmap, other]),
            vec![Point::new(-80.0, 220.0), Point::new(18.0, 56.0)]
        );
    }

    #[test]
    fn the_pick_tool_marks_a_clip_frames_outline_without_its_contents() {
        use tracedraw_core::{Shape, ShapeId};
        let mut path = BezPath::new();
        path.move_to((0.0, 0.0));
        path.line_to((30.0, 0.0));
        path.line_to((10.0, 20.0));
        path.close_path();
        let mut outline = Shape::new(ShapeId(1), ShapeKind::Path { path, closed: true });
        outline.transform = Affine::translate((5.0, 7.0));
        let content = Shape::new(
            ShapeId(2),
            ShapeKind::Rect {
                rect: Rect::new(-100.0, -100.0, 100.0, 100.0),
                radius: 0.0,
                corners: None,
            },
        );
        let mut clip = Shape::new(
            ShapeId(3),
            ShapeKind::ClipFrame {
                frame: Box::new(outline),
                contents: vec![content],
            },
        );
        clip.transform = Affine::new([0.0, 2.0, -3.0, 0.0, 100.0, 200.0]);
        let expected = vec![
            Point::new(79.0, 210.0),
            Point::new(79.0, 270.0),
            Point::new(19.0, 230.0),
        ];
        assert_eq!(pick_node_marks_every(std::slice::from_ref(&clip)), expected);
        let mut nested = Shape::new(
            ShapeId(4),
            ShapeKind::ClipFrame {
                frame: Box::new(clip),
                contents: Vec::new(),
            },
        );
        nested.transform = Affine::translate((8.0, -4.0));
        let other = Shape::new(
            ShapeId(5),
            ShapeKind::Ellipse {
                rect: Rect::new(0.0, 0.0, 40.0, 40.0),
                arc: None,
            },
        );
        assert_eq!(
            pick_node_marks_every(&[nested.clone(), other]),
            vec![Point::new(87.0, 206.0), Point::new(20.0, 40.0)]
        );
        assert_eq!(
            pick_node_marks_every(&[nested]),
            expected
                .into_iter()
                .map(|p| p + tracedraw_core::geometry::Vec2::new(8.0, -4.0))
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn the_pick_tool_marks_each_selected_bitmap_and_clip_frame_once() {
        use tracedraw_core::{Shape, ShapeId};
        let rect = Shape::new(
            ShapeId(1),
            ShapeKind::Rect {
                rect: Rect::new(10.0, 20.0, 40.0, 60.0),
                radius: 0.0,
                corners: None,
            },
        );
        let frame = Shape::new(
            ShapeId(2),
            ShapeKind::ClipFrame {
                frame: Box::new(rect.clone()),
                contents: Vec::new(),
            },
        );
        let bitmap = Shape::new(
            ShapeId(3),
            ShapeKind::Bitmap {
                rect: Rect::new(50.0, 20.0, 80.0, 60.0),
                width_px: 1,
                height_px: 1,
                png: Vec::new().into(),
                fx: None,
            },
        );
        assert_eq!(
            pick_node_marks_every(std::slice::from_ref(&frame)),
            vec![
                Point::new(10.0, 60.0),
                Point::new(40.0, 60.0),
                Point::new(10.0, 20.0),
                Point::new(40.0, 20.0),
            ]
        );
        assert_eq!(
            pick_node_marks_every(&[frame.clone(), bitmap.clone()]),
            vec![Point::new(10.0, 60.0), Point::new(50.0, 60.0)]
        );
        let mut filled = frame.clone();
        filled.id = ShapeId(4);
        filled.transform = Affine::translate((100.0, 0.0));
        if let ShapeKind::ClipFrame { contents, .. } = &mut filled.kind {
            contents.push(bitmap.clone());
        }
        assert_eq!(
            pick_node_marks_every(&[rect, frame, bitmap, filled]),
            vec![
                Point::new(10.0, 60.0),
                Point::new(10.0, 60.0),
                Point::new(50.0, 60.0),
                Point::new(110.0, 60.0),
            ]
        );
    }

    #[test]
    fn the_pick_tool_limits_marks_for_single_and_multiple_selections() {
        use tracedraw_core::{Shape, ShapeId};
        let mut path = BezPath::new();
        path.move_to((0.0, 0.0));
        for i in 1..PICK_NODE_MARKS_MAX {
            path.line_to((i as f64, 0.0));
        }
        let mut curve = Shape::new(
            ShapeId(1),
            ShapeKind::Path {
                path,
                closed: false,
            },
        );
        assert_eq!(
            pick_node_marks_every(std::slice::from_ref(&curve)).len(),
            PICK_NODE_MARKS_MAX
        );
        if let ShapeKind::Path { path, .. } = &mut curve.kind {
            path.line_to((PICK_NODE_MARKS_MAX as f64, 0.0));
        }
        assert!(pick_node_marks_every(std::slice::from_ref(&curve)).is_empty());
        let mut selected: Vec<_> = (0..PICK_NODE_MARKS_MAX)
            .map(|i| {
                let mut shape = curve.clone();
                shape.id = ShapeId(i as u64 + 1);
                shape.transform = Affine::translate((i as f64, 0.0));
                shape
            })
            .collect();
        let marks = pick_node_marks_every(&selected);
        assert_eq!(marks.len(), PICK_NODE_MARKS_MAX);
        assert_eq!(marks.last(), Some(&Point::new(999.0, 0.0)));
        selected.push(curve);
        assert!(pick_node_marks_every(&selected).is_empty());
    }

    /// #1906: View > Page > Page Border and Page Shadow are two options:
    /// each draws its part of the page's edge alone, and both are kept
    /// with the view's preferences.
    /// The page border's top band over `paper` (see [`page_frame`]), as
    /// the stroke it stands for.
    fn border_band(r: &epaint::RectShape, paper: ERect) -> Option<EStroke> {
        let w = paper.min.y - r.rect.min.y;
        (w > 0.0
            && r.fill != Color32::TRANSPARENT
            && (r.rect.max.y - paper.min.y).abs() < 1e-3
            && (r.rect.min.x - (paper.min.x - w)).abs() < 1e-3
            && (r.rect.max.x - (paper.max.x + w)).abs() < 1e-3)
            .then(|| EStroke::new(w, r.fill))
    }

    #[test]
    fn the_zoom_border_stays_behind_art_that_crosses_the_page_edges() {
        let page = Rect::new(0.0, 0.0, 200.0, 100.0);
        let art = [
            Rect::new(-30.0, 20.0, 40.0, 70.0),
            Rect::new(-10.0, 60.0, 20.0, 80.0),
            Rect::new(190.0, -10.0, 210.0, 10.0),
            Rect::new(20.0, 10.0, 180.0, 90.0),
        ];
        let [top, bottom, left, right] = uncovered_page_edges(page, art.into_iter());
        assert_eq!(top, [(0.0, 200.0)]);
        assert_eq!(bottom, [(0.0, 190.0)]);
        assert_eq!(left, [(0.0, 20.0), (80.0, 100.0)]);
        assert_eq!(right, [(10.0, 100.0)]);

        let beyond = [Rect::new(-10.0, -10.0, 210.0, 110.0)];
        let edges = uncovered_page_edges(page, beyond.into_iter());
        assert!(edges.iter().all(Vec::is_empty));
    }

    #[test]
    fn the_zoom_border_repaints_only_the_exposed_parts_beside_a_bitmap() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.view = View {
            zoom: 1.0,
            origin: Pos2::new(50.0, 330.0),
        };
        app.new_shape(ShapeKind::Bitmap {
            rect: Rect::new(-20.0, 60.0, 100.0, 140.0),
            width_px: 1,
            height_px: 1,
            png: Default::default(),
            fx: None,
        })
        .expect("bitmap crossing the left page edge");
        let page = app.page_rect();
        let paper = app.view.rect_to_screen(page);
        let input = egui::RawInput {
            screen_rect: Some(ERect::from_min_size(Pos2::ZERO, egui::vec2(400.0, 400.0))),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            paint_zoom_page_border(
                &app,
                app.doc(),
                app.engine.revision(),
                ui.painter(),
                page,
                paper,
            );
        });
        output.textures_delta.clear();
        let border = page_border_stroke(&app).color;
        let painted = |x, y| {
            output.shapes.iter().any(|shape| {
                matches!(&shape.shape, egui::Shape::Rect(rect)
                    if rect.fill == border && rect.rect.contains(Pos2::new(x, y)))
            })
        };
        assert!(painted(paper.left() - 0.5, 160.0));
        assert!(!painted(paper.left() - 0.5, 230.0));
        assert!(painted(paper.left() - 0.5, 290.0));
        assert!(painted(paper.right() + 0.5, 230.0));
    }

    #[test]
    fn the_page_border_and_its_shadow_are_separate_options() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.show_welcome = false;
        let drawn = |app: &mut App| -> (bool, bool) {
            let mut seen = (false, false);
            for _ in 0..2 {
                let input = egui::RawInput {
                    screen_rect: Some(ERect::from_min_size(Pos2::ZERO, egui::vec2(1600.0, 1000.0))),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| crate::ui::root(app, ui));
                out.textures_delta.clear();
                // The page on the screen: other widgets share the border's
                // grey, so only rectangles on the page's own edge count.
                let r = app.view.rect_to_screen(app.page_rect());
                let paper = ERect::from_min_max(r.min.round(), r.max.round());
                fn walk(s: &egui::Shape, paper: ERect, seen: &mut (bool, bool)) {
                    match s {
                        egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, paper, seen)),
                        egui::Shape::Rect(r) => {
                            let shadow = paper.expand(1.0).translate(Tokens::PAGE_SHADOW_OFFSET);
                            seen.0 |= r.fill == Tokens::page_shadow() && r.rect == shadow;
                            // The border's top band (#4883: four bands).
                            seen.1 |= border_band(r, paper)
                                .is_some_and(|b| b.color == Tokens::page_border());
                        }
                        _ => {}
                    }
                }
                seen = (false, false);
                out.shapes
                    .iter()
                    .for_each(|c| walk(&c.shape, paper, &mut seen));
            }
            seen
        };
        assert_eq!(drawn(&mut app), (true, true), "both by default");
        app.show_page_shadow = false;
        assert_eq!(
            drawn(&mut app),
            (false, true),
            "the border without the shadow"
        );
        app.show_page_shadow = true;
        app.show_page_border = false;
        assert_eq!(
            drawn(&mut app),
            (true, false),
            "the shadow without the border"
        );
        app.show_page_shadow = false;
        assert_eq!(drawn(&mut app), (false, false));
        // Kept with the view's preferences, apart.
        app.show_page_border = true;
        let v = app.view_prefs();
        assert!(v.page_border && !v.page_shadow);
        let json = serde_json::to_string(&v).expect("json");
        let back: crate::settings::ViewPrefs = serde_json::from_str(&json).expect("back");
        let mut next = App::headless();
        next.apply_view_prefs(&back);
        assert!(next.show_page_border && !next.show_page_shadow);
        // Older preferences, with no word on the shadow, keep it.
        let old: crate::settings::ViewPrefs =
            serde_json::from_str(r#"{"page_border": false}"#).expect("old");
        assert!(!old.page_border && old.page_shadow);
    }

    /// #5346: with Mask Outside Page on, the page border follows View >
    /// Page Border too: turned off, no line stays round the page over
    /// the mask (it was drawn there always).
    #[test]
    fn the_mask_outside_the_page_keeps_the_border_off_when_it_is_off() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.show_welcome = false;
        app.mask_outside_page = true;
        let edged = |app: &mut App| -> bool {
            let mut seen = false;
            for _ in 0..2 {
                let input = egui::RawInput {
                    screen_rect: Some(ERect::from_min_size(Pos2::ZERO, egui::vec2(1600.0, 1000.0))),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| crate::ui::root(app, ui));
                out.textures_delta.clear();
                let r = app.view.rect_to_screen(app.page_rect());
                let paper = ERect::from_min_max(r.min.round(), r.max.round());
                fn walk(s: &egui::Shape, paper: ERect, seen: &mut bool) {
                    match s {
                        egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, paper, seen)),
                        egui::Shape::Rect(r) => {
                            *seen |= border_band(r, paper)
                                .is_some_and(|b| b.color == Tokens::page_border());
                            *seen |= r.rect == paper
                                && r.stroke.width > 0.0
                                && r.stroke.color == Tokens::page_border();
                        }
                        _ => {}
                    }
                }
                seen = false;
                out.shapes.iter().for_each(|c| walk(&c.shape, paper, &mut seen));
            }
            seen
        };
        assert!(edged(&mut app), "the border over the mask when it is on");
        app.show_page_border = false;
        assert!(!edged(&mut app), "no border over the mask when it is off");
    }

    /// #3078: the page's shadow and border take the colour, offset,
    /// softness and width Options set; unset, they look as they always
    /// did; and the look is kept with the settings.
    #[test]
    fn the_page_shadow_and_border_look_as_options_set() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.show_welcome = false;
        // The page's shadow and border as drawn: the flat shadow's
        // rectangle, a soft shadow (a mesh), and the border's stroke.
        let drawn = |app: &mut App| {
            let mut found = (None, false, None);
            for _ in 0..2 {
                let input = egui::RawInput {
                    screen_rect: Some(ERect::from_min_size(Pos2::ZERO, egui::vec2(1600.0, 1000.0))),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| crate::ui::root(app, ui));
                out.textures_delta.clear();
                let r = app.view.rect_to_screen(app.page_rect());
                let paper = ERect::from_min_max(r.min.round(), r.max.round());
                let shadow_at = page_shadow_rect(app, paper);
                found = (None, false, None);
                fn walk(
                    s: &egui::Shape,
                    paper: ERect,
                    shadow_at: ERect,
                    found: &mut (Option<Color32>, bool, Option<EStroke>),
                ) {
                    match s {
                        egui::Shape::Vec(v) => {
                            v.iter().for_each(|s| walk(s, paper, shadow_at, found))
                        }
                        egui::Shape::Rect(r) => {
                            if r.rect == shadow_at && r.fill != Color32::TRANSPARENT {
                                if r.blur_width > 0.0 {
                                    found.1 = true;
                                } else {
                                    found.0 = Some(r.fill);
                                }
                            }
                            if let Some(b) = border_band(r, paper) {
                                found.2 = Some(b);
                            }
                        }
                        _ => {}
                    }
                }
                out.shapes
                    .iter()
                    .for_each(|c| walk(&c.shape, paper, shadow_at, &mut found));
            }
            found
        };
        let (flat, _, border) = drawn(&mut app);
        assert_eq!(flat, Some(Tokens::page_shadow()), "the theme's shadow");
        assert_eq!(border, Some(EStroke::new(1.0, Tokens::page_border())));
        app.settings.page_look = crate::settings::PageLook {
            shadow_color: Some([10, 20, 30, 128]),
            shadow_offset: [12.0, 9.0],
            shadow_softness: 0.0,
            border_color: Some([200, 0, 0, 255]),
            border_width: 3.0,
        };
        let (flat, _, border) = drawn(&mut app);
        assert_eq!(flat, Some(Color32::from_rgba_unmultiplied(10, 20, 30, 128)));
        assert_eq!(
            border,
            Some(EStroke::new(3.0, Color32::from_rgb(200, 0, 0))),
            "the border's colour and width"
        );
        // Soft: a blurred shadow, no longer a hard rectangle.
        app.settings.page_look.shadow_softness = 16.0;
        let (flat, soft, _) = drawn(&mut app);
        assert!(flat.is_none() && soft, "a soft shadow");
        // Kept with the settings; values out of range come back usable.
        let json = serde_json::to_string(&app.settings).expect("json");
        let back: crate::settings::Settings = serde_json::from_str(&json).expect("back");
        assert_eq!(back.page_look, app.settings.page_look);
        let wild = crate::settings::PageLook {
            shadow_offset: [f32::NAN, 1000.0],
            shadow_softness: -4.0,
            border_width: 0.0,
            ..Default::default()
        }
        .sanitized();
        assert_eq!(
            wild.shadow_offset,
            [6.0, crate::settings::PageLook::MAX_OFFSET]
        );
        assert_eq!(wild.shadow_softness, 0.0);
        assert_eq!(wild.border_width, 0.5);
    }

    /// The parts of the window outside the pages: bands around one page,
    /// and around two side by side, with nothing left over or covered.
    #[test]
    fn the_mask_covers_everything_outside_the_pages() {
        let area = ERect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(100.0, 80.0));
        let page = ERect::from_min_max(Pos2::new(20.0, 10.0), Pos2::new(60.0, 70.0));
        let parts = outside(area, &[page]);
        let covered: f32 = parts.iter().map(|r| r.area()).sum();
        assert!(
            (covered - (area.area() - page.area())).abs() < 1e-3,
            "{parts:?}"
        );
        assert!(parts.iter().all(|r| !r.intersects(page.shrink(0.01))));
        let second = ERect::from_min_max(Pos2::new(70.0, 30.0), Pos2::new(120.0, 50.0));
        let parts = outside(area, &[page, second]);
        let covered: f32 = parts.iter().map(|r| r.area()).sum();
        let inside = page.area() + second.intersect(area).area();
        assert!((covered - (area.area() - inside)).abs() < 1e-3, "{parts:?}");
        assert!(parts
            .iter()
            .all(|r| !r.intersects(page.shrink(0.01)) && !r.intersects(second.shrink(0.01))));
        // No page in view: the whole window.
        assert_eq!(outside(area, &[]), vec![area]);
    }

    #[test]
    fn grid_fades_in_and_lands_on_whole_device_pixels() {
        // #2313: lines just past the thinning limit are faint, lines far
        // apart are drawn in full, and the strength grows with the gap.
        assert!((grid_fade(8.0, 8.0) - 0.55).abs() < 1e-6);
        assert_eq!(grid_fade(20.0, 8.0), 1.0);
        assert_eq!(grid_fade(80.0, 8.0), 1.0);
        let mut last = 0.0;
        for i in 0..40 {
            let f = grid_fade(8.0 + i as f64 * 0.5, 8.0);
            assert!(f >= last);
            last = f;
        }
        // At 125 % every line starts on a device pixel boundary, so a
        // line 1/ppp points wide fills exactly one device pixel: lines
        // 7.3 points apart are 9 or 10 device pixels apart, never a
        // pixel and a quarter that the rasteriser would split.
        let ppp = 1.25;
        for i in 0..200 {
            let x = device_pixel(3.1 + i as f32 * 7.3, ppp);
            let d = x * ppp;
            assert!((d - d.round()).abs() < 1e-3, "{x} is not on a device pixel");
        }
        assert_eq!(device_pixel(10.4, 1.0), 10.0);
        assert_eq!(device_pixel(10.6, 1.0), 11.0);
        assert_eq!(device_pixel(10.6, 0.0), 11.0);
    }

    #[test]
    fn grid_lines_thin_out_and_follow_the_origin() {
        // 10 mm at 2 px per mm is 20 px: every line.
        assert_eq!(grid_thinning(20.0, 6.0), 1.0);
        // At 0.5 px per mm, 5 px apart: every second line.
        assert_eq!(grid_thinning(5.0, 6.0), 2.0);
        assert_eq!(grid_thinning(1.0, 6.0), 10.0);
        assert!(grid_thinning(0.0, 6.0).is_infinite());
        // Lines pass through the origin.
        let xs = grid_positions(-12.0, 25.0, 3.0, 10.0);
        assert_eq!(xs, vec![-17.0, -7.0, 3.0, 13.0, 23.0, 33.0]);
        assert!(grid_positions(0.0, 1e9, 0.0, 1e-3).is_empty());
        assert!(grid_positions(0.0, 1.0, 0.0, 0.0).is_empty());
    }

    #[test]
    fn baselines_start_from_the_top_and_stop_at_the_bottom() {
        let mut app = App::headless();
        let page = app.page_rect();
        let ys = app.baseline_ys();
        let g = app.doc().metadata.grid;
        assert!((ys[0] - (page.y1 - g.baseline_start)).abs() < 1e-9);
        assert!((ys[0] - ys[1] - g.baseline_spacing).abs() < 1e-9);
        assert!(*ys.last().unwrap() >= page.y0);
        let mut m = app.doc().metadata.clone();
        m.grid.baseline_start = 0.0;
        app.run(tracedraw_core::Command::SetMetadata { metadata: m });
        assert!((app.baseline_ys()[0] - page.y1).abs() < 1e-9);
    }

    /// While the view zooms out the old picture shows smaller and the
    /// backdrop fills round it, edge to edge: no strip of bare paper
    /// between the two, not even half a pixel wide (#2899). At rest a
    /// picture a hair short of the canvas needs no backdrop.
    #[test]
    fn the_backdrop_meets_the_shrunk_picture_without_a_gap() {
        let canvas = ERect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(800.0, 600.0));
        let back = canvas.expand(200.0);
        let at = ERect::from_min_max(Pos2::new(200.3, 150.7), Pos2::new(600.2, 450.4));
        let parts = backdrop_parts(canvas, at, back);
        let covered: f32 = parts.iter().map(|r| r.area()).sum::<f32>() + at.area();
        let whole = canvas.area();
        assert!((covered - whole).abs() < 0.01, "{covered} of {whole}");
        for r in &parts {
            assert!(r.intersect(at).area() < 1e-3, "{r:?} over the picture");
        }
        let rest = ERect::from_min_max(Pos2::new(0.3, 0.2), Pos2::new(799.8, 599.6));
        assert!(backdrop_parts(canvas, rest, back).is_empty());
    }
}

#[cfg(test)]
mod kind_outline_tests {
    use super::*;

    /// The Shape tool's dashed outline of a rectangle goes round its four
    /// corners and closes; an ellipse gives one closed line too; an open
    /// curve is not closed (#670).
    #[test]
    fn the_outline_of_a_rectangle_goes_round_and_closes() {
        use tracedraw_core::geometry::{Point, Rect};
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 50.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        let s = app.doc().find_shape(id).cloned().expect("shape");
        let lines = kind_outline(&s, &app.view);
        assert_eq!(lines.len(), 1);
        let pts = &lines[0];
        assert_eq!(pts.first(), pts.last());
        for corner in [(10.0, 10.0), (50.0, 10.0), (50.0, 30.0), (10.0, 30.0)] {
            let c = app.view.to_screen(Point::new(corner.0, corner.1));
            assert!(pts.iter().any(|p| p.distance(c) < 0.01), "{corner:?}");
        }
        let e = app
            .new_shape(ShapeKind::Ellipse {
                rect: Rect::new(60.0, 10.0, 100.0, 30.0),
                arc: None,
            })
            .expect("ellipse");
        let s = app.doc().find_shape(e).cloned().expect("shape");
        let lines = kind_outline(&s, &app.view);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].first(), lines[0].last());
        assert!(lines[0].len() > 8, "a curve in many steps");
    }
}
