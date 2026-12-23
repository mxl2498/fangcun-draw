//! The rulers along the top and the left of the drawing window:
//! numbered marks centred over long
//! ticks, half and minor ticks, distances from the ruler origin without
//! sign, the unit name at the right end of the horizontal ruler and the
//! origin button in the corner where the rulers meet.
//!
//! Dragging out of a ruler adds a guideline, dragging out of the corner
//! moves the ruler origin, double-clicking a ruler or the corner opens the
//! ruler settings (Document Setup, Rulers), and a right click on either
//! opens their menu: Ruler, Grid and Guidelines Setup, and Rulers to hide
//! them (#1831).

use crate::app::{App, Drag};
use crate::theme::Tokens;
use crate::ui::tips::RichTip;
use egui::{epaint, Color32, FontId, Painter, Pos2, Rect, Sense, Stroke, Ui};
use tracedraw_core::geometry::Point;

/// Smallest distance between numbered marks, screen pixels.
const MIN_MAJOR_PX: f64 = 44.0;
/// Smallest distance between tick marks, screen pixels.
const MIN_TICK_PX: f64 = 3.0;
/// Lengths of the tick marks, pixels.
const MAJOR_TICK: f32 = 5.0;
const HALF_TICK: f32 = 2.0;
const MINOR_TICK: f32 = 1.0;
/// Gap between the ticks and the ruler's inner edge: one blank pixel row
/// and the one-pixel border.
const TICK_GAP: f32 = 2.0;
/// Size of the numbers.
const LABEL_SIZE: f32 = 10.0;
/// Offset of the number's text box from the ruler's outer edge.
const LABEL_OFFSET: f32 = 0.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TickKind {
    /// Numbered mark.
    Major,
    /// Halfway between two numbered marks.
    Half,
    Minor,
}

/// The step between numbered marks, in ruler units: 1, 2 or 5 times a
/// power of ten, the smallest that keeps the numbers apart.
pub fn major_step(px_per_unit: f64) -> f64 {
    if !(px_per_unit.is_finite() && px_per_unit > 0.0) {
        return 1.0;
    }
    for k in -6..=12 {
        for m in [1.0, 2.0, 5.0] {
            let step = m * 10f64.powi(k);
            if step * px_per_unit >= MIN_MAJOR_PX {
                return step;
            }
        }
    }
    1e12
}

/// Ticks per numbered step: the tick divisions setting, or fewer when the
/// ticks would crowd at this zoom.
pub fn divisions(major: f64, px_per_unit: f64, wanted: u32) -> u32 {
    let n = wanted.clamp(1, 100);
    let mut candidates = vec![n];
    if n.is_multiple_of(2) {
        candidates.push(n / 2);
    }
    for d in [5, 4, 2, 1] {
        if d < n && n.is_multiple_of(d) {
            candidates.push(d);
        }
    }
    candidates
        .into_iter()
        .find(|d| major / *d as f64 * px_per_unit >= MIN_TICK_PX)
        .unwrap_or(1)
}

/// The ticks whose values lie in `[v0, v1]` (ruler units), with their
/// kind. `wanted` is the tick divisions setting.
pub fn ticks(v0: f64, v1: f64, px_per_unit: f64, wanted: u32) -> Vec<(f64, TickKind)> {
    let (v0, v1) = (v0.min(v1), v0.max(v1));
    let major = major_step(px_per_unit);
    let d = divisions(major, px_per_unit, wanted);
    let minor = major / d as f64;
    let first = (v0 / minor).floor() as i64;
    let last = (v1 / minor).ceil() as i64;
    if last - first > 20_000 {
        return Vec::new();
    }
    let d = d as i64;
    (first..=last)
        .map(|i| {
            let kind = if i.rem_euclid(d) == 0 {
                TickKind::Major
            } else if d % 2 == 0 && i.rem_euclid(d / 2) == 0 {
                TickKind::Half
            } else {
                TickKind::Minor
            };
            (i as f64 * minor, kind)
        })
        .filter(|(v, _)| *v >= v0 - minor * 0.5 && *v <= v1 + minor * 0.5)
        .collect()
}

