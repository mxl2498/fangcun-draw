//! The Align and Distribute docker. Align: six picture buttons (left
//! edges, centres on a vertical line, right edges; top edges, centres on
//! a horizontal line, bottom edges), what they align to (the active
//! object, the page's edges, the page's centre, the grid) and Use Outline.
//! Distribute: eight picture buttons (left edges, centres, gaps and right
//! edges along x; top edges, centres, gaps and bottom edges along y) and
//! where they spread the objects (between the outermost, across the page,
//! or a set spacing apart, whose box and slider spread the selection
//! again live while they change, see `spacing_row`). Space by rows and
//! columns: one button and the gaps between columns and between rows,
//! which put the selection's rows and columns that far apart, edge to
//! edge, lined up across (#5180, see `rows_columns_row`).
//! See `docs/behavior/align-distribute.md`.

use crate::app::App;
use crate::i18n::tr;
use crate::ops::{Align, ButtSide, Distribute, DistributeTo};
use crate::ops2::AlignTo;
use crate::theme::Tokens;
use crate::ui::tips::RichTip;
use egui::{Color32, Painter, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2};

/// The blue of the boxes in the pictures.
const BOX: Color32 = Color32::from_rgb(0x4A, 0x90, 0xD9);
const BOX_EDGE: Color32 = Color32::from_rgb(0x2F, 0x6D, 0xB5);

/// A picture on a docker button.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Icon {
    Align(Align),
    Distribute(Distribute),
    To(AlignTo),
    Extent(DistributeTo),
    Outline,
    RowsColumns,
    Butt(ButtSide),
}

/// Draws on a 16 x 16 grid in `r`, with x and y swapped when `swap` (the
/// pictures along y are those along x turned over the diagonal).
struct Pen<'a> {
    p: &'a Painter,
    r: Rect,
    swap: bool,
    color: Color32,
}

impl Pen<'_> {
    fn at(&self, x: f32, y: f32) -> Pos2 {
        let (x, y) = if self.swap { (y, x) } else { (x, y) };
        self.r.min + Vec2::new(x, y) * (self.r.width() / 16.0)
    }

    fn rect(&self, x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
        Rect::from_two_pos(self.at(x0, y0), self.at(x1, y1))
    }

    /// A filled box with its edge.
    fn block(&self, x0: f32, y0: f32, x1: f32, y1: f32) {
        let r = self.rect(x0, y0, x1, y1);
        let enabled = self.color == Tokens::icon();
        let (fill, edge) = if enabled {
            (BOX, BOX_EDGE)
        } else {
            (Tokens::icon_off(), Tokens::icon_off())
        };
        self.p.rect_filled(r, 0.0, fill);
        self.p
            .rect_stroke(r, 0.0, Stroke::new(0.8, edge), egui::StrokeKind::Inside);
    }

    fn line(&self, x0: f32, y0: f32, x1: f32, y1: f32, width: f32) {
        self.p.line_segment(
            [self.at(x0, y0), self.at(x1, y1)],
            Stroke::new(width, self.color),
        );
    }

    fn frame(&self, x0: f32, y0: f32, x1: f32, y1: f32, width: f32) {
        self.p.rect_stroke(
            self.rect(x0, y0, x1, y1),
            0.0,
            Stroke::new(width, self.color),
            egui::StrokeKind::Middle,
        );
    }

    /// A dotted frame.
    fn dotted(&self, x0: f32, y0: f32, x1: f32, y1: f32) {
        let r = self.rect(x0, y0, x1, y1);
        let step = 2.5;
        let mut t = 0.0;
        let corners = [
            r.left_top(),
            r.right_top(),
            r.right_bottom(),
            r.left_bottom(),
        ];
        for i in 0..4 {
            let (a, b) = (corners[i], corners[(i + 1) % 4]);
            let len = (b - a).length();
            while t < len {
                let p = a + (b - a) * (t / len.max(1e-3));
                self.p.circle_filled(p, 0.6, self.color);
                t += step;
            }
            t -= len;
        }
    }
}

/// Align pictures: `edge` 0 the low edge (left, or top on screen), 1 the
/// centre, 2 the high edge; a line and two bars against it.
fn align_picture(pen: &Pen, edge: u8) {
    match edge {
        0 => {
            pen.block(2.5, 3.0, 11.0, 6.5);
            pen.block(2.5, 9.5, 14.5, 13.0);
            pen.line(1.5, 1.0, 1.5, 15.0, 1.3);
        }
        1 => {
            pen.block(4.0, 3.0, 12.0, 6.5);
            pen.block(2.0, 9.5, 14.0, 13.0);
            pen.line(8.0, 1.0, 8.0, 15.0, 1.3);
        }
        _ => {
            pen.block(5.0, 3.0, 13.5, 6.5);
            pen.block(1.5, 9.5, 13.5, 13.0);
            pen.line(14.5, 1.0, 14.5, 15.0, 1.3);
        }
    }
}

/// Distribute pictures: three boxes whose low edges (0), centres (1) or
/// high edges (2) are evenly spaced, marked by lines, or with equal gaps
/// (3), marked under them.
fn distribute_picture(pen: &Pen, kind: u8) {
    let boxes: [(f32, f32, f32, f32); 3] = match kind {
        0 => [
            (1.5, 5.0, 4.5, 11.0),
            (6.5, 3.0, 9.0, 13.0),
            (11.5, 6.0, 14.5, 10.0),
        ],
        1 => [
            (1.5, 5.0, 4.5, 11.0),
            (6.5, 3.0, 9.5, 13.0),
            (11.0, 6.0, 15.0, 10.0),
        ],
        2 => [
            (1.5, 5.0, 4.5, 11.0),
            (7.0, 3.0, 9.5, 13.0),
            (11.0, 6.0, 14.5, 10.0),
        ],
        _ => [
            (1.5, 4.0, 4.0, 11.0),
            (6.0, 2.0, 9.0, 11.0),
            (11.0, 5.0, 14.5, 11.0),
        ],
    };
    for (x0, y0, x1, y1) in boxes {
        pen.block(x0, y0, x1, y1);
    }
    match kind {
        0 => {
            for x in [1.5, 6.5, 11.5] {
                pen.line(x, 1.0, x, 15.0, 1.0);
            }
        }
        1 => {
            for x in [3.0, 8.0, 13.0] {
                pen.line(x, 1.0, x, 15.0, 1.0);
            }
        }
        2 => {
            for x in [4.5, 9.5, 14.5] {
                pen.line(x, 1.0, x, 15.0, 1.0);
            }
        }
        _ => {
            for (a, b) in [(4.0, 6.0), (9.0, 11.0)] {
                pen.line(a, 13.5, b, 13.5, 1.0);
                pen.line(a, 12.5, a, 14.5, 1.0);
                pen.line(b, 12.5, b, 14.5, 1.0);
            }
        }
    }
}

