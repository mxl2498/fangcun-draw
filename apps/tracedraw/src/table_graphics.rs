//! Pictures and drawings in table cells (#4919): Table > Put Into Cell
//! moves a selected object into the cell of a selected table it sits on;
//! it then moves, scales and turns with the table and follows its cell
//! when rows and columns change, fitted in the cell's margins by the
//! cell's alignment. Table > Cell Graphic Fit sets how it takes the room
//! and Table > Take Graphics Out of Cells puts them back on the page.

use crate::app::App;
use crate::i18n::tr;
use tracedraw_core::document::ShapeKind;
use tracedraw_core::geometry::{Affine, Point};
use tracedraw_core::table::{CellFit, CellGraphic};
use tracedraw_core::{Command, Shape, ShapeId, Table};

impl App {
    /// The table and the other object when the selection is one table
    /// and one object that is not a table, not locked.
    fn table_and_graphic(&self) -> Option<(Shape, Shape)> {
        if self.selection.len() != 2 {
            return None;
        }
        let shapes: Vec<Shape> = self
            .selection
            .iter()
            .filter_map(|id| self.doc().shape(*id).ok().map(|(_, s)| s.clone()))
            .collect();
        let is_table = |s: &Shape| matches!(s.kind, ShapeKind::Table(_));
        match shapes.as_slice() {
            [a, b] if is_table(a) && !is_table(b) && !b.locked => Some((a.clone(), b.clone())),
            [a, b] if is_table(b) && !is_table(a) && !a.locked => Some((b.clone(), a.clone())),
            _ => None,
        }
    }

    /// Whether Table > Put Into Cell can run.
    pub fn can_put_into_cell(&self) -> bool {
        self.table_and_graphic().is_some()
    }

    /// Table > Put Into Cell: the object goes into the cell under its
    /// middle (the nearest cell when it lies off the table), fitted with
    /// its proportions kept, and leaves the page. One undo step; the table
    /// is selected.
    pub fn table_put_into_cell(&mut self) -> bool {
        let Some((table, graphic)) = self.table_and_graphic() else {
            return false;
        };
        let ShapeKind::Table(mut t) = table.kind.clone() else {
            return false;
        };
        let Some(page) = self.doc().shape_on_page(graphic.id) else {
            return false;
        };
        let centre = page.bounds().center();
        let local = table.transform.inverse() * centre;
        let Some(i) = t.cell_at(local).or_else(|| nearest_cell(&t, local)) else {
            return false;
        };
        let mut shape = page.clone();
        // Its own place does not matter in the cell; keep it near zero.
        let b = shape.bounds();
        shape.transform_by(Affine::translate((-b.x0, -b.y0)));
        t.cells[i].graphic = Some(Box::new(CellGraphic {
            shape,
            fit: CellFit::Fit,
        }));
        let cmds = vec![
            Command::SetShapeKind {
                shape: table.id,
                kind: ShapeKind::Table(t),
            },
            Command::DeleteShapes {
                shapes: vec![graphic.id],
            },
        ];
        if let Err(e) = self.engine.run_batch("Put Into Cell", &cmds) {
            self.status = e.to_string();
            return false;
        }
        self.select(vec![table.id]);
        true
    }

    /// The cells of the selected table a cell graphic command works on:
    /// the selected cells while editing the table, else every cell.
    fn graphic_cells(&self, id: ShapeId, t: &Table) -> Vec<usize> {
        let picked: Vec<(u32, u32)> = self
            .table_edit
            .as_ref()
            .filter(|e| e.shape == id)
            .map(|e| e.cells.clone())
            .unwrap_or_default();
        (0..t.cells.len())
            .filter(|i| {
                let c = &t.cells[*i];
                c.graphic.is_some() && (picked.is_empty() || picked.contains(&(c.row, c.col)))
            })
            .collect()
    }

    /// Whether the selected table has a cell graphic.
    pub fn table_has_graphics(&self) -> bool {
        self.selected_table()
            .is_some_and(|(_, t)| t.cells.iter().any(|c| c.graphic.is_some()))
    }