/// The number shown at a numbered mark: the distance from the origin,
/// without sign, with as many decimals as the step needs.
pub fn label(v: f64, major: f64) -> String {
    let decimals = if major >= 1.0 {
        0
    } else {
        (-major.log10()).ceil().max(0.0) as usize
    };
    let s = format!("{:.*}", decimals, v.abs());
    // No "-0" for values that round to zero.
    if s.chars().all(|c| c == '0' || c == '.') {
        "0".to_string()
    } else {
        s
    }
}

/// The unit name at the end of the horizontal ruler, with the drawing
/// scale when it is not 1:1 ("meters (1:100)").
fn unit_text(app: &App) -> String {
    match crate::drawing_scale::short_label(&app.doc().metadata.rulers) {
        Some(scale) => format!("{} ({scale})", app.units.label()),
        None => app.units.label(),
    }
}

/// The ruler value (signed, in the ruler unit, through the drawing scale)
/// of a page position along one axis.
fn value_of(app: &App, mm: f64, origin: f64) -> f64 {
    app.units.world_from_mm(mm - origin)
}

/// The rulers, their corner, the pointer markers and their interaction.
/// `full` is the whole drawing window; the canvas starts one ruler width
/// in from its top-left corner.
pub fn rulers(app: &mut App, ui: &mut Ui, full: Rect) {
    let r = Tokens::RULER;
    let top = Rect::from_min_max(
        Pos2::new(full.min.x + r, full.min.y),
        Pos2::new(full.max.x, full.min.y + r),
    );
    let left = Rect::from_min_max(
        Pos2::new(full.min.x, full.min.y + r),
        Pos2::new(full.min.x + r, full.max.y),
    );
    let corner = Rect::from_min_size(full.min, egui::vec2(r, r));
    draw_horizontal(app, &ui.painter_at(top), top);
    draw_vertical(app, &ui.painter_at(left), left);
    draw_corner(&ui.painter_at(corner), corner, app.drag_is_origin());

    // Dragging out of a ruler creates a guideline; out of the corner, it
    // moves the ruler origin. A double-click opens the ruler settings.
    let top_resp = ui.interact(top, egui::Id::new("ruler_top"), Sense::click_and_drag());
    let left_resp = ui.interact(left, egui::Id::new("ruler_left"), Sense::click_and_drag());
    let corner_resp = ui
        .interact(
            corner,
            egui::Id::new("ruler_corner"),
            Sense::click_and_drag(),
        )
        .rich_tip(crate::i18n::tr("rulers.origin_tip"));
    // The tab ruler of a paragraph frame being edited is the horizontal
    // ruler over the frame (#1912): a click there adds a stop, a drag
    // moves a stop or an indent, a right click picks a stop's kind; no
    // guideline comes out of it.
    let tab_took = app.tool == crate::tools::Tool::Text && app.tab_ruler_docked() && {
        let at = top_resp
            .interact_pointer_pos()
            .or(top_resp.hover_pos())
            .or(ui.input(|i| i.pointer.latest_pos()));
        at.is_some_and(|p| app.tab_ruler_input(&top_resp, p))
    };
    if top_resp.drag_started() && !tab_took {
        app.drag = Drag::NewGuide {
            horizontal: true,
            pos: Point::ZERO,
        };
    }
    if left_resp.drag_started() {
        app.drag = Drag::NewGuide {
            horizontal: false,
            pos: Point::ZERO,
        };
    }
    if corner_resp.drag_started() {
        app.drag = Drag::RulerOrigin { pos: Point::ZERO };
    }
    if (top_resp.double_clicked() && !tab_took)
        || left_resp.double_clicked()
        || corner_resp.double_clicked()
    {
        app.open_ruler_options();
    }
    for (i, r) in [&top_resp, &left_resp, &corner_resp]
        .into_iter()
        .enumerate()
    {
        if r.secondary_clicked() && !(i == 0 && tab_took) {
            app.ruler_menu = r.interact_pointer_pos();
        }
    }
    ruler_menu(app, ui);
    if top_resp.hovered() || left_resp.hovered() || corner_resp.hovered() {
        ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::Default);
    }
    // While a guideline or the origin is dragged out, wherever the pointer
    // is.
    if let Some(c) = crate::ui::cursors::ruler_drag_cursor(app) {
        crate::ui::cursors::show(ui.ctx(), c, ui.input(|i| i.pointer.latest_pos()));
    }
}

