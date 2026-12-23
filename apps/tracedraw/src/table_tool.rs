//! The Table tool's pointer work and the cell-selection edits: dragging
//! across cells, Ctrl+click and Shift+click, the row and column pointers
//! at the table's left and top edges, dragging the dividing lines to
//! resize, dragging selected rows or columns to move them, and the edits
//! that act on the selected cells (size, fill, borders, text style,
//! inserting several rows or columns, splitting into N). Each edit is one
//! `SetShapeKind` command, so it undoes in one step.

use crate::app::App;
use crate::table::TableEdit;
use crate::tools::Tool;
use egui::{PointerButton, Response};
use serde::{Deserialize, Serialize};
use tracedraw_core::{
    document::ShapeKind,
    geometry::{Affine, Point},
    BorderSet, Command, EdgeBorder, Fill, ShapeId, Stroke, Table, TableHit, TextSpan,
};

/// Reach of the table's lines and edge pointers, screen points.
const REACH_PX: f64 = 4.0;

/// Options > Tools > Table: what Tab does in a cell.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct TablePrefs {
    /// Tab types a tab character into the cell (Ctrl+Tab then moves to
    /// the next cell); off: Tab moves to the next cell.
    pub tab_inserts_tab: bool,
    /// Tab goes down the columns (top to bottom, then the next column)
    /// rather than along the rows.
    pub tab_by_columns: bool,
}

/// What a Table tool drag is doing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TableDragKind {
    /// Selecting the block of cells from this cell to the pointer.
    Select { start: (u32, u32) },
    /// Selecting characters of the text of this cell, from where the
    /// drag started to the pointer; leaving the cell selects cells
    /// instead (#5484).
    SelectText { cell: (u32, u32) },
    /// Moving the vertical line `k` (1..=cols).
    ColLine(u32),
    /// Moving the horizontal line `k` (1..=rows).
    RowLine(u32),
    /// Moving the selected rows `first..first + count`.
    MoveRows { first: u32, count: u32 },
    /// Moving the selected columns.
    MoveCols { first: u32, count: u32 },
}

/// A Table tool drag in table-local millimetres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TableDrag {
    pub shape: ShapeId,
    pub kind: TableDragKind,
    pub start: Point,
    pub current: Point,
}

/// The Table tool's state besides the cell selection.
#[derive(Debug, Clone)]
pub struct TableUi {
    pub drag: Option<TableDrag>,
    /// Which borders of the selected cells the bar's border fields set.
    pub border_set: BorderSet,
    /// The bar's margins are given per side (else one value for all).
    pub margins_separate: bool,
    /// How many header rows a table split or flowed into parts repeats
    /// on top of each later part (#4691).
    pub repeat_header: u32,
}

impl Default for TableUi {
    fn default() -> Self {
        TableUi {
            drag: None,
            border_set: BorderSet::default(),
            margins_separate: false,
            repeat_header: 0,
        }
    }
}

/// Border styles offered on the bar: solid, dashed, dotted.
pub const BORDER_DASHES: [(&str, &[f64]); 3] = [
    ("table.border_solid", &[]),
    ("table.border_dashed", &[4.0, 2.0]),
    ("table.border_dotted", &[1.0, 1.5]),
];

/// How a click of the Pick or the Shape tool chooses cells of a table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellPick {
    /// The cell clicked alone.
    One,
    /// The cell clicked added to the chosen ones, or taken from them.
    Toggle,
    /// Every cell from the active one to the cell clicked.
    Range,
}

impl App {
    /// The table being edited with the Table tool, else the selected one,
    /// with its transform.
    pub fn table_target(&self) -> Option<(ShapeId, Affine, Table)> {
        let id = self.table_target_id()?;
        let table = self.table_ref(id)?;
        let transform = self.doc().parent_transform(id)? * self.doc().find_shape(id)?.transform;
        Some((id, transform, table.clone()))
    }

    /// The table the controls read. For a whole-table selection with
    /// several tables, the first one supplies the displayed values.
    pub fn table_target_id(&self) -> Option<ShapeId> {
        if let Some(edit) = &self.table_edit {
            return self.table_ref(edit.shape).map(|_| edit.shape);
        }
        if let [id] = self.selection.as_slice() {
            if self.table_ref(*id).is_some() {
                return Some(*id);
            }
        }
        self.many_tables()?.first().copied()
    }

    /// The selected cells of table `id`, or every cell when none are.
    pub fn table_selected_cells(&self, id: ShapeId, t: &Table) -> Vec<(u32, u32)> {
        match &self.table_edit {
            Some(e) if e.shape == id && !e.cells.is_empty() => e.cells.clone(),
            _ => t.all_cells(),
        }
    }