    /// The fit of the first graphic the cell graphic commands work on.
    pub fn table_graphic_fit(&self) -> Option<CellFit> {
        let (id, t) = self.selected_table()?;
        let i = *self.graphic_cells(id, &t).first()?;
        t.cells[i].graphic.as_ref().map(|g| g.fit)
    }

    /// Table > Cell Graphic Fit: how the graphics of the selected cells
    /// (every cell when none is) take the room. One undo step.
    pub fn table_set_graphic_fit(&mut self, fit: CellFit) {
        let Some((id, mut t)) = self.selected_table() else {
            return;
        };
        let cells = self.graphic_cells(id, &t);
        if cells.is_empty() {
            return;
        }
        for i in cells {
            if let Some(g) = t.cells[i].graphic.as_mut() {
                g.fit = fit;
            }
        }
        self.run(Command::SetShapeKind {
            shape: id,
            kind: ShapeKind::Table(t),
        });
    }

    /// Table > Take Graphics Out of Cells: the graphics of the selected
    /// cells (every cell when none is) go back on the page where the
    /// table drew them, selected, and leave their cells. One undo step.
    pub fn table_take_graphics_out(&mut self) -> Vec<ShapeId> {
        let Some((id, mut t)) = self.selected_table() else {
            return Vec::new();
        };
        let Ok((layer, _)) = self.doc().locate(id) else {
            return Vec::new();
        };
        let Some(table) = self.doc().shape_on_page(id) else {
            return Vec::new();
        };
        let cells = self.graphic_cells(id, &t);
        let mut cmds = Vec::new();
        let mut ids = Vec::new();
        for i in cells {
            let cell = t.cells[i].clone();
            let Some(g) = t.cells[i].graphic.take() else {
                continue;
            };
            let Some(mut s) = g.placed(t.cell_inner(&cell), cell.align, cell.valign) else {
                continue;
            };
            s.transform_by(table.transform);
            let new = self.engine.new_shape_id();
            let s = crate::app::reid_pub(s, new, &mut self.engine);
            ids.push(new);
            cmds.push(Command::AddShape { layer, shape: s });
        }
        if ids.is_empty() {
            return ids;
        }
        cmds.insert(
            0,
            Command::SetShapeKind {
                shape: id,
                kind: ShapeKind::Table(t),
            },
        );
        if let Err(e) = self.engine.run_batch("Take Graphics Out of Cells", &cmds) {
            self.status = e.to_string();
            return Vec::new();
        }
        self.select(ids.clone());
        self.status = tr("table.graphics_taken_out");
        ids
    }
}