/// The rulers' right-click menu, drawn like the canvas context menu at
/// the place of the click while [`App::ruler_menu`] is set. Clicking an
/// item or anywhere else closes it.
fn ruler_menu(app: &mut App, ui: &mut Ui) {
    let Some(pos) = app.ruler_menu else {
        return;
    };
    let id = egui::Id::new("ruler_context_menu");
    let ctx = ui.ctx().clone();
    // A new right click (a new position) opens the menu afresh.
    let pos_id = id.with("pos");
    if !crate::ui::context_menus::has_visible_items(&app.settings.context_menus, "rulers") {
        egui::Popup::close_id(&ctx, id);
        app.ruler_menu = None;
        ctx.data_mut(|data| data.remove::<Pos2>(pos_id));
        return;
    }
    if ctx.data(|d| d.get_temp::<Pos2>(pos_id)) != Some(pos) {
        ctx.data_mut(|d| d.insert_temp(pos_id, pos));
        egui::Popup::open_id(&ctx, id);
    }
    let mut close = false;
    let shown = egui::Popup::new(
        id,
        ctx.clone(),
        egui::PopupAnchor::Position(pos),
        ui.layer_id(),
    )
    .kind(egui::PopupKind::Menu)
    .layout(egui::Layout::top_down_justified(egui::Align::Min))
    .style(crate::ui::menus::menu_popup_style)
    .open_memory(None)
    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
    .show(|ui| {
        let _scope = crate::ui::context_menus::Scope::new(&app.settings.context_menus, "rulers");
        ui.set_min_width(200.0);
        crate::ui::menus::body(ui, |ui| close = ruler_menu_rows(app, ui))
    });
    if close || shown.is_none() {
        egui::Popup::close_id(&ctx, id);
        app.ruler_menu = None;
        ctx.data_mut(|d| d.remove::<Pos2>(pos_id));
    }
}

/// The rows of the rulers' menu; true when one was clicked.
fn ruler_menu_rows(app: &mut App, ui: &mut Ui) -> bool {
    use crate::ui::menus::{check, item, sep};
    let mut clicked = false;
    for menu_key in crate::ui::context_menu_filter::ordered_keys(&[
        "rulers.ruler_setup",
        "rulers.grid_setup",
        "rulers.guidelines_setup",
        "menu.view.rulers",
    ])
    .iter()
    .copied()
    {
        match menu_key {
            "rulers.ruler_setup" => {
                if item(ui, "rulers.ruler_setup", "", true) {
                    app.open_ruler_options();
                    clicked = true;
                }
            }
            "rulers.grid_setup" => {
                if item(ui, "rulers.grid_setup", "", true) {
                    app.open_grid_options();
                    clicked = true;
                }
            }
            "rulers.guidelines_setup" => {
                if item(ui, "rulers.guidelines_setup", "", true) {
                    app.open_guidelines_options();
                    clicked = true;
                }
            }
            "menu.view.rulers" => {
                sep(ui);
                if check(ui, "menu.view.rulers", "Alt+Shift+R", app.show_rulers) {
                    app.show_rulers = !app.show_rulers;
                    clicked = true;
                }
            }
            _ => {}
        }
    }
    clicked
}

/// Follow the pointer while a guideline or the ruler origin is dragged out
/// of the rulers, and finish on release. Returns true while such a drag is
/// active (the canvas then ignores the pointer).
pub fn ruler_drag(app: &mut App, ui: &Ui) -> bool {
    let pos = ui.input(|i| i.pointer.latest_pos());
    let released = ui.input(|i| i.pointer.primary_released());
    match app.drag {
        Drag::NewGuide { horizontal, .. } => {
            // The canvas, which clears the snap mark each frame, sees no
            // pointer meanwhile: the mark is the guideline's own.
            app.snap_mark.set(None);
            if let Some(s) = pos {
                // Only the guideline's own axis snaps (and is marked).
                let q = app.view.to_page(s);
                let p = if horizontal {
                    tracedraw_core::geometry::Point::new(q.x, app.snap_guide_near(q.y, false, q.x))
                } else {
                    tracedraw_core::geometry::Point::new(app.snap_guide_near(q.x, true, q.y), q.y)
                };
                app.drag = Drag::NewGuide { horizontal, pos: p };
            }
            if released {
                app.finish_guide_drag();
            }
            true
        }
        Drag::RulerOrigin { .. } => {
            app.snap_mark.set(None);
            if let Some(s) = pos {
                let p = app.snap_point_without_guides(app.view.to_page(s));
                app.drag = Drag::RulerOrigin { pos: p };
            }
            if released {
                if let Drag::RulerOrigin { pos } = app.drag {
                    if app.canvas_rect.contains(app.view.to_screen(pos)) {
                        app.set_ruler_origin(pos);
                    }
                }
                app.drag = Drag::None;
            }
            true
        }
        _ => false,
    }
}

