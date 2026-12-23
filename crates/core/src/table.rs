//! Table model operations: per-edge cell borders, cell margins, separated
//! borders, inserting several rows or columns, splitting cells into N,
//! moving rows and columns, resizing by their dividing lines and hit
//! testing those lines. The app turns each edit into one `SetShapeKind`
//! command, so all of it undoes as one step.

use crate::document::{Table, TableCell, TextAlign, VerticalAlign};
use crate::geometry::{Affine, BezPath, Point, Rect};
use crate::style::Stroke;
use serde::{Deserialize, Serialize};

/// Smallest row height or column width a drag or a split leaves, mm.
pub const MIN_CELL: f64 = 1.0;

/// One side of a cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CellSide {
    Top,
    Right,
    Bottom,
    Left,
}

impl CellSide {
    pub const ALL: [CellSide; 4] = [
        CellSide::Top,
        CellSide::Right,
        CellSide::Bottom,
        CellSide::Left,
    ];

    pub fn opposite(self) -> CellSide {
        match self {
            CellSide::Top => CellSide::Bottom,
            CellSide::Bottom => CellSide::Top,
            CellSide::Left => CellSide::Right,
            CellSide::Right => CellSide::Left,
        }
    }

    fn horizontal(self) -> bool {
        matches!(self, CellSide::Top | CellSide::Bottom)
    }
}

/// The border on one side of a cell.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub enum EdgeBorder {
    /// The table's border (`Table::border`).
    #[default]
    Table,
    /// No border on this side.
    None,
    /// This side's own outline.
    Stroke(Box<Stroke>),
}

impl EdgeBorder {
    fn is_table(&self) -> bool {
        matches!(self, EdgeBorder::Table)
    }
}

/// The borders of a cell's four sides.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CellBorders {
    pub top: EdgeBorder,
    pub right: EdgeBorder,
    pub bottom: EdgeBorder,
    pub left: EdgeBorder,
}

impl CellBorders {
    pub fn is_default(&self) -> bool {
        *self == CellBorders::default()
    }

    pub fn side(&self, s: CellSide) -> &EdgeBorder {
        match s {
            CellSide::Top => &self.top,
            CellSide::Right => &self.right,
            CellSide::Bottom => &self.bottom,
            CellSide::Left => &self.left,
        }
    }

    pub fn side_mut(&mut self, s: CellSide) -> &mut EdgeBorder {
        match s {
            CellSide::Top => &mut self.top,
            CellSide::Right => &mut self.right,
            CellSide::Bottom => &mut self.bottom,
            CellSide::Left => &mut self.left,
        }
    }
}

/// Space between a cell's edge and its text, per side, mm.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CellMargins {
    pub left: f64,
    pub right: f64,
    pub top: f64,
    pub bottom: f64,
}

impl CellMargins {
    pub fn uniform(v: f64) -> Self {
        CellMargins {
            left: v,
            right: v,
            top: v,
            bottom: v,
        }
    }
}

/// Which borders of the selected cells a border change applies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BorderSet {
    #[default]
    All,
    Outside,
    Inside,
    Top,
    Bottom,
    Left,
    Right,
    InnerHorizontal,
    InnerVertical,
}

impl BorderSet {
    pub const ALL: [BorderSet; 9] = [
        BorderSet::All,
        BorderSet::Outside,
        BorderSet::Inside,
        BorderSet::Top,
        BorderSet::Bottom,
        BorderSet::Left,
        BorderSet::Right,
        BorderSet::InnerHorizontal,
        BorderSet::InnerVertical,
    ];

    /// i18n key of the choice's name.
    pub fn key(self) -> &'static str {
        match self {
            BorderSet::All => "table.borders_all",
            BorderSet::Outside => "table.borders_outside",
            BorderSet::Inside => "table.borders_inside",
            BorderSet::Top => "table.borders_top",
            BorderSet::Bottom => "table.borders_bottom",
            BorderSet::Left => "table.borders_left",
            BorderSet::Right => "table.borders_right",
            BorderSet::InnerHorizontal => "table.borders_inner_h",
            BorderSet::InnerVertical => "table.borders_inner_v",
        }
    }

    /// Whether the side `s` of a selected cell is in the set; `outer`
    /// tells whether that side lies on the selection's outline.
    fn takes(self, s: CellSide, outer: bool) -> bool {
        match self {
            BorderSet::All => true,
            BorderSet::Outside => outer,
            BorderSet::Inside => !outer,
            BorderSet::Top => outer && s == CellSide::Top,
            BorderSet::Bottom => outer && s == CellSide::Bottom,
            BorderSet::Left => outer && s == CellSide::Left,
            BorderSet::Right => outer && s == CellSide::Right,
            BorderSet::InnerHorizontal => !outer && s.horizontal(),
            BorderSet::InnerVertical => !outer && !s.horizontal(),
        }
    }
}

/// Which corners of a table are rounded (#4688).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum RoundCorners {
    /// The four outer corners of the table.
    #[default]
    Outer,
    /// The top left and top right corners.
    Top,
    /// The bottom left and bottom right corners.
    Bottom,
    /// Every cell's box: with separated borders the cells stand apart,
    /// with shared borders they touch.
    Cells,
}

impl RoundCorners {
    pub const ALL: [RoundCorners; 4] = [
        RoundCorners::Outer,
        RoundCorners::Top,
        RoundCorners::Bottom,
        RoundCorners::Cells,
    ];

    pub fn key(self) -> &'static str {
        match self {
            RoundCorners::Outer => "table.round_outer",
            RoundCorners::Top => "table.round_top",
            RoundCorners::Bottom => "table.round_bottom",
            RoundCorners::Cells => "table.round_cells",
        }
    }

    /// Whether each table corner is rounded: top left, top right,
    /// bottom left, bottom right.
    fn table_corners(self) -> [bool; 4] {
        match self {
            RoundCorners::Outer => [true; 4],
            RoundCorners::Top => [true, true, false, false],
            RoundCorners::Bottom => [false, false, true, true],
            RoundCorners::Cells => [false; 4],
        }
    }
}

/// Rounded corners of a table: the radius, mm, and which corners.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TableRounding {
    pub radius: f64,
    #[serde(default)]
    pub corners: RoundCorners,
}

/// Largest corner radius a table takes, mm.
pub const MAX_TABLE_RADIUS: f64 = 200.0;

/// The handle length of a cubic drawing a quarter circle, as a share of
/// the radius.
const QUARTER: f64 = 0.552_284_749_8;

/// A quarter circle from `a` to `b` round the corner point `corner`.
fn quarter(p: &mut BezPath, a: Point, corner: Point, b: Point) {
    p.move_to(a);
    p.curve_to(
        a + (corner - a) * QUARTER,
        b + (corner - b) * QUARTER,
        b,
    );
}

/// The outline of `r` with the corner radii `[tl, tr, bl, br]` (top is
/// +y), clockwise from the top left.
pub fn rounded_box(r: Rect, radii: [f64; 4]) -> BezPath {
    let [tl, tr, bl, br] = radii.map(|v| v.max(0.0).min(r.width() / 2.0).min(r.height() / 2.0));
    let mut p = BezPath::new();
    p.move_to((r.x0 + tl, r.y1));
    p.line_to((r.x1 - tr, r.y1));
    if tr > 0.0 {
        let (a, c, b) = (Point::new(r.x1 - tr, r.y1), Point::new(r.x1, r.y1), Point::new(r.x1, r.y1 - tr));
        p.curve_to(a + (c - a) * QUARTER, b + (c - b) * QUARTER, b);
    }
    p.line_to((r.x1, r.y0 + br));
    if br > 0.0 {
        let (a, c, b) = (Point::new(r.x1, r.y0 + br), Point::new(r.x1, r.y0), Point::new(r.x1 - br, r.y0));
        p.curve_to(a + (c - a) * QUARTER, b + (c - b) * QUARTER, b);
    }
    p.line_to((r.x0 + bl, r.y0));
    if bl > 0.0 {
        let (a, c, b) = (Point::new(r.x0 + bl, r.y0), Point::new(r.x0, r.y0), Point::new(r.x0, r.y0 + bl));
        p.curve_to(a + (c - a) * QUARTER, b + (c - b) * QUARTER, b);
    }
    p.line_to((r.x0, r.y1 - tl));
    if tl > 0.0 {
        let (a, c, b) = (Point::new(r.x0, r.y1 - tl), Point::new(r.x0, r.y1), Point::new(r.x0 + tl, r.y1));
        p.curve_to(a + (c - a) * QUARTER, b + (c - b) * QUARTER, b);
    }
    p.close_path();
    p
}

/// The path of the stroke `s` in `groups`, added when missing.
fn group(groups: &mut Vec<(Stroke, BezPath)>, s: Stroke) -> &mut BezPath {
    let i = match groups.iter().position(|(g, _)| *g == s) {
        Some(i) => i,
        None => {
            groups.push((s, BezPath::new()));
            groups.len() - 1
        }
    };
    &mut groups[i].1
}