/// The cell whose box is nearest to `p` (table space).
fn nearest_cell(t: &Table, p: Point) -> Option<usize> {
    (0..t.cells.len())
        .filter(|i| !t.covered(t.cells[*i].row, t.cells[*i].col))
        .min_by(|a, b| {
            let d = |i: usize| {
                let r = t.cell_box(&t.cells[i]);
                let dx = (r.x0 - p.x).max(p.x - r.x1).max(0.0);
                let dy = (r.y0 - p.y).max(p.y - r.y1).max(0.0);
                dx * dx + dy * dy
            };
            d(*a).total_cmp(&d(*b))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::geometry::Rect;
    use tracedraw_core::{TextAlign, VerticalAlign};

    fn table(app: &mut App) -> ShapeId {
        let t = Table::new(Rect::new(0.0, 0.0, 100.0, 60.0), 2, 2, None);
        app.new_shape(ShapeKind::Table(t)).expect("table")
    }

    fn square(app: &mut App, x: f64, y: f64, w: f64, h: f64) -> ShapeId {
        app.new_shape(ShapeKind::Rect {
            rect: Rect::new(x, y, x + w, y + h),
            radius: 0.0,
            corners: None,
        })
        .expect("rect")
    }

    fn drawn(app: &App, id: ShapeId) -> Vec<Rect> {
        let s = app.doc().shape_on_page(id).expect("table");
        s.expand(&[])
            .into_iter()
            .filter(|c| matches!(c.kind, ShapeKind::Rect { .. }))
            .map(|c| c.bounds())
            .collect()
    }

    #[test]
    fn an_object_goes_into_the_cell_it_sits_on_and_follows_the_table() {
        let mut app = App::headless();
        let t = table(&mut app);
        // On the bottom-right cell (50..100, 0..30), 20 x 10.
        let g = square(&mut app, 70.0, 5.0, 20.0, 10.0);
        app.select(vec![t, g]);
        assert!(app.can_put_into_cell());
        assert!(app.table_put_into_cell());
        assert!(app.doc().find_shape(g).is_none(), "it left the page");
        assert_eq!(app.selection, vec![t]);
        let ShapeKind::Table(tb) = app.doc().find_shape(t).expect("t").kind.clone() else {
            panic!();
        };
        let i = tb.cells.iter().position(|c| c.graphic.is_some()).expect("in a cell");
        assert_eq!((tb.cells[i].row, tb.cells[i].col), (1, 1));
        // Fitted in the cell's margins, its proportions kept, at the top
        // left as the cell's text would be.
        let inner = tb.cell_inner(&tb.cells[i]);
        let r = drawn(&app, t)[0];
        assert!((r.width() / r.height() - 2.0).abs() < 1e-6, "{r:?}");
        assert!((r.width() - inner.width()).abs() < 1e-6, "{r:?} {inner:?}");
        assert!((r.x0 - inner.x0).abs() < 1e-6 && (r.y1 - inner.y1).abs() < 1e-6);
        // Centred, then stretched.
        let mut tb2 = tb.clone();
        tb2.cells[i].align = TextAlign::Center;
        tb2.cells[i].valign = VerticalAlign::Center;
        app.run(Command::SetShapeKind {
            shape: t,
            kind: ShapeKind::Table(tb2),
        });
        app.select(vec![t]);
        let r = drawn(&app, t)[0];
        assert!((r.center() - inner.center()).hypot() < 1e-6, "{r:?}");
        app.table_set_graphic_fit(CellFit::Stretch);
        assert_eq!(app.table_graphic_fit(), Some(CellFit::Stretch));
        let r = drawn(&app, t)[0];
        assert!((r.width() - inner.width()).abs() < 1e-6 && (r.height() - inner.height()).abs() < 1e-6);
        // Wider columns: the graphic follows its cell.
        app.select(vec![t]);
        app.table_set_counts(2, 3);
        let ShapeKind::Table(tb) = &app.doc().find_shape(t).expect("t").kind else {
            panic!();
        };
        assert!(tb.cells.iter().any(|c| c.graphic.is_some() && c.row == 1 && c.col == 1));
        // Out again: on the page where the table drew it.
        app.select(vec![t]);
        let before = drawn(&app, t)[0];
        let out = app.table_take_graphics_out();
        assert_eq!(out.len(), 1);
        let b = app.doc().shape_on_page(out[0]).expect("back").bounds();
        assert!((b.center() - before.center()).hypot() < 1e-6, "{b:?} {before:?}");
        assert!(!app.selection.contains(&t));
        // One undo step puts it back in its cell.
        app.undo();
        assert!(app.doc().find_shape(out[0]).is_none());
    }

    #[test]
    fn put_into_cell_needs_one_table_and_one_object() {
        let mut app = App::headless();
        let t = table(&mut app);
        let a = square(&mut app, 10.0, 10.0, 5.0, 5.0);
        let b = square(&mut app, 20.0, 10.0, 5.0, 5.0);
        app.select(vec![a, b]);
        assert!(!app.can_put_into_cell());
        app.select(vec![t]);
        assert!(!app.can_put_into_cell());
        // Off the table: the nearest cell, the top left one here.
        let far = square(&mut app, -50.0, 100.0, 5.0, 5.0);
        app.select(vec![far, t]);
        assert!(app.table_put_into_cell());
        let ShapeKind::Table(tb) = &app.doc().find_shape(t).expect("t").kind else {
            panic!();
        };
        let c = tb.cells.iter().find(|c| c.graphic.is_some()).expect("cell");
        assert_eq!((c.row, c.col), (0, 0));
    }
}