fn label_font() -> FontId {
    FontId::proportional(LABEL_SIZE)
}

/// Whole-pixel rectangles collected into one mesh: meshes are drawn
/// without anti-aliasing, so one-pixel ticks stay crisp and dark.
#[derive(Default)]
pub struct Pixels(epaint::Mesh);

impl Pixels {
    pub fn rect(&mut self, r: Rect, c: Color32) {
        self.0.add_colored_rect(r, c);
    }

    pub fn dot(&mut self, x: f32, y: f32, c: Color32) {
        self.rect(
            Rect::from_min_size(Pos2::new(x, y), egui::vec2(1.0, 1.0)),
            c,
        );
    }

    pub fn paint(self, painter: &Painter) {
        if !self.0.is_empty() {
            painter.add(egui::Shape::mesh(self.0));
        }
    }
}

/// A dashed axis-aligned line, 3 pixels on and 3 off (the pointer
/// markers); `a` and `b` share x or y.
fn dashed(painter: &Painter, a: Pos2, b: Pos2, color: Color32) {
    let mut pixels = Pixels::default();
    for r in dash_rects(a, b, painter.pixels_per_point()) {
        pixels.rect(r, color);
    }
    pixels.paint(painter);
}

/// The dashes of [`dashed`] at `ppp` screen pixels a point: one screen
/// pixel wide and on whole screen pixels, so the line is as thin
/// wherever it is when the screen is scaled (125 %, 150 %), where a
/// point wide dash covered one pixel here and two there (#5416).
fn dash_rects(a: Pos2, b: Pos2, ppp: f32) -> Vec<Rect> {
    let ppp = if ppp.is_finite() && ppp > 0.0 { ppp } else { 1.0 };
    let snap = |v: f32| (v * ppp).floor() / ppp;
    let one = 1.0 / ppp;
    let dash = (3.0 * ppp).round().max(1.0) / ppp;
    let (x0, y0) = (snap(a.x), snap(a.y));
    let mut out = Vec::new();
    if (a.x - b.x).abs() < 0.5 {
        let mut y = snap(a.y.min(b.y));
        let end = a.y.max(b.y);
        while y < end {
            out.push(Rect::from_min_max(
                Pos2::new(x0, y),
                Pos2::new(x0 + one, (y + dash).min(end)),
            ));
            y += 2.0 * dash;
        }
    } else {
        let mut x = snap(a.x.min(b.x));
        let end = a.x.max(b.x);
        while x < end {
            out.push(Rect::from_min_max(
                Pos2::new(x, y0),
                Pos2::new((x + dash).min(end), y0 + one),
            ));
            x += 2.0 * dash;
        }
    }
    out
}

