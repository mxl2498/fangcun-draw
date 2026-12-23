//! Object > Clip Frame > Photo Collage (#4903): select pictures (or any
//! objects) and the shape to fill, a heart, a letter, a rectangle; the
//! shape's inside is split into a grid of cells as the number of pictures
//! asks, each cell cut to the shape and holding one picture filling it,
//! like the pieces of a puzzle. Gap, rounded corners, a border and a
//! shadow are set; every cell is a clip frame, so its picture can be
//! edited, moved inside it or swapped later.

use crate::app::App;
use crate::i18n::tr;
use crate::ui::dialogs::{ok_cancel, window};
use crate::ui::field::NumField;
use crate::ui::tips::RichTip;
use egui::Context;
use tracedraw_core::document::{Corners, CornerKind, Shadow, Shape, ShapeKind};
use tracedraw_core::geometry::{Affine, BezPath, Rect, Shape as _};
use tracedraw_core::shaping::{self, Op};
use tracedraw_core::style::{Fill, Stroke};
use tracedraw_core::{Color, Command, ShapeId};

/// The dialog's settings, kept for the next collage. Lengths in mm.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Collage {
    /// Room between the cells.
    pub gap: f64,
    /// Rounding of the cells' corners.
    pub radius: f64,
    /// Width of each cell's border; 0 for none.
    pub border: f64,
    pub border_color: Color,
    pub shadow: bool,
    /// Pictures used again when there are more cells than pictures, so
    /// the shape is filled.
    pub repeat: bool,
}

impl Default for Collage {
    fn default() -> Self {
        Collage {
            gap: 2.0,
            radius: 0.0,
            border: 0.0,
            border_color: Color::WHITE,
            shadow: false,
            repeat: true,
        }
    }
}

/// The cells of a grid of `cols` x `rows` over `b` with `gap` between
/// them, cut to `inside`; only cells that keep at least half their area,
/// top row first.
fn grid(inside: &BezPath, b: Rect, cols: usize, rows: usize, gap: f64, radius: f64) -> Vec<BezPath> {
    let w = (b.width() - gap * (cols as f64 - 1.0)) / cols as f64;
    let h = (b.height() - gap * (rows as f64 - 1.0)) / rows as f64;
    if !(w > 0.5 && h > 0.5) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for row in 0..rows {
        for col in 0..cols {
            let x = b.x0 + col as f64 * (w + gap);
            let y1 = b.y1 - row as f64 * (h + gap);
            let r = Rect::new(x, y1 - h, x + w, y1);
            let cell = if radius > 0.0 {
                let k = radius.min(w / 2.0).min(h / 2.0);
                Shape::new(ShapeId(0), ShapeKind::rect_with_corners(r, Corners::uniform(k, CornerKind::Round)))
                    .local_path()
            } else {
                r.to_path(0.01)
            };
            let cut = shaping::overlay(&cell, inside, Op::Intersect);
            let a = cut.area().abs();
            if a >= 0.5 * w * h {
                out.push(cut);
            }
        }
    }
    out
}

impl Collage {
    /// The cells for `n` pictures in the shape `inside`: the smallest
    /// grid, with cells about as wide as tall, that gives at least `n`
    /// cells inside the shape.
    pub fn cells(&self, inside: &BezPath, n: usize) -> Vec<BezPath> {
        let b = inside.bounding_box();
        if n == 0 || !(b.width() > 1.0 && b.height() > 1.0) {
            return Vec::new();
        }
        let gap = if self.gap.is_finite() { self.gap.clamp(0.0, 100.0) } else { 0.0 };
        let radius = if self.radius.is_finite() { self.radius.max(0.0) } else { 0.0 };
        let aspect = b.width() / b.height();
        let mut last = Vec::new();
        for k in 1..=40usize {
            // k cells along the shorter side.
            let (cols, rows) = if aspect >= 1.0 {
                (((k as f64) * aspect).round().max(1.0) as usize, k)
            } else {
                (k, ((k as f64) / aspect).round().max(1.0) as usize)
            };
            let cells = grid(inside, b, cols, rows, gap, radius);
            if cells.len() >= n {
                return cells;
            }
            if !cells.is_empty() {
                last = cells;
            }
        }
        last
    }
}

impl App {
    pub fn open_collage_dialog(&mut self) {
        self.dialog = crate::ui::dialogs::Dialog::Collage(self.last_collage);
    }

