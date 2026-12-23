//! Ready table styles (#4691): a look for the whole table in one click,
//! from Table > Table Styles or the Table tool's bar. A style sets the
//! borders, the fills of the header row and of every other row, the
//! header text and the rounding; the text, the rows and columns and
//! their sizes stay as they are, so a style can be tried and another one
//! picked, or undone in one step.

use crate::app::App;
use tracedraw_core::table::{CellBorders, EdgeBorder};
use tracedraw_core::{Color, Fill, RoundCorners, Stroke, Table, TableRounding};

/// A table style: the key of its name and what it does to a table.
pub struct TableTemplate {
    pub key: &'static str,
    pub apply: fn(&mut Table),
}

/// The styles offered, in menu order.
pub const TEMPLATES: &[TableTemplate] = &[
    TableTemplate {
        key: "table.tpl_grid",
        apply: grid,
    },
    TableTemplate {
        key: "table.tpl_header",
        apply: header,
    },
    TableTemplate {
        key: "table.tpl_banded",
        apply: banded,
    },
    TableTemplate {
        key: "table.tpl_lines",
        apply: lines,
    },
    TableTemplate {
        key: "table.tpl_minimal",
        apply: minimal,
    },
    TableTemplate {
        key: "table.tpl_rounded",
        apply: rounded,
    },
    TableTemplate {
        key: "table.tpl_tiles",
        apply: tiles,
    },
    TableTemplate {
        key: "table.tpl_totals",
        apply: totals,
    },
];

const INK: Color = Color::BLACK;

fn grey(v: u8) -> Color {
    Color::rgb8(v, v, v)
}

fn navy() -> Color {
    Color::rgb8(0x1f, 0x3a, 0x5f)
}

fn pale_blue() -> Color {
    Color::rgb8(0xe8, 0xef, 0xf7)
}

fn line(color: Color, width: f64) -> EdgeBorder {
    EdgeBorder::Stroke(Box::new(Stroke::new(color, width)))
}

/// Every cell back to the table's border, no fill, plain text in its
/// own colour, square corners and shared borders: the base each style
/// starts from.
fn reset(t: &mut Table, border: Option<Stroke>) {
    t.border = border;
    t.cell_fill = Fill::None;
    t.spacing = None;
    t.rounding = None;
    for c in t.cells.iter_mut() {
        c.fill = None;
        c.borders = CellBorders::default();
        for s in c.text.iter_mut() {
            s.bold = false;
            // The text keeps its own colour, such as a calendar's red
            // Sundays and holidays (#6111); only the white a style gave a
            // dark header goes, so it shows on the next style's.
            if s.fill == Some(Fill::Solid(Color::WHITE)) {
                s.fill = None;
            }
        }
    }
}

/// How many rows the header takes: the first row, or the rows of a cell
/// merged down from it.
fn header_rows(t: &Table) -> u32 {
    t.cells
        .iter()
        .filter(|c| c.row == 0)
        .map(|c| c.row_span)
        .max()
        .unwrap_or(1)
        .min(t.rows())
}

/// The header cells get `fill` and bold text, in `ink` when given.
fn style_header(t: &mut Table, fill: Option<Color>, ink: Option<Color>) {
    let h = header_rows(t);
    for c in t.cells.iter_mut().filter(|c| c.row < h) {
        c.fill = fill.map(Fill::Solid);
        for s in c.text.iter_mut() {
            s.bold = true;
            if let Some(ink) = ink {
                s.fill = Some(Fill::Solid(ink));
            }
        }
    }
}

/// Every other body row filled with `color`.
fn band(t: &mut Table, color: Color) {
    let h = header_rows(t);
    for c in t.cells.iter_mut().filter(|c| c.row >= h) {
        if (c.row - h) % 2 == 1 {
            c.fill = Some(Fill::Solid(color));
        }
    }
}

/// A plain grid of thin black lines, the header in bold.
fn grid(t: &mut Table) {
    reset(t, Some(Stroke::new(INK, 0.25)));
    style_header(t, None, None);
}