fn draw_horizontal(app: &App, painter: &Painter, top: Rect) {
    painter.rect_filled(top, 0.0, Tokens::ruler_bg());
    painter.hline(
        top.x_range(),
        top.bottom() - 0.5,
        Stroke::new(1.0, crate::theme::Tokens::border()),
    );
    let view = &app.view;
    let rulers = app.doc().metadata.rulers.clone();
    let ppu = view.zoom as f64 * app.units.world_mm();
    let a = value_of(app, view.to_page(top.left_top()).x, rulers.origin_x);
    let b = value_of(app, view.to_page(top.right_top()).x, rulers.origin_x);
    let major = major_step(ppu);
    let font = label_font();

    // The unit name at the right end, over a patch of background so the
    // numbers do not run into it.
    let unit = painter.layout_no_wrap(
        unit_text(app),
        font.clone(),
        crate::theme::Tokens::ruler_label(),
    );
    let unit_rect = Rect::from_min_size(
        Pos2::new(top.right() - unit.size().x - 4.0, top.top() + LABEL_OFFSET),
        unit.size(),
    );
    let base = top.bottom() - TICK_GAP;
    let mut pixels = Pixels::default();
    for (v, kind) in ticks(a, b, ppu, rulers.tick_divisions) {
        let px = view
            .to_screen(Point::new(app.units.world_to_mm(v) + rulers.origin_x, 0.0))
            .x
            .round();
        let x = px + 0.5;
        let h = match kind {
            TickKind::Major => MAJOR_TICK,
            TickKind::Half => HALF_TICK,
            TickKind::Minor => MINOR_TICK,
        };
        pixels.rect(
            Rect::from_min_max(Pos2::new(px, base - h), Pos2::new(px + 1.0, base)),
            crate::theme::Tokens::ruler_tick(),
        );
        if kind == TickKind::Major {
            let g = painter.layout_no_wrap(
                label(v, major),
                font.clone(),
                crate::theme::Tokens::ruler_label(),
            );
            let rect = Rect::from_min_size(
                Pos2::new((x - g.size().x / 2.0).round(), top.top() + LABEL_OFFSET),
                g.size(),
            );
            if !rect.intersects(unit_rect.expand2(egui::vec2(3.0, 0.0))) {
                painter.galley(rect.min, g, crate::theme::Tokens::ruler_label());
            }
        }
    }
    pixels.paint(painter);
    crate::tab_ruler::draw_in_ruler(app, painter);
    painter.rect_filled(
        unit_rect.expand2(egui::vec2(2.0, 0.0)),
        0.0,
        Tokens::ruler_bg(),
    );
    painter.galley(unit_rect.min, unit, crate::theme::Tokens::ruler_label());

    if let Some(x) = marker_x(app) {
        dashed(
            painter,
            Pos2::new(x, top.top() + 1.0),
            Pos2::new(x, top.bottom() - 1.0),
            crate::theme::Tokens::ruler_marker(),
        );
    }
}

fn draw_vertical(app: &App, painter: &Painter, left: Rect) {
    painter.rect_filled(left, 0.0, Tokens::ruler_bg());
    painter.vline(
        left.right() - 0.5,
        left.y_range(),
        Stroke::new(1.0, crate::theme::Tokens::border()),
    );
    let view = &app.view;
    let rulers = app.doc().metadata.rulers.clone();
    let ppu = view.zoom as f64 * app.units.world_mm();
    // The zero of the ruler: the origin, or mirrored to the top of the
    // page when the ruler counts downwards (#3872); the numbers carry no
    // sign, so they grow away from it either way.
    let page = app.page_rect();
    let zero = rulers.vertical_zero(page.y0, page.y1);
    // Y up: the bottom of the ruler has the smaller values.
    let a = value_of(app, view.to_page(left.left_bottom()).y, zero);
    let b = value_of(app, view.to_page(left.left_top()).y, zero);
    let major = major_step(ppu);
    let font = label_font();
    let base = left.right() - TICK_GAP;
    let mut pixels = Pixels::default();
    for (v, kind) in ticks(a, b, ppu, rulers.tick_divisions) {
        let py = view
            .to_screen(Point::new(0.0, app.units.world_to_mm(v) + zero))
            .y
            .round();
        let y = py + 0.5;
        let w = match kind {
            TickKind::Major => MAJOR_TICK,
            TickKind::Half => HALF_TICK,
            TickKind::Minor => MINOR_TICK,
        };
        pixels.rect(
            Rect::from_min_max(Pos2::new(base - w, py), Pos2::new(base, py + 1.0)),
            crate::theme::Tokens::ruler_tick(),
        );
        if kind == TickKind::Major {
            // Numbers read upwards, centred on their tick.
            let g = painter.layout_no_wrap(
                label(v, major),
                font.clone(),
                crate::theme::Tokens::ruler_label(),
            );
            let len = g.size().x;
            let mut ts = epaint::TextShape::new(
                Pos2::new(left.left() + LABEL_OFFSET, (y + len / 2.0).round()),
                g,
                crate::theme::Tokens::ruler_label(),
            );
            ts.angle = -std::f32::consts::FRAC_PI_2;
            painter.add(ts);
        }
    }
    pixels.paint(painter);
    if let Some(y) = marker_y(app) {
        dashed(
            painter,
            Pos2::new(left.left() + 1.0, y),
            Pos2::new(left.right() - 1.0, y),
            crate::theme::Tokens::ruler_marker(),
        );
    }
}