    /// The shape to fill (the largest selected object by its box) and the
    /// pictures, in the order selected; None unless two or more objects
    /// are selected.
    fn collage_parts(&self) -> Option<(Shape, Vec<Shape>)> {
        let shapes = self.selected_shapes();
        if shapes.len() < 2 {
            return None;
        }
        let size = |s: &Shape| {
            let b = s.page_path().bounding_box();
            b.width() * b.height()
        };
        let (h, _) = shapes
            .iter()
            .enumerate()
            .max_by(|a, b| size(a.1).total_cmp(&size(b.1)).then(b.0.cmp(&a.0)))?;
        let holder = shapes[h].clone();
        let pictures = shapes.into_iter().enumerate().filter(|(i, _)| *i != h).map(|(_, s)| s).collect();
        Some((holder, pictures))
    }

    /// Whether Photo Collage can run.
    pub fn can_collage(&self) -> bool {
        self.collage_parts().is_some()
    }

    /// Photo Collage: the pictures go into cells inside the largest
    /// selected object, each a clip frame its picture fills, its
    /// proportions kept; the cells become one group, selected, the
    /// pictures leave the page and the shape stays behind them. One undo
    /// step. The number of cells.
    pub fn make_collage(&mut self, c: &Collage) -> usize {
        self.last_collage = *c;
        let Some((holder, pictures)) = self.collage_parts() else {
            return 0;
        };
        let Ok((layer, _)) = self.doc().locate(holder.id) else {
            return 0;
        };
        let inside = holder.page_path();
        let cells = c.cells(&inside, pictures.len());
        if cells.is_empty() {
            self.status = tr("collage.no_room");
            return 0;
        }
        let count = if c.repeat { cells.len() } else { cells.len().min(pictures.len()) };
        let mut kids = Vec::new();
        for (i, cell) in cells.into_iter().take(count).enumerate() {
            let Some(pic) = pictures.get(i % pictures.len()) else {
                continue;
            };
            let cb = cell.bounding_box();
            let pb = pic.bounds();
            if !(pb.width() > 1e-9 && pb.height() > 1e-9) {
                continue;
            }
            // Filling the cell's box, its proportions kept, centred.
            let k = (cb.width() / pb.width()).max(cb.height() / pb.height());
            let t = Affine::translate(cb.center().to_vec2())
                * Affine::scale(k)
                * Affine::translate(-pb.center().to_vec2());
            let mut content = self.doc().shape_on_page(pic.id).unwrap_or_else(|| pic.clone());
            content.transform_by(t);
            let content = crate::app::reid_pub(content, self.engine.new_shape_id(), &mut self.engine);
            let mut frame = Shape::new(
                self.engine.new_shape_id(),
                ShapeKind::Path {
                    path: cell,
                    closed: true,
                },
            );
            frame.fill = Fill::None;
            frame.stroke = (c.border > 0.0).then(|| Stroke::new(c.border_color, c.border));
            let mut clip = Shape::new(
                self.engine.new_shape_id(),
                ShapeKind::ClipFrame {
                    frame: Box::new(frame),
                    contents: vec![content],
                },
            );
            clip.fill = Fill::None;
            clip.stroke = None;
            if c.shadow {
                clip.shadow = Some(Shadow::default());
            }
            kids.push(clip);
        }
        if kids.is_empty() {
            return 0;
        }
        let n = kids.len();
        let id = self.engine.new_shape_id();
        let mut group = Shape::new(id, ShapeKind::Group { children: kids });
        group.fill = Fill::None;
        group.stroke = None;
        group.name = Some(tr("collage.object_name"));
        let cmds = vec![
            Command::AddShape { layer, shape: group },
            Command::DeleteShapes {
                shapes: pictures.iter().map(|p| p.id).collect(),
            },
        ];
        if let Err(e) = self.engine.run_batch("Photo Collage", &cmds) {
            self.status = e.to_string();
            return 0;
        }
        self.select(vec![id]);
        self.status = crate::i18n::trf("collage.made", &[("n", &n.to_string())]);
        n
    }
}