/// What lies under the pointer near a table, for the Table tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableHit {
    /// Just outside the top-left corner: every cell.
    Corner,
    /// Just left of row `r`: that row.
    RowHeader(u32),
    /// Just above column `c`: that column.
    ColHeader(u32),
    /// The vertical line at the right of column `k - 1` (1..=cols).
    ColLine(u32),
    /// The horizontal line under row `k - 1` (1..=rows).
    RowLine(u32),
}

pub fn blank_cell(row: u32, col: u32) -> TableCell {
    TableCell {
        row,
        col,
        row_span: 1,
        col_span: 1,
        text: Vec::new(),
        fill: None,
        align: TextAlign::Left,
        borders: CellBorders::default(),
        valign: VerticalAlign::Top,
        graphic: None,
    }
}

/// How a cell's graphic takes the room inside the cell's margins (#4919).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum CellFit {
    /// As large as it fits, its proportions kept.
    #[default]
    Fit,
    /// Stretched to fill the room.
    Stretch,
    /// At its own size (cut by nothing: it may stand out of the cell).
    Original,
}

/// A picture or drawing that belongs to a table cell (#4919): it moves,
/// scales and turns with the table and follows its cell when rows and
/// columns change.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CellGraphic {
    /// The object as it was put in, in its own place; only its box
    /// matters, the cell decides where it is drawn.
    pub shape: crate::Shape,
    #[serde(default)]
    pub fit: CellFit,
}

impl CellGraphic {
    /// The object placed in `room` (the cell inside its margins, table
    /// space) as `fit` and the alignments say. `None` when it has no size.
    pub fn placed(&self, room: Rect, align: TextAlign, valign: VerticalAlign) -> Option<crate::Shape> {
        let b = self.shape.bounds();
        let (w, h) = (b.width(), b.height());
        if !(w.is_finite() && h.is_finite() && w > 1e-9 && h > 1e-9) {
            return None;
        }
        let (rw, rh) = (room.width().max(0.0), room.height().max(0.0));
        let (sx, sy) = match self.fit {
            CellFit::Fit => {
                let k = (rw / w).min(rh / h);
                (k, k)
            }
            CellFit::Stretch => (rw / w, rh / h),
            CellFit::Original => (1.0, 1.0),
        };
        if !(sx > 1e-9 && sy > 1e-9) {
            return None;
        }
        let (nw, nh) = (w * sx, h * sy);
        let x = match align {
            TextAlign::Center => room.x0 + (rw - nw) / 2.0,
            TextAlign::Right => room.x1 - nw,
            _ => room.x0,
        };
        // Table space has y up: the top is y1.
        let y = match valign {
            VerticalAlign::Center => room.y0 + (rh - nh) / 2.0,
            VerticalAlign::Bottom => room.y0,
            _ => room.y1 - nh,
        };
        let t = Affine::translate((x, y)) * Affine::scale_non_uniform(sx, sy) * Affine::translate((-b.x0, -b.y0));
        let mut s = self.shape.clone();
        s.transform_by(t);
        Some(s)
    }
}

/// Whether a cell's text sits at its top, as cells were before they
/// could align it otherwise (not written to files).
pub fn is_top(v: &VerticalAlign) -> bool {
    *v == VerticalAlign::Top
}

// Keep tiny selections allocation-free. For larger selections, use one bit
// per grid position only when it costs at most as much as the coordinates.
const SMALL_SELECTION: usize = 32;

enum CellSelection {
    Dense { cols: usize, bits: Vec<u64> },
    Sparse(std::collections::HashSet<(u32, u32)>),
}

impl CellSelection {
    fn new(t: &Table, cells: &[(u32, u32)]) -> Self {
        let cols = t.col_widths.len();
        let rows = t.row_heights.len();
        if let Some(size) = rows.checked_mul(cols).filter(|size| {
            size.div_ceil(64) <= cells.len()
                && cells
                    .iter()
                    .all(|&(r, c)| (r as usize) < rows && (c as usize) < cols)
        }) {
            let mut bits = vec![0; size.div_ceil(64)];
            for &(r, c) in cells {
                let i = r as usize * cols + c as usize;
                if let Some(word) = bits.get_mut(i / 64) {
                    *word |= 1 << (i % 64);
                }
            }
            return Self::Dense { cols, bits };
        }
        Self::Sparse(cells.iter().copied().collect())
    }

    // Extents use the first matching anchor, like cell_index. Painting
    // visits every matching cell, even if a file repeats an anchor.
    fn matches(&mut self, cell: &TableCell, consume: bool) -> bool {
        let key = (cell.row, cell.col);
        match self {
            Self::Sparse(set) if consume => set.remove(&key),
            Self::Sparse(set) => set.contains(&key),
            Self::Dense { cols, bits } => {
                let col = cell.col as usize;
                let Some(i) = (cell.row as usize)
                    .checked_mul(*cols)
                    .and_then(|i| i.checked_add(col))
                    .filter(|_| col < *cols)
                else {
                    return false;
                };
                let Some(word) = bits.get_mut(i / 64) else {
                    return false;
                };
                let mask = 1 << (i % 64);
                let found = *word & mask != 0;
                if consume {
                    *word &= !mask;
                }
                found
            }
        }
    }
}

fn offsets(sizes: &[f64], origin: f64, sign: f64) -> Vec<f64> {
    let mut sum = -0.0;
    std::iter::once(origin + sign * sum)
        .chain(sizes.iter().map(|&size| {
            sum += size;
            origin + sign * sum
        }))
        .collect()
}

fn grid_rect(x: &[f64], y: &[f64], c: &TableCell) -> Option<Rect> {
    Some(Rect::new(
        *x.get(c.col as usize)?,
        *y.get(c.row.checked_add(c.row_span)? as usize)?,
        *x.get(c.col.checked_add(c.col_span)? as usize)?,
        *y.get(c.row as usize)?,
    ))
}

impl Table {
    /// The cells' texts as rows (#4146, #4143): a merged cell's text in
    /// its first row and column, the grid positions it covers empty.
    pub fn text_rows(&self) -> Vec<Vec<String>> {
        let mut rows = vec![vec![String::new(); self.cols() as usize]; self.rows() as usize];
        for c in &self.cells {
            if let Some(slot) = rows
                .get_mut(c.row as usize)
                .and_then(|r| r.get_mut(c.col as usize))
            {
                *slot = c.text.iter().map(|s| s.text.as_str()).collect();
            }
        }
        rows
    }

    /// Index of the cell anchored at (row, col).
    pub fn cell_index(&self, row: u32, col: u32) -> Option<usize> {
        self.cells.iter().position(|c| c.row == row && c.col == col)
    }

    /// The anchor (top-left grid position) of the cell covering a grid
    /// position.
    pub fn anchor_of(&self, row: u32, col: u32) -> Option<(u32, u32)> {
        self.cells
            .iter()
            .find(|c| {
                row >= c.row && row < c.row + c.row_span && col >= c.col && col < c.col + c.col_span
            })
            .map(|c| (c.row, c.col))
    }

    /// The cells of the rectangular block spanned by two cells, grown until
    /// no merged cell sticks out of it; anchors in row-major order.
    pub fn block_cells(&self, a: (u32, u32), b: (u32, u32)) -> Vec<(u32, u32)> {
        let (mut r0, mut r1) = (a.0.min(b.0), a.0.max(b.0));
        let (mut c0, mut c1) = (a.1.min(b.1), a.1.max(b.1));
        // Take in the far ends of the corner cells.
        for (r, c) in [a, b] {
            if let Some(cell) = self.cell_index(r, c).and_then(|i| self.cells.get(i)) {
                r1 = r1.max(cell.row + cell.row_span - 1);
                c1 = c1.max(cell.col + cell.col_span - 1);
            }
        }
        loop {
            let mut grown = false;
            for c in &self.cells {
                let (cr1, cc1) = (c.row + c.row_span - 1, c.col + c.col_span - 1);
                let meets = c.row <= r1 && cr1 >= r0 && c.col <= c1 && cc1 >= c0;
                if !meets {
                    continue;
                }
                if c.row < r0 || cr1 > r1 || c.col < c0 || cc1 > c1 {
                    r0 = r0.min(c.row);
                    r1 = r1.max(cr1);
                    c0 = c0.min(c.col);
                    c1 = c1.max(cc1);
                    grown = true;
                }
            }
            if !grown {
                break;
            }
        }
        let mut out: Vec<(u32, u32)> = self
            .cells
            .iter()
            .filter(|c| c.row >= r0 && c.row <= r1 && c.col >= c0 && c.col <= c1)
            .map(|c| (c.row, c.col))
            .collect();
        out.sort_unstable();
        out
    }

    /// Every cell, row-major.
    pub fn all_cells(&self) -> Vec<(u32, u32)> {
        let mut out: Vec<(u32, u32)> = self.cells.iter().map(|c| (c.row, c.col)).collect();
        out.sort_unstable();
        out
    }