fn paint(p: &Painter, r: Rect, icon: Icon, color: Color32) {
    let pen = |swap: bool| Pen { p, r, swap, color };
    match icon {
        Icon::Align(a) => match a {
            Align::Left => align_picture(&pen(false), 0),
            Align::CenterV => align_picture(&pen(false), 1),
            Align::Right => align_picture(&pen(false), 2),
            Align::Top => align_picture(&pen(true), 0),
            Align::CenterH => align_picture(&pen(true), 1),
            Align::Bottom | Align::CenterPage => align_picture(&pen(true), 2),
        },
        Icon::Distribute(d) => match d {
            Distribute::Left => distribute_picture(&pen(false), 0),
            Distribute::CentersH => distribute_picture(&pen(false), 1),
            Distribute::Right => distribute_picture(&pen(false), 2),
            Distribute::SpacingH => distribute_picture(&pen(false), 3),
            // Along y the top is the low edge on screen.
            Distribute::Top => distribute_picture(&pen(true), 0),
            Distribute::CentersV => distribute_picture(&pen(true), 1),
            Distribute::Bottom => distribute_picture(&pen(true), 2),
            Distribute::SpacingV => distribute_picture(&pen(true), 3),
        },
        Icon::To(to) => {
            let pen = pen(false);
            match to {
                AlignTo::ActiveObject => {
                    pen.frame(1.5, 6.0, 9.5, 14.0, 1.0);
                    pen.block(6.5, 2.0, 14.5, 10.0);
                }
                AlignTo::PageEdge => {
                    pen.frame(3.0, 1.5, 13.0, 14.5, 1.2);
                    pen.block(3.0, 6.0, 7.5, 10.0);
                }
                AlignTo::PageCenter => {
                    pen.frame(3.0, 1.5, 13.0, 14.5, 1.2);
                    pen.block(5.75, 6.0, 10.25, 10.0);
                }
                AlignTo::Grid => {
                    for i in 0..4 {
                        let t = 2.0 + 4.0 * i as f32;
                        pen.line(t, 2.0, t, 14.0, 0.9);
                        pen.line(2.0, t, 14.0, t, 0.9);
                    }
                }
            }
        }
        Icon::Extent(to) => {
            let pen = pen(false);
            match to {
                DistributeTo::Selection => {
                    pen.dotted(1.0, 3.0, 15.0, 13.0);
                    pen.block(2.5, 6.0, 5.0, 10.0);
                    pen.block(6.75, 6.0, 9.25, 10.0);
                    pen.block(11.0, 6.0, 13.5, 10.0);
                }
                DistributeTo::Page => {
                    pen.frame(1.5, 1.5, 14.5, 14.5, 1.2);
                    pen.block(1.5, 6.0, 4.0, 10.0);
                    pen.block(6.75, 6.0, 9.25, 10.0);
                    pen.block(12.0, 6.0, 14.5, 10.0);
                }
                DistributeTo::Spacing => {
                    // Three blocks with the set gap measured between two.
                    pen.block(1.0, 6.0, 4.0, 12.0);
                    pen.block(6.5, 6.0, 9.5, 12.0);
                    pen.block(12.0, 6.0, 15.0, 12.0);
                    pen.line(4.0, 3.5, 6.5, 3.5, 0.9);
                    pen.line(4.0, 2.0, 4.0, 5.0, 0.9);
                    pen.line(6.5, 2.0, 6.5, 5.0, 0.9);
                }
                DistributeTo::PageEven => {
                    // The page with equal room at its edges.
                    pen.frame(1.5, 1.5, 14.5, 14.5, 1.2);
                    pen.block(3.5, 6.0, 5.5, 10.0);
                    pen.block(7.0, 6.0, 9.0, 10.0);
                    pen.block(10.5, 6.0, 12.5, 10.0);
                }
                DistributeTo::Frame => {
                    // A filled frame object with the blocks inside it.
                    pen.frame(1.0, 3.0, 15.0, 13.0, 1.0);
                    pen.block(3.5, 6.0, 5.5, 10.0);
                    pen.block(7.0, 6.0, 9.0, 10.0);
                    pen.block(10.5, 6.0, 12.5, 10.0);
                }
            }
        }
        Icon::RowsColumns => {
            // Four blocks in two rows and two columns, the gaps between
            // them marked across and down.
            let pen = pen(false);
            pen.block(1.0, 1.0, 6.0, 6.0);
            pen.block(10.0, 1.0, 15.0, 6.0);
            pen.block(1.0, 10.0, 6.0, 15.0);
            pen.block(10.0, 10.0, 15.0, 15.0);
            pen.line(6.0, 8.0, 10.0, 8.0, 0.9);
            pen.line(8.0, 6.0, 8.0, 10.0, 0.9);
        }
        Icon::Butt(side) => butt_picture(p, r, side, color),
        Icon::Outline => {
            let pen = pen(false);
            pen.dotted(1.0, 1.0, 15.0, 15.0);
            pen.block(4.0, 4.0, 12.0, 12.0);
            pen.frame(4.0, 4.0, 12.0, 12.0, 2.2);
        }
    }
}

/// Butt Shapes pictures (#5512): the key object's frame in the middle and
/// an arrow from it towards `side`, a block set against that side.
fn butt_picture(p: &Painter, r: Rect, side: ButtSide, color: Color32) {
    // Drawn for Right on a 16 x 16 grid, then turned to `side`.
    let turn = |x: f32, y: f32| -> Pos2 {
        let (dx, dy) = (x - 8.0, y - 8.0);
        let (x, y) = match side {
            ButtSide::Right => (dx, dy),
            ButtSide::Left => (-dx, dy),
            ButtSide::Above => (dy, -dx),
            ButtSide::Below => (dy, dx),
        };
        r.min + Vec2::new(x + 8.0, y + 8.0) * (r.width() / 16.0)
    };
    let enabled = color == Tokens::icon();
    let (fill, edge) = if enabled {
        (BOX, BOX_EDGE)
    } else {
        (Tokens::icon_off(), Tokens::icon_off())
    };
    let quad = |pts: [(f32, f32); 4]| pts.map(|(x, y)| turn(x, y)).to_vec();
    // The key object.
    p.add(egui::Shape::closed_line(
        quad([(1.0, 2.0), (8.0, 2.0), (8.0, 14.0), (1.0, 14.0)]),
        Stroke::new(1.0, color),
    ));
    // The block against its side, top edges level.
    p.add(egui::Shape::convex_polygon(
        quad([(8.0, 2.0), (14.0, 2.0), (14.0, 9.0), (8.0, 9.0)]),
        fill,
        Stroke::new(0.8, edge),
    ));
    // The arrow inside the key object pointing at the side.
    p.line_segment([turn(2.5, 11.0), turn(6.5, 11.0)], Stroke::new(1.2, color));
    p.add(egui::Shape::convex_polygon(
        vec![turn(7.5, 11.0), turn(5.5, 9.5), turn(5.5, 12.5)],
        color,
        Stroke::NONE,
    ));
}