pub fn dialog(app: &mut App, ctx: &Context, st: &mut Collage, close: &mut bool) {
    let units = app.units;
    window(ctx, tr("collage.title")).show(ctx, |ui| {
        ui.set_width(300.0);
        let length = |ui: &mut egui::Ui, v: &mut f64, key: &str| {
            let mut u = units.from_mm(*v);
            if ui
                .add(
                    NumField::new(&mut u)
                        .range(0.0..=units.from_mm(100.0))
                        .speed(0.1)
                        .suffix(format!(" {}", units.short())),
                )
                .rich_tip(crate::ui::tips::keyed(key))
                .changed()
            {
                *v = units.to_mm(u);
            }
        };
        egui::Grid::new("collage").num_columns(2).show(ui, |ui| {
            ui.label(tr("collage.gap"));
            length(ui, &mut st.gap, "collage.gap");
            ui.end_row();
            ui.label(tr("collage.radius"));
            length(ui, &mut st.radius, "collage.radius");
            ui.end_row();
            ui.label(tr("collage.border"));
            ui.horizontal(|ui| {
                length(ui, &mut st.border, "collage.border");
                crate::ui::color_picker::color_button(ui, &mut st.border_color);
            });
            ui.end_row();
        });
        ui.checkbox(&mut st.shadow, tr("collage.shadow"))
            .rich_tip(crate::ui::tips::keyed("collage.shadow"));
        ui.checkbox(&mut st.repeat, tr("collage.repeat"))
            .rich_tip(crate::ui::tips::keyed("collage.repeat"));
        // How many cells OK makes.
        let n = app
            .collage_parts()
            .map(|(h, p)| st.cells(&h.page_path(), p.len()).len())
            .unwrap_or(0);
        ui.weak(crate::i18n::trf("collage.cells", &[("n", &n.to_string())]));
        ui.add_space(6.0);
        if ok_cancel(ui, close) {
            let st = *st;
            app.make_collage(&st);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::geometry::Circle;

    #[test]
    fn the_grid_gives_enough_cells_inside_the_shape() {
        let disc = Circle::new((0.0, 0.0), 50.0).to_path(0.01);
        let c = Collage::default();
        for n in [1, 4, 10, 25] {
            let cells = c.cells(&disc, n);
            assert!(cells.len() >= n && cells.len() < n * 3 + 4, "{n}: {}", cells.len());
            for cell in &cells {
                let b = cell.bounding_box();
                assert!((b.center().to_vec2()).hypot() < 50.0, "{b:?}");
                // Cut to the disc.
                assert!(b.x0 >= -50.0 - 1e-6 && b.x1 <= 50.0 + 1e-6);
            }
        }
        // A wide box gets more columns than rows.
        let wide = Rect::new(0.0, 0.0, 200.0, 50.0).to_path(0.01);
        let cells = c.cells(&wide, 8);
        assert!(cells.len() >= 8);
        let h = cells[0].bounding_box().height();
        let w = cells[0].bounding_box().width();
        assert!(w > h * 0.8 && w < h * 1.3, "{w} {h}");
        assert!(cells.iter().all(|p| (p.bounding_box().height() - h).abs() < 1e-6));
    }

    #[test]
    fn a_collage_fills_the_shape_with_clip_frames_of_the_pictures() {
        let mut app = App::headless();
        let heart = app
            .new_shape(ShapeKind::Ellipse {
                rect: Rect::new(0.0, 0.0, 120.0, 100.0),
                arc: None,
            })
            .expect("shape");
        let pics: Vec<ShapeId> = (0..3)
            .map(|i| {
                app.new_shape(ShapeKind::Rect {
                    rect: Rect::new(200.0 + 40.0 * f64::from(i), 0.0, 230.0 + 40.0 * f64::from(i), 20.0),
                    radius: 0.0,
                    corners: None,
                })
                .expect("pic")
            })
            .collect();
        let mut sel = vec![heart];
        sel.extend(&pics);
        app.select(sel);
        assert!(app.can_collage());
        let c = Collage {
            border: 1.0,
            shadow: true,
            ..Default::default()
        };
        let n = app.make_collage(&c);
        assert!(n >= 3, "{n}");
        assert!(pics.iter().all(|p| app.doc().find_shape(*p).is_none()), "the pictures were used");
        assert!(app.doc().find_shape(heart).is_some(), "the shape stays");
        let g = app.doc().find_shape(app.selection[0]).expect("group").clone();
        let ShapeKind::Group { children } = &g.kind else {
            panic!("{:?}", g.kind);
        };
        assert_eq!(children.len(), n);
        for k in children {
            let ShapeKind::ClipFrame { frame, contents } = &k.kind else {
                panic!();
            };
            assert!(k.shadow.is_some());
            assert_eq!(frame.stroke.as_ref().map(|s| s.width), Some(1.0));
            // The picture covers its cell.
            let fb = frame.bounds();
            let cb = contents[0].bounds();
            assert!(cb.x0 <= fb.x0 + 1e-6 && cb.x1 >= fb.x1 - 1e-6 && cb.y0 <= fb.y0 + 1e-6 && cb.y1 >= fb.y1 - 1e-6);
            // Inside the ellipse's box.
            assert!(fb.x0 >= -1e-6 && fb.x1 <= 120.0 + 1e-6 && fb.y0 >= -1e-6 && fb.y1 <= 100.0 + 1e-6, "{fb:?}");
        }
        app.undo();
        assert!(pics.iter().all(|p| app.doc().find_shape(*p).is_some()));
    }
}