    /// First and last grid row and column the cells cover.
    pub fn span_of(&self, cells: &[(u32, u32)]) -> Option<(u32, u32, u32, u32)> {
        let mut out: Option<(u32, u32, u32, u32)> = None;
        let mut include = |cell: &TableCell| {
            let (r1, c1) = (cell.row + cell.row_span - 1, cell.col + cell.col_span - 1);
            out = Some(match out {
                None => (cell.row, r1, cell.col, c1),
                Some((a, b, x, y)) => (a.min(cell.row), b.max(r1), x.min(cell.col), y.max(c1)),
            });
        };
        if cells.len() <= SMALL_SELECTION {
            for &(r, c) in cells {
                if let Some(cell) = self.cell_index(r, c).and_then(|i| self.cells.get(i)) {
                    include(cell);
                }
            }
        } else {
            let mut selection = CellSelection::new(self, cells);
            self.cells
                .iter()
                .filter(|c| selection.matches(c, true))
                .for_each(include);
        }
        out
    }

    /// Unspaced selection boxes in document order, including merged spans.
    pub fn selected_cell_rects(&self, cells: &[(u32, u32)], mut visit: impl FnMut(Rect)) {
        if cells.len() <= SMALL_SELECTION {
            for cell in &self.cells {
                if cells.contains(&(cell.row, cell.col)) {
                    visit(self.cell_rect(cell));
                }
            }
            return;
        }
        let mut selection = CellSelection::new(self, cells);
        let axes = matches!(selection, CellSelection::Dense { .. }).then(|| {
            (
                offsets(&self.col_widths, self.rect.x0, 1.0),
                offsets(&self.row_heights, self.rect.y1, -1.0),
            )
        });
        for cell in &self.cells {
            if selection.matches(cell, false) {
                let rect = axes.as_ref().and_then(|(x, y)| grid_rect(x, y, cell));
                visit(rect.unwrap_or_else(|| self.cell_rect(cell)));
            }
        }
    }

    /// The margins between a cell's edges and its text.
    pub fn cell_margins(&self) -> CellMargins {
        self.margins
            .unwrap_or_else(|| CellMargins::uniform(self.padding))
    }

    /// The rectangle a cell is drawn in: its grid rectangle, made smaller
    /// by half the spacing on each side when the borders are separated.
    pub fn cell_box(&self, cell: &TableCell) -> Rect {
        let r = self.cell_rect(cell);
        match self.spacing {
            Some([h, v]) => {
                let (h, v) = ((h / 2.0).max(0.0), (v / 2.0).max(0.0));
                let x0 = (r.x0 + h).min(r.center().x);
                let x1 = (r.x1 - h).max(r.center().x);
                let y0 = (r.y0 + v).min(r.center().y);
                let y1 = (r.y1 - v).max(r.center().y);
                Rect::new(x0, y0, x1, y1)
            }
            None => r,
        }
    }

    /// Where a cell's text goes: its box less the margins.
    pub fn cell_inner(&self, cell: &TableCell) -> Rect {
        let b = self.cell_box(cell);
        let m = self.cell_margins();
        let x0 = b.x0 + m.left.max(0.0);
        let x1 = (b.x1 - m.right.max(0.0)).max(x0);
        let y1 = b.y1 - m.top.max(0.0);
        let y0 = (b.y0 + m.bottom.max(0.0)).min(y1);
        Rect::new(x0, y0, x1, y1)
    }

    /// The radius of the table's rounded corners as drawn: no larger
    /// than the outer rows and columns, so no inner line meets a curve.
    fn outer_radius(&self) -> f64 {
        let Some(r) = self.rounding.filter(|r| r.corners != RoundCorners::Cells) else {
            return 0.0;
        };
        if !r.radius.is_finite() || r.radius <= 0.0 {
            return 0.0;
        }
        let first = |v: &[f64]| v.first().copied().unwrap_or(0.0);
        let last = |v: &[f64]| v.last().copied().unwrap_or(0.0);
        r.radius
            .min(MAX_TABLE_RADIUS)
            .min(first(&self.col_widths))
            .min(last(&self.col_widths))
            .min(first(&self.row_heights))
            .min(last(&self.row_heights))
            .min(self.rect.width() / 2.0)
            .min(self.rect.height() / 2.0)
            .max(0.0)
    }

    /// The radius of each rounded table corner: top left, top right,
    /// bottom left, bottom right (0 where square).
    pub fn corner_radii(&self) -> [f64; 4] {
        let r = self.outer_radius();
        match self.rounding {
            Some(t) if r > 0.0 => t.corners.table_corners().map(|on| if on { r } else { 0.0 }),
            _ => [0.0; 4],
        }
    }

    /// Whether every cell's box is rounded.
    fn cells_rounded(&self) -> bool {
        self.rounding
            .is_some_and(|r| r.corners == RoundCorners::Cells && r.radius.is_finite() && r.radius > 0.0)
    }

    /// The corner radii of a cell's box (top left, top right, bottom
    /// left, bottom right): every corner when the cells are rounded, else
    /// the table's rounded corners the cell lies in.
    pub fn cell_corner_radii(&self, cell: &TableCell) -> [f64; 4] {
        let b = self.cell_box(cell);
        let room = (b.width() / 2.0).min(b.height() / 2.0).max(0.0);
        if self.cells_rounded() {
            let r = self.rounding.map_or(0.0, |r| r.radius.min(MAX_TABLE_RADIUS));
            return [r.min(room); 4];
        }
        let [tl, tr, bl, br] = self.corner_radii();
        let top = cell.row == 0;
        let bottom = cell.row + cell.row_span >= self.rows();
        let left = cell.col == 0;
        let right = cell.col + cell.col_span >= self.cols();
        [
            if top && left { tl } else { 0.0 },
            if top && right { tr } else { 0.0 },
            if bottom && left { bl } else { 0.0 },
            if bottom && right { br } else { 0.0 },
        ]
        .map(|v| v.min(room))
    }

    fn resolve(&self, e: &EdgeBorder) -> Option<Stroke> {
        match e {
            EdgeBorder::Table => self.border.clone(),
            EdgeBorder::None => None,
            EdgeBorder::Stroke(s) => Some(s.as_ref().clone()),
        }
    }