/// Butt Shapes (#5512, an option): four arrows that set the other selected
/// objects against a side of the key (last-selected) object.
fn butt_row(app: &mut App, ui: &mut Ui) {
    ui.add_space(4.0);
    ui.separator();
    ui.label(egui::RichText::new(tr("docker.butt_shapes")).font(crate::theme::bold(13.0)));
    ui.add_space(2.0);
    let can = app.selection.len() >= 2;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for (side, key) in [
            (ButtSide::Left, "docker.butt_left"),
            (ButtSide::Above, "docker.butt_above"),
            (ButtSide::Below, "docker.butt_below"),
            (ButtSide::Right, "docker.butt_right"),
        ] {
            if button(ui, Icon::Butt(side), &tr(key), can, false).clicked() {
                app.butt_shapes(side);
            }
        }
    });
    if !can {
        dim(ui, tr("docker.butt_hint"));
    }
}

/// A 28 x 26 picture button, shaded while `pressed`.
fn button(ui: &mut Ui, icon: Icon, tip: &str, enabled: bool, pressed: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(28.0, 26.0),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let fill = if pressed {
        Some(Tokens::tool_active())
    } else if enabled && resp.hovered() {
        Some(Tokens::tool_hover())
    } else {
        None
    };
    if let Some(c) = fill {
        ui.painter().rect_filled(rect, 2.0, c);
    }
    paint(
        ui.painter(),
        Rect::from_center_size(rect.center(), Vec2::splat(18.0)),
        icon,
        if enabled {
            Tokens::icon()
        } else {
            Tokens::icon_off()
        },
    );
    resp.rich_tip(tip)
}

/// A small gap between groups of buttons.
fn gap(ui: &mut Ui) {
    ui.add_space(8.0);
}

fn dim(ui: &mut Ui, text: String) {
    ui.label(
        egui::RichText::new(text)
            .color(Tokens::text_dim())
            .size(11.0),
    );
}

/// The key naming what Align aligns to.
fn align_to_key(to: AlignTo) -> &'static str {
    match to {
        AlignTo::ActiveObject => "docker.align_active",
        AlignTo::PageEdge => "docker.align_page_edge",
        AlignTo::PageCenter => "docker.align_page_center",
        AlignTo::Grid => "docker.align_grid",
    }
}

/// The set spacing's slider covers 0 to this many millimetres; the box
/// takes any value.
const GAP_SLIDER_MM: f64 = 100.0;

/// A change of the set spacing with its slider or the wheel, made live:
/// the selection is spread again at each new value, as a preview on the
/// drawing (`Engine::begin_preview`), so the whole change is one undo
/// step once kept, and putting it back leaves the drawing and the
/// history as they were.
#[derive(Debug, Clone, PartialEq)]
pub struct GapLive {
    /// The Distribute button the selection was spread with.
    how: Distribute,
    /// The spacing before the change, mm.
    before: f64,
    /// The selection being spread.
    selection: Vec<tracedraw_core::ShapeId>,
    /// The spacing row was drawn this frame.
    seen: bool,
}

/// A Distribute button clicked: the selection spreads as Distribute To
/// says; with a set spacing the button is kept, so changing the spacing
/// next spreads the same objects again, live.
pub(crate) fn distribute_clicked(app: &mut App, how: Distribute) {
    keep_gap(app);
    let to = app.distribute_to;
    app.distribute_with(how, to);
    app.distribute_last = (to == DistributeTo::Spacing).then(|| (how, app.selection.clone()));
}

/// The spacing changed from `before` to `app.distribute_gap` (mm) while
/// it is being adjusted: spread the selection again at the new spacing,
/// in place of the preview shown so far. Nothing happens to the drawing
/// when no Distribute button spread this selection with a set spacing.
fn gap_changed(app: &mut App, before: f64) {
    let Some((how, selection)) = app.distribute_last.clone() else {
        return;
    };
    if selection != app.selection || !app.can_distribute(DistributeTo::Spacing) {
        return;
    }
    if app.gap_live.is_some() {
        app.engine.withdraw_preview();
    } else {
        app.gap_live = Some(GapLive {
            how,
            before,
            selection,
            seen: true,
        });
    }
    app.engine.begin_preview();
    app.distribute_with(how, DistributeTo::Spacing);
}

/// Keep the spacing being adjusted and what it did: one undo step.
pub(crate) fn keep_gap(app: &mut App) {
    if app.gap_live.take().is_some() {
        app.engine.keep_preview();
    }
}

/// Put back the spacing and the drawing as they were before the
/// adjustment began (Esc, or the docker or the selection gone).
pub(crate) fn cancel_gap(app: &mut App) {
    if let Some(live) = app.gap_live.take() {
        app.engine.withdraw_preview();
        app.distribute_gap = live.before;
    }
}

/// Once a frame, after the dockers: an adjustment whose spacing row was
/// not drawn (the docker closed or showing something else) or whose
/// selection changed is put back.
pub fn settle_gap(app: &mut App) {
    let Some(live) = app.gap_live.as_mut() else {
        return;
    };
    let seen = std::mem::take(&mut live.seen);
    if !seen || live.selection != app.selection {
        cancel_gap(app);
    }
}

/// Distribute To > Set spacing: the spacing's box (typed, its arrows or
/// the wheel over it) and a slider under it. With the selection spread
/// by a Distribute button, a change spreads it again at once; the change
/// is kept as one undo step when the slider is let go, the box is left
/// (Enter or a click elsewhere) or the pointer leaves the row after the
/// wheel, and Esc puts everything back.
fn spacing_row(app: &mut App, ui: &mut Ui) {
    let units = app.units;
    let unit_mm = units.world_mm();
    let unit_mm = if unit_mm.is_finite() && unit_mm > 0.0 {
        unit_mm
    } else {
        1.0
    };
    let before = app.distribute_gap;
    let row = ui.scope(|ui| {
        let field = ui
            .horizontal(|ui| {
                ui.label(tr("docker.distribute_gap"));
                let mut v = app.distribute_gap / unit_mm;
                let resp = ui
                    .add(
                        crate::ui::field::NumField::new(&mut v)
                            .speed(0.1)
                            .max_decimals(4)
                            .suffix(format!(" {}", units.short())),
                    )
                    .rich_tip(crate::ui::tips::pair(
                        "docker.distribute_gap",
                        "docker.distribute_gap_tip",
                    ));
                if resp.changed() && v.is_finite() {
                    app.distribute_gap = v * unit_mm;
                }
                resp
            })
            .inner;
        let mut v = app.distribute_gap / unit_mm;
        let slider = ui
            .add(
                crate::ui::slider::Slider::new(&mut v, 0.0..=GAP_SLIDER_MM / unit_mm)
                    .show_value(false)
                    .max_decimals(4),
            )
            .rich_tip(crate::ui::tips::pair(
                "docker.distribute_gap",
                "docker.distribute_gap_slider_tip",
            ));
        if slider.changed() && v.is_finite() {
            app.distribute_gap = v * unit_mm;
        }
        (field, slider)
    });
    let (field, slider) = row.inner;
    #[cfg(test)]
    ui.ctx().data_mut(|d| {
        d.insert_temp(egui::Id::new("gap_field_rect"), field.rect);
        d.insert_temp(egui::Id::new("gap_slider_rect"), slider.rect);
    });
    if app.distribute_gap != before {
        gap_changed(app, before);
    }
    let Some(live) = app.gap_live.as_mut() else {
        return;
    };
    live.seen = true;
    if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        cancel_gap(app);
        return;
    }
    let over = ui.rect_contains_pointer(row.response.rect);
    let busy = slider.dragged() || field.has_focus() || field.dragged();
    if slider.drag_stopped() || field.lost_focus() || (!over && !busy) {
        keep_gap(app);
    }
}