/// Screen x of the pointer marker on the horizontal ruler.
fn marker_x(app: &App) -> Option<f32> {
    let p = marker_point(app)?;
    Some(app.view.to_screen(p).x.round() + 0.5)
}

fn marker_y(app: &App) -> Option<f32> {
    let p = marker_point(app)?;
    Some(app.view.to_screen(p).y.round() + 0.5)
}

fn marker_point(app: &App) -> Option<Point> {
    match app.drag {
        Drag::NewGuide { pos, .. } | Drag::RulerOrigin { pos } => Some(pos),
        _ => app.pointer_page,
    }
}

/// The origin button: a dotted cross with a handle pulled out of it.
fn draw_corner(painter: &Painter, corner: Rect, active: bool) {
    painter.rect_filled(corner, 0.0, Tokens::ruler_bg());
    if active {
        painter.rect_filled(corner.shrink(1.0), 0.0, Tokens::tool_hover());
    }
    painter.hline(
        corner.x_range(),
        corner.bottom() - 0.5,
        Stroke::new(1.0, crate::theme::Tokens::border()),
    );
    painter.vline(
        corner.right() - 0.5,
        corner.y_range(),
        Stroke::new(1.0, crate::theme::Tokens::border()),
    );
    // Pixel pattern (17 px corner): a
    // dotted vertical line at x 6, a dotted horizontal one at y 6, and a
    // diagonal from (7, 7) to (11, 11) ending in a 2x2 square.
    let mut pixels = Pixels::default();
    let (x0, y0) = (corner.min.x.round(), corner.min.y.round());
    let dot = Color32::from_gray(148);
    for i in (0..10).step_by(2) {
        pixels.dot(x0 + 6.0, y0 + 4.0 + i as f32, dot);
        pixels.dot(x0 + 4.0 + i as f32, y0 + 6.0, dot);
    }
    let d = Color32::from_gray(109);
    for i in 0..5 {
        pixels.dot(x0 + 7.0 + i as f32, y0 + 7.0 + i as f32, d);
    }
    for (x, y) in [(11.0, 12.0), (12.0, 11.0), (12.0, 12.0)] {
        pixels.dot(x0 + x, y0 + y, Color32::from_gray(136));
    }
    pixels.paint(painter);
}