    /// The outline of each border, grouped by stroke: per-edge settings
    /// first, the table's border where a side has none of its own. A line
    /// shared by two cells takes the setting of the cell that has one (the
    /// cell below or to the right when both do). With separated borders
    /// every cell draws its own box, closed when its sides share an
    /// outline, and the table no outline of its own (#4687).
    pub fn border_paths(&self) -> Vec<(Stroke, BezPath)> {
        let mut groups: Vec<(Stroke, BezPath)> = Vec::new();
        // A run of points, closed into a box when `closed`.
        fn add_run(groups: &mut Vec<(Stroke, BezPath)>, s: Option<Stroke>, pts: &[Point], closed: bool) {
            let Some(s) = s else {
                return;
            };
            let p = group(groups, s);
            p.move_to(pts[0]);
            for q in &pts[1..] {
                p.line_to(*q);
            }
            if closed {
                p.close_path();
            }
        }
        let cells_rounded = self.cells_rounded();
        if self.spacing.is_some() || cells_rounded {
            // Each cell is a box of its own, closed when its four sides
            // share one outline; the table draws no outline round them,
            // which lay half the spacing outside the outer cells and
            // doubled their borders (#4687).
            // The positions under another cell's span, found once (#4793).
            let mut under: std::collections::HashSet<(u32, u32)> = std::collections::HashSet::new();
            for c in &self.cells {
                for r in c.row..c.row.saturating_add(c.row_span) {
                    for k in c.col..c.col.saturating_add(c.col_span) {
                        if (r, k) != (c.row, c.col) {
                            under.insert((r, k));
                        }
                    }
                }
            }
            for cell in &self.cells {
                if under.contains(&(cell.row, cell.col)) {
                    continue;
                }
                let r = self.cell_box(cell);
                let (tl, tr) = (Point::new(r.x0, r.y1), Point::new(r.x1, r.y1));
                let (bl, br) = (Point::new(r.x0, r.y0), Point::new(r.x1, r.y0));
                let sides = [
                    self.resolve(&cell.borders.top),
                    self.resolve(&cell.borders.right),
                    self.resolve(&cell.borders.bottom),
                    self.resolve(&cell.borders.left),
                ];
                let same = sides[0]
                    .as_ref()
                    .is_some_and(|s| sides.iter().all(|x| x.as_ref() == Some(s)));
                let radii = self.cell_corner_radii(cell);
                if radii.iter().any(|v| *v > 0.0) {
                    // A rounded box (#4688): its own outline when the
                    // sides share one, else the first side's.
                    if let Some(s) = sides.iter().flatten().next().cloned() {
                        let p = group(&mut groups, s);
                        for el in rounded_box(r, radii).elements() {
                            p.push(*el);
                        }
                    }
                    continue;
                }
                if same {
                    add_run(&mut groups, sides[0].clone(), &[tl, tr, br, bl], true);
                    continue;
                }
                let [t, rt, b, l] = sides;
                add_run(&mut groups, t, &[tl, tr], false);
                add_run(&mut groups, rt, &[tr, br], false);
                add_run(&mut groups, b, &[br, bl], false);
                add_run(&mut groups, l, &[bl, tl], false);
            }
            return groups;
        }
        let (rows, cols) = (self.rows(), self.cols());
        // The cell covering each grid position, found once: asking the
        // cells for each position of each line searched them all twice,
        // which on a table of thousands of cells took most of a render
        // (#4793). The same cell as `anchor_of` then `cell_index` find.
        let owner: Vec<Option<usize>> = {
            let mut first_at: std::collections::HashMap<(u32, u32), usize> =
                std::collections::HashMap::with_capacity(self.cells.len());
            for (i, c) in self.cells.iter().enumerate() {
                first_at.entry((c.row, c.col)).or_insert(i);
            }
            let mut grid: Vec<Option<(u32, u32)>> = vec![None; rows as usize * cols as usize];
            for c in &self.cells {
                for r in c.row..c.row.saturating_add(c.row_span).min(rows) {
                    for k in c.col..c.col.saturating_add(c.col_span).min(cols) {
                        let at = &mut grid[r as usize * cols as usize + k as usize];
                        if at.is_none() {
                            *at = Some((c.row, c.col));
                        }
                    }
                }
            }
            grid.into_iter()
                .map(|a| a.and_then(|a| first_at.get(&a).copied()))
                .collect()
        };
        let cell_at = |r: u32, c: u32| {
            if r >= rows || c >= cols {
                return None;
            }
            owner[r as usize * cols as usize + c as usize].and_then(|i| self.cells.get(i))
        };
        // Where each line lies, worked out once.
        let xs: Vec<f64> = (0..=cols).map(|k| self.col_x(k)).collect();
        let ys: Vec<f64> = (0..=rows).map(|k| self.row_top(k)).collect();
        let pick = |before: Option<&TableCell>, after: Option<&TableCell>, s: CellSide| {
            // `after` is below or to the right of the line; its side facing
            // the line is `s`, the other cell's is the opposite one.
            let a = after.map(|c| c.borders.side(s));
            let b = before.map(|c| c.borders.side(s.opposite()));
            match (a, b) {
                (Some(e), _) if !e.is_table() => self.resolve(e),
                (_, Some(e)) if !e.is_table() => self.resolve(e),
                _ => self.border.clone(),
            }
        };
        // Rounded table corners shorten the outer lines, joined by arcs
        // (#4688).
        let [r_tl, r_tr, r_bl, r_br] = self.corner_radii();
        // Horizontal lines: line k is the top of row k.
        for k in 0..=rows {
            let y = ys[k as usize];
            let (cut_l, cut_r) = match k {
                0 => (r_tl, r_tr),
                k if k == rows => (r_bl, r_br),
                _ => (0.0, 0.0),
            };
            let mut run: Option<(Option<Stroke>, f64)> = None;
            for j in 0..cols {
                let above = if k > 0 { cell_at(k - 1, j) } else { None };
                let below = if k < rows { cell_at(k, j) } else { None };
                let inside = match (above, below) {
                    (Some(a), Some(b)) => a.row == b.row && a.col == b.col,
                    _ => false,
                };
                let s = if inside {
                    None
                } else {
                    pick(above, below, CellSide::Top)
                };
                let x = xs[j as usize];
                match &run {
                    Some((rs, _)) if *rs == s => {}
                    Some((rs, x0)) => {
                        add_run(&mut groups, rs.clone(), &[Point::new(*x0, y), Point::new(x, y)], false);
                        run = Some((s, x));
                    }
                    None => run = Some((s, x + cut_l)),
                }
            }
            if let Some((rs, x0)) = run {
                add_run(
                    &mut groups,
                    rs,
                    &[Point::new(x0, y), Point::new(xs[cols as usize] - cut_r, y)],
                    false,
                );
            }
        }
        // Vertical lines: line k is the left of column k.
        for k in 0..=cols {
            let x = xs[k as usize];
            // Y is up: the run starts at the top.
            let (cut_t, cut_b) = match k {
                0 => (r_tl, r_bl),
                k if k == cols => (r_tr, r_br),
                _ => (0.0, 0.0),
            };
            let mut run: Option<(Option<Stroke>, f64)> = None;
            for i in 0..rows {
                let left = if k > 0 { cell_at(i, k - 1) } else { None };
                let right = if k < cols { cell_at(i, k) } else { None };
                let inside = match (left, right) {
                    (Some(a), Some(b)) => a.row == b.row && a.col == b.col,
                    _ => false,
                };
                let s = if inside {
                    None
                } else {
                    pick(left, right, CellSide::Left)
                };
                let y = ys[i as usize];
                match &run {
                    Some((rs, _)) if *rs == s => {}
                    Some((rs, y0)) => {
                        add_run(&mut groups, rs.clone(), &[Point::new(x, *y0), Point::new(x, y)], false);
                        run = Some((s, y));
                    }
                    None => run = Some((s, y - cut_t)),
                }
            }
            if let Some((rs, y0)) = run {
                add_run(
                    &mut groups,
                    rs,
                    &[Point::new(x, y0), Point::new(x, ys[rows as usize] + cut_b)],
                    false,
                );
            }
        }
        // The arcs, in the outline of the outer line beside them (the
        // top or bottom one, else the side).
        let (x0, x1) = (xs[0], xs[cols as usize]);
        let (top, bottom) = (ys[0], ys[rows as usize]);
        let last_r = rows.saturating_sub(1);
        let last_c = cols.saturating_sub(1);
        for (r, row, col, horiz, side, corner, a, b) in [
            (r_tl, 0, 0, CellSide::Top, CellSide::Left, Point::new(x0, top), Point::new(x0, top - r_tl), Point::new(x0 + r_tl, top)),
            (r_tr, 0, last_c, CellSide::Top, CellSide::Right, Point::new(x1, top), Point::new(x1 - r_tr, top), Point::new(x1, top - r_tr)),
            (r_br, last_r, last_c, CellSide::Bottom, CellSide::Right, Point::new(x1, bottom), Point::new(x1, bottom + r_br), Point::new(x1 - r_br, bottom)),
            (r_bl, last_r, 0, CellSide::Bottom, CellSide::Left, Point::new(x0, bottom), Point::new(x0 + r_bl, bottom), Point::new(x0, bottom + r_bl)),
        ] {
            if r <= 0.0 {
                continue;
            }
            let cell = cell_at(row, col);
            let edge = |s: CellSide| match cell.map(|c| c.borders.side(s)) {
                Some(e) if !e.is_table() => self.resolve(e),
                _ => self.border.clone(),
            };
            if let Some(s) = edge(horiz).or_else(|| edge(side)) {
                quarter(group(&mut groups, s), a, corner, b);
            }
        }
        groups
    }

    /// The cells across side `s` of a cell (anchors, without repeats).
    fn neighbours(&self, cell: &TableCell, s: CellSide) -> Vec<(u32, u32)> {
        let mut out = Vec::new();
        let mut push = |r: u32, c: u32| {
            if let Some(a) = self.anchor_of(r, c) {
                if !out.contains(&a) {
                    out.push(a);
                }
            }
        };
        match s {
            CellSide::Top if cell.row > 0 => {
                (cell.col..cell.col + cell.col_span).for_each(|c| push(cell.row - 1, c))
            }
            CellSide::Bottom => {
                (cell.col..cell.col + cell.col_span).for_each(|c| push(cell.row + cell.row_span, c))
            }
            CellSide::Left if cell.col > 0 => {
                (cell.row..cell.row + cell.row_span).for_each(|r| push(r, cell.col - 1))
            }
            CellSide::Right => {
                (cell.row..cell.row + cell.row_span).for_each(|r| push(r, cell.col + cell.col_span))
            }
            _ => {}
        }
        out
    }

    /// Set the borders `set` of the selected cells to `border`. A side on
    /// the selection's outline also changes the facing side of the cell
    /// across it when that one had a setting of its own, so the shared
    /// line shows the new border.
    pub fn apply_borders(&mut self, selected: &[(u32, u32)], set: BorderSet, border: EdgeBorder) {
        let mut changes: Vec<((u32, u32), CellSide)> = Vec::new();
        for &(r, c) in selected {
            let Some(cell) = self.cell_index(r, c).and_then(|i| self.cells.get(i)) else {
                continue;
            };
            for s in CellSide::ALL {
                let across = self.neighbours(cell, s);
                let outer = across.is_empty() || across.iter().any(|a| !selected.contains(a));
                if !set.takes(s, outer) {
                    continue;
                }
                changes.push(((r, c), s));
                for a in across {
                    if !selected.contains(&a) {
                        changes.push((a, s.opposite()));
                    }
                }
            }
        }
        for ((r, c), s) in changes {
            let Some(i) = self.cell_index(r, c) else {
                continue;
            };
            let Some(cell) = self.cells.get_mut(i) else {
                continue;
            };
            let own = selected.contains(&(r, c));
            let side = cell.borders.side_mut(s);
            if own || !side.is_table() {
                *side = border.clone();
            }
        }
    }