/// Space by rows and columns (#5180): the button, then the gap between
/// columns and the gap between rows (in the ruler unit through the
/// drawing scale, kept as mm). The button needs two or more objects.
fn rows_columns_row(app: &mut App, ui: &mut Ui) {
    let units = app.units;
    let unit_mm = units.world_mm();
    let unit_mm = if unit_mm.is_finite() && unit_mm > 0.0 {
        unit_mm
    } else {
        1.0
    };
    let can = app.selection.len() >= 2;
    ui.label(tr("docker.rows_columns"));
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        if button(
            ui,
            Icon::RowsColumns,
            &crate::ui::tips::pair("docker.rows_columns_button", "docker.rows_columns_tip"),
            can,
            false,
        )
        .clicked()
        {
            keep_gap(app);
            let [gx, gy] = app.rows_columns_gap;
            app.space_rows_and_columns(gx, gy);
        }
        for (i, (label, tip)) in [
            ("docker.rows_columns_gap_x", "docker.rows_columns_gap_x_tip"),
            ("docker.rows_columns_gap_y", "docker.rows_columns_gap_y_tip"),
        ]
        .into_iter()
        .enumerate()
        {
            ui.label(tr(label));
            let mut v = app.rows_columns_gap[i] / unit_mm;
            let resp = ui
                .add(
                    crate::ui::field::NumField::new(&mut v)
                        .speed(0.1)
                        .max_decimals(4)
                        .suffix(format!(" {}", units.short())),
                )
                .rich_tip(crate::ui::tips::pair(label, tip));
            if resp.changed() && v.is_finite() {
                app.rows_columns_gap[i] = v * unit_mm;
                // Live preview: the objects follow the gap typed (#5437).
                if app.settings.rows_columns_live && can {
                    app.preview_rows_and_columns();
                }
            }
        }
    });
    // Live preview with Apply, OK and Cancel (#5437): Apply shows the
    // spacing and keeps the controls, OK keeps it as one Undo step,
    // Cancel puts the objects back, Apply included.
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut app.settings.rows_columns_live, tr("docker.rows_columns_live"))
            .rich_tip(crate::ui::tips::pair("docker.rows_columns_live", "docker.rows_columns_live_tip"));
        if app.settings.rows_columns_live {
            if ui
                .add_enabled(can, crate::ui::btn_icons::Ib::new("docker.apply"))
                .rich_tip(crate::ui::tips::pair("docker.apply", "docker.rows_columns_apply_tip"))
                .clicked()
            {
                app.preview_rows_and_columns();
            }
            let previewing = app.rows_columns_preview.is_some();
            if ui
                .add_enabled(can || previewing, crate::ui::btn_icons::Ib::new("docker.rows_columns_ok"))
                .rich_tip(crate::ui::tips::pair("docker.rows_columns_ok", "docker.rows_columns_ok_tip"))
                .clicked()
            {
                app.keep_rows_and_columns();
            }
            if ui
                .add_enabled(previewing, crate::ui::btn_icons::Ib::new("docker.rows_columns_cancel"))
                .rich_tip(crate::ui::tips::pair("docker.rows_columns_cancel", "docker.rows_columns_cancel_tip"))
                .clicked()
            {
                app.cancel_rows_and_columns();
            }
        }
    });
}