/// A dark header with white bold text over thin grey lines.
fn header(t: &mut Table) {
    reset(t, Some(Stroke::new(grey(0xa0), 0.2)));
    style_header(t, Some(navy()), Some(Color::WHITE));
}

/// A dark header and every other row tinted, for long lists.
fn banded(t: &mut Table) {
    reset(t, Some(Stroke::new(grey(0xc8), 0.2)));
    style_header(t, Some(navy()), Some(Color::WHITE));
    band(t, pale_blue());
}

/// Lines across only: no lines down, a heavier line under the header and
/// at the bottom.
fn lines(t: &mut Table) {
    reset(t, Some(Stroke::new(grey(0x90), 0.2)));
    let h = header_rows(t);
    let last = t.rows();
    for c in t.cells.iter_mut() {
        c.borders.left = EdgeBorder::None;
        c.borders.right = EdgeBorder::None;
        if c.row == 0 {
            c.borders.top = line(INK, 0.5);
        }
        if c.row + c.row_span == h {
            c.borders.bottom = line(INK, 0.35);
        }
        if c.row + c.row_span == last {
            c.borders.bottom = line(INK, 0.5);
        }
    }
    style_header(t, None, None);
}

/// No lines but one under the header, which is in bold.
fn minimal(t: &mut Table) {
    reset(t, None);
    let h = header_rows(t);
    for c in t.cells.iter_mut().filter(|c| c.row + c.row_span == h) {
        c.borders.bottom = line(INK, 0.35);
    }
    style_header(t, None, None);
}

/// Rounded outer corners, a dark header and tinted rows.
fn rounded(t: &mut Table) {
    reset(t, Some(Stroke::new(grey(0xb0), 0.25)));
    style_header(t, Some(navy()), Some(Color::WHITE));
    band(t, pale_blue());
    t.rounding = Some(TableRounding {
        radius: 3.0,
        corners: RoundCorners::Outer,
    });
}

/// Every cell a rounded tile apart from the others, the header tiles
/// dark.
fn tiles(t: &mut Table) {
    reset(t, Some(Stroke::new(grey(0xb8), 0.2)));
    t.cell_fill = Fill::Solid(grey(0xf3));
    t.spacing = Some([1.5, 1.5]);
    t.rounding = Some(TableRounding {
        radius: 2.0,
        corners: RoundCorners::Cells,
    });
    style_header(t, Some(navy()), Some(Color::WHITE));
}

/// A grey header and a last row in bold under a heavier line, for sums
/// and totals.
fn totals(t: &mut Table) {
    reset(t, Some(Stroke::new(grey(0xa0), 0.2)));
    style_header(t, Some(grey(0xdd)), None);
    let last = t.rows();
    if last > header_rows(t) {
        for c in t.cells.iter_mut().filter(|c| c.row + c.row_span == last) {
            c.borders.top = line(INK, 0.5);
            for s in c.text.iter_mut() {
                s.bold = true;
            }
        }
    }
}