    /// Insert `count` rows before row `at` (0..=rows), each as tall as row
    /// `like`. Merged cells crossing the insertion line grow.
    pub fn insert_rows(&mut self, at: u32, count: u32, like: u32) {
        let at = at.min(self.rows());
        let h = self.row_heights.get(like as usize).copied().unwrap_or(10.0);
        for _ in 0..count {
            self.row_heights.insert(at as usize, h);
        }
        for c in self.cells.iter_mut() {
            if c.row >= at {
                c.row += count;
            } else if c.row + c.row_span > at {
                c.row_span += count;
            }
        }
        for r in at..at + count {
            for col in 0..self.cols() {
                if !self.covered(r, col) && self.cell_index(r, col).is_none() {
                    self.cells.push(blank_cell(r, col));
                }
            }
        }
    }

    /// Insert `count` columns before column `at` (0..=cols), each as wide
    /// as column `like`.
    pub fn insert_cols(&mut self, at: u32, count: u32, like: u32) {
        let at = at.min(self.cols());
        let w = self.col_widths.get(like as usize).copied().unwrap_or(20.0);
        for _ in 0..count {
            self.col_widths.insert(at as usize, w);
        }
        for c in self.cells.iter_mut() {
            if c.col >= at {
                c.col += count;
            } else if c.col + c.col_span > at {
                c.col_span += count;
            }
        }
        for row in 0..self.rows() {
            for col in at..at + count {
                if !self.covered(row, col) && self.cell_index(row, col).is_none() {
                    self.cells.push(blank_cell(row, col));
                }
            }
        }
    }

    /// Remove `count` rows from row `at` on, at least one row staying.
    /// Cells wholly inside the band go; a merged cell reaching into it
    /// keeps the rows it has outside.
    pub fn remove_rows(&mut self, at: u32, count: u32) {
        let end = at.saturating_add(count).min(self.rows());
        if at >= end || end - at >= self.rows() {
            return;
        }
        let count = end - at;
        self.row_heights.drain(at as usize..end as usize);
        self.cells
            .retain(|c| !(c.row >= at && c.row + c.row_span <= end));
        for c in self.cells.iter_mut() {
            let (r0, r1) = (c.row, c.row + c.row_span);
            let before = r1.min(at).saturating_sub(r0);
            let after = r1.saturating_sub(r0.max(end));
            c.row = if r0 < at {
                r0
            } else if r0 >= end {
                r0 - count
            } else {
                at
            };
            c.row_span = (before + after).max(1);
        }
    }

    /// Whether the table can be cut above row `k` (0..=rows): no merged
    /// cell runs across that line.
    pub fn can_cut(&self, k: u32) -> bool {
        k <= self.rows()
            && self
                .cells
                .iter()
                .all(|c| !(c.row < k && c.row + c.row_span > k))
    }

    /// Rows `from..to` as a table of their own, its top left corner where
    /// the table's is (#4691). A merged cell cut by the range keeps its
    /// text in the part holding its first row; rows above `from` it
    /// covered are left out.
    pub fn take_rows(&self, from: u32, to: u32) -> Table {
        let rows = self.rows();
        let to = to.min(rows);
        let from = from.min(to.saturating_sub(1));
        let mut t = self.clone();
        for c in t.cells.iter_mut() {
            if c.row < from && c.row + c.row_span > from {
                c.text.clear();
            }
        }
        if to < rows {
            t.remove_rows(to, rows - to);
        }
        if from > 0 {
            t.remove_rows(0, from);
        }
        t.source_xlsx = None;
        t.refit();
        t
    }

    /// Add the rows of `other` below this table's, leaving out its first
    /// `skip` rows (a repeated header, #4691). Columns past this table's
    /// are dropped and missing ones filled with empty cells; the columns
    /// keep this table's widths.
    pub fn append_rows(&mut self, other: &Table, skip: u32) {
        let skip = skip.min(other.rows());
        let base = self.rows();
        let cols = self.cols();
        self.row_heights
            .extend(other.row_heights.iter().skip(skip as usize).copied());
        for c in &other.cells {
            if c.row < skip || c.col >= cols {
                continue;
            }
            let mut c = c.clone();
            c.row = c.row - skip + base;
            c.col_span = c.col_span.min(cols - c.col).max(1);
            self.cells.push(c);
        }
        for r in base..self.rows() {
            for col in 0..cols {
                if !self.covered(r, col) && self.cell_index(r, col).is_none() {
                    self.cells.push(blank_cell(r, col));
                }
            }
        }
        self.refit();
    }

    /// Where to cut the table so each part fits: the first part in
    /// `first` mm of height, the next ones in `room` mm each with the
    /// first `header` rows repeated on top (#4691). Returns the row range
    /// of each part (without the repeated rows); a part always takes at
    /// least one row, and no cut goes through a merged cell.
    pub fn flow_ranges(&self, first: f64, room: f64, header: u32) -> Vec<(u32, u32)> {
        let rows = self.rows();
        let header = header.min(rows.saturating_sub(1));
        let head_h: f64 = self.row_heights.iter().take(header as usize).sum();
        let mut out = Vec::new();
        let mut from = 0u32;
        while from < rows {
            let fit = if out.is_empty() {
                first
            } else {
                room - head_h
            };
            let mut used = 0.0;
            let mut last_cut = None;
            let mut k = from;
            while k < rows {
                used += self.row_heights[k as usize];
                if used > fit + 1e-6 {
                    break;
                }
                k += 1;
                if self.can_cut(k) {
                    last_cut = Some(k);
                }
            }
            // Nothing fits: the smallest piece that can be cut off.
            let to = last_cut.unwrap_or_else(|| {
                (from + 1..=rows).find(|k| self.can_cut(*k)).unwrap_or(rows)
            });
            out.push((from, to));
            from = to;
        }
        out
    }

    /// [`Table::remove_rows`] for columns.
    pub fn remove_cols(&mut self, at: u32, count: u32) {
        let end = at.saturating_add(count).min(self.cols());
        if at >= end || end - at >= self.cols() {
            return;
        }
        let count = end - at;
        self.col_widths.drain(at as usize..end as usize);
        self.cells
            .retain(|c| !(c.col >= at && c.col + c.col_span <= end));
        for c in self.cells.iter_mut() {
            let (c0, c1) = (c.col, c.col + c.col_span);
            let before = c1.min(at).saturating_sub(c0);
            let after = c1.saturating_sub(c0.max(end));
            c.col = if c0 < at {
                c0
            } else if c0 >= end {
                c0 - count
            } else {
                at
            };
            c.col_span = (before + after).max(1);
        }
    }

    /// Split the cells into `n` rows each. The cells must lie in one band
    /// (the same first row and row span); others in the band stay whole
    /// (they span the new rows). A merged band of `k` rows splits without
    /// new grid rows when `n` divides `k`. Returns false (nothing changed)
    /// when the split is not possible.
    pub fn split_rows(&mut self, cells: &[(u32, u32)], n: u32) -> bool {
        self.split(cells, n, true)
    }

    /// [`Table::split_rows`] for columns.
    pub fn split_cols(&mut self, cells: &[(u32, u32)], n: u32) -> bool {
        self.split(cells, n, false)
    }

    fn split(&mut self, cells: &[(u32, u32)], n: u32, rows: bool) -> bool {
        if !(2..=100).contains(&n) {
            return false;
        }
        let picked: Vec<usize> = cells
            .iter()
            .filter_map(|&(r, c)| self.cell_index(r, c))
            .collect();
        let Some(&first) = picked.first() else {
            return false;
        };
        let band = |c: &TableCell| {
            if rows {
                (c.row, c.row_span)
            } else {
                (c.col, c.col_span)
            }
        };
        let Some(b) = self.cells.get(first).map(band) else {
            return false;
        };
        let picked: Vec<usize> = picked
            .into_iter()
            .filter(|&i| self.cells.get(i).map(band) == Some(b))
            .collect();
        let (start, span) = b;
        let sizes = if rows {
            &self.row_heights
        } else {
            &self.col_widths
        };
        let total: f64 = sizes.iter().skip(start as usize).take(span as usize).sum();
        // Pieces thinner than a tenth of a millimetre are refused.
        // (NaN sizes are refused too.)
        if total / (n as f64) < 0.1 || total.is_nan() {
            return false;
        }
        let originals: Vec<TableCell> = picked
            .iter()
            .filter_map(|&i| self.cells.get(i).cloned())
            .collect();
        let piece = |orig: &TableCell, k: u32, at: u32, len: u32| {
            let mut c = orig.clone();
            if k > 0 {
                c.text = Vec::new();
            }
            if rows {
                c.row = at;
                c.row_span = len;
                if k > 0 {
                    c.borders.top = EdgeBorder::Table;
                }
                if k + 1 < n {
                    c.borders.bottom = EdgeBorder::Table;
                }
            } else {
                c.col = at;
                c.col_span = len;
                if k > 0 {
                    c.borders.left = EdgeBorder::Table;
                }
                if k + 1 < n {
                    c.borders.right = EdgeBorder::Table;
                }
            }
            c
        };
        if span % n == 0 {
            let per = span / n;
            let mut out = Vec::new();
            for o in &originals {
                for k in 0..n {
                    out.push(piece(o, k, start + k * per, per));
                }
            }
            self.cells
                .retain(|c| !originals.iter().any(|o| o.row == c.row && o.col == c.col));
            self.cells.extend(out);
            return true;
        }
        if span != 1 {
            return false;
        }
        // One grid row (column) becomes n equal ones.
        let s = start as usize;
        let size = total / n as f64;
        let list = if rows {
            &mut self.row_heights
        } else {
            &mut self.col_widths
        };
        if let Some(x) = list.get_mut(s) {
            *x = size;
        }
        for _ in 1..n {
            list.insert(s + 1, size);
        }
        let extra = n - 1;
        for c in self.cells.iter_mut() {
            let is_picked = originals.iter().any(|o| o.row == c.row && o.col == c.col);
            let (pos, len) = if rows {
                (&mut c.row, &mut c.row_span)
            } else {
                (&mut c.col, &mut c.col_span)
            };
            if *pos > start {
                *pos += extra;
            } else if *pos + *len > start && !is_picked {
                *len += extra;
            }
        }
        let mut out = Vec::new();
        for o in &originals {
            for k in 0..n {
                out.push(piece(o, k, start + k, 1));
            }
        }
        self.cells
            .retain(|c| !originals.iter().any(|o| o.row == c.row && o.col == c.col));
        self.cells.extend(out);
        true
    }