/// Draw the docker.
pub fn align_distribute(app: &mut App, ui: &mut Ui) {
    let has = !app.selection.is_empty();
    ui.label(egui::RichText::new(tr("docker.align")).font(crate::theme::bold(13.0)));
    ui.add_space(2.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for (i, (key, a)) in [
            ("menu.object.align_left", Align::Left),
            ("menu.object.align_centers_v", Align::CenterV),
            ("menu.object.align_right", Align::Right),
            ("menu.object.align_top", Align::Top),
            ("menu.object.align_centers_h", Align::CenterH),
            ("menu.object.align_bottom", Align::Bottom),
        ]
        .into_iter()
        .enumerate()
        {
            if i == 3 {
                gap(ui);
            }
            if button(ui, Icon::Align(a), &tr(key), has, false).clicked() {
                let to = app.align_to;
                app.align_with(a, to);
            }
        }
    });
    ui.add_space(4.0);
    ui.label(tr("docker.align_to"));
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for to in [
            AlignTo::ActiveObject,
            AlignTo::PageEdge,
            AlignTo::PageCenter,
            AlignTo::Grid,
        ] {
            if button(
                ui,
                Icon::To(to),
                &tr(align_to_key(to)),
                true,
                app.align_to == to,
            )
            .clicked()
            {
                app.align_to = to;
            }
        }
        gap(ui);
        if button(
            ui,
            Icon::Outline,
            &tr("docker.align_use_outline"),
            true,
            app.align_use_outline,
        )
        .clicked()
        {
            app.align_use_outline = !app.align_use_outline;
        }
    });
    dim(ui, tr(align_to_key(app.align_to)));
    ui.add_space(4.0);
    ui.separator();
    ui.label(egui::RichText::new(tr("docker.distribute")).font(crate::theme::bold(13.0)));
    ui.add_space(2.0);
    let can = app.can_distribute(app.distribute_to);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for (i, (key, d)) in [
            ("menu.object.distribute_left", Distribute::Left),
            ("menu.object.distribute_centers_h", Distribute::CentersH),
            ("menu.object.distribute_spacing_h", Distribute::SpacingH),
            ("menu.object.distribute_right", Distribute::Right),
            ("menu.object.distribute_top", Distribute::Top),
            ("menu.object.distribute_centers_v", Distribute::CentersV),
            ("menu.object.distribute_spacing_v", Distribute::SpacingV),
            ("menu.object.distribute_bottom", Distribute::Bottom),
        ]
        .into_iter()
        .enumerate()
        {
            if i == 4 {
                gap(ui);
            }
            if button(ui, Icon::Distribute(d), &tr(key), can, false).clicked() {
                distribute_clicked(app, d);
            }
        }
    });
    ui.add_space(4.0);
    ui.label(tr("docker.distribute_to"));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for (to, key) in [
            (DistributeTo::Selection, "docker.distribute_selection"),
            (DistributeTo::Page, "docker.distribute_page"),
            (DistributeTo::Spacing, "docker.distribute_spacing"),
            (DistributeTo::PageEven, "docker.distribute_page_even"),
            (DistributeTo::Frame, "docker.distribute_frame"),
        ] {
            if button(
                ui,
                Icon::Extent(to),
                &tr(key),
                true,
                app.distribute_to == to,
            )
            .clicked()
            {
                app.distribute_to = to;
            }
        }
    });
    dim(
        ui,
        tr(match app.distribute_to {
            DistributeTo::Selection => "docker.distribute_selection",
            DistributeTo::Page => "docker.distribute_page",
            DistributeTo::Spacing => "docker.distribute_spacing",
            DistributeTo::PageEven => "docker.distribute_page_even",
            DistributeTo::Frame => "docker.distribute_frame",
        }),
    );
    // The set spacing, in the ruler unit through the drawing scale.
    if app.distribute_to == DistributeTo::Spacing {
        spacing_row(app, ui);
    }
    if !can {
        ui.add_space(2.0);
        dim(
            ui,
            tr(match app.distribute_to {
                DistributeTo::Selection => "docker.distribute_hint",
                DistributeTo::Page => "docker.distribute_page_hint",
                DistributeTo::Spacing => "docker.distribute_spacing_hint",
                DistributeTo::PageEven => "docker.distribute_page_even_hint",
                DistributeTo::Frame => "docker.distribute_frame_hint",
            }),
        );
    }
    ui.add_space(4.0);
    rows_columns_row(app, ui);
    if app.settings.butt_shapes {
        butt_row(app, ui);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::{geometry::Rect as PageRect, ShapeId, ShapeKind};

    fn rect(app: &mut App, x0: f64, y0: f64, x1: f64, y1: f64) -> ShapeId {
        app.new_shape(ShapeKind::Rect {
            rect: tracedraw_core::Rect::new(x0, y0, x1, y1),
            radius: 0.0,
            corners: None,
        })
        .expect("shape")
    }

    fn bounds(app: &App, id: ShapeId) -> PageRect {
        app.doc().shape_on_page(id).expect("shape").bounds()
    }

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn butt_shapes_set_the_others_against_a_side_of_the_last_selected() {
        let mut app = App::headless();
        let a = rect(&mut app, 100.0, 10.0, 120.0, 30.0);
        let b = rect(&mut app, 130.0, 15.0, 140.0, 25.0);
        let key = rect(&mut app, 10.0, 50.0, 50.0, 90.0);
        app.select(vec![a, b, key]);
        // To the right: the block's left edge on the key's right edge,
        // the tops level; the two keep their places among themselves.
        app.butt_shapes(ButtSide::Right);
        assert!(near(bounds(&app, a).x0, 50.0) && near(bounds(&app, a).y1, 90.0));
        assert!(near(bounds(&app, b).x0, 80.0) && near(bounds(&app, b).y1, 85.0));
        assert!(near(bounds(&app, key).x0, 10.0), "the key object stays");
        // One undo step.
        app.undo();
        assert!(near(bounds(&app, a).x0, 100.0) && near(bounds(&app, b).x0, 130.0));
        // To the left, above and below.
        app.butt_shapes(ButtSide::Left);
        assert!(near(bounds(&app, b).x1, 10.0) && near(bounds(&app, a).y1, 90.0));
        app.butt_shapes(ButtSide::Above);
        assert!(near(bounds(&app, a).y0, 90.0) && near(bounds(&app, a).x0, 10.0));
        app.butt_shapes(ButtSide::Below);
        assert!(near(bounds(&app, a).y1, 50.0));
        assert!(near(bounds(&app, a).x0, 10.0));
        // One object: nothing moves.
        app.select(vec![a]);
        let before = bounds(&app, a);
        app.butt_shapes(ButtSide::Right);
        assert!(near(bounds(&app, a).x0, before.x0));
    }

    #[test]
    fn align_follows_the_target_the_docker_shows() {
        let mut app = App::headless();
        let a = rect(&mut app, 10.0, 10.0, 20.0, 20.0);
        let b = rect(&mut app, 50.0, 40.0, 70.0, 60.0);
        app.select(vec![a, b]);
        // The active object is the last selected.
        app.align_with(Align::Left, AlignTo::ActiveObject);
        assert!(near(bounds(&app, a).x0, 50.0));
        // The page's edges.
        app.align_with(Align::Right, AlignTo::PageEdge);
        let page = app.page_rect();
        assert!(near(bounds(&app, a).x1, page.x1) && near(bounds(&app, b).x1, page.x1));
        // The page's centre: the top edges go to its middle.
        app.align_with(Align::Top, AlignTo::PageCenter);
        let c = page.center();
        assert!(near(bounds(&app, a).y1, c.y) && near(bounds(&app, b).y1, c.y));
        // The grid: each left edge to its nearest grid line.
        app.align_with(Align::Left, AlignTo::Grid);
        let g = app.doc().metadata.grid;
        let o = app.doc().metadata.rulers.origin_x;
        for id in [a, b] {
            let k = (bounds(&app, id).x0 - o) / g.spacing_x;
            assert!(near(k, k.round()), "{k}");
        }
        // Centres on a vertical line share x.
        app.align_with(Align::CenterV, AlignTo::ActiveObject);
        assert!(near(bounds(&app, a).center().x, bounds(&app, b).center().x));
    }

    #[test]
    fn use_outline_aligns_the_outer_edges_of_the_outlines() {
        let mut app = App::headless();
        let a = rect(&mut app, 10.0, 10.0, 20.0, 20.0);
        let b = rect(&mut app, 50.0, 40.0, 70.0, 60.0);
        let thick = tracedraw_core::style::Stroke::new(tracedraw_core::Color::BLACK, 4.0);
        app.run(tracedraw_core::Command::SetStroke {
            shapes: vec![a],
            stroke: Some(thick),
        });
        app.run(tracedraw_core::Command::SetStroke {
            shapes: vec![b],
            stroke: None,
        });
        app.select(vec![a, b]);
        app.align_use_outline = true;
        app.align_with(Align::Left, AlignTo::ActiveObject);
        // The outline's outer edge (2 mm out) meets b's left edge.
        assert!(near(bounds(&app, a).x0 - 2.0, 50.0));
    }

    #[test]
    fn distribute_spreads_edges_centres_and_gaps() {
        let mut app = App::headless();
        let a = rect(&mut app, 0.0, 0.0, 10.0, 10.0);
        let b = rect(&mut app, 13.0, 0.0, 33.0, 10.0);
        let c = rect(&mut app, 90.0, 0.0, 100.0, 10.0);
        app.select(vec![a, b, c]);
        // Left edges between 0 and 90: b's goes to 45.
        app.distribute_with(Distribute::Left, DistributeTo::Selection);
        assert!(near(bounds(&app, b).x0, 45.0));
        // Right edges between 10 and 100: b's goes to 55.
        app.distribute_with(Distribute::Right, DistributeTo::Selection);
        assert!(near(bounds(&app, b).x1, 55.0));
        // Equal gaps: 100 - 40 of boxes = 60, two gaps of 30.
        app.distribute_with(Distribute::SpacingH, DistributeTo::Selection);
        assert!(near(bounds(&app, b).x0, 40.0));
        // Across the page: the first touches its left edge, the last its
        // right edge.
        app.distribute_with(Distribute::SpacingH, DistributeTo::Page);
        let page = app.page_rect();
        assert!(near(bounds(&app, a).x0, page.x0));
        assert!(near(bounds(&app, c).x1, page.x1));
        // Along y the tops of two objects go to the page's top and to
        // the height of the lower one above its bottom.
        app.select(vec![a, c]);
        assert!(app.can_distribute(DistributeTo::Page));
        assert!(!app.can_distribute(DistributeTo::Selection));
        app.distribute_with(Distribute::Top, DistributeTo::Page);
        let tops = [bounds(&app, a).y1, bounds(&app, c).y1];
        assert!(tops.iter().any(|t| near(*t, page.y1)));
        assert!(tops.iter().any(|t| near(*t, page.y0 + 10.0)));
    }

    /// Even margins (#3768): across the page, and inside the largest
    /// selected object, the gaps at the edges equal the gaps between the
    /// objects; the frame object stays put.
    #[test]
    fn distribute_with_even_margins_on_the_page_and_in_a_frame() {
        let mut app = App::headless();
        let page = app.page_rect();
        let a = rect(&mut app, 0.0, 0.0, 10.0, 10.0);
        let b = rect(&mut app, 30.0, 0.0, 50.0, 10.0);
        app.select(vec![a]);
        assert!(app.can_distribute(DistributeTo::PageEven));
        app.select(vec![a, b]);
        app.distribute_with(Distribute::SpacingH, DistributeTo::PageEven);
        let gap = (page.width() - 30.0) / 3.0;
        assert!(near(bounds(&app, a).x0, page.x0 + gap));
        assert!(near(bounds(&app, b).x0, page.x0 + 2.0 * gap + 10.0));
        assert!(near(page.x1 - bounds(&app, b).x1, gap));
        let frame = rect(&mut app, 100.0, 0.0, 170.0, 40.0);
        app.select(vec![a, b, frame]);
        assert!(app.can_distribute(DistributeTo::Frame));
        app.distribute_with(Distribute::Left, DistributeTo::Frame);
        // 70 wide, 30 of objects: three gaps of 40 / 3.
        let g = 40.0 / 3.0;
        assert!(near(bounds(&app, frame).x0, 100.0), "the frame stays");
        assert!(near(bounds(&app, a).x0, 100.0 + g));
        assert!(near(bounds(&app, b).x0, 100.0 + 2.0 * g + 10.0));
        // Along y, inside the frame too.
        app.distribute_with(Distribute::SpacingV, DistributeTo::Frame);
        let ys = [bounds(&app, a).y0, bounds(&app, b).y0];
        let g = 20.0 / 3.0;
        assert!(ys.iter().any(|y| near(*y, g)), "{ys:?}");
        assert!(ys.iter().any(|y| near(*y, 2.0 * g + 10.0)), "{ys:?}");
    }

    /// Fill With Copies (#3834): the smaller object fills the inside of
    /// the larger in a grid of whole copies, counted; it takes the first
    /// place itself.
    #[test]
    fn fill_with_copies_fills_the_larger_object_and_counts_the_copies() {
        let mut app = App::headless();
        let frame = rect(&mut app, 0.0, 0.0, 100.0, 50.0);
        let item = rect(&mut app, 200.0, 0.0, 210.0, 10.0);
        app.select(vec![frame, item]);
        assert_eq!(app.fill_with_copies(2.0, 2.0), 32);
        assert_eq!(app.selection.len(), 32);
        assert!(app.selection.contains(&item) && !app.selection.contains(&frame));
        let b = bounds(&app, item);
        assert!(b.x0 > 0.0 && b.x1 < 100.0 && b.y1 < 50.0 && b.y0 > 0.0, "{b:?}");
        assert!(app.status.contains("32"), "{}", app.status);
        // With no gap, four fit in a box twice as wide and high.
        let big = rect(&mut app, 400.0, 0.0, 420.0, 20.0);
        app.select(vec![big, item]);
        assert_eq!(app.fill_with_copies(0.0, 0.0), 4);
    }

    /// Fill With Copies for rhinestones and punched holes (#4962): round
    /// copies fit by their own outline, honeycomb rows pack more of them,
    /// a margin keeps them off the edge and none sits over a hole.
    #[test]
    fn fill_with_copies_packs_round_copies_with_a_margin() {
        use crate::ops::CopiesLayout;
        let mut app = App::headless();
        let circle = |app: &mut App, x0: f64, y0: f64, d: f64| {
            app.new_shape(ShapeKind::Ellipse {
                rect: tracedraw_core::Rect::new(x0, y0, x0 + d, y0 + d),
                arc: None,
            })
            .expect("circle")
        };
        let disc = circle(&mut app, 0.0, 0.0, 100.0);
        let dot = circle(&mut app, 200.0, 0.0, 4.0);
        app.select(vec![disc, dot]);
        let count = |app: &App, l: CopiesLayout| {
            app.fill_with_copies_layout_plan(&l).expect("plan").2.len()
        };
        let grid = CopiesLayout {
            gap_x: 1.0,
            gap_y: 1.0,
            ..Default::default()
        };
        let comb = CopiesLayout { stagger: true, ..grid };
        let (n_grid, n_comb) = (count(&app, grid), count(&app, comb));
        // About the disc's area over a 5 mm square (314), more as a comb.
        assert!(n_grid > 280 && n_grid < 330, "{n_grid}");
        assert!(n_comb as f64 > n_grid as f64 * 1.08, "{n_grid} {n_comb}");
        // Every honeycomb copy is inside the disc and at least the gap
        // from each other copy.
        let (_, b, places) = app.fill_with_copies_layout_plan(&comb).expect("plan");
        let centres: Vec<_> = places.iter().map(|d| (b + *d).center()).collect();
        for (i, c) in centres.iter().enumerate() {
            assert!((*c - tracedraw_core::geometry::Point::new(50.0, 50.0)).hypot() <= 48.1);
            for o in &centres[i + 1..] {
                assert!((*c - *o).hypot() >= 5.0 - 1e-6, "{c:?} {o:?}");
            }
        }
        // A margin of 10 mm leaves the copies in a 80 mm disc.
        let kept = CopiesLayout { margin: 10.0, ..comb };
        let (_, b, places) = app.fill_with_copies_layout_plan(&kept).expect("plan");
        assert!(places.len() < n_comb * 7 / 10, "{}", places.len());
        for d in &places {
            let c = (b + *d).center();
            assert!((c - tracedraw_core::geometry::Point::new(50.0, 50.0)).hypot() <= 38.1);
        }
        assert_eq!(app.fill_with_copies_layout(&kept), places.len());
        assert!(app.status.contains(&places.len().to_string()), "{}", app.status);
    }

    /// A set spacing: the first object stays, the others follow it the
    /// spacing apart, as gaps or between left edges (#2005).
    #[test]
    fn distribute_with_a_set_spacing() {
        let mut app = App::headless();
        let a = rect(&mut app, 0.0, 0.0, 10.0, 10.0);
        let b = rect(&mut app, 30.0, 0.0, 50.0, 10.0);
        let c = rect(&mut app, 90.0, 0.0, 100.0, 10.0);
        app.select(vec![a, c]);
        assert!(app.can_distribute(DistributeTo::Spacing));
        app.select(vec![a, b, c]);
        app.distribute_gap = 0.5;
        app.distribute_with(Distribute::SpacingH, DistributeTo::Spacing);
        assert!(near(bounds(&app, a).x0, 0.0));
        assert!(near(bounds(&app, b).x0, 10.5));
        assert!(near(bounds(&app, c).x0, 31.0));
        app.distribute_gap = 15.0;
        app.distribute_with(Distribute::Left, DistributeTo::Spacing);
        assert!(near(bounds(&app, b).x0, 15.0));
        assert!(near(bounds(&app, c).x0, 30.0));
    }

    /// #5033: Alt+click marks a key object among the selected ones; it
    /// stays put when they are spread a set distance apart (the others
    /// line up either side of it) and when they are aligned to the
    /// active object.
    #[test]
    fn a_key_object_stays_put() {
        let mut app = App::headless();
        let a = rect(&mut app, 0.0, 0.0, 10.0, 10.0);
        let b = rect(&mut app, 30.0, 0.0, 50.0, 10.0);
        let c = rect(&mut app, 90.0, 0.0, 100.0, 10.0);
        app.select(vec![a, b, c]);
        assert!(app.toggle_key_object(b));
        assert_eq!(app.key_object_in_selection(), Some(b));
        app.distribute_gap = 5.0;
        app.distribute_with(Distribute::SpacingH, DistributeTo::Spacing);
        assert!(near(bounds(&app, b).x0, 30.0), "the key stays");
        assert!(near(bounds(&app, a).x1, 25.0));
        assert!(near(bounds(&app, c).x0, 55.0));
        // Aligned to the active object: the key, not the last selected.
        app.align_with(Align::Top, crate::ops2::AlignTo::ActiveObject);
        assert!(near(bounds(&app, c).y1, bounds(&app, b).y1));
        // A second Alt+click clears it; a selection without it has none.
        assert!(app.toggle_key_object(b));
        assert_eq!(app.key_object_in_selection(), None);
        assert!(app.toggle_key_object(a));
        app.select(vec![b, c]);
        assert_eq!(app.key_object_in_selection(), None);
        assert!(!app.toggle_key_object(a), "not selected");
    }

    /// Live test: the set spacing had no live adjustment. The wheel over
    /// its box and the slider under it spread the selection again at
    /// each new value, as a preview: the whole adjustment is one undo
    /// step once kept (the slider let go, the pointer off the row after
    /// the wheel), and Esc, or the docker gone, puts back the spacing
    /// and the drawing with nothing added to the history.
    #[test]
    fn the_set_spacing_spreads_the_selection_live_in_one_undo_step() {
        use egui::{Event, Modifiers, PointerButton};
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        let unit = app.units.world_mm();
        let a = rect(&mut app, 0.0, 0.0, 10.0, 10.0);
        let b = rect(&mut app, 30.0, 0.0, 50.0, 10.0);
        let c = rect(&mut app, 90.0, 0.0, 100.0, 10.0);
        app.select(vec![a, b, c]);
        app.distribute_to = DistributeTo::Spacing;
        app.distribute_gap = 5.0 * unit;
        distribute_clicked(&mut app, Distribute::SpacingH);
        let gap_now = |app: &App| bounds(app, b).x0 - bounds(app, a).x1;
        assert!(near(gap_now(&app), 5.0 * unit));
        let frame = |app: &mut App, events: Vec<Event>, docker: bool| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(320.0, 700.0),
                )),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                if docker {
                    align_distribute(app, ui);
                }
                settle_gap(app);
            });
            out.textures_delta.clear();
        };
        let rect_of = |name: &str| {
            ctx.data(|d| d.get_temp::<Rect>(egui::Id::new(name)))
                .expect("drawn")
        };
        // The pointer comes over the box, then the wheel turns a notch.
        let notch = |app: &mut App, at: Pos2| {
            frame(app, vec![Event::PointerMoved(at)], true);
            let turn = Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: Vec2::new(0.0, 1.0),
                phase: egui::TouchPhase::Move,
                modifiers: Modifiers::NONE,
            };
            frame(app, vec![turn], true);
        };
        let away = Pos2::new(300.0, 690.0);
        let steps = |app: &App| app.engine.history_labels().0.len();
        frame(&mut app, Vec::new(), true);
        let field = rect_of("gap_field_rect");
        // A notch steps the box by a whole unit (its arrows step a
        // tenth; Ctrl+wheel the tenth, #2705).
        let step = unit;
        let before = steps(&app);
        // Two notches over the box: the selection follows each at once.
        notch(&mut app, field.center());
        assert!(near(app.distribute_gap, 5.0 * unit + step));
        assert!(near(gap_now(&app), 5.0 * unit + step), "live");
        assert!(near(
            bounds(&app, c).x0 - bounds(&app, b).x1,
            5.0 * unit + step
        ));
        notch(&mut app, field.center());
        assert!(near(gap_now(&app), 5.0 * unit + 2.0 * step));
        assert!(app.gap_live.is_some(), "still adjusting");
        // The pointer leaves the row: kept, one step for both notches.
        frame(&mut app, vec![Event::PointerMoved(away)], true);
        assert!(app.gap_live.is_none());
        assert_eq!(steps(&app), before + 1, "one undo step");
        app.undo();
        assert!(near(gap_now(&app), 5.0 * unit));
        app.redo();
        assert!(near(gap_now(&app), 5.0 * unit + 2.0 * step));
        // Esc puts back the spacing and the drawing, adding no step.
        notch(&mut app, field.center());
        assert!(near(gap_now(&app), 5.0 * unit + 3.0 * step));
        let esc = |pressed| Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        frame(&mut app, vec![esc(true), esc(false)], true);
        assert!(app.gap_live.is_none());
        assert!(near(app.distribute_gap, 5.0 * unit + 2.0 * step));
        assert!(near(gap_now(&app), 5.0 * unit + 2.0 * step));
        assert_eq!(steps(&app), before + 1);
        // The slider: dragged, the selection follows; let go, one step.
        let slider = rect_of("gap_slider_rect");
        let from = Pos2::new(slider.left() + 2.0, slider.center().y);
        let to = Pos2::new(slider.center().x, slider.center().y);
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(&mut app, vec![Event::PointerMoved(from)], true);
        frame(&mut app, vec![button(from, true)], true);
        frame(&mut app, vec![Event::PointerMoved(to)], true);
        let dragged = app.distribute_gap;
        assert!(
            !near(dragged, 5.0 * unit + 2.0 * step),
            "the slider moved the spacing"
        );
        assert!(near(gap_now(&app), dragged), "live");
        assert!(app.gap_live.is_some());
        frame(
            &mut app,
            vec![Event::PointerMoved(to + Vec2::new(4.0, 0.0))],
            true,
        );
        let moved = app.distribute_gap;
        assert!(near(gap_now(&app), moved));
        frame(
            &mut app,
            vec![button(to + Vec2::new(4.0, 0.0), false)],
            true,
        );
        assert!(app.gap_live.is_none(), "let go: kept");
        assert_eq!(steps(&app), before + 2, "one more step for the whole drag");
        app.undo();
        assert!(near(gap_now(&app), 5.0 * unit + 2.0 * step));
        app.redo();
        // The docker gone while adjusting: put back.
        frame(&mut app, vec![Event::PointerMoved(away)], true);
        notch(&mut app, field.center());
        assert!(app.gap_live.is_some());
        frame(&mut app, Vec::new(), false);
        assert!(app.gap_live.is_none());
        assert!(near(gap_now(&app), moved));
        assert_eq!(steps(&app), before + 2);
    }

    #[test]
    fn the_docker_draws_with_and_without_a_selection() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        // Butt Shapes shows too when its option is on (#5512).
        app.settings.butt_shapes = true;
        for select in [false, true] {
            if select {
                let a = rect(&mut app, 0.0, 0.0, 10.0, 10.0);
                app.select(vec![a]);
                app.distribute_to = DistributeTo::Page;
            }
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(320.0, 600.0),
                )),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| align_distribute(&mut app, ui));
            out.textures_delta.clear();
        }
    }

    /// Space by rows and columns (#5180): a print layout a little out of
    /// line, with an empty place in its second row, keeps its rows and
    /// columns, gets the set gaps edge to edge and lines up across; the
    /// top left corner stays and the whole change is one undo step.
    #[test]
    fn space_by_rows_and_columns_keeps_the_grid() {
        let mut app = App::headless();
        let a = rect(&mut app, 0.0, 80.0, 20.0, 100.0);
        let b = rect(&mut app, 27.0, 78.0, 47.0, 98.0);
        let c = rect(&mut app, 60.0, 81.0, 80.0, 101.0);
        let d = rect(&mut app, 2.0, 42.0, 22.0, 62.0);
        let f = rect(&mut app, 58.0, 40.0, 78.0, 60.0);
        app.select(vec![a, b, c, d, f]);
        let steps = |app: &App| app.engine.history_labels().0.len();
        let before = steps(&app);
        app.space_rows_and_columns(5.0, 4.0);
        assert_eq!(steps(&app), before + 1, "one undo step");
        // Columns at x 0, 25 and 50, rows from the top (101) down.
        for (id, x0, y1) in [
            (a, 0.0, 101.0),
            (b, 25.0, 101.0),
            (c, 50.0, 101.0),
            (d, 0.0, 77.0),
            (f, 50.0, 77.0),
        ] {
            let r = bounds(&app, id);
            assert!(near(r.x0, x0) && near(r.y1, y1), "{id:?} {r:?}");
        }
        // Edge to edge: 5 between columns, 4 between rows.
        assert!(near(bounds(&app, b).x0 - bounds(&app, a).x1, 5.0));
        assert!(near(bounds(&app, a).y0 - bounds(&app, d).y1, 4.0));
        // Fewer than two objects: nothing moves.
        app.select(vec![a]);
        let r = bounds(&app, a);
        app.space_rows_and_columns(50.0, 50.0);
        assert_eq!(bounds(&app, a), r);
    }

    /// Rows and columns of different sizes: each column as wide as its
    /// widest object, each row as tall as its tallest, every object at
    /// its cell's centre.
    #[test]
    fn rows_and_columns_of_different_sizes_centre_in_their_cells() {
        use tracedraw_core::Rect as R;
        let boxes = [
            R::new(0.0, 90.0, 30.0, 100.0),
            R::new(40.0, 94.0, 50.0, 100.0),
            R::new(5.0, 60.0, 25.0, 80.0),
            R::new(41.0, 70.0, 49.0, 78.0),
        ];
        let moves = crate::ops::rows_columns_plan(&boxes, 2.0, 3.0);
        let placed: Vec<R> = boxes
            .iter()
            .zip(&moves)
            .map(|(b, m)| *b + *m)
            .collect();
        // Column 0 is 30 wide, so column 1 (10 wide) is centred at 37.
        assert!(near(placed[1].center().x, 37.0), "{:?}", placed[1]);
        assert!(near(placed[2].center().x, 15.0), "{:?}", placed[2]);
        // Row 0 is 10 tall (90 to 100), row 1 is 20 tall from 87 down.
        assert!(near(placed[1].center().y, 95.0), "{:?}", placed[1]);
        assert!(near(placed[2].center().y, 77.0), "{:?}", placed[2]);
        assert!(near(placed[3].center().y, 77.0), "{:?}", placed[3]);
        // Nonsense gaps count as none; one box or none moves nothing.
        let none = crate::ops::rows_columns_plan(&boxes, f64::NAN, f64::INFINITY);
        assert_eq!(none.len(), 4);
        assert!(crate::ops::rows_columns_plan(&boxes[..1], 1.0, 1.0)
            .iter()
            .all(|m| m.hypot() == 0.0));
    }
}