/// While the origin is dragged, dashed lines across the drawing window
/// show where it will go.
pub fn draw_origin_drag(app: &App, painter: &Painter, canvas: Rect) {
    if let Drag::RulerOrigin { pos } = app.drag {
        let s = app.view.to_screen(pos);
        let (x, y) = (s.x.round() + 0.5, s.y.round() + 0.5);
        dashed(
            painter,
            Pos2::new(canvas.left(), y),
            Pos2::new(canvas.right(), y),
            Tokens::text(),
        );
        dashed(
            painter,
            Pos2::new(x, canvas.top()),
            Pos2::new(x, canvas.bottom()),
            Tokens::text(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #5416: on a screen scaled to 125 % the origin's dashed lines are
    /// one screen pixel wide wherever they cross, on whole pixels.
    #[test]
    fn dashes_are_one_screen_pixel_wide_at_any_scale() {
        for ppp in [1.0f32, 1.25, 1.5, 1.75, 2.0] {
            for at in [10.0f32, 10.3, 10.5, 10.8, 11.2, 333.6] {
                let down = dash_rects(Pos2::new(at, 0.0), Pos2::new(at, 50.0), ppp);
                let across = dash_rects(Pos2::new(0.0, at), Pos2::new(50.0, at), ppp);
                assert!(!down.is_empty() && !across.is_empty());
                for r in down.iter().chain(&across) {
                    let thin = r.width().min(r.height()) * ppp;
                    assert!((thin - 1.0).abs() < 1e-3, "{ppp} {at}: {r:?}");
                    for v in [r.min.x, r.min.y] {
                        let px = v * ppp;
                        assert!((px - px.round()).abs() < 1e-3, "{ppp} {at}: {r:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn numbered_marks_keep_their_distance() {
        // Half a screen pixel per unit: a mark every 100 units (50 px).
        assert_eq!(major_step(0.5), 100.0);
        assert_eq!(major_step(2.0), 50.0);
        assert_eq!(major_step(10.0), 5.0);
        assert_eq!(major_step(100.0), 0.5);
        for ppu in [0.001, 0.37, 1.0, 3.3, 47.0, 2000.0] {
            let s = major_step(ppu);
            assert!(s * ppu >= MIN_MAJOR_PX, "{ppu}");
            assert!(s * ppu < MIN_MAJOR_PX * 2.6, "{ppu}");
        }
        assert_eq!(major_step(0.0), 1.0);
        assert_eq!(major_step(f64::NAN), 1.0);
    }

    #[test]
    fn ticks_follow_the_tick_divisions_and_thin_out() {
        // 0.5 px per unit: majors of 100 with ten 10-unit ticks (5 px).
        let t = ticks(0.0, 100.0, 0.5, 10);
        assert_eq!(t.len(), 11);
        assert_eq!(t[0], (0.0, TickKind::Major));
        assert_eq!(t[5], (50.0, TickKind::Half));
        assert_eq!(t[1].1, TickKind::Minor);
        assert_eq!(t[10], (100.0, TickKind::Major));
        // When ten would crowd, five, then two.
        assert_eq!(divisions(100.0, 0.25, 10), 5);
        assert_eq!(divisions(100.0, 0.07, 10), 2);
        assert_eq!(divisions(100.0, 0.01, 10), 1);
        // Eight divisions (inches) keep a half mark.
        let t = ticks(0.0, 1.0, 50.0, 8);
        assert_eq!(t.iter().filter(|(_, k)| *k == TickKind::Half).count(), 1);
        // Absurd ranges give nothing rather than millions of ticks.
        assert!(ticks(-1e12, 1e12, 1000.0, 10).is_empty());
    }

    #[test]
    fn the_vertical_ruler_can_count_from_the_top() {
        // #3872: from the top, the default origin lies at the page's top
        // edge and a moved origin is mirrored within the page.
        let mut r = tracedraw_core::document::RulerSettings::default();
        assert_eq!(r.vertical_zero(0.0, 297.0), 0.0);
        r.vertical_from_top = true;
        assert_eq!(r.vertical_zero(0.0, 297.0), 297.0);
        r.origin_y = 10.0;
        assert_eq!(r.vertical_zero(0.0, 297.0), 287.0);
        // Older files without the setting read as bottom to top.
        let old: tracedraw_core::document::RulerSettings =
            serde_json::from_str("{\"origin_y\": 5.0}").expect("reads");
        assert!(!old.vertical_from_top);
    }

    #[test]
    fn labels_have_no_sign_and_just_enough_decimals() {
        assert_eq!(label(-200.0, 100.0), "200");
        assert_eq!(label(0.0, 100.0), "0");
        assert_eq!(label(-0.0, 100.0), "0");
        assert_eq!(label(2.5, 0.5), "2.5");
        assert_eq!(label(0.05, 0.05), "0.05");
        assert_eq!(label(-0.001, 0.5), "0");
    }

    /// One frame of the whole window with `events`.
    fn window(ctx: &egui::Context, app: &mut App, events: Vec<egui::Event>) {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1600.0, 1000.0))),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| crate::ui::root(app, ui));
        out.textures_delta.clear();
    }

    fn right_click(at: Pos2) -> Vec<egui::Event> {
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        vec![egui::Event::PointerMoved(at), button(true), button(false)]
    }

    /// A right click on either ruler or on their corner opens the rulers'
    /// menu where it was clicked (#1831); a right click elsewhere does
    /// not.
    #[test]
    fn a_right_click_on_a_ruler_opens_its_menu() {
        let start = || {
            let ctx = crate::theme::ui_context();
            let mut app = App::headless();
            window(&ctx, &mut app, Vec::new());
            window(&ctx, &mut app, Vec::new());
            (ctx, app)
        };
        let (_, app) = start();
        let c = app.canvas_rect;
        let r = Tokens::RULER;
        for at in [
            Pos2::new(c.center().x, c.min.y - r / 2.0),
            Pos2::new(c.min.x - r / 2.0, c.center().y),
            Pos2::new(c.min.x - r / 2.0, c.min.y - r / 2.0),
        ] {
            let (ctx, mut app) = start();
            window(&ctx, &mut app, right_click(at));
            window(&ctx, &mut app, Vec::new());
            assert_eq!(app.ruler_menu, Some(at), "{at:?}");
            assert!(app.context_menu.is_none(), "not the canvas menu");
        }
        let (ctx, mut app) = start();
        window(&ctx, &mut app, right_click(c.center()));
        assert_eq!(app.ruler_menu, None);
    }

    /// The menu's rows, in order: Ruler Setup, Grid Setup and Guidelines
    /// Setup open those pages of Options, and Rulers (checked) hides the
    /// rulers (#1831).
    #[test]
    fn the_ruler_menu_opens_the_setup_pages_and_hides_the_rulers() {
        use crate::ui::dialogs::{Dialog, OptionsPage};
        use crate::ui::menus::replay;
        let ctx = crate::theme::ui_context();
        let mut seen = Vec::new();
        for i in 0.. {
            let mut app = App::headless();
            replay::start(i);
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 600.0))),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                ruler_menu_rows(&mut app, ui);
            });
            out.textures_delta.clear();
            let (hit, rows) = replay::finish();
            if let Some(key) = hit {
                let page = matches!(app.dialog, Dialog::Options).then_some(app.options_page);
                seen.push((key, page, app.show_rulers));
            }
            if i + 1 >= rows {
                break;
            }
        }
        assert_eq!(
            seen,
            vec![
                (
                    "rulers.ruler_setup".to_string(),
                    Some(OptionsPage::Rulers),
                    true
                ),
                (
                    "rulers.grid_setup".to_string(),
                    Some(OptionsPage::Grid),
                    true
                ),
                (
                    "rulers.guidelines_setup".to_string(),
                    Some(OptionsPage::Guidelines),
                    true
                ),
                ("menu.view.rulers".to_string(), None, false),
            ]
        );
    }
}