    /// Move rows `first..first + count` so they come before row `to` of
    /// the current order (0..=rows). Returns false, changing nothing, when
    /// the move would cut a merged cell or goes nowhere.
    pub fn move_rows(&mut self, first: u32, count: u32, to: u32) -> bool {
        self.move_lines(first, count, to, true)
    }

    /// [`Table::move_rows`] for columns.
    pub fn move_cols(&mut self, first: u32, count: u32, to: u32) -> bool {
        self.move_lines(first, count, to, false)
    }

    fn move_lines(&mut self, first: u32, count: u32, to: u32, rows: bool) -> bool {
        let len = if rows { self.rows() } else { self.cols() };
        let end = first.saturating_add(count);
        if count == 0 || end > len || to > len || (to >= first && to <= end) {
            return false;
        }
        // New order of the old indices.
        let moving: Vec<u32> = (first..end).collect();
        let rest: Vec<u32> = (0..len).filter(|i| !moving.contains(i)).collect();
        let insert_at = rest.iter().filter(|&&i| i < to).count();
        let mut order = rest.clone();
        for (k, m) in moving.iter().enumerate() {
            order.insert(insert_at + k, *m);
        }
        let mut new_of = vec![0u32; len as usize];
        for (new, &old) in order.iter().enumerate() {
            if let Some(slot) = new_of.get_mut(old as usize) {
                *slot = new as u32;
            }
        }
        // Merged cells must stay in one piece and in order.
        for c in &self.cells {
            let (pos, span) = if rows {
                (c.row, c.row_span)
            } else {
                (c.col, c.col_span)
            };
            let Some(&base) = new_of.get(pos as usize) else {
                return false;
            };
            for k in 1..span {
                if new_of.get((pos + k) as usize) != Some(&(base + k)) {
                    return false;
                }
            }
        }
        let sizes = if rows {
            &mut self.row_heights
        } else {
            &mut self.col_widths
        };
        let old = sizes.clone();
        *sizes = order
            .iter()
            .filter_map(|&i| old.get(i as usize).copied())
            .collect();
        for c in self.cells.iter_mut() {
            let pos = if rows { &mut c.row } else { &mut c.col };
            if let Some(&n) = new_of.get(*pos as usize) {
                *pos = n;
            }
        }
        true
    }

    /// Drag the vertical line `k` (1..=cols) by `dx` mm: an inner line
    /// trades width between its two columns (the table keeps its width),
    /// the right edge resizes the last column. No column gets narrower
    /// than [`MIN_CELL`].
    pub fn drag_col_line(&mut self, k: u32, dx: f64) {
        Self::drag_line(&mut self.col_widths, k, dx);
    }

    /// Drag the horizontal line `k` (1..=rows) down by `dy` mm (the row
    /// above grows); the bottom edge resizes the last row.
    pub fn drag_row_line(&mut self, k: u32, dy: f64) {
        Self::drag_line(&mut self.row_heights, k, dy);
    }

    fn drag_line(sizes: &mut [f64], k: u32, d: f64) {
        if !d.is_finite() || k == 0 {
            return;
        }
        let i = k as usize - 1;
        let n = sizes.len();
        if i >= n {
            return;
        }
        if i + 1 == n {
            if let Some(a) = sizes.get_mut(i) {
                *a = (*a + d).max(MIN_CELL);
            }
            return;
        }
        let (a, b) = (sizes[i], sizes[i + 1]);
        let lo = MIN_CELL - a;
        let hi = b - MIN_CELL;
        let d = if lo > hi { 0.0 } else { d.clamp(lo, hi) };
        sizes[i] = a + d;
        sizes[i + 1] = b - d;
    }