    /// The tables a table style change goes to (#5558, Options > Edit,
    /// off at first): two or more tables selected, also inside selected
    /// groups (a calendar is a group of one table per month), while no
    /// table is being edited with the Table tool. `None` otherwise.
    pub fn many_tables(&self) -> Option<Vec<ShapeId>> {
        if !self.settings.table_style_many || self.table_edit.is_some() {
            return None;
        }
        fn walk(s: &tracedraw_core::Shape, out: &mut Vec<ShapeId>) {
            match &s.kind {
                ShapeKind::Table(_) => out.push(s.id),
                ShapeKind::Group { children } => {
                    for c in children {
                        walk(c, out);
                    }
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        for id in &self.selection {
            if let Some(s) = self.doc().find_shape(*id) {
                walk(s, &mut out);
            }
        }
        out.dedup();
        (out.len() >= 2).then_some(out)
    }

    /// Store an edited table as one labelled undo step. With several
    /// tables selected and the option on (#5558), what changed in the
    /// table's look goes to the other selected tables too, in the same
    /// step.
    pub fn set_table_as(&mut self, id: ShapeId, mut t: Table, label: &'static str) {
        if let Some(ids) = self.many_tables().filter(|ids| ids.contains(&id)) {
            if let Some(before) = self.table_of(id) {
                let mut cmds = Vec::new();
                for other in ids {
                    let new = if other == id {
                        t.clone()
                    } else {
                        let Some(mut o) = self.table_of(other) else {
                            continue;
                        };
                        crate::table_tool::copy_table_look(&before, &t, &mut o);
                        o
                    };
                    let mut new = new;
                    new.refit();
                    cmds.push(Command::SetShapeKind {
                        shape: other,
                        kind: ShapeKind::Table(new),
                    });
                }
                if let Err(e) = self.engine.run_batch(label, &cmds) {
                    self.status = e.to_string();
                }
                return;
            }
        }
        t.refit();
        if let Err(e) = self.engine.run_with_label(
            &Command::SetShapeKind {
                shape: id,
                kind: ShapeKind::Table(t),
            },
            label,
        ) {
            self.status = e.to_string();
        }
    }

    pub(crate) fn table_of(&self, id: ShapeId) -> Option<Table> {
        self.table_ref(id).cloned()
    }

    pub(crate) fn table_ref(&self, id: ShapeId) -> Option<&Table> {
        match &self.doc().find_shape(id)?.kind {
            ShapeKind::Table(t) => Some(t),
            _ => None,
        }
    }

    /// Select cells of table `id`; the first one is the active cell.
    fn set_table_cells(&mut self, id: ShapeId, cells: Vec<(u32, u32)>) {
        let len = self
            .table_ref(id)
            .and_then(|t| {
                let (r, c) = cells.first().copied()?;
                let i = t.cell_index(r, c)?;
                Some(tracedraw_core::spans_char_count(&t.cells.get(i)?.text))
            })
            .unwrap_or(0);
        self.table_edit = Some(TableEdit::new(id, cells, len));
    }

    /// Anchor of the cell under a local point, or of the cell nearest to it
    /// inside the table (a drag beyond an edge takes the edge cells).
    fn cell_near(t: &Table, local: Point) -> Option<(u32, u32)> {
        let r = t.rect;
        let x = local.x.clamp(r.x0 + 1e-6, r.x1 - 1e-6);
        let y = local.y.clamp(r.y0 + 1e-6, r.y1 - 1e-6);
        let i = t.cell_at(Point::new(x, y))?;
        t.cells.get(i).map(|c| (c.row, c.col))
    }

    /// Ctrl+click: add the cell under the point to the selection, or take
    /// it out (the last cell stays).
    /// A click of the Pick or the Shape tool on a table that chooses
    /// cells, at page point `p`: one cell, one more or less (`Toggle`),
    /// or the block from the active cell (`Range`, with a cell of this
    /// table chosen, else one cell). The table becomes the selection, so
    /// the property bar has the cells' borders, fill, merge and split.
    /// False when no table is under `p` (#2434, #2436).
    pub fn pick_table_cell(&mut self, p: Point, how: CellPick) -> bool {
        let Some(id) = self.table_under(p) else {
            return false;
        };
        let Some(tf) = self
            .table_shape(id)
            .filter(|s| matches!(s.kind, ShapeKind::Table(_)))
            .map(|s| s.transform)
        else {
            return false;
        };
        let local = tf.inverse() * p;
        let chosen = self.table_edit.as_ref().is_some_and(|e| e.shape == id);
        match how {
            CellPick::Toggle => self.table_toggle_cell(id, local),
            CellPick::Range if chosen => self.table_range_to(id, local),
            CellPick::One | CellPick::Range => self.table_click(id, local, false),
        }
        self.select(vec![id]);
        true
    }

    pub fn table_toggle_cell(&mut self, id: ShapeId, local: Point) {
        let Some(t) = self.table_of(id) else {
            return;
        };
        let Some(rc) = t
            .cell_at(local)
            .and_then(|i| t.cells.get(i))
            .map(|c| (c.row, c.col))
        else {
            return;
        };
        let mut cells = match &self.table_edit {
            Some(e) if e.shape == id => e.cells.clone(),
            _ => Vec::new(),
        };
        if let Some(pos) = cells.iter().position(|c| *c == rc) {
            if cells.len() > 1 {
                cells.remove(pos);
            }
        } else {
            cells.push(rc);
        }
        self.set_table_cells(id, cells);
    }

    /// Shift+click: the block from the active cell to the cell under the
    /// point.
    pub fn table_range_to(&mut self, id: ShapeId, local: Point) {
        let Some(t) = self.table_of(id) else {
            return;
        };
        let Some(to) = Self::cell_near(&t, local) else {
            return;
        };
        let from = match &self.table_edit {
            Some(e) if e.shape == id => e.cells.first().copied().unwrap_or(to),
            _ => to,
        };
        let mut cells = t.block_cells(from, to);
        // The active cell stays first.
        if let Some(pos) = cells.iter().position(|c| *c == from) {
            cells.swap(0, pos);
        }
        self.set_table_cells(id, cells);
    }

    /// Options > Tools > Table: the row or column pointer (or the corner)
    /// of any table on the page at `p`, selected or not (#6359): the arrow
    /// that shows just outside a table's left or top edge. None while the
    /// option is off, as at first: only the selected table has them.
    pub fn any_table_header_at(&self, p: Point) -> Option<(ShapeId, TableHit)> {
        if !self.settings.table_arrows_any {
            return None;
        }
        let tol = REACH_PX / self.view.zoom.max(1e-3) as f64;
        fn walk(
            s: &tracedraw_core::document::Shape,
            above: Affine,
            p: Point,
            tol: f64,
        ) -> Option<(ShapeId, TableHit)> {
            if !s.visible {
                return None;
            }
            let tf = above * s.transform;
            match &s.kind {
                ShapeKind::Table(t) => {
                    let h = t.hit(tf.inverse() * p, tol / scale_of(&tf))?;
                    matches!(h, TableHit::RowHeader(_) | TableHit::ColHeader(_) | TableHit::Corner)
                        .then_some((s.id, h))
                }
                ShapeKind::Group { children } => {
                    children.iter().rev().find_map(|c| walk(c, tf, p, tol))
                }
                _ => None,
            }
        }
        self.page_layers()
            .into_iter()
            .rev()
            .filter(|l| l.visible && !l.locked)
            .find_map(|l| {
                l.shapes
                    .iter()
                    .rev()
                    .find_map(|s| walk(s, Affine::IDENTITY, p, tol))
            })
    }

    /// A click on the corner or on a row or column pointer: every cell, the
    /// row or the column (with `extend`, the rows or columns from the
    /// active one to it).
    pub fn table_header_select(&mut self, id: ShapeId, hit: TableHit, extend: bool) {
        let Some(t) = self.table_of(id) else {
            return;
        };
        let (rows, cols) = (t.rows(), t.cols());
        if rows == 0 || cols == 0 {
            return;
        }
        let active = match &self.table_edit {
            Some(e) if e.shape == id && extend => e.cells.first().copied(),
            _ => None,
        };
        let cells = match hit {
            TableHit::Corner => t.all_cells(),
            TableHit::RowHeader(r) => {
                let from = active.map_or(r, |a| a.0);
                t.block_cells((from.min(r), 0), (from.max(r), cols - 1))
            }
            TableHit::ColHeader(c) => {
                let from = active.map_or(c, |a| a.1);
                t.block_cells((0, from.min(c)), (rows - 1, from.max(c)))
            }
            TableHit::ColLine(_) | TableHit::RowLine(_) => return,
        };
        self.set_table_cells(id, cells);
    }

    /// The selected cells make whole rows: their first row and count.
    pub fn table_selected_rows(&self, id: ShapeId, t: &Table) -> Option<(u32, u32)> {
        let e = self.table_edit.as_ref().filter(|e| e.shape == id)?;
        let (r0, r1, c0, c1) = t.span_of(&e.cells)?;
        if c0 != 0 || c1 + 1 != t.cols() || (r0 == 0 && r1 + 1 == t.rows()) {
            return None;
        }
        let mut want = t.block_cells((r0, 0), (r1, t.cols() - 1));
        let mut have = e.cells.clone();
        want.sort_unstable();
        have.sort_unstable();
        (want == have).then_some((r0, r1 - r0 + 1))
    }

    /// The selected cells make whole columns: their first column and count.
    pub fn table_selected_cols(&self, id: ShapeId, t: &Table) -> Option<(u32, u32)> {
        let e = self.table_edit.as_ref().filter(|e| e.shape == id)?;
        let (r0, r1, c0, c1) = t.span_of(&e.cells)?;
        if r0 != 0 || r1 + 1 != t.rows() || (c0 == 0 && c1 + 1 == t.cols()) {
            return None;
        }
        let mut want = t.block_cells((0, c0), (t.rows() - 1, c1));
        let mut have = e.cells.clone();
        want.sort_unstable();
        have.sort_unstable();
        (want == have).then_some((c0, c1 - c0 + 1))
    }

    /// Start a Table tool drag at a local point of table `id`: on a
    /// dividing line it resizes, inside selected whole rows or columns it
    /// moves them, elsewhere in the table it selects cells. `tol` is the
    /// lines' reach in mm. Returns false when the drag is not the table's.
    pub fn table_drag_begin(&mut self, id: ShapeId, local: Point, tol: f64) -> bool {
        let Some(t) = self.table_of(id) else {
            return false;
        };
        let kind = match t.hit(local, tol) {
            Some(TableHit::ColLine(k)) => TableDragKind::ColLine(k),
            Some(TableHit::RowLine(k)) => TableDragKind::RowLine(k),
            Some(_) => return false,
            None => {
                let Some(rc) = t
                    .cell_at(local)
                    .and_then(|i| t.cells.get(i))
                    .map(|c| (c.row, c.col))
                else {
                    return false;
                };
                let in_selection = self
                    .table_edit
                    .as_ref()
                    .is_some_and(|e| e.shape == id && e.cells.contains(&rc));
                match (
                    in_selection,
                    self.table_selected_rows(id, &t),
                    self.table_selected_cols(id, &t),
                ) {
                    (true, Some((first, count)), _) => TableDragKind::MoveRows { first, count },
                    (true, _, Some((first, count))) => TableDragKind::MoveCols { first, count },
                    // In a cell, the drag selects its characters (the
                    // caret where it starts) until it leaves the cell.
                    _ => {
                        self.table_click(id, local, false);
                        TableDragKind::SelectText { cell: rc }
                    }
                }
            }
        };
        self.table_ui.drag = Some(TableDrag {
            shape: id,
            kind,
            start: local,
            current: local,
        });
        true
    }

    /// The Text tool pressed in a cell of table `id` at a local point and
    /// dragging: the caret goes there and the drag selects the cell's
    /// characters, as with the Table tool (#5484).
    pub fn table_text_drag_begin(&mut self, id: ShapeId, local: Point) {
        let Some(t) = self.table_of(id) else {
            return;
        };
        let Some(rc) = t.cell_at(local).and_then(|i| t.cells.get(i)).map(|c| (c.row, c.col)) else {
            return;
        };
        self.table_click(id, local, false);
        self.table_ui.drag = Some(TableDrag {
            shape: id,
            kind: TableDragKind::SelectText { cell: rc },
            start: local,
            current: local,
        });
    }

    /// The drag went on to a local point.
    pub fn table_drag_to(&mut self, local: Point) {
        let Some(d) = self.table_ui.drag.as_mut() else {
            return;
        };
        d.current = local;
        let mut d = *d;
        if let TableDragKind::SelectText { cell } = d.kind {
            let Some(t) = self.table_of(d.shape) else {
                return;
            };
            if Self::cell_near(&t, local) == Some(cell) {
                if let Some(i) = self.cell_hit_char(local) {
                    self.set_cell_caret(i, true);
                }
                return;
            }
            // Out of the cell: the block of cells from it to the pointer.
            d.kind = TableDragKind::Select { start: cell };
            if let Some(drag) = self.table_ui.drag.as_mut() {
                drag.kind = d.kind;
            }
            self.set_table_cells(d.shape, vec![cell]);
        }
        if let TableDragKind::Select { start } = d.kind {
            let Some(t) = self.table_of(d.shape) else {
                return;
            };
            if let Some(to) = Self::cell_near(&t, local) {
                let mut cells = t.block_cells(start, to);
                if let Some(pos) = cells.iter().position(|c| *c == start) {
                    cells.swap(0, pos);
                }
                if let Some(e) = self.table_edit.as_mut().filter(|e| e.shape == d.shape) {
                    e.cells = cells;
                } else {
                    self.set_table_cells(d.shape, cells);
                }
            }
        }
    }

    /// Where moved rows or columns would go: the line nearest the pointer.
    pub fn table_drop_line(t: &Table, kind: TableDragKind, p: Point) -> Option<u32> {
        match kind {
            TableDragKind::MoveRows { .. } => (0..=t.rows()).min_by(|a, b| {
                let da = (t.row_top(*a) - p.y).abs();
                let db = (t.row_top(*b) - p.y).abs();
                da.total_cmp(&db)
            }),
            TableDragKind::MoveCols { .. } => (0..=t.cols()).min_by(|a, b| {
                let da = (t.col_x(*a) - p.x).abs();
                let db = (t.col_x(*b) - p.x).abs();
                da.total_cmp(&db)
            }),
            _ => None,
        }
    }

    /// The table as the drag in progress would leave it (resizes only).
    pub fn table_drag_result(&self, d: &TableDrag) -> Option<Table> {
        let mut t = self.table_of(d.shape)?;
        match d.kind {
            TableDragKind::ColLine(k) => t.drag_col_line(k, d.current.x - d.start.x),
            TableDragKind::RowLine(k) => t.drag_row_line(k, d.start.y - d.current.y),
            _ => return None,
        }
        t.refit();
        Some(t)
    }

    /// Release: resize, move the rows or columns, or keep the selection.
    pub fn table_drag_end(&mut self) {
        let Some(d) = self.table_ui.drag.take() else {
            return;
        };
        match d.kind {
            TableDragKind::Select { .. } | TableDragKind::SelectText { .. } => {}
            TableDragKind::ColLine(_) | TableDragKind::RowLine(_) => {
                if (d.current - d.start).hypot() < 1e-9 {
                    return;
                }
                if let Some(t) = self.table_drag_result(&d) {
                    self.set_table_as(d.shape, t, "Resize Table");
                }
            }
            TableDragKind::MoveRows { first, count } | TableDragKind::MoveCols { first, count } => {
                let Some(mut t) = self.table_of(d.shape) else {
                    return;
                };
                let Some(to) = Self::table_drop_line(&t, d.kind, d.current) else {
                    return;
                };
                if to >= first && to <= first + count {
                    return;
                }
                let rows = matches!(d.kind, TableDragKind::MoveRows { .. });
                let moved = if rows {
                    t.move_rows(first, count, to)
                } else {
                    t.move_cols(first, count, to)
                };
                if !moved {
                    self.status = crate::i18n::tr("table.move_blocked");
                    return;
                }
                let new_first = if to > first { to - count } else { to };
                let cells = if rows {
                    t.block_cells((new_first, 0), (new_first + count - 1, t.cols() - 1))
                } else {
                    t.block_cells((0, new_first), (t.rows() - 1, new_first + count - 1))
                };
                self.set_table_as(d.shape, t, if rows { "Move Rows" } else { "Move Columns" });
                self.set_table_cells(d.shape, cells);
            }
        }
    }

    /// The Table tool on the canvas (`p` in page space).
    pub fn table_tool_input(&mut self, response: &Response, p: Point, mods: egui::Modifiers) {
        // A release the canvas did not see ends the drag.
        let primary_down = response.ctx.input(|i| i.pointer.primary_down());
        if self.table_ui.drag.is_some()
            && !primary_down
            && !response.drag_stopped_by(PointerButton::Primary)
        {
            self.table_drag_end();
        }
        let tol = REACH_PX / self.view.zoom.max(1e-3) as f64;
        let target = self.table_target();
        let hit = target.as_ref().and_then(|(id, tf, t)| {
            let local = tf.inverse() * p;
            t.hit(local, tol / scale_of(tf)).map(|h| (*id, h))
        });
        let over_table = self.table_under(p).and_then(|id| {
            let s = self.table_shape(id)?;
            matches!(s.kind, ShapeKind::Table(_)).then_some((id, s.transform))
        });
        // Any table's pointers when Options asks (#6359).
        let hit = hit.or_else(|| self.any_table_header_at(p));
        if response.clicked_by(PointerButton::Primary) {
            if let Some((id, h)) = hit {
                if !matches!(h, TableHit::ColLine(_) | TableHit::RowLine(_)) {
                    self.table_header_select(id, h, mods.shift);
                    self.select(vec![id]);
                    return;
                }
            }
            if let Some((id, tf)) = over_table {
                let local = tf.inverse() * p;
                if mods.command || mods.ctrl {
                    self.table_toggle_cell(id, local);
                } else if mods.shift && self.table_edit.as_ref().is_some_and(|e| e.shape == id) {
                    self.table_range_to(id, local);
                } else {
                    self.table_click(id, local, false);
                }
                self.select(vec![id]);
                self.status = crate::i18n::tr("table.type_hint");
                return;
            }
            // Elsewhere a click selects, as with the other drawing tools.
            self.table_edit = None;
            self.click_select(p, mods);
            return;
        }
        if response.drag_started_by(PointerButton::Primary) {
            let start = hit.map(|(id, _)| id).or(over_table.map(|(id, _)| id));
            if let Some(id) = start {
                let tf = self
                    .table_shape(id)
                    .map(|s| s.transform)
                    .unwrap_or(Affine::IDENTITY);
                if self.table_drag_begin(id, tf.inverse() * p, tol / scale_of(&tf)) {
                    self.select(vec![id]);
                }
                // A drag that starts on a table never draws a new one.
                return;
            }
        }
        if let Some(d) = self.table_ui.drag {
            let tf = self
                .table_shape(d.shape)
                .map(|s| s.transform)
                .unwrap_or(Affine::IDENTITY);
            if response.dragged_by(PointerButton::Primary) {
                self.table_drag_to(tf.inverse() * p);
            }
            if response.drag_stopped_by(PointerButton::Primary) {
                self.table_drag_to(tf.inverse() * p);
                self.table_drag_end();
            }
            return;
        }
        self.box_like_input(response, p, mods);
    }

    /// Shape tool on the selected table (#4686): a drag on a dividing line
    /// resizes the rows or columns beside it, as with the Table tool, so
    /// the tool need not be changed. True while the drag is the table's.
    pub fn shape_tool_table_drag(&mut self, response: &Response, p: Point) -> bool {
        if self.table_ui.drag.is_none() {
            if !response.drag_started_by(PointerButton::Primary) {
                return false;
            }
            let Some((id, tf, t)) = self.table_target() else {
                return false;
            };
            let tol = REACH_PX / self.view.zoom.max(1e-3) as f64 / scale_of(&tf);
            let local = tf.inverse() * p;
            if !matches!(t.hit(local, tol), Some(TableHit::ColLine(_) | TableHit::RowLine(_)))
                || !self.table_drag_begin(id, local, tol)
            {
                return false;
            }
        }
        let Some(d) = self.table_ui.drag else {
            return false;
        };
        let tf = self
            .table_shape(d.shape)
            .map(|s| s.transform)
            .unwrap_or(Affine::IDENTITY);
        let primary_down = response.ctx.input(|i| i.pointer.primary_down());
        if response.dragged_by(PointerButton::Primary) {
            self.table_drag_to(tf.inverse() * p);
        }
        if response.drag_stopped_by(PointerButton::Primary) || !primary_down {
            self.table_drag_to(tf.inverse() * p);
            self.table_drag_end();
        }
        true
    }

    /// The cursor of the Table tool at a screen point: resize arrows over a
    /// dividing line, an arrow into the table over the row and column
    /// pointers, the I-beam over a cell, else the tool's cross hair.
    pub fn table_cursor(&self, pos: Option<egui::Pos2>) -> crate::ui::cursors::ToolCursor {
        use crate::ui::cursors::ToolCursor;
        if let Some(d) = &self.table_ui.drag {
            return match d.kind {
                TableDragKind::ColLine(_) => ToolCursor::System(egui::CursorIcon::ResizeColumn),
                TableDragKind::RowLine(_) => ToolCursor::System(egui::CursorIcon::ResizeRow),
                TableDragKind::MoveRows { .. } | TableDragKind::MoveCols { .. } => {
                    ToolCursor::System(egui::CursorIcon::Grabbing)
                }
                TableDragKind::Select { .. } => ToolCursor::System(egui::CursorIcon::Cell),
                TableDragKind::SelectText { .. } => ToolCursor::System(egui::CursorIcon::Text),
            };
        }
        let Some(pos) = pos else {
            return ToolCursor::Badge(Tool::Table);
        };
        let p = self.view.to_page(pos);
        let tol = REACH_PX / self.view.zoom.max(1e-3) as f64;
        if let Some((_, tf, t)) = self.table_target() {
            match t.hit(tf.inverse() * p, tol / scale_of(&tf)) {
                Some(TableHit::ColLine(_)) => {
                    return ToolCursor::System(egui::CursorIcon::ResizeColumn)
                }
                Some(TableHit::RowLine(_)) => {
                    return ToolCursor::System(egui::CursorIcon::ResizeRow)
                }
                Some(TableHit::RowHeader(_)) => return ToolCursor::TableArrow { down: false },
                Some(TableHit::ColHeader(_)) => return ToolCursor::TableArrow { down: true },
                Some(TableHit::Corner) => return ToolCursor::TableArrow { down: true },
                None => {}
            }
        }
        // Any table's pointers when Options asks (#6359).
        match self.any_table_header_at(p).map(|(_, h)| h) {
            Some(TableHit::RowHeader(_)) => return ToolCursor::TableArrow { down: false },
            Some(_) => return ToolCursor::TableArrow { down: true },
            None => {}
        }
        let over = self.table_under(p).is_some();
        if over {
            ToolCursor::IBeam
        } else {
            ToolCursor::Badge(Tool::Table)
        }
    }

    // ----- Edits on the selected cells -----

    /// Insert `count` rows above (or below) the selected cells' rows.
    pub fn table_insert_rows(&mut self, count: u32, below: bool) {
        let Some((id, _, mut t)) = self.table_target() else {
            return;
        };
        let cells = self.table_selected_cells(id, &t);
        let Some((r0, r1, _, _)) = t.span_of(&cells) else {
            return;
        };
        let count = count.clamp(1, 1000);
        let keep = t.rows();
        if below {
            t.insert_rows(r1 + 1, count, r1);
        } else {
            t.insert_rows(r0, count, r0);
            self.shift_table_selection(count as i64, 0);
        }
        // A part of a split table keeps its size: its last rows go on
        // into the next part (#4882).
        if self.table_store_passing_rows(id, t.clone(), keep, "Insert Rows") {
            return;
        }
        self.set_table_as(id, t, "Insert Rows");
    }

    /// Insert `count` columns left (or right) of the selected cells.
    pub fn table_insert_cols(&mut self, count: u32, right: bool) {
        let Some((id, _, mut t)) = self.table_target() else {
            return;
        };
        let cells = self.table_selected_cells(id, &t);
        let Some((_, _, c0, c1)) = t.span_of(&cells) else {
            return;
        };
        let count = count.clamp(1, 1000);
        if right {
            t.insert_cols(c1 + 1, count, c1);
        } else {
            t.insert_cols(c0, count, c0);
            self.shift_table_selection(0, count as i64);
        }
        self.set_table_as(id, t, "Insert Columns");
    }

    /// How many rows and columns the selected cells cover (one each
    /// without a selection): what Insert takes by default.
    pub fn table_selection_extent(&self) -> (u32, u32) {
        let Some((id, _, t)) = self.table_target() else {
            return (1, 1);
        };
        if !self.table_edit.as_ref().is_some_and(|e| e.shape == id) {
            return (1, 1);
        }
        let cells = self.table_selected_cells(id, &t);
        t.span_of(&cells)
            .map_or((1, 1), |(r0, r1, c0, c1)| (r1 - r0 + 1, c1 - c0 + 1))
    }

    fn shift_table_selection(&mut self, dr: i64, dc: i64) {
        if let Some(e) = self.table_edit.as_mut() {
            for c in e.cells.iter_mut() {
                c.0 = (c.0 as i64 + dr).max(0) as u32;
                c.1 = (c.1 as i64 + dc).max(0) as u32;
            }
        }
    }

    /// Split the selected cells (those in the active cell's band) into
    /// `n` rows or columns.
    pub fn table_split(&mut self, rows: bool, n: u32) {
        let Some((id, _, mut t)) = self.table_target() else {
            return;
        };
        let cells = match &self.table_edit {
            Some(e) if e.shape == id && !e.cells.is_empty() => e.cells.clone(),
            _ => vec![(0, 0)],
        };
        let ok = if rows {
            t.split_rows(&cells, n)
        } else {
            t.split_cols(&cells, n)
        };
        if !ok {
            self.status = crate::i18n::tr("table.split_blocked");
            return;
        }
        self.set_table_as(id, t, if rows { "Split Rows" } else { "Split Columns" });
        if let Some(first) = cells.first().copied() {
            self.set_table_cells(id, vec![first]);
        }
    }

    /// Width of the columns and height of the rows the selected cells cover
    /// (the bar's fields): the first one's.
    pub fn table_cell_size(&self) -> Option<(f64, f64)> {
        let id = self.table_target_id()?;
        let t = self.table_ref(id)?;
        let (r0, r1, c0, c1) = match &self.table_edit {
            Some(e) if e.shape == id && !e.cells.is_empty() => t.span_of(&e.cells)?,
            _ => t.span_of(&t.all_cells())?,
        };
        let w: f64 = t
            .col_widths
            .iter()
            .skip(c0 as usize)
            .take((c1 - c0 + 1) as usize)
            .sum();
        let h: f64 = t
            .row_heights
            .iter()
            .skip(r0 as usize)
            .take((r1 - r0 + 1) as usize)
            .sum();
        Some((w, h))
    }

    /// Give the selected cells' columns a total width of `width` and their
    /// rows a total height of `height` (shared out in proportion); the
    /// table grows or shrinks to the right and downwards.
    pub fn table_set_cell_size(&mut self, width: Option<f64>, height: Option<f64>) {
        let Some((id, _, mut t)) = self.table_target() else {
            return;
        };
        let cells = self.table_selected_cells(id, &t);
        let Some((r0, r1, c0, c1)) = t.span_of(&cells) else {
            return;
        };
        let scale = |sizes: &mut Vec<f64>, a: u32, b: u32, total: f64| {
            if !total.is_finite() || total <= 0.0 {
                return;
            }
            let n = (b - a + 1) as f64;
            let total = total.max(tracedraw_core::table::MIN_CELL * n);
            let old: f64 = sizes
                .iter()
                .skip(a as usize)
                .take((b - a + 1) as usize)
                .sum();
            for s in sizes.iter_mut().skip(a as usize).take((b - a + 1) as usize) {
                *s = if old > 0.0 {
                    *s * total / old
                } else {
                    total / n
                };
            }
        };
        if let Some(w) = width {
            scale(&mut t.col_widths, c0, c1, w);
        }
        if let Some(h) = height {
            scale(&mut t.row_heights, r0, r1, h);
        }
        self.set_table_as(id, t, "Cell Size");
    }

    /// Distribute the selected rows (or columns) evenly, or all of them
    /// when the selection covers only one.
    pub fn table_distribute(&mut self, rows: bool) {
        let Some((id, _, mut t)) = self.table_target() else {
            return;
        };
        let cells = self.table_selected_cells(id, &t);
        let (a, b) = match t.span_of(&cells) {
            Some((r0, r1, _, _)) if rows && r1 > r0 => (r0, r1),
            Some((_, _, c0, c1)) if !rows && c1 > c0 => (c0, c1),
            _ if rows => (0, t.rows().saturating_sub(1)),
            _ => (0, t.cols().saturating_sub(1)),
        };
        let sizes = if rows {
            &mut t.row_heights
        } else {
            &mut t.col_widths
        };
        let n = (b - a + 1) as usize;
        let sum: f64 = sizes.iter().skip(a as usize).take(n).sum();
        for s in sizes.iter_mut().skip(a as usize).take(n) {
            *s = sum / n as f64;
        }
        self.set_table_as(
            id,
            t,
            if rows {
                "Distribute Rows"
            } else {
                "Distribute Columns"
            },
        );
    }

    /// Background of the selected cells (`None`: the table's cell fill).
    /// Returns false when no cells are selected.
    pub fn table_set_cell_fill(&mut self, fill: Option<Fill>) -> bool {
        let Some(e) = self.table_edit.clone() else {
            return false;
        };
        let Some(mut t) = self.table_of(e.shape) else {
            return false;
        };
        let mut any = false;
        for (r, c) in &e.cells {
            if let Some(cell) = t.cell_index(*r, *c).and_then(|i| t.cells.get_mut(i)) {
                cell.fill = fill.clone();
                any = true;
            }
        }
        if any {
            self.set_table_as(e.shape, t, "Cell Fill");
        }
        any
    }

    /// A palette colour goes to the chosen cells of a table rather than
    /// to the whole table: with the Table tool, and with the Pick or the
    /// Shape tool when the table whose cells they chose is the selection
    /// (#2707).
    pub fn palette_goes_to_cells(&self) -> bool {
        let Some(e) = self.table_edit.as_ref().filter(|e| !e.cells.is_empty()) else {
            return false;
        };
        self.tool == Tool::Table || self.selection == [e.shape]
    }

    /// A palette's outline colour (right click) for the chosen cells:
    /// every border of each takes `color`, keeping the width and style
    /// the bar shows; `None` (No Color) takes the borders away. False when
    /// no cell is chosen (#2707).
    pub fn table_set_cell_outline_color(&mut self, color: Option<tracedraw_core::Color>) -> bool {
        let Some(e) = self.table_edit.clone().filter(|e| !e.cells.is_empty()) else {
            return false;
        };
        let Some(mut t) = self.table_of(e.shape) else {
            return false;
        };
        let edge = match color {
            Some(c) => {
                let mut s = self
                    .table_shown_border()
                    .unwrap_or_else(|| Stroke::hairline(c));
                s.color = c;
                EdgeBorder::Stroke(Box::new(s))
            }
            None => EdgeBorder::None,
        };
        t.apply_borders(&e.cells, BorderSet::All, edge);
        self.set_table_as(e.shape, t, "Cell Borders");
        true
    }

    /// The fill of the active cell (its own, else the table's).
    pub fn table_active_fill(&self) -> Option<Fill> {
        let e = self.table_edit.as_ref()?;
        let t = self.table_ref(e.shape)?;
        let (r, c) = e.cells.first().copied()?;
        let cell = t.cells.get(t.cell_index(r, c)?)?;
        Some(cell.fill.clone().unwrap_or_else(|| t.cell_fill.clone()))
    }

    /// Set the chosen borders (`table_ui.border_set`) of the selected
    /// cells, or of every cell, to `border` (`None`: no border).
    pub fn table_apply_borders(&mut self, border: Option<Stroke>) {
        let Some((id, _, mut t)) = self.table_target() else {
            return;
        };
        let whole = !self.table_edit.as_ref().is_some_and(|e| e.shape == id);
        let set = self.table_ui.border_set;
        if whole && set == BorderSet::All {
            // The whole table: its border, and no cell keeps its own.
            t.border = border;
            for c in t.cells.iter_mut() {
                c.borders = Default::default();
            }
            self.set_table_as(id, t, "Cell Borders");
            return;
        }
        let cells = self.table_selected_cells(id, &t);
        let edge = match border {
            Some(s) => EdgeBorder::Stroke(Box::new(s)),
            None => EdgeBorder::None,
        };
        t.apply_borders(&cells, set, edge);
        self.set_table_as(id, t, "Cell Borders");
    }

    /// The border the bar shows: the active cell's first chosen side with a
    /// setting of its own, else the table's.
    pub fn table_shown_border(&self) -> Option<Stroke> {
        let id = self.table_target_id()?;
        let t = self.table_ref(id)?;
        let own = self
            .table_edit
            .as_ref()
            .filter(|e| e.shape == id)
            .and_then(|e| {
                let (r, c) = e.cells.first().copied()?;
                let cell = t.cells.get(t.cell_index(r, c)?)?;
                let b = &cell.borders;
                [&b.top, &b.left, &b.bottom, &b.right]
                    .into_iter()
                    .find(|s| !matches!(s, EdgeBorder::Table))
                    .cloned()
            });
        match own {
            Some(EdgeBorder::Stroke(s)) => Some(*s),
            Some(_) => None,
            None => t.border.clone(),
        }
    }

    /// Margins of the table's cells.
    pub fn table_set_margins(&mut self, m: tracedraw_core::CellMargins) {
        let Some((id, _, mut t)) = self.table_target() else {
            return;
        };
        let clean = |v: f64| {
            if v.is_finite() {
                v.clamp(0.0, 100.0)
            } else {
                0.0
            }
        };
        let m = tracedraw_core::CellMargins {
            left: clean(m.left),
            right: clean(m.right),
            top: clean(m.top),
            bottom: clean(m.bottom),
        };
        t.margins = Some(m);
        self.set_table_as(id, t, "Cell Margins");
    }

    /// Separated borders with this horizontal and vertical spacing, or
    /// shared borders (`None`).
    pub fn table_set_spacing(&mut self, spacing: Option<[f64; 2]>) {
        let Some((id, _, mut t)) = self.table_target() else {
            return;
        };
        t.spacing = spacing.map(|[h, v]| {
            let clean = |v: f64| {
                if v.is_finite() {
                    v.clamp(0.0, 100.0)
                } else {
                    0.0
                }
            };
            [clean(h), clean(v)]
        });
        self.set_table_as(id, t, "Cell Spacing");
    }

    /// Restyle the text of the selected cells: the selected characters of
    /// the one cell being typed in, else every character of every
    /// selected cell (one undo step).
    pub fn cells_apply_style(&mut self, f: impl Fn(&mut TextSpan)) {
        let Some(e) = self.table_edit.clone() else {
            return;
        };
        if e.cells.len() <= 1 {
            self.cell_apply_style(f);
            return;
        }
        let Some(mut t) = self.table_of(e.shape) else {
            return;
        };
        for (r, c) in &e.cells {
            if let Some(cell) = t.cell_index(*r, *c).and_then(|i| t.cells.get_mut(i)) {
                cell.text.iter_mut().for_each(&f);
            }
        }
        self.set_table_as(e.shape, t, "Cell Text");
    }

    /// The bar's text style (font, size, bold, italic, underline) and
    /// alignment on the selected cells.
    pub fn cells_apply_text_style(&mut self) {
        let (font, size, bold, italic, underline, align) = (
            self.text_font.clone(),
            self.text_size_pt,
            self.text_bold,
            self.text_italic,
            self.text_underline,
            self.text_align,
        );
        let strike = self.text_strikethrough;
        self.cells_apply_style(move |sp| {
            sp.font_family = font.clone();
            sp.size_pt = size;
            sp.bold = bold;
            sp.italic = italic;
            sp.underline = underline.into();
            sp.strikethrough = strike.into();
        });
        let Some(e) = self.table_edit.clone() else {
            return;
        };
        let Some(mut t) = self.table_of(e.shape) else {
            return;
        };
        let mut changed = false;
        for (r, c) in &e.cells {
            if let Some(cell) = t.cell_index(*r, *c).and_then(|i| t.cells.get_mut(i)) {
                if cell.align != align {
                    cell.align = align;
                    changed = true;
                }
            }
        }
        if changed {
            self.set_table_as(e.shape, t, "Cell Text");
        }
    }

    /// Line the text up left, centred, right or justified in the cells
    /// being edited, as the alignment buttons do in a text (#6172). One
    /// undo step; nothing when they are already so.
    pub fn set_cells_align(&mut self, align: tracedraw_core::TextAlign) {
        let Some(e) = self.table_edit.clone() else {
            return;
        };
        let Some(mut t) = self.table_of(e.shape) else {
            return;
        };
        let mut changed = false;
        for (r, c) in &e.cells {
            if let Some(cell) = t.cell_index(*r, *c).and_then(|i| t.cells.get_mut(i)) {
                if cell.align != align {
                    cell.align = align;
                    changed = true;
                }
            }
        }
        if changed {
            self.set_table_as(e.shape, t, "Cell Text");
        }
    }

    /// Where the text sits in the cells being edited, top to bottom
    /// (#3859: Align within Frame did nothing in a table). One undo step.
    pub fn set_cells_vertical_align(&mut self, v: tracedraw_core::VerticalAlign) {
        let Some(e) = self.table_edit.clone() else {
            return;
        };
        let Some(mut t) = self.table_of(e.shape) else {
            return;
        };
        let mut changed = false;
        for (r, c) in &e.cells {
            if let Some(cell) = t.cell_index(*r, *c).and_then(|i| t.cells.get_mut(i)) {
                if cell.valign != v {
                    cell.valign = v;
                    changed = true;
                }
            }
        }
        if changed {
            self.set_table_as(e.shape, t, "Vertical Alignment");
        }
    }

    /// Where the text sits in the active cell, top to bottom.
    pub fn active_cell_vertical_align(&self) -> Option<tracedraw_core::VerticalAlign> {
        let e = self.table_edit.as_ref()?;
        let t = self.table_ref(e.shape)?;
        let (r, c) = e.cells.first().copied()?;
        let i = t.cell_index(r, c)?;
        t.cells.get(i).map(|cell| cell.valign)
    }

    /// The active cell's text as a text object, for the Text docker.
    pub fn active_cell_text_shape(&self) -> Option<tracedraw_core::Shape> {
        self.table_edit.as_ref()?;
        self.cell_text_shape()
    }

    /// Tab in a cell, by the Table tool options.
    pub fn table_tab(&mut self, backwards: bool, ctrl: bool) {
        let prefs = self.settings.table.clone();
        if prefs.tab_inserts_tab && !ctrl && !backwards {
            self.cell_insert("\t");
            return;
        }
        if prefs.tab_by_columns {
            self.table_next_cell_by_columns(backwards);
        } else {
            self.table_next_cell(backwards);
        }
    }

    /// Tab down the columns: the cell below, then the top of the next
    /// column (wrapping); covered cells are skipped.
    pub fn table_next_cell_by_columns(&mut self, backwards: bool) {
        let Some(e) = self.table_edit.clone() else {
            return;
        };
        let Some(t) = self.table_of(e.shape) else {
            return;
        };
        let Some((mut r, mut c)) = e.cells.first().copied() else {
            return;
        };
        let (rows, cols) = (t.rows(), t.cols());
        if rows == 0 || cols == 0 {
            return;
        }
        for _ in 0..(rows * cols) {
            if backwards {
                if r == 0 {
                    r = rows - 1;
                    c = if c == 0 { cols - 1 } else { c - 1 };
                } else {
                    r -= 1;
                }
            } else {
                r += 1;
                if r >= rows {
                    r = 0;
                    c = (c + 1) % cols;
                }
            }
            if !t.covered(r, c) {
                break;
            }
        }
        self.set_table_cells(e.shape, vec![(r, c)]);
    }

    /// Ctrl+A in a cell: its text; again (or in an empty cell), every cell
    /// of the table.
    pub fn table_select_all(&mut self) {
        let Some(e) = self.table_edit.clone() else {
            return;
        };
        let len = self.cell_text().chars().count();
        let (a, b) = e.selection();
        if len > 0 && !(a == 0 && b == len) {
            self.cell_select_all();
            return;
        }
        if let Some(t) = self.table_ref(e.shape) {
            let mut cells = t.all_cells();
            if let Some(first) = e.cells.first() {
                if let Some(pos) = cells.iter().position(|c| c == first) {
                    cells.swap(0, pos);
                }
            }
            if let Some(ed) = self.table_edit.as_mut() {
                ed.cells = cells;
            }
        }
    }
}

/// Mean scale of a transform, so reaches in page millimetres become local
/// ones.
fn scale_of(t: &Affine) -> f64 {
    let c = t.as_coeffs();
    let det = (c[0] * c[3] - c[1] * c[2]).abs().sqrt();
    if det.is_finite() && det > 1e-9 {
        det
    } else {
        1.0
    }
}

/// The resize line or the drop line of a Table tool drag, on the canvas.
pub fn draw_table_drag(app: &App, painter: &egui::Painter) {
    let Some(d) = &app.table_ui.drag else {
        return;
    };
    let Some(s) = app.table_shape(d.shape) else {
        return;
    };
    let ShapeKind::Table(t) = &s.kind else {
        return;
    };
    let view = &app.view;
    let stroke = egui::Stroke::new(2.0, crate::theme::Tokens::SELECTION);
    let line = |a: Point, b: Point| {
        painter.line_segment(
            [
                view.to_screen(s.transform * a),
                view.to_screen(s.transform * b),
            ],
            stroke,
        );
    };
    let r = t.rect;
    match d.kind {
        TableDragKind::ColLine(k) => {
            if let Some(nt) = app.table_drag_result(d) {
                let x = nt.col_x(k);
                line(Point::new(x, nt.rect.y0), Point::new(x, nt.rect.y1));
            }
        }
        TableDragKind::RowLine(k) => {
            if let Some(nt) = app.table_drag_result(d) {
                let y = nt.row_top(k);
                line(Point::new(nt.rect.x0, y), Point::new(nt.rect.x1, y));
            }
        }
        TableDragKind::MoveRows { .. } => {
            if let Some(k) = App::table_drop_line(t, d.kind, d.current) {
                let y = t.row_top(k);
                line(Point::new(r.x0, y), Point::new(r.x1, y));
            }
        }
        TableDragKind::MoveCols { .. } => {
            if let Some(k) = App::table_drop_line(t, d.kind, d.current) {
                let x = t.col_x(k);
                line(Point::new(x, r.y0), Point::new(x, r.y1));
            }
        }
        TableDragKind::Select { .. } | TableDragKind::SelectText { .. } => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::geometry::Rect;

    /// A 3 x 4 table of 30 x 10 mm cells from (0, 0) to (120, 30).
    fn app_with_table() -> (App, ShapeId) {
        let mut app = App::headless();
        app.tool = Tool::Table;
        let t = Table::new(
            Rect::new(0.0, 0.0, 120.0, 30.0),
            3,
            4,
            Some(Stroke::hairline(tracedraw_core::Color::BLACK)),
        );
        let id = app.new_shape(ShapeKind::Table(t)).unwrap();
        app.select(vec![id]);
        (app, id)
    }

    #[test]
    fn selecting_a_large_table_keeps_the_active_cell_and_full_extent() {
        let (mut app, id) = app_with_table();
        app.table_set_counts(12, 8);
        app.table_click(id, Point::new(45.0, 15.0), false);
        let before = app.table_edit.as_ref().unwrap().cells[0];
        let fill = app.table_active_fill();
        let caret = app.cell_caret_geometry().unwrap();
        app.table_select_all();
        let cells = &app.table_edit.as_ref().unwrap().cells;
        assert_eq!(cells.len(), 96);
        assert_eq!(cells[0], before);
        assert_eq!(app.table_active_fill(), fill);
        assert_eq!(app.cell_caret_geometry().unwrap(), caret);
        let t = app.table_ref(id).unwrap();
        assert_eq!(
            app.table_cell_size(),
            Some((t.rect.width(), t.rect.height()))
        );
    }

    /// The Pick and the Shape tool choose cells of a table: one cell, one
    /// more or less, a block from the active cell; a point off any table
    /// chooses nothing and says so (#2434, #2436).
    #[test]
    fn the_pick_and_shape_tools_choose_cells_of_a_table() {
        let (mut app, id) = app_with_table();
        app.tool = Tool::Pick;
        app.select(Vec::new());
        assert!(app.pick_table_cell(at(1, 2), CellPick::One));
        assert_eq!(app.selection, vec![id]);
        assert_eq!(cells(&app), vec![(1, 2)]);
        // One more, then that one taken away again.
        assert!(app.pick_table_cell(at(0, 0), CellPick::Toggle));
        assert_eq!(cells(&app), vec![(0, 0), (1, 2)]);
        assert!(app.pick_table_cell(at(0, 0), CellPick::Toggle));
        assert_eq!(cells(&app), vec![(1, 2)]);
        // A block from the active cell.
        app.tool = Tool::Shape;
        assert!(app.pick_table_cell(at(0, 0), CellPick::One));
        assert!(app.pick_table_cell(at(1, 1), CellPick::Range));
        assert_eq!(cells(&app), vec![(0, 0), (0, 1), (1, 0), (1, 1)]);
        // With no cell chosen yet, a block is the cell clicked.
        app.table_edit = None;
        assert!(app.pick_table_cell(at(2, 3), CellPick::Range));
        assert_eq!(cells(&app), vec![(2, 3)]);
        // Off the table: nothing.
        assert!(!app.pick_table_cell(Point::new(500.0, 500.0), CellPick::One));
    }

    /// A palette colour on a whole table selected with the Pick tool
    /// fills its cells and colours its borders, as on any other object;
    /// it went to the object's own fill and outline, which a table does
    /// not show, so nothing changed (#6373). A cell with a fill or a
    /// border of its own keeps it; one undo gives each back.
    #[test]
    fn a_palette_colour_on_a_whole_table_fills_its_cells_and_colours_its_borders() {
        use tracedraw_core::table::EdgeBorder;
        use tracedraw_core::Color;
        let (mut app, id) = app_with_table();
        app.tool = Tool::Pick;
        app.table_edit = None;
        app.select(vec![id]);
        let shown = |app: &App| {
            let s = app.doc().find_shape(id).expect("table").clone();
            s.expand(&app.doc().symbols)
        };
        let (green, red, blue) = (
            Color::rgb8(0, 160, 0),
            Color::rgb8(200, 0, 0),
            Color::rgb8(0, 0, 200),
        );
        let mut t = table(&app);
        t.cells[5].fill = Some(Fill::Solid(blue));
        t.cells[5].borders.top = EdgeBorder::Stroke(Box::new(Stroke::hairline(blue)));
        app.set_table_as(id, t, "test");
        app.apply_fill(Fill::Solid(green));
        let fills: Vec<Fill> = shown(&app)
            .iter()
            .filter(|s| matches!(s.kind, ShapeKind::Rect { .. }))
            .map(|s| s.fill.clone())
            .collect();
        assert_eq!(fills.len(), 12, "{fills:?}");
        assert_eq!(
            fills.iter().filter(|f| **f == Fill::Solid(green)).count(),
            11,
            "{fills:?}"
        );
        assert_eq!(table(&app).cells[5].fill, Some(Fill::Solid(blue)));
        let width = table(&app).border.as_ref().map(|b| b.width);
        app.apply_outline_color(Some(red));
        let t = table(&app);
        assert_eq!(t.border.as_ref().map(|b| b.color), Some(red));
        assert_eq!(t.border.as_ref().map(|b| b.width), width, "the width stays");
        assert!(matches!(&t.cells[5].borders.top, EdgeBorder::Stroke(s) if s.color == blue));
        let lines: Vec<_> = shown(&app).into_iter().filter_map(|s| s.stroke).collect();
        assert!(lines.iter().any(|s| s.color == red), "{lines:?}");
        // No Color on the right takes the table's border away.
        app.apply_outline_color(None);
        assert!(table(&app).border.is_none());
        app.undo();
        app.undo();
        assert_eq!(table(&app).border.as_ref().map(|b| b.color), Some(Color::BLACK));
        app.undo();
        assert_eq!(table(&app).cell_fill, Fill::None);
    }

    /// A palette click goes to the cells chosen with the Pick tool
    /// (Ctrl+click) or the Shape tool, not to the whole table nor to its
    /// first cell: left fills them, right colours their borders (#2707).
    #[test]
    fn a_palette_colour_goes_to_cells_chosen_with_the_pick_or_shape_tool() {
        use tracedraw_core::Color;
        let (mut app, id) = app_with_table();
        let filled = |app: &App| -> Vec<(u32, u32, Option<Fill>)> {
            let t = table(app);
            let mut v: Vec<_> = t
                .cells
                .iter()
                .filter(|c| c.fill.is_some())
                .map(|c| (c.row, c.col, c.fill.clone()))
                .collect();
            v.sort_by_key(|c| (c.0, c.1));
            v
        };
        let blue = Fill::Solid(Color::rgb8(0, 0, 200));
        app.tool = Tool::Pick;
        app.select(Vec::new());
        assert!(app.pick_table_cell(at(1, 2), CellPick::One));
        app.apply_fill(blue.clone());
        assert_eq!(filled(&app), vec![(1, 2, Some(blue.clone()))]);
        assert_eq!(table(&app).cell_fill, Fill::None, "not the whole table");
        // The Shape tool, two cells.
        let green = Fill::Solid(Color::rgb8(0, 160, 0));
        app.tool = Tool::Shape;
        assert!(app.pick_table_cell(at(0, 0), CellPick::One));
        assert!(app.pick_table_cell(at(2, 3), CellPick::Toggle));
        app.apply_fill(green.clone());
        assert_eq!(
            filled(&app),
            vec![
                (0, 0, Some(green.clone())),
                (1, 2, Some(blue)),
                (2, 3, Some(green))
            ]
        );
        // Right click: the chosen cells' borders take the colour.
        let red = Color::rgb8(200, 0, 0);
        app.apply_outline_color(Some(red));
        let t = table(&app);
        let c = &t.cells[t.cell_index(2, 3).unwrap()];
        for b in [
            &c.borders.top,
            &c.borders.left,
            &c.borders.bottom,
            &c.borders.right,
        ] {
            assert!(
                matches!(b, EdgeBorder::Stroke(s) if s.color == red),
                "{b:?}"
            );
        }
        assert_eq!(
            t.cells[t.cell_index(1, 1).unwrap()].borders.top,
            EdgeBorder::Table
        );
        assert_eq!(t.border, Some(Stroke::hairline(Color::BLACK)));
        // The cells let go: the colour goes to the table as before, no
        // cell takes it.
        let before = filled(&app);
        app.table_edit = None;
        app.apply_fill(Fill::Solid(Color::WHITE));
        assert_eq!(filled(&app), before);
    }

    /// Centre of cell (r, c).
    fn at(r: u32, c: u32) -> Point {
        Point::new(c as f64 * 30.0 + 15.0, 30.0 - r as f64 * 10.0 - 5.0)
    }

    fn table(app: &App) -> Table {
        app.selected_table().unwrap().1
    }

    fn cells(app: &App) -> Vec<(u32, u32)> {
        let mut c = app.table_edit.as_ref().unwrap().cells.clone();
        c.sort_unstable();
        c
    }

    /// #6801: the character outline of Properties (colour and width) on a
    /// cell being edited goes to the cell's characters, the selected ones
    /// or all of them; the borders of the table stay as they were.
    #[test]
    fn the_character_outline_in_a_cell_outlines_its_letters_not_the_borders() {
        use tracedraw_core::Color;
        let (mut app, id) = app_with_table();
        app.table_click(id, at(0, 0), false);
        app.cell_insert("Hello");
        let before = table(&app);
        let red = Color::rgb8(220, 0, 0);
        crate::ui::text_docker::cells_outline_color(&mut app, red);
        crate::ui::text_docker::cells_outline_width(&mut app, 0.5);
        let after = table(&app);
        let cell = &after.cells[after.cell_index(0, 0).unwrap()];
        assert!(!cell.text.is_empty());
        for sp in &cell.text {
            let o = sp.outline.as_ref().expect("the letters take an outline");
            assert_eq!(o.color, red, "{:?}", sp.text);
            assert!((o.width - 0.5).abs() < 1e-9, "{:?}", sp.text);
        }
        let strip = |t: &tracedraw_core::Table| {
            let mut t = t.clone();
            for c in &mut t.cells {
                c.text.clear();
            }
            t
        };
        assert_eq!(strip(&after), strip(&before), "the borders keep theirs");
        // Width 0 takes the letters' outline off.
        crate::ui::text_docker::cells_outline_width(&mut app, 0.0);
        let t = table(&app);
        let cell = &t.cells[t.cell_index(0, 0).unwrap()];
        assert!(cell.text.iter().all(|sp| sp.outline.as_ref().is_some_and(|o| o.width == 0.0)));
    }

    /// #5484: a drag inside a cell selects its characters (with the
    /// Table and the Text tool), leaving the cell it selects cells; a
    /// palette colour then goes to the selected characters, not to the
    /// cell, one undo step of its own.
    #[test]
    fn a_drag_in_a_cell_selects_its_characters_and_they_take_the_colour() {
        use tracedraw_core::{Color, Fill};
        let (mut app, id) = app_with_table();
        app.table_click(id, at(0, 0), false);
        app.cell_insert("Hello world");
        let y = at(0, 0).y;
        let from = app.cell_hit_char(Point::new(1.0, y)).expect("a character");
        let to = app.cell_hit_char(Point::new(12.0, y)).expect("a character");
        assert!(to > from, "the text runs past the drag");
        // The Table tool: press near the start, drag along the text.
        assert!(app.table_drag_begin(id, Point::new(1.0, y), 0.5));
        app.table_drag_to(Point::new(6.0, y));
        app.table_drag_to(Point::new(12.0, y));
        app.table_drag_end();
        let e = app.table_edit.clone().expect("editing");
        assert_eq!(e.cells, vec![(0, 0)]);
        assert_eq!(e.selection(), (from, to));
        let steps = app.engine.history_labels().0.len();
        let red = Color::rgb8(220, 0, 0);
        app.apply_fill(Fill::Solid(red));
        let t = table(&app);
        let cell = &t.cells[t.cell_index(0, 0).unwrap()];
        assert_eq!(cell.fill, None, "the cell keeps its fill");
        let mut i = 0;
        for sp in &cell.text {
            let n = sp.text.chars().count();
            let inside = i >= from && i + n <= to;
            let outside = i + n <= from || i >= to;
            if inside {
                assert_eq!(sp.fill, Some(Fill::Solid(red)), "{:?}", sp.text);
            } else {
                assert!(outside, "a span across the selection's edge");
                assert_ne!(sp.fill, Some(Fill::Solid(red)), "{:?}", sp.text);
            }
            i += n;
        }
        assert_eq!(app.engine.history_labels().0.len(), steps + 1);
        assert_eq!(app.engine.undo_label(), Some("Character Fill"));
        // A right click: their outline.
        app.apply_outline_color(Some(red));
        let t = table(&app);
        let cell = &t.cells[t.cell_index(0, 0).unwrap()];
        assert!(cell.text.iter().any(|sp| sp.outline.as_ref().is_some_and(|o| o.color == red)));
        assert_eq!(app.engine.undo_label(), Some("Character Outline"));
        // Leaving the cell, the drag selects cells as before.
        assert!(app.table_drag_begin(id, Point::new(1.0, y), 0.5));
        app.table_drag_to(at(1, 1));
        app.table_drag_end();
        assert_eq!(cells(&app), vec![(0, 0), (0, 1), (1, 0), (1, 1)]);
        assert!(!app.table_edit.as_ref().unwrap().has_selection());
        // The Text tool: a drag in a cell selects its characters too.
        app.tool = Tool::Text;
        app.table_text_drag_begin(id, Point::new(1.0, y));
        app.table_drag_to(Point::new(12.0, y));
        app.table_drag_end();
        let e = app.table_edit.clone().expect("editing");
        assert_eq!(e.cells, vec![(0, 0)]);
        assert_eq!(e.selection(), (from, to));
        assert!(app.palette_goes_to_cells());
    }

    #[test]
    fn drag_ctrl_and_shift_select_cells() {
        let (mut app, id) = app_with_table();
        assert!(app.table_drag_begin(id, at(0, 0), 0.5));
        app.table_drag_to(at(1, 2));
        app.table_drag_end();
        assert_eq!(
            cells(&app),
            vec![(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (1, 2)]
        );
        assert_eq!(app.table_edit.as_ref().unwrap().cells[0], (0, 0));
        // Dragging beyond the table takes the edge cells.
        assert!(app.table_drag_begin(id, at(2, 3), 0.5));
        app.table_drag_to(Point::new(500.0, 500.0));
        app.table_drag_end();
        assert_eq!(cells(&app), vec![(0, 3), (1, 3), (2, 3)]);
        // Ctrl+click adds and takes away a cell.
        app.table_click(id, at(0, 0), false);
        app.table_toggle_cell(id, at(2, 2));
        assert_eq!(cells(&app), vec![(0, 0), (2, 2)]);
        app.table_toggle_cell(id, at(0, 0));
        assert_eq!(cells(&app), vec![(2, 2)]);
        app.table_toggle_cell(id, at(2, 2));
        assert_eq!(cells(&app), vec![(2, 2)], "the last cell stays");
        // Shift+click: the block from the active cell.
        app.table_range_to(id, at(1, 0));
        assert_eq!(
            cells(&app),
            vec![(1, 0), (1, 1), (1, 2), (2, 0), (2, 1), (2, 2)]
        );
    }

    #[test]
    fn edge_pointers_select_rows_columns_and_everything() {
        let (mut app, id) = app_with_table();
        app.table_header_select(id, TableHit::RowHeader(1), false);
        assert_eq!(cells(&app), vec![(1, 0), (1, 1), (1, 2), (1, 3)]);
        app.table_header_select(id, TableHit::RowHeader(2), true);
        assert_eq!(cells(&app).len(), 8);
        app.table_header_select(id, TableHit::ColHeader(3), false);
        assert_eq!(cells(&app), vec![(0, 3), (1, 3), (2, 3)]);
        app.table_header_select(id, TableHit::Corner, false);
        assert_eq!(cells(&app).len(), 12);
        // Ctrl+A: the cell's text first, then every cell.
        app.table_click(id, at(0, 0), false);
        app.cell_insert("ab");
        app.table_select_all();
        assert_eq!(app.cell_selected_text(), "ab");
        assert_eq!(cells(&app), vec![(0, 0)]);
        app.table_select_all();
        assert_eq!(cells(&app).len(), 12);
    }

    #[test]
    fn tab_options_insert_a_tab_or_go_down_the_columns() {
        let (mut app, id) = app_with_table();
        app.table_click(id, at(0, 0), false);
        app.table_tab(false, false);
        assert_eq!(cells(&app), vec![(0, 1)]);
        app.settings.table.tab_by_columns = true;
        app.table_tab(false, false);
        assert_eq!(cells(&app), vec![(1, 1)]);
        app.table_tab(true, false);
        assert_eq!(cells(&app), vec![(0, 1)]);
        app.settings.table.tab_inserts_tab = true;
        app.table_tab(false, false);
        assert_eq!(app.cell_text(), "\t");
        app.table_tab(false, true);
        assert_eq!(cells(&app), vec![(1, 1)], "Ctrl+Tab still moves on");
    }

    #[test]
    fn dragging_lines_resizes_and_undoes_in_one_step() {
        let (mut app, id) = app_with_table();
        // The line between columns 0 and 1 at x = 30.
        assert!(app.table_drag_begin(id, Point::new(30.2, 15.0), 0.5));
        app.table_drag_to(Point::new(40.0, 15.0));
        app.table_drag_end();
        let t = table(&app);
        assert!((t.col_widths[0] - 39.8).abs() < 1e-9, "{:?}", t.col_widths);
        assert!((t.col_widths[1] - 20.2).abs() < 1e-9);
        assert!((t.rect.width() - 120.0).abs() < 1e-9);
        // The bottom edge grows the last row downwards; the top stays.
        assert!(app.table_drag_begin(id, Point::new(50.0, 0.1), 0.5));
        app.table_drag_to(Point::new(50.0, -4.9));
        app.table_drag_end();
        let t = table(&app);
        assert!(
            (t.row_heights[2] - 15.0).abs() < 1e-9,
            "{:?}",
            t.row_heights
        );
        assert!((t.rect.y1 - 30.0).abs() < 1e-9);
        app.engine.undo().unwrap();
        app.engine.undo().unwrap();
        assert_eq!(table(&app).col_widths, vec![30.0; 4]);
    }

    #[test]
    fn selected_rows_and_columns_move_by_dragging() {
        let (mut app, id) = app_with_table();
        app.table_click(id, at(0, 0), false);
        app.cell_insert("first");
        app.table_header_select(id, TableHit::RowHeader(0), false);
        assert_eq!(app.table_selected_rows(id, &table(&app)), Some((0, 1)));
        assert!(app.table_drag_begin(id, at(0, 1), 0.5));
        // Drop on the bottom edge.
        app.table_drag_to(Point::new(45.0, 0.5));
        app.table_drag_end();
        let t = table(&app);
        let moved = t.cells.iter().find(|c| !c.text.is_empty()).unwrap();
        assert_eq!((moved.row, moved.col), (2, 0));
        assert_eq!(cells(&app), vec![(2, 0), (2, 1), (2, 2), (2, 3)]);
        // A column goes to the far left.
        app.table_header_select(id, TableHit::ColHeader(0), false);
        assert!(app.table_drag_begin(id, at(1, 0), 0.5));
        app.table_drag_to(Point::new(119.0, 15.0));
        app.table_drag_end();
        let t = table(&app);
        let moved = t.cells.iter().find(|c| !c.text.is_empty()).unwrap();
        assert_eq!((moved.row, moved.col), (2, 3));
    }

    #[test]
    fn bar_size_insert_n_and_split_n_follow_the_selection() {
        let (mut app, id) = app_with_table();
        app.table_header_select(id, TableHit::ColHeader(1), false);
        app.table_header_select(id, TableHit::ColHeader(2), true);
        assert_eq!(app.table_cell_size(), Some((60.0, 30.0)));
        app.table_set_cell_size(Some(80.0), None);
        let t = table(&app);
        assert_eq!(t.col_widths, vec![30.0, 40.0, 40.0, 30.0]);
        assert!((t.rect.width() - 140.0).abs() < 1e-9);
        // Two columns selected: Insert Column Right adds two.
        assert_eq!(app.table_selection_extent(), (3, 2));
        app.table_insert_cols(2, true);
        assert_eq!(table(&app).cols(), 6);
        // Above the selection: the selection moves down with its cells.
        app.table_click(id, at(1, 0), false);
        app.table_insert_rows(3, false);
        assert_eq!(table(&app).rows(), 6);
        assert_eq!(cells(&app), vec![(4, 0)]);
        // Split the active cell into three columns.
        app.table_split(false, 3);
        let t = table(&app);
        assert_eq!(t.cols(), 8);
        assert!(t.cell_index(4, 2).is_some());
        // Distribute just the selected rows.
        app.table_header_select(id, TableHit::RowHeader(0), false);
        app.table_header_select(id, TableHit::RowHeader(1), true);
        app.table_set_cell_size(None, Some(30.0));
        app.table_distribute(true);
        let t = table(&app);
        assert!((t.row_heights[0] - 15.0).abs() < 1e-9 && (t.row_heights[1] - 15.0).abs() < 1e-9);
    }

    #[test]
    fn fill_borders_margins_and_spacing_of_selected_cells() {
        let (mut app, id) = app_with_table();
        assert!(!{
            app.table_edit = None;
            app.table_set_cell_fill(Some(Fill::Solid(tracedraw_core::Color::WHITE)))
        });
        app.table_click(id, at(0, 0), false);
        app.table_toggle_cell(id, at(1, 1));
        let red = Fill::Solid(tracedraw_core::Color::rgb8(200, 0, 0));
        assert!(app.table_set_cell_fill(Some(red.clone())));
        let t = table(&app);
        let fills: Vec<_> = t.cells.iter().filter(|c| c.fill.is_some()).collect();
        assert_eq!(fills.len(), 2);
        assert_eq!(app.table_active_fill(), Some(red));
        // A palette click with the Table tool fills the selected cells.
        app.apply_fill(Fill::Solid(tracedraw_core::Color::rgb8(0, 0, 200)));
        let t = table(&app);
        assert_eq!(t.cell_fill, Fill::None, "the table's fill is untouched");
        assert!(t
            .cells
            .iter()
            .filter(|c| c.fill.is_some())
            .all(|c| c.fill == Some(Fill::Solid(tracedraw_core::Color::rgb8(0, 0, 200)))));
        // Top borders of the selection only.
        app.table_ui.border_set = BorderSet::Top;
        let mut s = Stroke::hairline(tracedraw_core::Color::rgb8(0, 120, 0));
        s.width = 0.7;
        app.table_apply_borders(Some(s.clone()));
        let t = table(&app);
        let c = &t.cells[t.cell_index(0, 0).unwrap()];
        assert_eq!(c.borders.top, EdgeBorder::Stroke(Box::new(s.clone())));
        assert_eq!(c.borders.bottom, EdgeBorder::Table);
        assert_eq!(app.table_shown_border(), Some(s));
        app.table_set_margins(tracedraw_core::CellMargins {
            left: 2.0,
            right: f64::NAN,
            top: 1.0,
            bottom: 0.5,
        });
        let t = table(&app);
        assert_eq!(t.margins.unwrap().right, 0.0);
        app.table_set_spacing(Some([1.0, 2.0]));
        assert_eq!(table(&app).spacing, Some([1.0, 2.0]));
        // Every one of these is a single undo step.
        for _ in 0..5 {
            app.engine.undo().unwrap();
        }
        let t = table(&app);
        assert!(t
            .cells
            .iter()
            .all(|c| c.fill.is_none() && c.borders.is_default()));
    }

    /// #5744: with the caret in a cell the bar's text fields show the
    /// font and size of the text there, each cell its own, and follow
    /// the caret into a part of the cell set in another size; an empty
    /// cell leaves them.
    #[test]
    fn the_text_fields_show_the_text_at_the_caret_of_a_cell() {
        let (mut app, id) = app_with_table();
        app.table_click(id, at(0, 0), false);
        app.cell_insert("one");
        app.text_size_pt = 30.0;
        app.text_bold = true;
        app.apply_text_style();
        app.table_next_cell(false);
        app.cell_insert("two");
        app.text_size_pt = 9.0;
        app.text_bold = false;
        app.apply_text_style();
        // Back in the first cell the fields are still those of the second.
        app.table_click(id, at(0, 0), false);
        assert!((app.text_size_pt - 9.0).abs() < 1e-9);
        app.sync_text_bar_from_cell();
        assert!((app.text_size_pt - 30.0).abs() < 1e-9, "{}", app.text_size_pt);
        assert!(app.text_bold);
        app.table_click(id, at(0, 1), false);
        app.sync_text_bar_from_cell();
        assert!((app.text_size_pt - 9.0).abs() < 1e-9 && !app.text_bold);
        // A size set in the bar is not read back over until the cell,
        // the caret or the drawing changes.
        app.text_size_pt = 14.0;
        app.sync_text_bar_from_cell();
        assert!((app.text_size_pt - 14.0).abs() < 1e-9);
        // An empty cell leaves the fields.
        app.table_click(id, at(1, 0), false);
        app.sync_text_bar_from_cell();
        assert!((app.text_size_pt - 14.0).abs() < 1e-9);
    }

    #[test]
    fn text_style_reaches_every_selected_cell() {
        let (mut app, id) = app_with_table();
        app.table_click(id, at(0, 0), false);
        app.cell_insert("one");
        app.table_next_cell(false);
        app.cell_insert("two");
        app.table_click(id, at(0, 0), false);
        app.table_range_to(id, at(0, 1));
        app.text_bold = true;
        app.text_size_pt = 30.0;
        app.text_align = tracedraw_core::TextAlign::Center;
        app.apply_text_style();
        let t = table(&app);
        for c in [(0, 0), (0, 1)] {
            let cell = &t.cells[t.cell_index(c.0, c.1).unwrap()];
            assert!(cell
                .text
                .iter()
                .all(|s| s.bold && (s.size_pt - 30.0).abs() < 1e-9));
            assert_eq!(cell.align, tracedraw_core::TextAlign::Center);
        }
        // The Text docker's span edits go to the cells as well.
        crate::ui::text_docker::edit_spans(&mut app, |s| s.italic = true);
        let t = table(&app);
        assert!(t
            .cells
            .iter()
            .filter(|c| !c.text.is_empty())
            .all(|c| c.text.iter().all(|s| s.italic)));
        assert!(app.active_cell_text_shape().is_some());
    }

    /// #6172: the alignment buttons of the text bar line the text up in
    /// the cells being edited (centred, right, justified), and the table
    /// draws it so; one undo step takes it back.
    #[test]
    fn alignment_buttons_line_up_the_text_of_the_edited_cells() {
        use tracedraw_core::TextAlign;
        let (mut app, id) = app_with_table();
        app.table_click(id, at(0, 0), false);
        app.cell_insert("one");
        assert!(app.has_text_target());
        let drawn = |app: &App| {
            let s = app.doc().find_shape(id).expect("table");
            s.expand(&[])
                .into_iter()
                .find_map(|s| match &s.kind {
                    ShapeKind::Text { align, .. } => Some(*align),
                    _ => None,
                })
        };
        assert_eq!(drawn(&app), Some(TextAlign::Left));
        app.apply_text_align(TextAlign::Center);
        let t = table(&app);
        assert_eq!(t.cells[t.cell_index(0, 0).unwrap()].align, TextAlign::Center);
        assert_eq!(drawn(&app), Some(TextAlign::Center));
        app.apply_text_align(TextAlign::Right);
        assert_eq!(drawn(&app), Some(TextAlign::Right));
        app.undo();
        assert_eq!(drawn(&app), Some(TextAlign::Center));
    }

    /// #3859: the text of a table cell centres from top to bottom with
    /// the vertical alignment of the text bar (Align within Frame); the
    /// table draws it there, and it is kept in the file.
    #[test]
    fn cell_text_aligns_vertically() {
        let (mut app, id) = app_with_table();
        app.table_click(id, at(0, 0), false);
        app.cell_insert("one");
        let top = |app: &App| {
            let s = app.doc().find_shape(id).expect("table");
            s.expand(&[])
                .into_iter()
                .find(|s| matches!(s.kind, ShapeKind::Text { .. }))
                .and_then(|s| match &s.kind {
                    ShapeKind::Text { para, .. } => Some(para.vertical_align),
                    _ => None,
                })
        };
        assert_eq!(top(&app), Some(tracedraw_core::VerticalAlign::Top));
        assert_eq!(
            app.frame_text_vertical_align(),
            Some(tracedraw_core::VerticalAlign::Top)
        );
        app.set_frame_text_vertical_align(tracedraw_core::VerticalAlign::Center);
        let t = table(&app);
        assert_eq!(
            t.cells[t.cell_index(0, 0).unwrap()].valign,
            tracedraw_core::VerticalAlign::Center
        );
        assert_eq!(top(&app), Some(tracedraw_core::VerticalAlign::Center));
        assert_eq!(
            app.frame_text_vertical_align(),
            Some(tracedraw_core::VerticalAlign::Center)
        );
        let json = serde_json::to_string(&t).expect("json");
        assert!(json.contains("\"valign\":\"center\""), "{json}");
        let back: tracedraw_core::Table = serde_json::from_str(&json).expect("read");
        assert_eq!(back, t);
        app.undo();
        assert_eq!(top(&app), Some(tracedraw_core::VerticalAlign::Top));
    }

    /// Pointing at a size or a font in a list while typing in a cell shows
    /// it on the cell's text and, when the pointer leaves, the table is
    /// there as it was with its text (#4102: the table and everything
    /// drawn before it went, and did not come back).
    #[test]
    fn a_font_preview_while_typing_in_a_cell_leaves_the_table() {
        let (mut app, id) = app_with_table();
        app.table_click(id, at(1, 1), false);
        app.cell_insert("abc");
        let before = table(&app);
        let size = app.text_size_pt;
        app.preview_text("size", Some(crate::ui::font_list::LiveText::Size(size * 3.0)));
        app.preview_text("size", None);
        assert!(app.doc().find_shape(id).is_some(), "the table is there");
        assert_eq!(table(&app), before);
        assert_eq!(app.cell_text(), "abc");
        // A size picked for real changes the cell, and one undo takes it back.
        app.text_size_pt = size * 3.0;
        app.apply_text_style();
        assert!(app.doc().find_shape(id).is_some());
        assert_eq!(app.cell_text(), "abc");
    }
}

/// Carry what changed in a table's look from `before` to `after` over to
/// `other` (#5558): the table's border, cell fill, margins, separated
/// borders and rounding where they changed, and the cells' borders and
/// fills that changed, in the cell of the same row and column; a change
/// every cell got alike goes to every cell of `other` (a month of six
/// weeks gets it in its last row too). Text, sizes, rows and columns
/// stay as they are.
pub fn copy_table_look(before: &Table, after: &Table, other: &mut Table) {
    if before.border != after.border {
        other.border = after.border.clone();
    }
    if before.cell_fill != after.cell_fill {
        other.cell_fill = after.cell_fill.clone();
    }
    if before.padding != after.padding {
        other.padding = after.padding;
    }
    if before.margins != after.margins {
        other.margins = after.margins;
    }
    if before.spacing != after.spacing {
        other.spacing = after.spacing;
    }
    if before.rounding != after.rounding {
        other.rounding = after.rounding;
    }
    let pairs: Vec<(&tracedraw_core::TableCell, &tracedraw_core::TableCell)> = before
        .cells
        .iter()
        .filter_map(|b| {
            let a = after
                .cells
                .iter()
                .find(|a| a.row == b.row && a.col == b.col)?;
            Some((b, a))
        })
        .collect();
    let borders: Vec<_> = pairs.iter().filter(|(b, a)| b.borders != a.borders).collect();
    let fills: Vec<_> = pairs.iter().filter(|(b, a)| b.fill != a.fill).collect();
    let all = |changed: usize| changed == pairs.len() && changed > 0;
    if all(borders.len()) && borders.iter().all(|(_, a)| a.borders == borders[0].1.borders) {
        for c in other.cells.iter_mut() {
            c.borders = borders[0].1.borders.clone();
        }
    } else {
        for (_, a) in &borders {
            if let Some(c) = other.cells.iter_mut().find(|c| c.row == a.row && c.col == a.col) {
                c.borders = a.borders.clone();
            }
        }
    }
    if all(fills.len()) && fills.iter().all(|(_, a)| a.fill == fills[0].1.fill) {
        for c in other.cells.iter_mut() {
            c.fill = fills[0].1.fill.clone();
        }
    } else {
        for (_, a) in &fills {
            if let Some(c) = other.cells.iter_mut().find(|c| c.row == a.row && c.col == a.col) {
                c.fill = a.fill.clone();
            }
        }
    }
}

#[cfg(test)]
mod many_tables_tests {
    use super::*;
    use crate::ui::calendar::Calendar;

    fn month_tables(app: &App) -> Vec<Table> {
        let mut out = Vec::new();
        for id in app.many_tables().unwrap_or_default() {
            if let Some(ShapeKind::Table(t)) = app.doc().find_shape(id).map(|s| &s.kind) {
                out.push(t.clone());
            }
        }
        out
    }

    /// #5558: a year calendar selected, with the option on, takes a table
    /// style, a border and separated borders in all twelve months at
    /// once, each in one undo step; with the option off nothing is a
    /// table target.
    #[test]
    fn a_calendar_takes_table_settings_in_every_month() {
        let mut app = App::headless();
        let cal = Calendar {
            year: 2027,
            month: 0,
            ..Default::default()
        };
        app.insert_calendar(&cal).expect("a calendar");
        assert!(app.many_tables().is_none(), "off at first");
        assert!(app.table_target().is_none());
        app.settings.table_style_many = true;
        assert_eq!(app.many_tables().map(|v| v.len()), Some(12));
        assert!(app.table_target().is_some());

        let red = Stroke::new(tracedraw_core::Color::rgb8(255, 0, 0), 0.7);
        app.table_apply_borders(Some(red.clone()));
        assert!(month_tables(&app).iter().all(|t| t.border.as_ref() == Some(&red)));
        app.table_set_spacing(Some([1.0, 1.5]));
        assert!(month_tables(&app).iter().all(|t| t.spacing == Some([1.0, 1.5])));
        app.engine.undo().expect("undo");
        assert!(month_tables(&app).iter().all(|t| t.spacing.is_none()), "one step");

        let tpl = &crate::table_templates::TEMPLATES[1];
        app.table_apply_template(tpl);
        let tables = month_tables(&app);
        for t in &tables {
            let mut want = t.clone();
            (tpl.apply)(&mut want);
            assert_eq!(t.cells.iter().map(|c| &c.fill).collect::<Vec<_>>(), want.cells.iter().map(|c| &c.fill).collect::<Vec<_>>());
        }
    }

    /// The cells' own borders changed alike in every cell go to every
    /// cell of a taller month; the text stays.
    #[test]
    fn a_change_in_every_cell_reaches_the_extra_row() {
        let small = Table::new(tracedraw_core::geometry::Rect::new(0.0, 0.0, 70.0, 50.0), 5, 7, None);
        let mut after = small.clone();
        let edge = tracedraw_core::table::EdgeBorder::None;
        let all = after.all_cells();
        after.apply_borders(&all, BorderSet::All, edge);
        let mut tall = Table::new(tracedraw_core::geometry::Rect::new(0.0, 0.0, 70.0, 60.0), 6, 7, None);
        tall.cells[40].text = vec![tracedraw_core::TextSpan::new("31", "Arial", 9.0)];
        copy_table_look(&small, &after, &mut tall);
        let want = &after.cells[0].borders;
        assert!(tall.cells.iter().all(|c| &c.borders == want));
        assert_eq!(tall.cells[40].text[0].text, "31");
    }
}