#[cfg(test)]
mod context_menu_settings_tests {
    use super::*;

    #[test]
    fn the_ruler_popup_hides_only_the_requested_setup_action() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.ruler_menu = Some(egui::pos2(32.0, 32.0));
        app.settings
            .context_menus
            .set_visible("rulers", "rulers.ruler_setup", false);
        let draw = |app: &mut App| {
            crate::ui::menus::ROWS.with(|rows| rows.borrow_mut().clear());
            for _ in 0..2 {
                let mut out = ctx.run_ui(egui::RawInput::default(), |ui| ruler_menu(app, ui));
                out.textures_delta.clear();
            }
            crate::ui::menus::ROWS.with(|rows| rows.borrow().clone())
        };
        let hidden = draw(&mut app);
        assert!(!hidden.iter().any(|(key, _)| key == "rulers.ruler_setup"));
        for key in [
            "rulers.grid_setup",
            "rulers.guidelines_setup",
            "menu.view.rulers",
        ] {
            assert!(hidden.iter().any(|(drawn, _)| drawn == key), "{key}");
        }
        app.settings
            .context_menus
            .set_visible("rulers", "rulers.ruler_setup", true);
        let restored = draw(&mut app);
        assert!(restored.iter().any(|(key, _)| key == "rulers.ruler_setup"));
    }
}

#[cfg(test)]
mod hidden_root_popup_tests {
    use super::*;

    #[test]
    fn hiding_every_operation_clears_the_popup_and_pending_menu() {
        let mut app = App::headless();
        let position = egui::pos2(30.0, 30.0);
        app.ruler_menu = Some(position);
        let definition = crate::ui::context_menus::CATALOG
            .iter()
            .find(|menu| menu.id == "rulers")
            .expect("menu");
        for key in definition.items {
            app.settings
                .context_menus
                .set_visible(definition.id, key, false);
        }
        let context = crate::theme::ui_context();
        let id = egui::Id::new("ruler_context_menu");
        egui::Popup::open_id(&context, id);
        context.data_mut(|data| data.insert_temp(id.with("pos"), position));
        let mut output = context.run_ui(Default::default(), |ui| ruler_menu(&mut app, ui));
        output.textures_delta.clear();
        assert!(app.ruler_menu.is_none());
        assert!(!egui::Popup::is_id_open(&context, id));
        assert!(context
            .data(|data| data.get_temp::<egui::Pos2>(id.with("pos")))
            .is_none());
    }
}