    /// What is at a local point near the table: `tol` is the reach in mm.
    /// The header zones lie just outside the left and top edges.
    pub fn hit(&self, p: Point, tol: f64) -> Option<TableHit> {
        let r = self.rect;
        let reach = tol * 3.0;
        let left = p.x >= r.x0 - reach && p.x <= r.x0 + tol * 0.5;
        let top = p.y <= r.y1 + reach && p.y >= r.y1 - tol * 0.5;
        if left && top {
            return Some(TableHit::Corner);
        }
        let in_x = p.x >= r.x0 && p.x <= r.x1;
        let in_y = p.y >= r.y0 && p.y <= r.y1;
        if top && in_x {
            return (0..self.cols())
                .find(|&c| p.x < self.col_x(c + 1))
                .or(self.cols().checked_sub(1))
                .map(TableHit::ColHeader);
        }
        if left && in_y {
            return (0..self.rows())
                .find(|&k| p.y > self.row_top(k + 1))
                .or(self.rows().checked_sub(1))
                .map(TableHit::RowHeader);
        }
        if p.y >= r.y0 - tol && p.y <= r.y1 {
            if let Some(k) = (1..=self.cols()).find(|&k| (p.x - self.col_x(k)).abs() <= tol) {
                return Some(TableHit::ColLine(k));
            }
        }
        if p.x >= r.x0 && p.x <= r.x1 + tol {
            if let Some(k) = (1..=self.rows()).find(|&k| (p.y - self.row_top(k)).abs() <= tol) {
                return Some(TableHit::RowLine(k));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Color;

    #[test]
    fn selection_boxes_and_spans_match_direct_lookup() {
        let mut t = grid(48, 48);
        t.col_widths[1] = 3.125;
        t.row_heights[2] = 8.6;
        t.spacing = Some([2.0, 1.0]);
        t.cells[0].col_span = 2;
        t.cells.remove(1);
        t.cells.reverse();
        let all = t.all_cells();
        for n in [0, 1, 30, 31, 64, all.len()] {
            let mut selected = all[..n].to_vec();
            if n > 1 {
                selected.push((0, 0));
                selected.push((0, 1));
            }
            let expected: Vec<_> = t
                .cells
                .iter()
                .filter(|c| selected.contains(&(c.row, c.col)))
                .map(|c| t.cell_rect(c))
                .collect();
            let mut actual = Vec::new();
            t.selected_cell_rects(&selected, |r| actual.push(r));
            assert_eq!(actual, expected);
            let mut span = None;
            for key in &selected {
                if let Some((r, r1, c, c1)) = t.span_of(&[*key]) {
                    let (a, b, x, y) = span.unwrap_or((r, r1, c, c1));
                    span = Some((a.min(r), b.max(r1), x.min(c), y.max(c1)));
                }
            }
            assert_eq!(t.span_of(&selected), span);
        }
    }

    fn grid(rows: u32, cols: u32) -> Table {
        Table::new(
            Rect::new(0.0, 0.0, cols as f64 * 10.0, rows as f64 * 10.0),
            rows,
            cols,
            Some(Stroke::hairline(Color::BLACK)),
        )
    }

    fn red() -> Stroke {
        let mut s = Stroke::hairline(Color::rgb8(255, 0, 0));
        s.width = 0.5;
        s
    }

    fn text(t: &Table, r: u32, c: u32) -> String {
        t.cell_index(r, c)
            .map(|i| t.cells[i].text.iter().map(|s| s.text.as_str()).collect())
            .unwrap_or_default()
    }

    fn put(t: &mut Table, r: u32, c: u32, v: &str) {
        let i = t.cell_index(r, c).expect("cell");
        t.cells[i].text = vec![crate::document::TextSpan::new(v, "Arial", 10.0)];
    }

    /// A table cut into parts keeps every row once, a merged cell across
    /// the cut keeps its text in the first part, and the parts attach
    /// back without the repeated header (#4691).
    #[test]
    fn a_table_splits_into_parts_and_attaches_back() {
        let mut t = grid(6, 2);
        for r in 0..6 {
            put(&mut t, r, 0, &format!("r{r}"));
        }
        // Rows 2 and 3 of column 1 merged.
        put(&mut t, 2, 1, "merged");
        let i = t.cell_index(2, 1).expect("cell");
        t.cells[i].row_span = 2;
        t.cells.retain(|c| !(c.row == 3 && c.col == 1));
        assert!(!t.can_cut(3) && t.can_cut(2) && t.can_cut(4));
        let a = t.take_rows(0, 3);
        let b = t.take_rows(3, 6);
        assert_eq!((a.rows(), b.rows()), (3, 3));
        assert_eq!(text(&a, 2, 1), "merged");
        assert_eq!(text(&b, 0, 1), "", "the cut merged cell's text stays above");
        assert_eq!(text(&b, 0, 0), "r3");
        assert!((b.rect.height() - 30.0).abs() < 1e-9);
        // A part with the header row repeated, attached back.
        let mut part = t.take_rows(0, 1);
        part.append_rows(&t.take_rows(4, 6), 0);
        assert_eq!(text(&part, 0, 0), "r0");
        assert_eq!(text(&part, 1, 0), "r4");
        let mut whole = t.take_rows(0, 4);
        whole.append_rows(&part, 1);
        assert_eq!(whole.rows(), 6);
        for r in 0..6 {
            assert_eq!(text(&whole, r, 0), format!("r{r}"));
        }
        assert_eq!(whole.cells.len(), 12 - 1, "every grid place covered once");
    }

    /// Flowing a table: each part fits its room, the later ones leave
    /// room for the repeated header, and a too tall row still goes on.
    #[test]
    fn a_table_flows_into_parts_that_fit() {
        let t = grid(10, 2);
        // 25 mm on the first page, 40 on the next with a 10 mm header.
        let parts = t.flow_ranges(25.0, 40.0, 1);
        assert_eq!(parts, vec![(0, 2), (2, 5), (5, 8), (8, 10)]);
        let mut tall = grid(3, 1);
        tall.row_heights[1] = 100.0;
        assert_eq!(tall.flow_ranges(30.0, 30.0, 0), vec![(0, 1), (1, 2), (2, 3)]);
    }

    /// Rounded corners (#4688): the outer lines stop short of a rounded
    /// corner and an arc joins them, no larger than the outer cells; the
    /// corner cells' fills round with them; rounded cells each get a
    /// rounded box.
    #[test]
    fn rounded_tables_round_their_corners() {
        let mut t = grid(3, 3);
        t.rounding = Some(TableRounding {
            radius: 4.0,
            corners: RoundCorners::Top,
        });
        assert_eq!(t.corner_radii(), [4.0, 4.0, 0.0, 0.0]);
        let corner = t.cell_index(0, 0).map(|i| t.cells[i].clone()).expect("cell");
        assert_eq!(t.cell_corner_radii(&corner), [4.0, 0.0, 0.0, 0.0]);
        let (_, path) = t.border_paths().remove(0);
        let curves = path
            .elements()
            .iter()
            .filter(|e| matches!(e, crate::geometry::PathEl::CurveTo(..)))
            .count();
        assert_eq!(curves, 2);
        // Nothing of the outline reaches the square corner.
        let near = |p: Point| (p - Point::new(0.0, 30.0)).hypot() < 1.0;
        assert!(path.elements().iter().all(|e| match e {
            crate::geometry::PathEl::MoveTo(p) | crate::geometry::PathEl::LineTo(p) => !near(*p),
            _ => true,
        }));
        // Too large a radius is held to the outer cells.
        t.rounding = Some(TableRounding {
            radius: 50.0,
            corners: RoundCorners::Outer,
        });
        assert_eq!(t.corner_radii(), [10.0; 4]);
        // Every cell rounded: nine closed boxes with four curves each.
        t.rounding = Some(TableRounding {
            radius: 2.0,
            corners: RoundCorners::Cells,
        });
        let (_, path) = t.border_paths().remove(0);
        let closes = path
            .elements()
            .iter()
            .filter(|e| matches!(e, crate::geometry::PathEl::ClosePath))
            .count();
        assert_eq!(closes, 9);
        assert_eq!(t.cell_corner_radii(&corner), [2.0; 4]);
    }

    /// Rows and columns removed from the end (the property bar's counts,
    /// #1680) and from the middle: the cells in them go, a merged cell
    /// reaching into them keeps the rest, and the last row or column
    /// cannot be removed.
    #[test]
    fn remove_rows_and_columns_keeps_the_rest_of_the_table() {
        let mut t = grid(4, 3);
        // A cell spanning rows 1..=2 of column 0.
        t.cells.retain(|c| !(c.col == 0 && c.row == 2));
        if let Some(i) = t.cell_index(1, 0) {
            t.cells[i].row_span = 2;
        }
        t.remove_rows(2, 2);
        assert_eq!(t.rows(), 2);
        assert_eq!(t.cells.len(), 6);
        assert!(t.cells.iter().all(|c| c.row + c.row_span <= 2));
        let merged = t.cells[t.cell_index(1, 0).unwrap()].clone();
        assert_eq!(merged.row_span, 1);
        // Columns from the middle: the merged cell spanning columns 0..=2
        // of row 0 loses the one removed and stays at column 0.
        let mut t = grid(2, 4);
        t.cells
            .retain(|c| !(c.row == 0 && (1..=2).contains(&c.col)));
        if let Some(i) = t.cell_index(0, 0) {
            t.cells[i].col_span = 3;
        }
        t.remove_cols(1, 1);
        assert_eq!(t.cols(), 3);
        // Row 0: the merged cell and the last one; row 1: three cells.
        assert_eq!(t.cells.len(), 5);
        let merged = t.cells[t.cell_index(0, 0).unwrap()].clone();
        assert_eq!((merged.col, merged.col_span), (0, 2));
        assert!(t.cell_index(1, 2).is_some());
        // Never below one row or column; nothing past the end.
        let mut t = grid(2, 2);
        t.remove_rows(0, 2);
        t.remove_cols(5, 1);
        assert_eq!((t.rows(), t.cols()), (2, 2));
    }

    fn total(p: &BezPath) -> f64 {
        use kurbo::ParamCurveArclen as _;
        p.segments().map(|s| s.arclen(1e-6)).sum()
    }

    #[test]
    fn default_borders_draw_every_grid_line_once() {
        let t = grid(2, 3);
        let g = t.border_paths();
        assert_eq!(g.len(), 1);
        // 3 horizontal lines of 30 mm and 4 vertical lines of 20 mm.
        assert!((total(&g[0].1) - (90.0 + 80.0)).abs() < 1e-6);
    }

    #[test]
    fn outside_borders_of_a_selection_take_their_own_stroke() {
        let mut t = grid(3, 3);
        let sel = t.block_cells((0, 0), (1, 1));
        assert_eq!(sel, vec![(0, 0), (0, 1), (1, 0), (1, 1)]);
        t.apply_borders(
            &sel,
            BorderSet::Outside,
            EdgeBorder::Stroke(Box::new(red())),
        );
        let g = t.border_paths();
        let red_len = g
            .iter()
            .find(|(s, _)| *s == red())
            .map(|(_, p)| total(p))
            .unwrap_or(0.0);
        // The outline of a 20 x 20 block.
        assert!((red_len - 80.0).abs() < 1e-6, "{red_len}");
        // Inner lines of the block keep the table's border.
        let c = &t.cells[t.cell_index(0, 0).unwrap()];
        assert_eq!(c.borders.right, EdgeBorder::Table);
        assert_eq!(c.borders.top, EdgeBorder::Stroke(Box::new(red())));
    }

    #[test]
    fn each_border_choice_picks_its_sides() {
        let lens = |set: BorderSet| {
            let mut t = grid(3, 3);
            let sel = t.block_cells((0, 0), (1, 1));
            t.apply_borders(&sel, set, EdgeBorder::Stroke(Box::new(red())));
            t.border_paths()
                .iter()
                .find(|(s, _)| *s == red())
                .map(|(_, p)| total(p))
                .unwrap_or(0.0)
        };
        assert!((lens(BorderSet::All) - 120.0).abs() < 1e-6);
        assert!((lens(BorderSet::Inside) - 40.0).abs() < 1e-6);
        assert!((lens(BorderSet::Top) - 20.0).abs() < 1e-6);
        assert!((lens(BorderSet::Bottom) - 20.0).abs() < 1e-6);
        assert!((lens(BorderSet::Left) - 20.0).abs() < 1e-6);
        assert!((lens(BorderSet::Right) - 20.0).abs() < 1e-6);
        assert!((lens(BorderSet::InnerHorizontal) - 20.0).abs() < 1e-6);
        assert!((lens(BorderSet::InnerVertical) - 20.0).abs() < 1e-6);
    }

    #[test]
    fn no_border_removes_the_line_shared_with_a_neighbour() {
        let mut t = grid(1, 2);
        t.apply_borders(
            &[(0, 0)],
            BorderSet::Right,
            EdgeBorder::Stroke(Box::new(red())),
        );
        // The neighbour had its own setting later: the new one replaces it.
        t.apply_borders(&[(0, 1)], BorderSet::Left, EdgeBorder::None);
        let g = t.border_paths();
        assert!(g.iter().all(|(s, _)| *s != red()));
        let black: f64 = g.iter().map(|(_, p)| total(p)).sum();
        // Outline 20 + 20 + 10 + 10, no middle line.
        assert!((black - 60.0).abs() < 1e-6, "{black}");
    }

    /// Separated borders: each cell is a closed box of its own, and no
    /// table outline doubles the outer cells' borders (#4687).
    #[test]
    fn separated_borders_make_a_closed_box_per_cell() {
        let mut t = grid(1, 2);
        t.spacing = Some([2.0, 4.0]);
        let c = t.cells[0].clone();
        let b = t.cell_box(&c);
        assert_eq!(b, Rect::new(1.0, 2.0, 9.0, 8.0));
        let g = t.border_paths();
        let len: f64 = g.iter().map(|(_, p)| total(p)).sum();
        // Two boxes of 8 x 6.
        assert!((len - 2.0 * 28.0).abs() < 1e-6, "{len}");
        let closes = g
            .iter()
            .flat_map(|(_, p)| p.elements().iter())
            .filter(|e| matches!(e, crate::geometry::PathEl::ClosePath))
            .count();
        assert_eq!(closes, 2);
    }

    /// Expanded (as Convert to Curves does), a table with separated
    /// borders gives one closed curve a cell (#4687).
    #[test]
    fn separated_borders_expand_to_closed_curves() {
        let mut t = grid(3, 4);
        t.spacing = Some([1.0, 1.0]);
        let shape = crate::Shape::new(crate::ShapeId(1), crate::ShapeKind::Table(t));
        let closed = shape
            .expand(&[])
            .iter()
            .filter(|s| matches!(s.kind, crate::ShapeKind::Path { closed: true, .. }))
            .count();
        assert_eq!(closed, 12);
    }

    #[test]
    fn margins_per_side_place_the_text() {
        let mut t = grid(1, 1);
        t.margins = Some(CellMargins {
            left: 1.0,
            right: 2.0,
            top: 3.0,
            bottom: 4.0,
        });
        let c = t.cells[0].clone();
        assert_eq!(t.cell_inner(&c), Rect::new(1.0, 4.0, 8.0, 7.0));
        t.margins = None;
        assert_eq!(t.cell_inner(&c), Rect::new(1.0, 1.0, 9.0, 9.0));
    }

    #[test]
    fn insert_several_rows_and_columns() {
        let mut t = grid(2, 2);
        t.row_heights[1] = 7.0;
        t.insert_rows(2, 3, 1);
        assert_eq!(t.rows(), 5);
        assert_eq!(t.cells.len(), 10);
        assert!(t.row_heights[2..].iter().all(|h| (*h - 7.0).abs() < 1e-9));
        t.insert_cols(0, 2, 0);
        assert_eq!(t.cols(), 4);
        assert_eq!(t.cells.len(), 20);
        // The old first cell moved two columns right.
        assert!(t.cell_index(0, 2).is_some());
    }

    #[test]
    fn split_a_cell_into_three_rows_and_columns() {
        let mut t = grid(2, 2);
        assert!(t.split_rows(&[(0, 0)], 3));
        assert_eq!(t.rows(), 4);
        // The other cell of the row spans the new rows.
        let other = &t.cells[t.cell_index(0, 1).unwrap()];
        assert_eq!(other.row_span, 3);
        assert!(t.row_heights[..3]
            .iter()
            .all(|h| (*h - 10.0 / 3.0).abs() < 1e-9));
        assert!(t.cell_index(2, 0).is_some());
        // A merged band of three rows splits into three without new rows.
        assert!(t.split_rows(&[(0, 1)], 3));
        assert_eq!(t.rows(), 4);
        assert_eq!(t.cell_index(1, 1).map(|i| t.cells[i].row_span), Some(1));
        assert!(t.split_cols(&[(3, 1)], 4));
        assert_eq!(t.cols(), 5);
        assert!(!t.split_cols(&[(3, 1)], 1));
    }

    #[test]
    fn rows_and_columns_move_unless_a_merged_cell_would_break() {
        let mut t = grid(3, 1);
        t.row_heights = vec![1.0, 2.0, 3.0];
        t.cells[0].text = vec![crate::TextSpan::new("a", "Sans", 10.0)];
        assert!(t.move_rows(0, 1, 3));
        assert_eq!(t.row_heights, vec![2.0, 3.0, 1.0]);
        let a = t.cells.iter().find(|c| !c.text.is_empty()).unwrap();
        assert_eq!(a.row, 2);
        assert!(!t.move_rows(1, 1, 2), "a move onto itself does nothing");
        let mut m = grid(2, 3);
        m.cells.retain(|c| !(c.row == 0 && c.col == 1));
        m.cells[0].col_span = 2;
        assert!(!m.move_cols(2, 1, 1), "would cut the merged cell");
        assert!(m.move_cols(2, 1, 0));
    }

    #[test]
    fn dragging_lines_resizes_with_a_minimum() {
        let mut t = grid(2, 3);
        t.drag_col_line(1, 4.0);
        assert_eq!(t.col_widths, vec![14.0, 6.0, 10.0]);
        t.drag_col_line(1, 100.0);
        assert_eq!(t.col_widths, vec![19.0, 1.0, 10.0]);
        t.drag_col_line(3, -2.5);
        assert_eq!(t.col_widths[2], 7.5);
        t.drag_row_line(2, 5.0);
        assert_eq!(t.row_heights, vec![10.0, 15.0]);
        t.drag_row_line(1, f64::NAN);
        assert_eq!(t.row_heights, vec![10.0, 15.0]);
    }

    #[test]
    fn hit_finds_headers_corner_and_lines() {
        let t = grid(2, 3);
        assert_eq!(t.hit(Point::new(-1.0, 21.0), 1.0), Some(TableHit::Corner));
        assert_eq!(
            t.hit(Point::new(15.0, 21.5), 1.0),
            Some(TableHit::ColHeader(1))
        );
        assert_eq!(
            t.hit(Point::new(-2.0, 5.0), 1.0),
            Some(TableHit::RowHeader(1))
        );
        assert_eq!(
            t.hit(Point::new(10.4, 5.0), 1.0),
            Some(TableHit::ColLine(1))
        );
        assert_eq!(
            t.hit(Point::new(25.0, 10.3), 1.0),
            Some(TableHit::RowLine(1))
        );
        assert_eq!(t.hit(Point::new(15.0, 15.0), 1.0), None);
    }

    #[test]
    fn a_block_grows_over_merged_cells() {
        let mut t = grid(3, 3);
        // Merge (1,1)-(2,2).
        t.cells
            .retain(|c| !(c.row >= 1 && c.col >= 1 && !(c.row == 1 && c.col == 1)));
        let i = t.cell_index(1, 1).unwrap();
        t.cells[i].row_span = 2;
        t.cells[i].col_span = 2;
        let b = t.block_cells((0, 0), (1, 1));
        assert_eq!(b, vec![(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (2, 0)]);
        assert_eq!(t.span_of(&b), Some((0, 2, 0, 2)));
    }

    /// #4793: a table of 100 x 100 cells with a merged block draws its
    /// borders from the cells found once per grid position: every grid
    /// line once, none inside the merged block, a cell's own border kept.
    #[test]
    fn a_large_table_with_a_merged_block_draws_each_border_once() {
        let mut t = grid(100, 100);
        // Merge rows 10-11, columns 20-22.
        t.cells.retain(|c| {
            !((10..=11).contains(&c.row) && (20..=22).contains(&c.col) && !(c.row == 10 && c.col == 20))
        });
        let i = t.cell_index(10, 20).unwrap();
        t.cells[i].row_span = 2;
        t.cells[i].col_span = 3;
        let j = t.cell_index(50, 50).unwrap();
        t.cells[j].borders.top = EdgeBorder::Stroke(Box::new(red()));
        let g = t.border_paths();
        let length: f64 = g.iter().map(|(_, p)| total(p)).sum();
        // 101 lines each way of 1000 mm, less what lies inside the block:
        // one horizontal line 30 mm long, two vertical ones 20 mm long.
        let want = 2.0 * 101.0 * 1000.0 - 30.0 - 2.0 * 20.0;
        assert!((length - want).abs() < 1e-6, "{length} vs {want}");
        let red_len: f64 = g.iter().filter(|(s, _)| *s == red()).map(|(_, p)| total(p)).sum();
        assert!((red_len - 10.0).abs() < 1e-6, "{red_len}");
    }
}