impl App {
    /// Give the edited or selected table a ready style, one undo step.
    pub fn table_apply_template(&mut self, tpl: &TableTemplate) {
        // Several tables selected, the option on (#5558): each gets the
        // style in full (its own header row and bands), in one step.
        if let Some(ids) = self.many_tables() {
            let cmds: Vec<tracedraw_core::Command> = ids
                .into_iter()
                .filter_map(|id| match &self.doc().find_shape(id)?.kind {
                    tracedraw_core::ShapeKind::Table(t) => {
                        let mut t = t.clone();
                        (tpl.apply)(&mut t);
                        t.refit();
                        Some(tracedraw_core::Command::SetShapeKind {
                            shape: id,
                            kind: tracedraw_core::ShapeKind::Table(t),
                        })
                    }
                    _ => None,
                })
                .collect();
            if let Err(e) = self.engine.run_batch("Table Style", &cmds) {
                self.status = e.to_string();
            }
            return;
        }
        let Some((id, _, mut t)) = self.table_target() else {
            return;
        };
        (tpl.apply)(&mut t);
        self.set_table_as(id, t, "Table Style");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::geometry::Rect;
    use tracedraw_core::{ShapeKind, TextSpan};

    fn table() -> Table {
        let mut t = Table::new(
            Rect::new(0.0, 0.0, 90.0, 40.0),
            4,
            3,
            Some(Stroke::hairline(INK)),
        );
        for c in t.cells.iter_mut() {
            c.text = vec![TextSpan::new("x", "Arial", 10.0)];
        }
        t
    }

    /// Every style keeps the text and the cells, and each one looks
    /// different from the others.
    #[test]
    fn every_table_style_keeps_the_cells_and_differs() {
        let base = table();
        let mut looks = Vec::new();
        for tpl in TEMPLATES {
            let mut t = base.clone();
            (tpl.apply)(&mut t);
            assert_eq!(t.cells.len(), base.cells.len(), "{}", tpl.key);
            assert_eq!(t.col_widths, base.col_widths, "{}", tpl.key);
            assert!(t.cells.iter().all(|c| c.text[0].text == "x"), "{}", tpl.key);
            let look = format!("{:?}", (&t.border, &t.cell_fill, &t.spacing, &t.rounding, t.cells.iter().map(|c| (&c.fill, &c.borders, c.text[0].bold)).collect::<Vec<_>>()));
            assert!(!looks.contains(&look), "{} looks like another style", tpl.key);
            looks.push(look);
        }
    }

    /// The banded style tints every other body row and makes the header
    /// bold and white on dark; the rounded one rounds the outer corners.
    #[test]
    fn banded_and_rounded_styles() {
        let mut t = table();
        banded(&mut t);
        let fill = |t: &Table, r: u32| t.cells[t.cell_index(r, 0).unwrap()].fill.clone();
        assert_eq!(fill(&t, 0), Some(Fill::Solid(navy())));
        assert_eq!(fill(&t, 1), None);
        assert_eq!(fill(&t, 2), Some(Fill::Solid(pale_blue())));
        assert_eq!(fill(&t, 3), None);
        let h = &t.cells[t.cell_index(0, 1).unwrap()].text[0];
        assert!(h.bold);
        assert_eq!(h.fill, Some(Fill::Solid(Color::WHITE)));
        rounded(&mut t);
        assert!(t.corner_radii().iter().all(|r| *r > 0.0));
    }

    /// #6111: a style keeps the colour of the text in the cells, such as
    /// a calendar's red Sundays, in every style; the white of a dark
    /// header goes with the next style, so the header can be read.
    #[test]
    fn styles_keep_the_texts_own_colours() {
        let red = Fill::Solid(Color::rgb8(220, 0, 0));
        let mut base = table();
        let sunday = base.cell_index(2, 0).unwrap();
        base.cells[sunday].text[0].fill = Some(red.clone());
        for tpl in TEMPLATES {
            let mut t = base.clone();
            (tpl.apply)(&mut t);
            assert_eq!(t.cells[sunday].text[0].fill, Some(red.clone()), "{}", tpl.key);
        }
        let mut t = base.clone();
        banded(&mut t);
        let head = t.cell_index(0, 1).unwrap();
        assert_eq!(t.cells[head].text[0].fill, Some(Fill::Solid(Color::WHITE)));
        grid(&mut t);
        assert_eq!(t.cells[head].text[0].fill, None);
        assert_eq!(t.cells[sunday].text[0].fill, Some(red));
    }

    /// Applying a style from the app is one undo step.
    #[test]
    fn a_style_applies_in_one_undo_step() {
        let mut app = App::headless();
        let id = app.new_shape(ShapeKind::Table(table())).unwrap();
        app.select(vec![id]);
        app.table_apply_template(&TEMPLATES[2]);
        let get = |app: &App| match &app.doc().find_shape(id).unwrap().kind {
            ShapeKind::Table(t) => t.clone(),
            _ => unreachable!(),
        };
        assert!(get(&app).cells.iter().any(|c| c.fill.is_some()));
        app.undo();
        assert!(get(&app).cells.iter().all(|c| c.fill.is_none()));
    }
}
