//! Higher-level editing operations built from commands: align, distribute,
//! transformations, lock, combine, bitmap import.

use crate::app::App;
use tracedraw_core::{
    document::{Shape, ShapeKind},
    geometry::{Affine, Point, Rect, Vec2},
    Command, ShapeId,
};

/// A bitmap prepared without touching the document, including its PNG encoding.
pub(crate) struct PreparedImage {
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

impl PreparedImage {
    pub(crate) fn encode(img: image::RgbaImage) -> Result<Self, String> {
        let (width, height) = img.dimensions();
        let png = crate::bitmap_fx::encode(&img).ok_or_else(|| "PNG encode failed".to_string())?;
        Ok(Self { png, width, height })
    }
}

/// The side of the key object that Butt Shapes sets the others against
/// (#5512).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtSide {
    Left,
    Right,
    Above,
    Below,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Right,
    Top,
    Bottom,
    CenterH,
    CenterV,
    CenterPage,
}

/// What Distribute spreads evenly: the left edges, centres or right
/// edges, or the gaps, along x; the same along y (Top and Bottom are the
/// top and bottom edges).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Distribute {
    Left,
    CentersH,
    Right,
    SpacingH,
    Top,
    CentersV,
    Bottom,
    SpacingV,
}

/// Where Distribute spreads the objects: between the outermost ones, or
/// across the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DistributeTo {
    #[default]
    Selection,
    Page,
    /// From the first object on, a set distance apart (`App::distribute_gap`):
    /// the gaps between them, or their edges or centres (#2005).
    Spacing,
    /// Across the page with the same gap at the page's edges as between
    /// the objects (#3768).
    PageEven,
    /// Inside the selected object that holds all the others (the
    /// largest), with the same gap at its edges as between the objects;
    /// that object stays put (#3768).
    Frame,
}

impl DistributeTo {
    /// The name kept in the preferences.
    pub fn id(self) -> &'static str {
        match self {
            DistributeTo::Selection => "selection",
            DistributeTo::Page => "page",
            DistributeTo::Spacing => "spacing",
            DistributeTo::PageEven => "page_even",
            DistributeTo::Frame => "frame",
        }
    }

    /// The extent a name stands for (the selection for an unknown name).
    pub fn from_id(id: &str) -> DistributeTo {
        match id {
            "page" => DistributeTo::Page,
            "spacing" => DistributeTo::Spacing,
            "page_even" => DistributeTo::PageEven,
            "frame" => DistributeTo::Frame,
            _ => DistributeTo::Selection,
        }
    }
}

/// The moves that spread `boxes` along x (`horizontal`) or y inside
/// `room` with equal gaps between them and at both of its edges, in the
/// order they lie; a row wider than the room overlaps evenly.
fn even_spread(boxes: &[(ShapeId, Rect)], room: Rect, horizontal: bool) -> Vec<Command> {
    let lo = |b: &Rect| if horizontal { b.x0 } else { b.y0 };
    let hi = |b: &Rect| if horizontal { b.x1 } else { b.y1 };
    let mut order: Vec<&(ShapeId, Rect)> = boxes.iter().filter(|(_, b)| b.is_finite()).collect();
    if order.is_empty() || !room.is_finite() {
        return Vec::new();
    }
    order.sort_by(|a, b| {
        (lo(&a.1) + hi(&a.1))
            .partial_cmp(&(lo(&b.1) + hi(&b.1)))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let total: f64 = order.iter().map(|(_, b)| hi(b) - lo(b)).sum();
    let gap = (hi(&room) - lo(&room) - total) / (order.len() + 1) as f64;
    let mut cursor = lo(&room) + gap;
    let mut cmds = Vec::new();
    for (id, b) in order {
        let d = cursor - lo(b);
        if d.abs() > 1e-9 {
            let v = if horizontal {
                Vec2::new(d, 0.0)
            } else {
                Vec2::new(0.0, d)
            };
            cmds.push(Command::TransformShapes {
                shapes: vec![*id],
                transform: Affine::translate(v),
            });
        }
        cursor += hi(b) - lo(b) + gap;
    }
    cmds
}


/// How Object > Align and Distribute > Arrange in Grid lays the selected
/// objects out.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridArrange {
    /// Objects in a row.
    pub columns: usize,
    /// The room between the columns and between the rows, mm.
    pub gap_x: f64,
    pub gap_y: f64,
    /// The cells are filled as text reads where the objects are now (top
    /// row first, left to right) instead of in the order the objects
    /// were selected.
    pub by_position: bool,
    /// Each column is as wide as its widest object and each row as tall
    /// as its tallest, instead of every cell being the size of the
    /// largest object.
    pub compact: bool,
    /// Where an object sits in its cell: 0 left, 1 centre, 2 right.
    pub align_x: u8,
    /// 0 top, 1 middle, 2 bottom.
    pub align_y: u8,
}

impl Default for GridArrange {
    fn default() -> Self {
        GridArrange {
            columns: 1,
            gap_x: 0.0,
            gap_y: 0.0,
            by_position: false,
            compact: false,
            align_x: 1,
            align_y: 1,
        }
    }
}

/// Bands of `boxes` along x (`across`: columns) or y (rows): indexes
/// into `boxes`, the bands in order of position (columns left to right,
/// rows top to bottom). A box joins a band when its centre lies inside
/// the band's extent and the band's centre inside the box, so boxes a
/// little out of line still share their column or row, and a box that
/// stands between two bands starts its own.
fn bands(boxes: &[Rect], across: bool) -> Vec<Vec<usize>> {
    let lo = |b: &Rect| if across { b.x0 } else { b.y0 };
    let hi = |b: &Rect| if across { b.x1 } else { b.y1 };
    let mid = |b: &Rect| (lo(b) + hi(b)) / 2.0;
    let mut order: Vec<usize> = (0..boxes.len()).collect();
    order.sort_by(|&a, &b| mid(&boxes[a]).total_cmp(&mid(&boxes[b])));
    // Each band: its members, extent and sum of centres.
    let mut out: Vec<(Vec<usize>, f64, f64, f64)> = Vec::new();
    for i in order {
        let b = &boxes[i];
        let joins = out.last().is_some_and(|(m, l, h, sum)| {
            let centre = sum / m.len() as f64;
            mid(b) >= *l && mid(b) <= *h && centre >= lo(b) && centre <= hi(b)
        });
        match out.last_mut() {
            Some((m, l, h, sum)) if joins => {
                m.push(i);
                *l = l.min(lo(b));
                *h = h.max(hi(b));
                *sum += mid(b);
            }
            _ => out.push((vec![i], lo(b), hi(b), mid(b))),
        }
    }
    let mut bands: Vec<Vec<usize>> = out.into_iter().map(|(m, ..)| m).collect();
    // Rows go from the top down (y grows upwards).
    if !across {
        bands.reverse();
    }
    bands
}

/// Space by rows and columns (#5180): the moves that put `boxes` into
/// the rows and columns they stand in now, `gap_x` apart from one column
/// to the next and `gap_y` from one row to the next, edge to edge. Each
/// column is as wide as its widest box and each row as tall as its
/// tallest; every box keeps its row and column (an empty place in a
/// row stays empty) and sits at the centre of its cell, so the grid
/// lines up across. The top left corner of the boxes stays put. One move
/// a box, in the order of `boxes`.
pub(crate) fn rows_columns_plan(boxes: &[Rect], gap_x: f64, gap_y: f64) -> Vec<Vec2> {
    let mut moves = vec![Vec2::ZERO; boxes.len()];
    if boxes.len() < 2 || boxes.iter().any(|b| !b.is_finite()) {
        return moves;
    }
    let gap_x = if gap_x.is_finite() { gap_x } else { 0.0 };
    let gap_y = if gap_y.is_finite() { gap_y } else { 0.0 };
    let cols = bands(boxes, true);
    let rows = bands(boxes, false);
    let left = boxes.iter().map(|b| b.x0).fold(f64::INFINITY, f64::min);
    let top = boxes.iter().map(|b| b.y1).fold(f64::NEG_INFINITY, f64::max);
    let mut cx = vec![0.0; boxes.len()];
    let mut x = left;
    for col in &cols {
        let w = col.iter().map(|&i| boxes[i].width()).fold(0.0, f64::max);
        for &i in col {
            cx[i] = x + w / 2.0;
        }
        x += w + gap_x;
    }
    let mut y = top;
    for row in &rows {
        let h = row.iter().map(|&i| boxes[i].height()).fold(0.0, f64::max);
        for &i in row {
            let c = boxes[i].center();
            moves[i] = Vec2::new(cx[i] - c.x, y - h / 2.0 - c.y);
        }
        y -= h + gap_y;
    }
    moves
}

fn gap_x_of(g: &GridArrange) -> f64 {
    if g.gap_x.is_finite() {
        g.gap_x.max(0.0)
    } else {
        0.0
    }
}

fn gap_y_of(g: &GridArrange) -> f64 {
    if g.gap_y.is_finite() {
        g.gap_y.max(0.0)
    } else {
        0.0
    }
}

/// How Fill With Copies lays out the copies; lengths in mm.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CopiesLayout {
    /// The gaps between neighbouring copies.
    pub gap_x: f64,
    pub gap_y: f64,
    /// Every other row half a step along and the rows closed up, so round
    /// objects (rhinestones, punched holes) pack as a honeycomb (#4962).
    pub stagger: bool,
    /// Room kept clear along the larger object's edge.
    pub margin: f64,
}

/// `v` when finite and positive, else 0.
fn fin_pos(v: f64) -> f64 {
    if v.is_finite() { v.max(0.0) } else { 0.0 }
}

impl App {
    /// The box Align and Distribute use for `s`: its bounds, grown by
    /// half its outline width with Use Outline.
    pub(crate) fn align_box(&self, s: &Shape) -> Rect {
        let b = self.visual_bounds(s);
        match (&s.stroke, self.align_use_outline) {
            (Some(st), true) if st.width.is_finite() && st.width > 0.0 => {
                b.inflate(st.width / 2.0, st.width / 2.0)
            }
            _ => b,
        }
    }

    /// The box of the clip frame whose contents are being edited.
    pub(crate) fn edited_clip_frame_box(&self) -> Option<Rect> {
        if !self.editing_clip_contents() {
            return None;
        }
        let b = self
            .clip_frame_edit
            .as_ref()
            .and_then(|(frame, _)| self.doc().find_shape(*frame))
            .map(|f| f.bounds())?;
        [b.x0, b.y0, b.x1, b.y1]
            .iter()
            .all(|v| v.is_finite())
            .then_some(b)
    }

    /// Align to the last-selected object; with one object, to the page
    /// (the menu, the L, R, T, B, E, C and P keys and scripts).
    pub fn align(&mut self, how: Align) {
        // With the Shape tool and nodes selected, the nodes align.
        if self.align_nodes_to(how) {
            return;
        }
        self.align_with(how, crate::ops2::AlignTo::ActiveObject);
    }

    /// Align the selected objects: to the last-selected object (to the
    /// page when there is only one), the page's edges, its centre, or each
    /// to the nearest grid line. Center to Page always takes the page
    /// centre.
    pub fn align_with(&mut self, how: Align, to: crate::ops2::AlignTo) {
        use crate::ops2::AlignTo;
        let shapes = self.selected_shapes();
        if shapes.is_empty() {
            return;
        }
        // Inside a clip frame being edited, the frame takes the page's
        // place: its contents line up with its box, as the page's
        // objects do with the page (#4734).
        let page = self.edited_clip_frame_box().unwrap_or_else(|| self.page_rect());
        let c = page.center();
        let target: Rect = match to {
            _ if how == Align::CenterPage => page,
            AlignTo::ActiveObject if shapes.len() > 1 => {
                // The key object when one is marked (#5033), else the
                // last selected.
                let key = self.key_object_in_selection();
                shapes
                    .iter()
                    .find(|s| Some(s.id) == key)
                    .or(shapes.last())
                    .map(|s| self.align_box(s))
                    .unwrap_or(page)
            }
            AlignTo::ActiveObject | AlignTo::PageEdge | AlignTo::Grid => page,
            AlignTo::PageCenter => Rect::new(c.x, c.y, c.x, c.y),
        };
        let geom = self.grid_geom();
        let on_grid = to == AlignTo::Grid && how != Align::CenterPage;
        // Cell edges of the grid (#4395); an angled grid lines objects up
        // on the crossings' rows and columns through its origin.
        let gx = |v: f64| geom.nearest_edge(v, true);
        let gy = |v: f64| geom.nearest_edge(v, false);
        let mut cmds = Vec::new();
        for s in &shapes {
            let b = self.align_box(s);
            let d = if on_grid {
                match how {
                    Align::Left => Vec2::new(gx(b.x0) - b.x0, 0.0),
                    Align::Right => Vec2::new(gx(b.x1) - b.x1, 0.0),
                    Align::CenterV => Vec2::new(gx(b.center().x) - b.center().x, 0.0),
                    Align::Top => Vec2::new(0.0, gy(b.y1) - b.y1),
                    Align::Bottom => Vec2::new(0.0, gy(b.y0) - b.y0),
                    Align::CenterH => Vec2::new(0.0, gy(b.center().y) - b.center().y),
                    Align::CenterPage => Vec2::ZERO,
                }
            } else {
                match how {
                    Align::Left => Vec2::new(target.x0 - b.x0, 0.0),
                    Align::Right => Vec2::new(target.x1 - b.x1, 0.0),
                    Align::Top => Vec2::new(0.0, target.y1 - b.y1),
                    Align::Bottom => Vec2::new(0.0, target.y0 - b.y0),
                    Align::CenterH => Vec2::new(0.0, target.center().y - b.center().y),
                    Align::CenterV => Vec2::new(target.center().x - b.center().x, 0.0),
                    Align::CenterPage => target.center() - b.center(),
                }
            };
            if d.hypot() > 1e-9 {
                cmds.push(Command::TransformShapes {
                    shapes: vec![s.id],
                    transform: Affine::translate(d),
                });
            }
        }
        if !cmds.is_empty() {
            let _ = self.run_batch_keeping_lines("Align", &cmds);
        }
    }

    /// Center to Page Horizontally (`horizontal`) or Vertically (#3752):
    /// each selected object moves across, or down, until its centre lies
    /// on the page centre's line; the other direction stays.
    pub fn center_to_page_axis(&mut self, horizontal: bool) {
        // Align::CenterV lines the centres up on a vertical line (moves
        // across); CenterH on a horizontal one (moves down).
        let how = if horizontal {
            Align::CenterV
        } else {
            Align::CenterH
        };
        self.align_with(how, crate::ops2::AlignTo::PageCenter);
    }

    /// Object > Align and Distribute > Fit to Page (#6181): the selected
    /// objects (`all` false), or every object of the page that Select All
    /// reaches (`all` true), scaled together in proportion until they
    /// fill the page across or down, whichever comes first, and centred
    /// on it. Their places among each other stay. Nothing happens when
    /// nothing is there or it has no size.
    pub fn fit_to_page(&mut self, all: bool) {
        let ids: Vec<ShapeId> = if all {
            self.selectable_ids()
        } else {
            self.selected_shapes().iter().map(|s| s.id).collect()
        };
        let mut area: Option<Rect> = None;
        for id in &ids {
            if let Some(s) = self.doc().find_shape(*id) {
                let b = self.align_box(s);
                if b.is_finite() {
                    area = Some(area.map_or(b, |m| m.union(b)));
                }
            }
        }
        let Some(m) = area else {
            return;
        };
        let page = self.edited_clip_frame_box().unwrap_or_else(|| self.page_rect());
        let k = fit_scale(m, page);
        let Some(k) = k else {
            return;
        };
        let t = Affine::translate(page.center().to_vec2())
            * Affine::scale(k)
            * Affine::translate(-m.center().to_vec2());
        let cmds = [Command::TransformShapes {
            shapes: ids.clone(),
            transform: t,
        }];
        let _ = self.run_batch_keeping_lines("Fit to Page", &cmds);
        if all {
            self.select(ids);
        }
    }

    /// The line Align Text Baselines (`top` false) or Align Text Tops
    /// (`top` true) lines `s` up by, as a height on the page (#5192): a
    /// text's first baseline, or the top of its first line (the font's
    /// ascent above that baseline), whatever letters it holds; any other
    /// object's bottom or top edge.
    pub(crate) fn text_line_y(&self, s: &Shape, top: bool) -> Option<f64> {
        if matches!(s.kind, ShapeKind::Text { .. }) {
            let parent = self.doc().parent_transform(s.id).unwrap_or(Affine::IDENTITY);
            if let Some((layout, to_page)) = crate::text_editing::layout_of_text_shape(s, parent)
            {
                if let Some(line) = layout.lines.first() {
                    let x = line.edges.first().copied().unwrap_or(0.0);
                    let y = if top {
                        line.baseline + line.ascent
                    } else {
                        line.baseline
                    };
                    let p = to_page * Point::new(x, y);
                    if p.y.is_finite() {
                        return Some(p.y);
                    }
                }
            }
        }
        let b = self.align_box(s);
        let y = if top { b.y1 } else { b.y0 };
        y.is_finite().then_some(y)
    }

    /// Text > Baseline > Align Text Baselines or Align Text
    /// Tops (#5192): the selected objects move up or down until their
    /// first baselines (or the tops of their first lines) are level with
    /// the last-selected object's, so texts of different sizes and letters
    /// sit on one line. Needs two objects.
    pub fn align_text_lines(&mut self, top: bool) {
        let shapes = self.selected_shapes();
        if shapes.len() < 2 {
            return;
        }
        let Some(target) = shapes.last().and_then(|s| self.text_line_y(s, top)) else {
            return;
        };
        let mut cmds = Vec::new();
        for s in &shapes[..shapes.len() - 1] {
            let Some(y) = self.text_line_y(s, top) else {
                continue;
            };
            let d = target - y;
            if d.abs() > 1e-9 {
                cmds.push(Command::TransformShapes {
                    shapes: vec![s.id],
                    transform: Affine::translate(Vec2::new(0.0, d)),
                });
            }
        }
        if !cmds.is_empty() {
            let _ = self.run_batch_keeping_lines("Align", &cmds);
        }
    }

    /// Butt Shapes (#5512): the selected objects other than the key (or
    /// last-selected) object move together, keeping their places among
    /// themselves, until their box sits against `side` of the key
    /// object's box with no gap: to the right or left their top edge
    /// lines up with its top, above or below their left edge with its
    /// left. Use Outline counts as it does for Align. One undo step;
    /// needs two objects.
    pub fn butt_shapes(&mut self, side: ButtSide) {
        let shapes = self.selected_shapes();
        if shapes.len() < 2 {
            return;
        }
        let key = self.key_object_in_selection();
        let anchor = shapes
            .iter()
            .position(|s| Some(s.id) == key)
            .unwrap_or(shapes.len() - 1);
        let a = self.align_box(&shapes[anchor]);
        let mut moving: Option<Rect> = None;
        let mut ids = Vec::new();
        for (i, s) in shapes.iter().enumerate() {
            if i == anchor {
                continue;
            }
            let b = self.align_box(s);
            moving = Some(moving.map_or(b, |m| m.union(b)));
            ids.push(s.id);
        }
        let Some(m) = moving else {
            return;
        };
        // Page y grows upwards: y1 is the top edge.
        let d = match side {
            ButtSide::Right => Vec2::new(a.x1 - m.x0, a.y1 - m.y1),
            ButtSide::Left => Vec2::new(a.x0 - m.x1, a.y1 - m.y1),
            ButtSide::Above => Vec2::new(a.x0 - m.x0, a.y1 - m.y0),
            ButtSide::Below => Vec2::new(a.x0 - m.x0, a.y0 - m.y1),
        };
        if !(d.x.is_finite() && d.y.is_finite()) || d.hypot() <= 1e-9 {
            return;
        }
        let cmds = [Command::TransformShapes {
            shapes: ids,
            transform: Affine::translate(d),
        }];
        let _ = self.run_batch_keeping_lines("Butt Shapes", &cmds);
    }

    /// The key object (#5033) while it is one of two or more selected
    /// objects; a selection without it has none.
    pub fn key_object_in_selection(&self) -> Option<ShapeId> {
        let k = self.key_object?;
        (self.selection.len() >= 2 && self.selection.contains(&k)).then_some(k)
    }

    /// Alt+click on `id` among two or more selected objects (#5033): it
    /// becomes the key object, or stops being it when it was already.
    /// Returns false (nothing done) when `id` is not selected or fewer
    /// than two objects are.
    pub fn toggle_key_object(&mut self, id: ShapeId) -> bool {
        if self.selection.len() < 2 || !self.selection.contains(&id) {
            return false;
        }
        self.key_object = if self.key_object_in_selection() == Some(id) {
            None
        } else {
            Some(id)
        };
        true
    }

    /// Distribute between the outermost selected objects (the menu).
    pub fn distribute(&mut self, how: Distribute) {
        self.distribute_with(how, DistributeTo::Selection);
    }

    /// How many objects `to` needs: three between the outermost ones, two
    /// across the page or a set distance apart.
    pub fn can_distribute(&self, to: DistributeTo) -> bool {
        let need = match to {
            DistributeTo::Selection | DistributeTo::Frame => 3,
            DistributeTo::Page | DistributeTo::Spacing => 2,
            DistributeTo::PageEven => 1,
        };
        self.selection.len() >= need
    }

    /// Spread the selected objects evenly along x or y: their left edges,
    /// centres or right edges (top, centres, bottom), or the gaps between
    /// them. Between the outermost objects they stay put; across the page
    /// the first and last touch its edges; with a set spacing the first
    /// stays put and the others follow it `distribute_gap` apart.
    pub fn distribute_with(&mut self, how: Distribute, to: DistributeTo) {
        if !self.can_distribute(to) {
            return;
        }
        let mut shapes = self.selected_shapes();
        let horizontal = matches!(
            how,
            Distribute::Left | Distribute::CentersH | Distribute::Right | Distribute::SpacingH
        );
        // With even margins the objects go along the axis with the same
        // gap between them and at the edges of the page or of the frame
        // object (the largest one, which stays put), whichever edges or
        // centres the button names (#3768).
        if matches!(to, DistributeTo::PageEven | DistributeTo::Frame) {
            let mut boxes: Vec<(ShapeId, Rect)> =
                shapes.iter().map(|s| (s.id, self.align_box(s))).collect();
            let room = if to == DistributeTo::Frame {
                let big = boxes
                    .iter()
                    .enumerate()
                    .max_by(|a, b| {
                        (a.1 .1.area())
                            .partial_cmp(&b.1 .1.area())
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
                    .map(|(i, _)| i)
                    .unwrap_or(0);
                boxes.remove(big).1
            } else {
                self.page_rect()
            };
            let cmds = even_spread(&boxes, room, horizontal);
            if !cmds.is_empty() {
                let _ = self.run_batch_keeping_lines("Distribute", &cmds);
            }
            return;
        }
        // Along the axis: the low and high edge of a box.
        let lo = |b: &Rect| if horizontal { b.x0 } else { b.y0 };
        let hi = |b: &Rect| if horizontal { b.x1 } else { b.y1 };
        // 0: low edges, 1: centres, 2: high edges, 3: gaps. Top is the
        // high edge along y (y grows upwards).
        let kind = match how {
            Distribute::Left | Distribute::Bottom => 0,
            Distribute::CentersH | Distribute::CentersV => 1,
            Distribute::Right | Distribute::Top => 2,
            Distribute::SpacingH | Distribute::SpacingV => 3,
        };
        let key = |b: &Rect| match kind {
            0 => lo(b),
            2 => hi(b),
            _ => (lo(b) + hi(b)) / 2.0,
        };
        let mut boxes: Vec<(Shape, Rect)> = shapes
            .drain(..)
            .map(|s| {
                let b = self.align_box(&s);
                (s, b)
            })
            .collect();
        boxes.sort_by(|a, b| {
            key(&a.1)
                .partial_cmp(&key(&b.1))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let n = boxes.len();
        let (first, last) = (boxes[0].1, boxes[n - 1].1);
        let page = self.page_rect();
        let (e0, e1) = (lo(&page), hi(&page));
        let mut moves: Vec<(ShapeId, f64)> = Vec::new();
        let mut shift = |s: &Shape, d: f64| moves.push((s.id, d));
        if kind == 3 {
            let total: f64 = boxes.iter().map(|(_, b)| hi(b) - lo(b)).sum();
            let (start, end) = match to {
                DistributeTo::Selection | DistributeTo::Spacing => (lo(&first), hi(&last)),
                // Spread with even margins above; the page otherwise.
                DistributeTo::Page | DistributeTo::PageEven | DistributeTo::Frame => (e0, e1),
            };
            let gap = match to {
                DistributeTo::Spacing => self.distribute_gap,
                _ => (end - start - total) / (n - 1) as f64,
            };
            let mut cursor = start;
            for (s, b) in &boxes {
                shift(s, cursor - lo(b));
                cursor += hi(b) - lo(b) + gap;
            }
        } else {
            let len = |b: &Rect| hi(b) - lo(b);
            let (k0, k1) = match to {
                DistributeTo::Selection => (key(&first), key(&last)),
                DistributeTo::Spacing => (
                    key(&first),
                    key(&first) + self.distribute_gap * (n - 1) as f64,
                ),
                DistributeTo::Page | DistributeTo::PageEven | DistributeTo::Frame => match kind {
                    0 => (e0, e1 - len(&last)),
                    1 => (e0 + len(&first) / 2.0, e1 - len(&last) / 2.0),
                    _ => (e0 + len(&first), e1),
                },
            };
            let step = (k1 - k0) / (n - 1) as f64;
            for (i, (s, b)) in boxes.iter().enumerate() {
                shift(s, k0 + step * i as f64 - key(b));
            }
        }
        // A set distance apart with a key object (#5033): the key stays
        // where it is and the others line up either side of it.
        if to == DistributeTo::Spacing {
            if let Some(k) = self.key_object_in_selection() {
                if let Some(&(_, dk)) = moves.iter().find(|(id, _)| *id == k) {
                    for m in &mut moves {
                        m.1 -= dk;
                    }
                }
            }
        }
        let cmds: Vec<Command> = moves
            .into_iter()
            .filter(|(_, d)| d.abs() > 1e-9 && d.is_finite())
            .map(|(id, d)| {
                let v = if horizontal {
                    Vec2::new(d, 0.0)
                } else {
                    Vec2::new(0.0, d)
                };
                Command::TransformShapes {
                    shapes: vec![id],
                    transform: Affine::translate(v),
                }
            })
            .collect();
        if !cmds.is_empty() {
            let _ = self.run_batch_keeping_lines("Distribute", &cmds);
        }
    }

    /// Align and Distribute > Space by rows and columns (#5180): the
    /// selected objects stay in the rows and columns they stand in and
    /// go `gap_x` apart from column to column and `gap_y` from row to
    /// row (mm, edge to edge), lined up across the grid; see
    /// [`rows_columns_plan`]. One undo step.
    pub fn space_rows_and_columns(&mut self, gap_x: f64, gap_y: f64) {
        let shapes = self.selected_shapes();
        if shapes.len() < 2 {
            return;
        }
        let boxes: Vec<Rect> = shapes.iter().map(|s| self.align_box(s)).collect();
        let moves = rows_columns_plan(&boxes, gap_x, gap_y);
        let cmds: Vec<Command> = shapes
            .iter()
            .zip(moves)
            .filter(|(_, d)| d.hypot() > 1e-9)
            .map(|(s, d)| Command::TransformShapes {
                shapes: vec![s.id],
                transform: Affine::translate(d),
            })
            .collect();
        if !cmds.is_empty() {
            let _ = self.run_batch_keeping_lines(crate::quick_cmds::ROWS_COLUMNS_LABEL, &cmds);
        }
    }

    /// Object > Align and Distribute > Arrange in Grid (#3489): the
    /// selected objects, in the order they were selected, go into rows of
    /// `columns` cells, left to right and top to bottom, starting at the
    /// top left corner of the selection. Every cell is as wide as the
    /// widest object and as tall as the tallest, `gap_x` and `gap_y` (mm)
    /// apart, and each object sits at its cell's centre. One undo step.
    pub fn arrange_in_grid(&mut self, columns: usize, gap_x: f64, gap_y: f64) {
        self.arrange_in_grid_with(&GridArrange {
            columns,
            gap_x,
            gap_y,
            ..GridArrange::default()
        });
    }

    /// Where Arrange in Grid set as `g` puts each selected object: its
    /// id, the box it is laid out by and how far it moves. Empty with
    /// fewer than two objects. The dialog's preview draws this and
    /// [`App::arrange_in_grid_with`] carries it out.
    pub fn arrange_grid_plan(&self, g: &GridArrange) -> Vec<(tracedraw_core::ShapeId, Rect, Vec2)> {
        let shapes = self.selected_shapes();
        if shapes.len() < 2 || g.columns == 0 {
            return Vec::new();
        }
        let mut boxes: Vec<(tracedraw_core::ShapeId, Rect)> = shapes
            .iter()
            .map(|s| (s.id, self.align_box(s)))
            .filter(|(_, b)| b.is_finite())
            .collect();
        if boxes.len() < 2 {
            return Vec::new();
        }
        let (gap_x, gap_y) = (gap_x_of(g), gap_y_of(g));
        let cell_w = boxes.iter().map(|(_, b)| b.width()).fold(0.0, f64::max);
        let cell_h = boxes.iter().map(|(_, b)| b.height()).fold(0.0, f64::max);
        let all = boxes.iter().skip(1).fold(boxes[0].1, |a, (_, b)| a.union(*b));
        if g.by_position {
            // As text reads where the objects are now: bands of objects
            // about level with each other, top band first, each band
            // left to right.
            boxes.sort_by(|a, b| b.1.center().y.total_cmp(&a.1.center().y));
            let mut bands: Vec<Vec<(tracedraw_core::ShapeId, Rect)>> = Vec::new();
            for item in boxes {
                match bands.last_mut() {
                    Some(band) if (band[0].1.center().y - item.1.center().y) <= cell_h / 2.0 => {
                        band.push(item)
                    }
                    _ => bands.push(vec![item]),
                }
            }
            for band in &mut bands {
                band.sort_by(|a, b| a.1.center().x.total_cmp(&b.1.center().x));
            }
            boxes = bands.into_iter().flatten().collect();
        }
        let rows = boxes.len().div_ceil(g.columns);
        let cols = g.columns.min(boxes.len());
        // The size of each column and row: all alike, or each its own.
        let mut widths = vec![cell_w; cols];
        let mut heights = vec![cell_h; rows];
        if g.compact {
            widths = vec![0.0; cols];
            heights = vec![0.0; rows];
            for (i, (_, b)) in boxes.iter().enumerate() {
                let (c, r) = (i % g.columns, i / g.columns);
                widths[c] = widths[c].max(b.width());
                heights[r] = heights[r].max(b.height());
            }
        }
        // y grows upwards: the first row is at the top.
        let (left, top) = (all.x0, all.y1);
        let (ax, ay) = (
            f64::from(g.align_x.min(2)) / 2.0,
            f64::from(g.align_y.min(2)) / 2.0,
        );
        boxes
            .iter()
            .enumerate()
            .map(|(i, (id, b))| {
                let (c, r) = (i % g.columns, i / g.columns);
                let x0 = left + widths[..c].iter().sum::<f64>() + gap_x * c as f64;
                let y1 = top - heights[..r].iter().sum::<f64>() - gap_y * r as f64;
                let x = x0 + (widths[c] - b.width()) * ax;
                let y = y1 - (heights[r] - b.height()) * ay;
                (*id, *b, Vec2::new(x - b.x0, y - b.y1))
            })
            .collect()
    }

    /// Arrange in Grid with every option of its dialog (see
    /// [`GridArrange`]). One undo step.
    pub fn arrange_in_grid_with(&mut self, g: &GridArrange) {
        let cmds: Vec<Command> = self
            .arrange_grid_plan(g)
            .into_iter()
            .filter(|(_, _, d)| d.hypot() > 1e-9)
            .map(|(id, _, d)| Command::TransformShapes {
                shapes: vec![id],
                transform: Affine::translate(d),
            })
            .collect();
        if !cmds.is_empty() {
            let _ = self.run_batch_keeping_lines("Arrange in Grid", &cmds);
        }
    }

    /// Where Fill With Copies with these gaps (mm) puts the copies: the
    /// smaller object's id and box and, for each place where a whole
    /// copy fits inside the larger, how far the object moves to it (top
    /// row first, left to right). None unless two objects are selected;
    /// no places when none fits.
    pub fn fill_with_copies_plan(
        &self,
        gap_x: f64,
        gap_y: f64,
    ) -> Option<(tracedraw_core::ShapeId, Rect, Vec<Vec2>)> {
        self.fill_with_copies_layout_plan(&CopiesLayout {
            gap_x,
            gap_y,
            ..Default::default()
        })
    }

    /// [`App::fill_with_copies_plan`] with every setting: honeycomb rows
    /// and a margin kept clear along the larger object's edge (#4962).
    /// A copy fits when its own outline, not only its box, is inside the
    /// larger object, at least the margin from its edge, and no part of
    /// that edge (a hole, a notch) comes inside the copy.
    pub fn fill_with_copies_layout_plan(
        &self,
        l: &CopiesLayout,
    ) -> Option<(tracedraw_core::ShapeId, Rect, Vec<Vec2>)> {
        use tracedraw_core::geometry::{flatten, PathEl, Shape as _};
        let shapes = self.selected_shapes();
        if shapes.len() != 2 {
            return None;
        }
        let area = |s: &Shape| {
            let b = s.page_path().bounding_box();
            b.width() * b.height()
        };
        let (frame, item) = if area(&shapes[0]) >= area(&shapes[1]) {
            (&shapes[0], &shapes[1])
        } else {
            (&shapes[1], &shapes[0])
        };
        let fp = frame.page_path();
        let ip = item.page_path();
        let fb = fp.bounding_box();
        let ib = ip.bounding_box();
        let (w, h) = (ib.width(), ib.height());
        let (gx, gy) = (fin_pos(l.gap_x), fin_pos(l.gap_y));
        let margin = fin_pos(l.margin);
        if !(w > 1e-6 && h > 1e-6 && fb.is_finite() && ib.is_finite()) {
            return None;
        }
        // The usable area: the frame's box less the margin.
        let ub = Rect::new(fb.x0 + margin, fb.y0 + margin, fb.x1 - margin, fb.y1 - margin);
        let (step_x, step_y) = if l.stagger {
            // Round objects the gap apart across the rows too.
            (w + gx, (h + gy) * 3f64.sqrt() / 2.0)
        } else {
            (w + gx, h + gy)
        };
        let half = if l.stagger { step_x / 2.0 } else { 0.0 };
        let cols = ((ub.width() + gx) / step_x).floor().max(0.0) as usize;
        let rows = if ub.height() + 1e-9 < h {
            0
        } else {
            ((ub.height() - h) / step_y + 1e-9).floor() as usize + 1
        };
        if cols == 0 || rows == 0 || cols.saturating_mul(rows) > 20_000 {
            return Some((item.id, ib, Vec::new()));
        }
        // Centred in the usable area; shifted rows start half a step on.
        let x0 = ub.x0 + (ub.width() - (cols as f64 * step_x - gx) - half) / 2.0;
        let y1 = ub.y1 - (ub.height() - ((rows - 1) as f64 * step_y + h)) / 2.0;
        // The copy's outline, pulled a hair towards its middle so a copy
        // that just touches the edge still counts as inside.
        let tol = (w.min(h) / 50.0).clamp(1e-3, 0.2);
        let mut outline = Vec::new();
        flatten(&ip, tol, &mut |el| {
            if let PathEl::MoveTo(q) | PathEl::LineTo(q) = el {
                outline.push(q);
            }
        });
        let c = ib.center();
        let e = 1e-6 * (1.0 + w.max(h));
        let k = (1.0 - e / w.max(h)).max(0.0);
        let outline: Vec<Point> = outline.into_iter().map(|q| c + (q - c) * k).collect();
        // The frame's edge as segments, for the margin and for holes.
        let mut edge: Vec<(Point, Point)> = Vec::new();
        let mut start = Point::ZERO;
        let mut last = Point::ZERO;
        flatten(&fp, (fb.width().min(fb.height()) / 500.0).clamp(1e-3, 0.2), &mut |el| match el {
            PathEl::MoveTo(q) => {
                start = q;
                last = q;
            }
            PathEl::LineTo(q) => {
                edge.push((last, q));
                last = q;
            }
            PathEl::ClosePath => {
                edge.push((last, start));
                last = start;
            }
            _ => {}
        });
        let near_edge = |q: Point| {
            edge.iter().any(|&(a, b)| {
                let ab = b - a;
                let t = ((q - a).dot(ab) / ab.hypot2().max(1e-18)).clamp(0.0, 1.0);
                (q - (a + ab * t)).hypot() < margin - e
            })
        };
        let fits = |d: Vec2| {
            let r = ib + d;
            outline.iter().all(|&q| fp.contains(q + d))
                && (margin <= 0.0 || !outline.iter().any(|&q| near_edge(q + d)))
                && !edge.iter().any(|&(a, _)| {
                    a.x > r.x0 && a.x < r.x1 && a.y > r.y0 && a.y < r.y1 && ip.contains(a - d)
                })
        };
        // Top row first, left to right, as text reads.
        let places: Vec<Vec2> = (0..rows)
            .flat_map(|row| (0..=cols).map(move |col| (row, col)))
            .filter_map(|(row, col)| {
                let shift = if row % 2 == 1 { half } else { 0.0 };
                if col == cols && shift == 0.0 {
                    return None;
                }
                let x = x0 + shift + col as f64 * step_x;
                let y = y1 - row as f64 * step_y - h;
                let d = Vec2::new(x - ib.x0, y - ib.y0);
                fits(d).then_some(d)
            })
            .collect();
        Some((item.id, ib, places))
    }

    /// Object > Align and Distribute > Fill With Copies (#3834): of the
    /// two selected objects, the smaller goes in a grid of copies, `gap_x`
    /// by `gap_y` mm apart and centred, over every place inside the larger
    /// where a whole copy fits; the object itself takes the first place.
    /// They become the selection, and the status line tells how many
    /// there are, which this returns (0: none fit).
    pub fn fill_with_copies(&mut self, gap_x: f64, gap_y: f64) -> usize {
        self.fill_with_copies_layout(&CopiesLayout {
            gap_x,
            gap_y,
            ..Default::default()
        })
    }

    /// Fill With Copies with every setting (#4962).
    pub fn fill_with_copies_layout(&mut self, l: &CopiesLayout) -> usize {
        let Some(layer) = self.active_layer() else {
            return 0;
        };
        let Some((item_id, _, places)) = self.fill_with_copies_layout_plan(l) else {
            return 0;
        };
        let n = places.len();
        self.status = crate::i18n::trf("status.fill_with_copies", &[("n", &n.to_string())]);
        let Some(first) = places.first() else {
            return 0;
        };
        let Some(item) = self.selected_shapes().into_iter().find(|s| s.id == item_id) else {
            return 0;
        };
        let mut cmds = vec![Command::TransformShapes {
            shapes: vec![item.id],
            transform: Affine::translate(*first),
        }];
        let mut ids = vec![item.id];
        for d in &places[1..] {
            let id = self.engine.new_shape_id();
            let mut copy = crate::app::reid_pub(item.clone(), id, &mut self.engine);
            copy.transform_by(Affine::translate(*d));
            ids.push(id);
            cmds.push(Command::AddShape { layer, shape: copy });
        }
        if let Err(e) = self.engine.run_batch("Fill With Copies", &cmds) {
            self.status = e.to_string();
            return 0;
        }
        self.select(ids);
        n
    }

    /// Copies of the selection right on top of it, which become the
    /// selection (a transform that leaves the originals).
    pub(crate) fn duplicate_in_place(&mut self) {
        let saved = self.duplicate_offset;
        self.duplicate_offset = Vec2::ZERO;
        // Copies in place start a Duplicate of their own (#559): left as
        // they are, the next Duplicate uses the offset; moved, turned or
        // scaled, it repeats that step from them, as after Ctrl+D (#3520).
        self.last_duplicate.clear();
        self.duplicate();
        self.last_duplicate_in_place = true;
        self.duplicate_offset = saved;
    }

    /// Overprint the fill (`fill`) or the outline of the painted objects
    /// of the selection (#1200).
    pub fn set_overprint(&mut self, fill: bool, on: bool) {
        let shapes: Vec<_> = self.paint_targets().iter().map(|s| s.id).collect();
        if shapes.is_empty() {
            return;
        }
        self.run(Command::SetOverprint {
            shapes,
            fill: fill.then_some(on),
            outline: (!fill).then_some(on),
        });
    }

    pub fn set_locked(&mut self, locked: bool) {
        if self.selection.is_empty() {
            return;
        }
        let shapes = self.selection.clone();
        self.run(Command::SetLocked { shapes, locked });
        if locked {
            self.selection.clear();
        }
    }

    pub fn set_visible(&mut self, visible: bool) {
        if self.selection.is_empty() {
            return;
        }
        let shapes = self.selection.clone();
        self.run(Command::SetVisible { shapes, visible });
        if !visible {
            self.selection.clear();
        }
    }

    pub fn show_all(&mut self) {
        let ids: Vec<_> = self
            .doc()
            .page(self.page)
            .map(|p| {
                p.layers
                    .iter()
                    .flat_map(|l| &l.shapes)
                    .filter(|s| !s.visible)
                    .map(|s| s.id)
                    .collect()
            })
            .unwrap_or_default();
        if !ids.is_empty() {
            self.run(Command::SetVisible {
                shapes: ids,
                visible: true,
            });
        }
    }

    /// Unlock object `id` and select it.
    pub fn unlock_object(&mut self, id: tracedraw_core::ShapeId) {
        self.run(Command::SetLocked {
            shapes: vec![id],
            locked: false,
        });
        if self.doc().find_shape(id).is_some_and(|s| !s.locked) {
            self.select(vec![id]);
        }
    }

    pub fn unlock_all(&mut self) {
        let ids: Vec<_> = self
            .doc()
            .page(self.page)
            .map(|p| {
                p.layers
                    .iter()
                    .flat_map(|l| &l.shapes)
                    .filter(|s| s.locked)
                    .map(|s| s.id)
                    .collect()
            })
            .unwrap_or_default();
        if !ids.is_empty() {
            self.run(Command::SetLocked {
                shapes: ids,
                locked: false,
            });
        }
    }

    pub fn combine(&mut self) {
        if self.selection.len() < 2 {
            return;
        }
        let shapes = self.selection.clone();
        // Artistic texts make one text, still text (#3763: Combine made
        // them curves).
        if self.combine_texts(&shapes) {
            return;
        }
        // Objects of one group (selected inside it): the curve they make
        // stays in the group, where the bottom one was (#2640: Combine
        // did nothing there).
        if self.shared_group(&shapes).is_some() {
            self.combine_in_group(shapes);
            return;
        }
        // Make everything a curve first so Combine has paths to merge.
        // One step with the Combine: a rectangle combined with an
        // ellipse took two Undos, the first leaving them as curves.
        // The curve takes the look of the object picked last (picked
        // with a marquee, the bottom one), as Weld does (#5826: it took
        // the top one's).
        let style = self.combine_style();
        let mark = self.engine.begin_group();
        self.convert_to_curves();
        self.run(Command::Combine {
            shapes: shapes.clone(),
            style,
        });
        self.engine.end_group(mark, "Combine");
        // The result keeps the id of the part on top, which is not the
        // last one picked when they were picked from the top down: select
        // the one that is left. The selection named a part combined away,
        // so nothing was selected after Combine.
        let mut kept = shapes.clone();
        self.doc().retain_existing(&mut kept);
        self.selection = kept;
    }

    /// [`Self::combine`] on artistic texts of one layer, turned alike:
    /// one text of them all, read from the top line down and left to
    /// right, a space between texts on one line and a line break between
    /// lines, each part keeping its own look. The top left one keeps its
    /// place and id; false (nothing done) for other
    /// selections. Breaking the text apart gives its lines back.
    ///
    /// With Options > Edit "Combine keeps texts as text" on (#5574),
    /// texts sized apart (one scaled bigger than the other) and texts
    /// with the same effects combine as text too: each part's letters
    /// take its scale into their size.
    fn combine_texts(&mut self, ids: &[tracedraw_core::ShapeId]) -> bool {
        let loose = self.settings.combine_text_loose;
        let doc = self.doc();
        #[allow(clippy::type_complexity)]
        let mut parts: Vec<(
            tracedraw_core::ShapeId,
            Vec<tracedraw_core::document::TextSpan>,
            Point,
            f64,
            Point,
        )> = Vec::new();
        let mut first: Option<Shape> = None;
        let mut parent = None;
        for id in ids {
            let Some(s) = doc.find_shape(*id) else {
                return false;
            };
            let ShapeKind::Text {
                spans,
                origin: own_origin,
                frame: None,
                on_path: None,
                ..
            } = &s.kind
            else {
                return false;
            };
            if spans.is_empty() {
                return false;
            }
            if !s.effects.is_empty() {
                let same = loose && first.as_ref().is_none_or(|f| f.effects == s.effects);
                if !same {
                    return false;
                }
            }
            let Ok((here, _)) = doc.locate(*id) else {
                return false;
            };
            // Each text's place in the first one's own space: texts moved
            // apart (lines pasted from another program, each placed by its
            // own move, #5002) combine as well as texts typed in place.
            let mut scale = 1.0;
            let origin = match (&first, parent) {
                (None, _) => {
                    first = Some(s.clone());
                    parent = Some(here);
                    *own_origin
                }
                (Some(f), Some(p)) => {
                    let (a, b) = (f.transform.as_coeffs(), s.transform.as_coeffs());
                    if p != here {
                        return false;
                    }
                    if !a[..4]
                        .iter()
                        .zip(&b[..4])
                        .all(|(a, b)| (a - b).abs() < 1e-9)
                    {
                        match loose.then(|| text_scale_ratio(&a, &b)).flatten() {
                            Some(k) => scale = k,
                            None => return false,
                        }
                    }
                    f.transform.inverse() * s.transform * *own_origin
                }
                _ => return false,
            };
            let spans: Vec<tracedraw_core::document::TextSpan> = spans
                .iter()
                .cloned()
                .map(|mut t| {
                    t.size_pt *= scale;
                    t
                })
                .collect();
            let size = spans.iter().map(|t| t.size_pt).fold(0.0, f64::max) * 25.4 / 72.0;
            parts.push((*id, spans, origin, size, *own_origin));
        }
        if parts.len() < 2 {
            return false;
        }
        // Top line first (y goes up), then left to right.
        parts.sort_by(|a, b| {
            let same = (a.2.y - b.2.y).abs() < 0.5 * a.3.max(b.3);
            if same {
                a.2.x.total_cmp(&b.2.x)
            } else {
                b.2.y.total_cmp(&a.2.y)
            }
        });
        let Some(Shape { kind: ShapeKind::Text { align, para, .. }, .. }) = first else {
            return false;
        };
        let keep = parts[0].0;
        // In the kept text's own space.
        let origin = parts[0].4;
        let mut spans = parts[0].1.clone();
        for w in parts.windows(2) {
            let (prev, next) = (&w[0], &w[1]);
            let same = (prev.2.y - next.2.y).abs() < 0.5 * prev.3.max(next.3);
            let mut gap = next.1[0].clone();
            gap.text = if same { " ".into() } else { "\n".into() };
            spans.push(gap);
            spans.extend(next.1.iter().cloned());
        }
        let kind = ShapeKind::Text {
            spans,
            origin,
            frame: None,
            align,
            para,
            on_path: None,
        };
        let gone: Vec<tracedraw_core::ShapeId> =
            parts.iter().skip(1).map(|p| p.0).collect();
        let cmds = vec![
            Command::SetShapeKind { shape: keep, kind },
            Command::DeleteShapes { shapes: gone },
        ];
        if let Err(e) = self.engine.run_batch("Combine", &cmds) {
            self.status = e.to_string();
            return true;
        }
        self.select(vec![keep]);
        true
    }

    /// The object whose look Combine gives the curve: the target of the
    /// shaping commands, the one picked last or, picked with a marquee,
    /// the bottom one (#5826).
    fn combine_style(&self) -> Option<tracedraw_core::ShapeId> {
        self.selected_shapes_target_last().last().map(|s| s.id)
    }

    /// [`Self::combine`] on objects of one group: made curves, then one
    /// curve of them all with the look of the object picked last (see
    /// [`Self::combine_style`]), in the group where the bottom one was;
    /// one undo step.
    fn combine_in_group(&mut self, ids: Vec<tracedraw_core::ShapeId>) {
        let style = self.combine_style();
        let mark = self.engine.begin_group();
        self.convert_to_curves();
        let Some(group) = self.shared_group(&ids) else {
            self.engine.end_group(mark, "Combine");
            return;
        };
        let mut parts: Vec<Shape> = ids
            .iter()
            .filter_map(|id| self.doc().shape_on_page(*id))
            .collect();
        parts.sort_by_key(|s| self.z_key(s.id));
        let (Some(bottom), Some(top)) = (parts.first().cloned(), parts.last().cloned()) else {
            self.engine.end_group(mark, "Combine");
            return;
        };
        let open = |s: &Shape| matches!(s.kind, ShapeKind::Path { closed: false, .. });
        let any_open = parts.iter().any(open);
        let mut path = tracedraw_core::BezPath::new();
        for s in &parts {
            let part = s.page_path();
            if any_open && !open(s) {
                path.extend(tracedraw_core::command::close_subpaths(&part));
            } else {
                path.extend(part);
            }
        }
        let mut combined = Shape::new(
            top.id,
            ShapeKind::Path {
                path,
                closed: !any_open,
            },
        );
        let look = style
            .and_then(|id| parts.iter().find(|s| s.id == id))
            .unwrap_or(&top);
        combined.fill = look.fill.for_result(look.transform, &combined.page_path());
        combined.stroke = look.stroke.clone();
        combined.opacity = look.opacity;
        let gone: Vec<_> = parts.iter().map(|s| s.id).collect();
        if let Some(cmd) = self.regroup_command(group, &gone, bottom.id, vec![combined]) {
            if let Err(e) = self.engine.run(&cmd) {
                self.status = e.to_string();
            }
        }
        self.engine.end_group(mark, "Combine");
        self.select(vec![top.id]);
    }

    /// The group that directly holds every one of `ids`, when they are
    /// all objects of one group (selected inside it, #2640).
    pub(crate) fn shared_group(
        &self,
        ids: &[tracedraw_core::ShapeId],
    ) -> Option<tracedraw_core::ShapeId> {
        let doc = self.doc();
        let mut shared = None;
        for id in ids {
            let parent = *doc.ancestors(*id).last()?;
            if !matches!(doc.find_shape(parent)?.kind, ShapeKind::Group { .. }) {
                return None;
            }
            match shared {
                None => shared = Some(parent),
                Some(p) if p == parent => {}
                _ => return None,
            }
        }
        shared
    }

    /// Where `id` lies in the stacking order: the place of the object on
    /// its layer that holds it, then its own place in the group or clip
    /// frame holding it, so objects of one group sort as they are
    /// stacked in it.
    pub(crate) fn z_key(&self, id: tracedraw_core::ShapeId) -> (usize, usize) {
        let doc = self.doc();
        let up = doc.ancestors(id);
        let outer = up.first().copied().unwrap_or(id);
        let top = doc.locate(outer).map(|(_, i)| i).unwrap_or(0);
        let inner = up
            .last()
            .and_then(|p| doc.find_shape(*p))
            .and_then(|p| match &p.kind {
                ShapeKind::Group { children } => children.iter().position(|c| c.id == id),
                ShapeKind::ClipFrame { contents, .. } => contents.iter().position(|c| c.id == id),
                _ => None,
            })
            .unwrap_or(0);
        (top, inner)
    }

    /// The command that takes objects `gone` out of `group` and puts
    /// `made` (in page space) in it where `at` is: in its place when it
    /// goes, else right above it. `None` when the group cannot hold them
    /// (no such group, or one squashed flat).
    pub(crate) fn regroup_command(
        &self,
        group: tracedraw_core::ShapeId,
        gone: &[tracedraw_core::ShapeId],
        at: tracedraw_core::ShapeId,
        made: Vec<Shape>,
    ) -> Option<Command> {
        let doc = self.doc();
        let g = doc.find_shape(group)?;
        let ShapeKind::Group { children } = &g.kind else {
            return None;
        };
        // The space the group's objects are drawn in.
        let space = doc.parent_transform(group)? * g.transform;
        let det = space.determinant();
        if !det.is_finite() || det.abs() < 1e-12 {
            return None;
        }
        let back = space.inverse();
        let index = children
            .iter()
            .position(|c| c.id == at)
            .or_else(|| children.iter().position(|c| gone.contains(&c.id)))?;
        let mut made = made.into_iter().map(|mut m| {
            m.transform = back * m.transform;
            m
        });
        let mut out = Vec::with_capacity(children.len() + 1);
        for (i, c) in children.iter().enumerate() {
            let stays = !gone.contains(&c.id);
            if i == index && !stays {
                out.extend(made.by_ref());
            }
            if stays {
                out.push(c.clone());
            }
            if i == index && stays {
                out.extend(made.by_ref());
            }
        }
        Some(Command::SetShapeKind {
            shape: group,
            kind: ShapeKind::Group { children: out },
        })
    }

    /// The menu label of the group Break Apart breaks first when a
    /// selected object carries a contour, a blend or an extrusion (Break
    /// Contour Group Apart and the like), else `None`.
    pub fn effect_group_to_break(&self) -> Option<&'static str> {
        use tracedraw_core::live::Effect;
        self.selection.iter().find_map(|id| {
            let (_, s) = self.doc().shape(*id).ok()?;
            s.effects.iter().find_map(|e| match e {
                Effect::Contour { .. } => Some("menu.object.break_contour_apart"),
                Effect::Blend { .. } => Some("menu.object.break_blend_apart"),
                Effect::Extrude { .. } => Some("menu.object.break_extrude_apart"),
                _ => None,
            })
        })
    }

    /// The label and shortcut state of Break Apart for the menus: the
    /// drop shadow's, an effect group's, else plain Break Apart.
    pub fn break_apart_label(&self) -> &'static str {
        if self.breaks_effect_shadow() {
            "menu.object.break_shadows_apart"
        } else if self.can_break_shadow_apart() {
            "menu.object.break_shadow_apart"
        } else {
            self.effect_group_to_break()
                .unwrap_or("menu.object.break_apart")
        }
    }

    /// Break Apart: every subpath becomes an object; the pieces come out
    /// selected.
    pub fn break_apart(&mut self) {
        // A drop shadow breaks off its object first (Break Drop Shadow
        // Apart).
        if self.can_break_shadow_apart() {
            self.break_shadow_apart();
            return;
        }
        // A contour, blend or extrude group: its steps become objects of
        // their own beside the object (Break Contour Group Apart, #424).
        if self.effect_group_to_break().is_some() {
            self.break_effect_groups();
            return;
        }
        let ids = self.selection.clone();
        // Objects picked inside a group break apart there (#6675: Break
        // Apart did nothing on them).
        if !ids.is_empty() && ids.iter().all(|id| self.shared_group(&[*id]).is_some()) {
            self.break_apart_in_groups(&ids);
            return;
        }
        let before: std::collections::HashSet<tracedraw_core::ShapeId> = self
            .doc()
            .pages
            .iter()
            .flat_map(|p| &p.layers)
            .flat_map(|l| &l.shapes)
            .map(|s| s.id)
            .collect();
        // Artistic text breaks into its lines, a single line into its
        // words, a single word into its characters; curves into their
        // subpaths. One undo step for the whole selection.
        let mut cmds = Vec::new();
        // Top of the stack first: an object's pieces go right above it, so
        // the places read for the objects below it stay true.
        let mut order = ids.clone();
        order.sort_by_key(|id| std::cmp::Reverse(self.doc().locate(*id).map_or(0, |(_, i)| i)));
        for id in &order {
            // A QR code object comes apart into its plain curves, the
            // background and the dark squares, for shaping (#6733: Break
            // Apart did nothing on it).
            if self
                .doc()
                .find_shape(*id)
                .is_some_and(|s| s.qr.is_some() && matches!(s.kind, ShapeKind::Group { .. }))
            {
                cmds.push(Command::Ungroup { group: *id });
                continue;
            }
            // A dimension frees its lines, arrowheads and label (#644).
            if let Some(mut c) = self.dimension_break_commands(*id) {
                cmds.append(&mut c);
                continue;
            }
            // An envelope, perspective or distortion first becomes part of
            // the curves (#647).
            if let Some(mut c) = self.warp_break_commands(*id) {
                cmds.append(&mut c);
                continue;
            }
            match self.text_break_commands(*id) {
                Some(mut c) => cmds.append(&mut c),
                None => cmds.push(Command::BreakApart { shape: *id }),
            }
        }
        if let Err(e) = self.engine.run_batch("Break Apart", &cmds) {
            self.status = e.to_string();
        }
        let mut pieces: Vec<tracedraw_core::ShapeId> = self
            .doc()
            .pages
            .iter()
            .flat_map(|p| &p.layers)
            .flat_map(|l| &l.shapes)
            .map(|s| s.id)
            .filter(|id| !before.contains(id) || ids.contains(id))
            .collect();
        pieces.sort_by_key(|id| id.0);
        self.select(pieces);
    }

    /// [`Self::break_apart`] on objects selected inside groups (#6675):
    /// each one's pieces take its place in its group, in the group's
    /// space, the pieces selected; one undo step.
    fn break_apart_in_groups(&mut self, ids: &[tracedraw_core::ShapeId]) {
        let mark = self.engine.begin_group();
        let mut picked = Vec::new();
        for id in ids {
            let Some(group) = self.shared_group(&[*id]) else {
                continue;
            };
            let Some(mut shape) = self.doc().shape_on_page(*id) else {
                continue;
            };
            // Broken in a drawing of its own, then put back numbered for
            // this one.
            let mut scratch = tracedraw_core::Document::new("break", tracedraw_core::Size::new(100.0, 100.0));
            let Some(layer) = scratch.pages.first().and_then(|p| p.layers.first()).map(|l| l.id) else {
                continue;
            };
            let sid = scratch.ids_mut().shape();
            shape.id = sid;
            let broke = Command::AddShape { layer, shape }
                .apply(&mut scratch)
                .and_then(|_| Command::BreakApart { shape: sid }.apply(&mut scratch));
            if broke.is_err() {
                continue;
            }
            let pieces: Vec<Shape> = scratch
                .pages
                .iter()
                .flat_map(|p| &p.layers)
                .flat_map(|l| &l.shapes)
                .cloned()
                .collect();
            if pieces.len() < 2 {
                continue;
            }
            let pieces: Vec<Shape> = pieces
                .into_iter()
                .map(|p| {
                    let nid = self.engine.new_shape_id();
                    crate::app::reid_pub(p, nid, &mut self.engine)
                })
                .collect();
            let made: Vec<_> = pieces.iter().map(|p| p.id).collect();
            if let Some(cmd) = self.regroup_command(group, &[*id], *id, pieces) {
                match self.engine.run(&cmd) {
                    Ok(_) => picked.extend(made),
                    Err(e) => self.status = e.to_string(),
                }
            }
        }
        self.engine.end_group(mark, "Break Apart");
        if !picked.is_empty() {
            self.select(picked);
        }
    }

    /// Object > Break Apart Keeping Holes (#3700): each curve becomes one
    /// object per island, the holes staying in the parts around them (the
    /// counter of an O stays in the O). The pieces come out selected,
    /// one undo step.
    pub fn break_apart_keep_holes(&mut self) {
        let ids = self.selection.clone();
        let before: std::collections::HashSet<tracedraw_core::ShapeId> = self
            .doc()
            .pages
            .iter()
            .flat_map(|p| &p.layers)
            .flat_map(|l| &l.shapes)
            .map(|s| s.id)
            .collect();
        let mut order = ids.clone();
        order.sort_by_key(|id| std::cmp::Reverse(self.doc().locate(*id).map_or(0, |(_, i)| i)));
        // A text (or other object that is not a curve yet) becomes curves
        // first, in the same undo step: on a word not converted the
        // command did nothing at all (#3700).
        let symbols = self.doc().symbols.clone();
        let mut cmds: Vec<Command> = Vec::new();
        for id in &order {
            let shape = self.doc().find_shape(*id).cloned();
            if let Some(s) = shape.filter(|s| {
                !matches!(
                    s.kind,
                    ShapeKind::Path { .. }
                        | ShapeKind::ClipFrame { .. }
                        | ShapeKind::Group { .. }
                        | ShapeKind::Table(_)
                        | ShapeKind::SymbolInstance { .. }
                        | ShapeKind::Bitmap { .. }
                ) && s.converts_to_curves()
            }) {
                let engine = &mut self.engine;
                let mut next_id = || engine.new_shape_id();
                if let Some(c) = s.converted_to_curves(&symbols, &mut next_id) {
                    cmds.push(Command::SetShapeKind {
                        shape: s.id,
                        kind: c.kind,
                    });
                    if c.effects != s.effects || c.parked_effects != s.parked_effects {
                        cmds.push(Command::SetEffectStack {
                            shape: s.id,
                            effects: c.effects,
                            parked: c.parked_effects,
                        });
                    }
                }
            }
            cmds.push(Command::BreakApartKeepHoles { shape: *id });
        }
        if cmds.is_empty() {
            return;
        }
        if let Err(e) = self.engine.run_batch("Break Apart", &cmds) {
            self.status = e.to_string();
        }
        let mut pieces: Vec<tracedraw_core::ShapeId> = self
            .doc()
            .pages
            .iter()
            .flat_map(|p| &p.layers)
            .flat_map(|l| &l.shapes)
            .map(|s| s.id)
            .filter(|id| !before.contains(id) || ids.contains(id))
            .collect();
        pieces.sort_by_key(|id| id.0);
        self.select(pieces);
    }

    /// The commands that break apart `id` when it has an outline warp a bake
    /// takes (`None` otherwise): the warp made part of its curves (#647),
    /// then a text in one curve per letter (each warped as the whole text
    /// is, holes kept), a curve in its parts. The first piece keeps the
    /// object; the others go right above it with its look and other
    /// effects. Groups, clip frames, tables and symbols have nothing to
    /// break and keep their warps (Convert to Curves bakes them), and so
    /// does a text inside a group.
    pub(crate) fn warp_break_commands(
        &mut self,
        id: tracedraw_core::ShapeId,
    ) -> Option<Vec<Command>> {
        let doc = self.doc();
        let shape = doc.find_shape(id)?.clone();
        if matches!(
            shape.kind,
            ShapeKind::Group { .. }
                | ShapeKind::ClipFrame { .. }
                | ShapeKind::Table(_)
                | ShapeKind::SymbolInstance { .. }
        ) {
            return None;
        }
        let place = doc.locate(id).ok();
        let letters = tracedraw_core::live::warped_letters(&shape);
        if letters.is_some() && place.is_none() {
            return None;
        }
        let baked = tracedraw_core::live::bake_outline_warps(&shape)?;
        let closed = |p: &tracedraw_core::geometry::BezPath| {
            p.elements()
                .iter()
                .any(|e| matches!(e, tracedraw_core::geometry::PathEl::ClosePath))
        };
        let mut cmds = vec![Command::SetEffectStack {
            shape: id,
            effects: baked.effects.clone(),
            parked: baked.parked_effects.clone(),
        }];
        match (place, letters) {
            (Some((layer, index)), Some(letters)) if !letters.is_empty() => {
                for (k, path) in letters.into_iter().enumerate() {
                    let kind = ShapeKind::Path {
                        closed: closed(&path),
                        path,
                    };
                    if k == 0 {
                        cmds.push(Command::SetShapeKind { shape: id, kind });
                    } else {
                        let mut s = baked.clone();
                        s.id = self.engine.new_shape_id();
                        s.uid = None;
                        s.kind = kind;
                        let new_id = s.id;
                        cmds.push(Command::AddShape { layer, shape: s });
                        cmds.push(Command::Reorder {
                            shape: new_id,
                            layer,
                            index: index + k,
                        });
                    }
                }
            }
            _ => {
                cmds.push(Command::SetShapeKind {
                    shape: id,
                    kind: baked.kind,
                });
                cmds.push(Command::BreakApart { shape: id });
            }
        }
        Some(cmds)
    }

    /// The commands that break the paragraph text `id` apart (`None` when
    /// it is in a chain of frames, vertical, overflowing or one line): one
    /// artistic text per line as the frame lays it out, where the line is
    /// drawn, with the same look; the first keeps the object (#3763: Break
    /// Apart did nothing on a text frame). Breaking a line again gives its
    /// words, then its letters.
    fn frame_text_break_commands(
        &mut self,
        id: tracedraw_core::ShapeId,
    ) -> Option<Vec<Command>> {
        if self.chain_of(id).len() > 1 {
            return None;
        }
        let doc = self.doc();
        let (layer, index) = doc.locate(id).ok()?;
        let shape = doc.find_shape(id)?.clone();
        let ShapeKind::Text {
            spans,
            origin,
            frame: Some(frame),
            para,
            on_path: None,
            ..
        } = &shape.kind
        else {
            return None;
        };
        let (layout, _) = crate::text_editing::layout_of_text_shape(
            &shape,
            tracedraw_core::geometry::Affine::IDENTITY,
        )?;
        let text: Vec<char> = tracedraw_core::document::spans_text(spans).chars().collect();
        if layout.vertical || layout.overflow || layout.fitted_chars < text.len() {
            return None;
        }
        // Each line without the spaces it ends or starts with; empty lines
        // are left out.
        let lines: Vec<(usize, usize)> = layout
            .lines
            .iter()
            .filter_map(|l| {
                let (mut a, mut b) = (l.start_char, l.end_char.min(text.len()));
                while a < b && text[a].is_whitespace() {
                    a += 1;
                }
                while b > a && text[b - 1].is_whitespace() {
                    b -= 1;
                }
                (a < b).then_some((a, b))
            })
            .collect();
        if lines.len() < 2 {
            return None;
        }
        let shift = tracedraw_core::document::text_layout_shift(
            *origin,
            Some(*frame),
            false,
            para.columns_from_right(),
        );
        let mut para = para.clone();
        para.vertical_align = Default::default();
        let mut cmds = Vec::new();
        for (k, (a, b)) in lines.iter().enumerate() {
            let (head, _) = tracedraw_core::document::split_spans_at(spans, *b);
            let (_, piece) = tracedraw_core::document::split_spans_at(&head, *a);
            let (x, baseline, _, _) = layout.caret(*a)?;
            let at = shift * tracedraw_core::geometry::Point::new(x, baseline);
            let kind = ShapeKind::Text {
                spans: piece,
                origin: at,
                frame: None,
                align: tracedraw_core::document::TextAlign::Left,
                para: para.clone(),
                on_path: None,
            };
            if k == 0 {
                cmds.push(Command::SetShapeKind { shape: id, kind });
            } else {
                let mut s = shape.clone();
                s.id = self.engine.new_shape_id();
                s.uid = None;
                s.kind = kind;
                let new_id = s.id;
                cmds.push(Command::AddShape { layer, shape: s });
                cmds.push(Command::Reorder {
                    shape: new_id,
                    layer,
                    index: index + k,
                });
            }
        }
        Some(cmds)
    }

    /// The commands that break the artistic text `id` apart (`None` when
    /// it is not artistic text, or holds a single character): each piece
    /// a text object of its own with the same look, placed where its
    /// letters were. The first piece keeps the object (its id, place in
    /// the stacking order and properties); the others go right above it.
    /// Whether Break Apart does something to `shape` beyond a curve's
    /// subpaths: an outline warp to bake into curves (#647), or artistic
    /// text of more than one line, word or character.
    pub(crate) fn breaks_apart(shape: &Shape) -> bool {
        // A clip frame whose frame is a curve of several parts (#1607).
        if shape.has_outline_warp() || shape.breaks_into_parts() || shape.qr.is_some() {
            return true;
        }
        match &shape.kind {
            ShapeKind::Text {
                spans,
                frame: None,
                on_path: None,
                ..
            } => text_pieces(&tracedraw_core::document::spans_text(spans)).len() > 1,
            _ => false,
        }
    }

    pub(crate) fn text_break_commands(
        &mut self,
        id: tracedraw_core::ShapeId,
    ) -> Option<Vec<Command>> {
        let doc = self.doc();
        let (layer, index) = doc.locate(id).ok()?;
        let shape = doc.find_shape(id)?.clone();
        if matches!(&shape.kind, ShapeKind::Text { frame: Some(_), on_path: None, .. }) {
            return self.frame_text_break_commands(id);
        }
        let ShapeKind::Text {
            spans,
            origin,
            frame: None,
            para,
            on_path: None,
            ..
        } = &shape.kind
        else {
            return None;
        };
        let pieces = text_pieces(&tracedraw_core::document::spans_text(spans));
        if pieces.len() < 2 {
            return None;
        }
        let (layout, _) = crate::text_editing::layout_of_text_shape(
            &shape,
            tracedraw_core::geometry::Affine::IDENTITY,
        )?;
        let mut cmds = Vec::new();
        for (k, (a, b)) in pieces.iter().enumerate() {
            let (head, _) = tracedraw_core::document::split_spans_at(spans, *b);
            let (_, piece) = tracedraw_core::document::split_spans_at(&head, *a);
            let (_, baseline, _, _) = layout.caret(*a)?;
            // The piece's left edge on the line: of right-to-left words
            // (Hebrew, Arabic) the first letter is on the right, and a
            // piece placed from there ran over the next one (#6365).
            let x = (*a..=*b)
                .filter_map(|i| layout.caret(i).map(|c| c.0))
                .fold(f64::INFINITY, f64::min);
            if !x.is_finite() {
                return None;
            }
            // Where the piece starts in the text's own space: the written
            // line's place turned into a column for vertical text, so its
            // pieces go down the column (and its lines to the left)
            // instead of side by side (#1303).
            let at = layout.line_frame() * tracedraw_core::geometry::Point::new(x, baseline);
            let kind = ShapeKind::Text {
                spans: piece,
                origin: tracedraw_core::geometry::Point::new(origin.x + at.x, origin.y + at.y),
                frame: None,
                align: tracedraw_core::document::TextAlign::Left,
                para: para.clone(),
                on_path: None,
            };
            if k == 0 {
                cmds.push(Command::SetShapeKind { shape: id, kind });
            } else {
                let mut s = shape.clone();
                s.id = self.engine.new_shape_id();
                s.uid = None;
                s.kind = kind;
                let new_id = s.id;
                cmds.push(Command::AddShape { layer, shape: s });
                cmds.push(Command::Reorder {
                    shape: new_id,
                    layer,
                    index: index + k,
                });
            }
        }
        Some(cmds)
    }

    /// Import a raster image as a bitmap object at the page centre (96 dpi).
    /// One undo step, named Import: the picture, its inks, its link to the
    /// file and the pages of a TIFF's other pictures come and go together
    /// (#5882: the link was a step of its own, so the first Ctrl+Z seemed
    /// to do nothing and Ctrl+Shift+Z had two steps to bring back).
    pub fn import_bitmap(&mut self, path: &std::path::Path) {
        let mark = self.engine.begin_group();
        self.import_bitmap_steps(path);
        self.engine.end_group(mark, "Import");
    }

    fn import_bitmap_steps(&mut self, path: &std::path::Path) {
        let bytes = match crate::files::read(path) {
            Ok(b) => b,
            Err(e) => {
                self.status = crate::i18n::trf(
                    "status.could_not_read",
                    &[("p", &path.display().to_string()), ("e", &e.to_string())],
                );
                return;
            }
        };
        // Print-size pictures too (#2000); a CMYK JPEG or TIFF keeps its
        // inks and shows them as the drawing's CMYK colours show (#2163).
        // A plain JPEG is taken apart once, its pixels the JPEG's own
        // (#3914: it was taken apart a second time to see that they were).
        let plain = plain_jpeg(&bytes);
        let jpeg_pixels = plain.is_some();
        let picture = match plain.map_or_else(|| crate::bitmap_file::read(&bytes), Ok) {
            Ok(p) => p,
            Err(e) => {
                self.status = crate::i18n::trf(
                    "status.could_not_read",
                    &[("p", &path.display().to_string()), ("e", &e)],
                );
                return;
            }
        };
        // A picture dragged in from another program (#2349) lies in a file
        // of the drag's own: no name and no link to it.
        let dropped = is_dropped_picture(path);
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(String::from)
            .filter(|_| !dropped);
        let frame_name = name.clone();
        // At the resolution the file records, else 96 dpi; a picture its
        // orientation stands upright has its across and down swapped.
        let dpi = crate::image_dpi::resolution(&bytes).map(|(x, y)| {
            if crate::files::picture_turns_sideways(&bytes) {
                (y, x)
            } else {
                (x, y)
            }
        });
        let planes = picture.planes;
        // A JPEG whose pixels are the picture's (not turned by its Exif
        // orientation, not CMYK) is kept, so a packed .tdraw saves the
        // JPEG instead of a PNG two to three times its size (#2849).
        let (w, h) = picture.rgba.dimensions();
        let keep_jpeg = jpeg_pixels
            || (planes.is_none()
                && tracedraw_core::jpeg_source::decodes_to(&bytes, w, h, picture.rgba.as_raw()));
        // A 1-bit, grayscale or indexed file keeps its colour mode; all
        // came in as RGB (#3025).
        let placed = if planes.is_none() && picture.mode != crate::bitmap_file::FileMode::Rgb {
            match crate::bitmap_file::encode_as(&picture.rgba, picture.mode) {
                Some(png) => self.place_png_at(png, w, h, name, dpi),
                None => self.place_image_at(picture.rgba, name, dpi),
            }
        } else {
            self.place_image_at(picture.rgba, name, dpi)
        };
        let Some(id) = placed else {
            return;
        };
        if keep_jpeg {
            if let Some(ShapeKind::Bitmap { png, .. }) = self.doc().find_shape(id).map(|s| &s.kind)
            {
                tracedraw_core::jpeg_source::remember(png, bytes.as_slice().into());
            }
        }
        if let Some(planes) = planes {
            // The pixels as the object keeps them, with the inks beside.
            let png = match self.doc().find_shape(id).map(|s| &s.kind) {
                Some(ShapeKind::Bitmap { png, .. }) => Some(png.clone()),
                _ => None,
            };
            if let Some(png) = png {
                let inks =
                    tracedraw_core::picture_inks::PictureInks::cmyk(png.as_slice(), planes.into());
                if let Err(e) = self.engine.amend(&Command::SetPictureInks {
                    shape: id,
                    cmyk: true,
                    inks: Some(Box::new(inks)),
                }) {
                    self.status = e.to_string();
                }
            }
        }
        // Remember where it came from: Image > Update from Link re-reads it.
        // Options > Global > File Formats can embed it only (#3089).
        if !dropped && self.settings.formats.import_link_pictures {
            self.run(Command::SetObjectData {
                shape: id,
                data: vec![("bitmap.link".into(), path.display().to_string())],
            });
        }
        // A TIFF of several pictures (#5012): the first one is placed, the
        // others each on a page of its own after the page in use, each
        // page the size of its picture, with the same undo step.
        self.add_tiff_frame_pages(&bytes, frame_name.as_deref());
        self.select(vec![id]);
    }

    /// The pictures after the first of a multi-picture TIFF `bytes`, each
    /// on a new page of its size (its pixels at the resolution it
    /// records, else 96 dpi) put after the page in use, in their order;
    /// joined to the undo step just made. Returns the pages added.
    pub fn add_tiff_frame_pages(&mut self, bytes: &[u8], name: Option<&str>) -> usize {
        let frames = crate::bitmap_file::tiff_frame_count(bytes);
        if frames < 2 {
            return 0;
        }
        let at = self
            .doc()
            .pages
            .iter()
            .position(|p| p.id == self.page)
            .map_or(self.doc().pages.len(), |i| i + 1);
        let mut cmds = Vec::new();
        let mut unread = 0;
        for frame in 1..frames {
            let Some((pic, dpi)) = crate::bitmap_file::read_tiff_frame(bytes, frame) else {
                unread += 1;
                continue;
            };
            let (w, h) = pic.rgba.dimensions();
            let mode = pic.mode;
            let png = if mode != crate::bitmap_file::FileMode::Rgb {
                crate::bitmap_file::encode_as(&pic.rgba, mode)
            } else {
                crate::bitmap_fx::encode(&pic.rgba)
            };
            let Some(png) = png else {
                unread += 1;
                continue;
            };
            let (dx, dy) =
                dpi.unwrap_or((crate::image_dpi::DEFAULT_DPI, crate::image_dpi::DEFAULT_DPI));
            let (mm_w, mm_h) = (w as f64 * 25.4 / dx, h as f64 * 25.4 / dy);
            if !(mm_w > 0.0 && mm_h > 0.0 && mm_w.is_finite() && mm_h.is_finite()) {
                unread += 1;
                continue;
            }
            let mut shape = Shape::new(
                self.engine.new_shape_id(),
                ShapeKind::Bitmap {
                    rect: Rect::new(0.0, 0.0, mm_w, mm_h),
                    width_px: w,
                    height_px: h,
                    png: png.into(),
                    fx: None,
                },
            );
            shape.stroke = None;
            shape.name = name.map(|n| format!("{n} ({})", frame + 1));
            cmds.push(Command::InsertPage {
                at: at + cmds.len(),
                name: None,
                size: tracedraw_core::Size::new(mm_w, mm_h),
                layer: None,
                shapes: vec![shape],
            });
        }
        let added = cmds.len();
        if added > 0 {
            if let Err(e) = self.engine.amend_batch("Import", &cmds) {
                self.status = e.to_string();
                return 0;
            }
        }
        if unread > 0 {
            self.status = crate::i18n::trf("status.tiff_frames_unread", &[("n", &unread.to_string())]);
        }
        added
    }

    /// Double-clicking the Rectangle tool: a rectangle exactly the size of
    /// the page (a page frame), behind every object of the layer
    /// (#2640: it came in front and hid the drawing),
    /// selected; one undo step.
    pub fn add_page_frame(&mut self) {
        let size = self.page_size();
        let Some(layer) = self.active_layer() else {
            return;
        };
        let id = self.engine.new_shape_id();
        let mut shape = Shape::new(
            id,
            ShapeKind::Rect {
                rect: Rect::new(0.0, 0.0, size.width, size.height),
                radius: 0.0,
                corners: None,
            },
        );
        self.apply_defaults(&mut shape);
        let cmds = [
            Command::AddShape { layer, shape },
            Command::Reorder {
                shape: id,
                layer,
                index: 0,
            },
        ];
        match self.engine.run_batch("Create Object", &cmds) {
            Ok(_) => self.select(vec![id]),
            Err(e) => self.status = e.to_string(),
        }
    }

    /// Shift + double-click on the Rectangle tool: a rectangle around the
    /// selection as it is drawn (its effects included), selected; with
    /// nothing selected, the page frame.
    pub fn add_selection_frame(&mut self) {
        let Some(b) = self.selection_bounds().filter(|b| {
            b.width().is_finite() && b.height().is_finite() && b.width() > 0.0 && b.height() > 0.0
        }) else {
            self.add_page_frame();
            return;
        };
        if let Some(id) = self.new_shape(tracedraw_core::ShapeKind::Rect {
            rect: b,
            radius: 0.0,
            corners: None,
        }) {
            self.select(vec![id]);
        }
    }

    /// Page > Page Background > Bitmap: an image file as the page's
    /// background, scaled to cover the page.
    pub fn set_page_background_image(
        &mut self,
        page: tracedraw_core::PageId,
        path: &std::path::Path,
    ) {
        let bytes = match crate::files::read(path) {
            Ok(b) => b,
            Err(e) => {
                self.status = crate::i18n::trf(
                    "status.could_not_read",
                    &[("p", &path.display().to_string()), ("e", &e.to_string())],
                );
                return;
            }
        };
        // Print-size pictures too (#2000).
        let img = match crate::files::decode_picture(&bytes)
            .map_err(|e| e.to_string())
            .and_then(crate::files::rgba8_of)
        {
            Ok(i) => i,
            Err(e) => {
                self.status = crate::i18n::trf(
                    "status.could_not_read",
                    &[("p", &path.display().to_string()), ("e", &e.to_string())],
                );
                return;
            }
        };
        let Some(png) = crate::bitmap_fx::encode(&img) else {
            return;
        };
        let size = self.page_size();
        self.run(Command::SetPageBackground {
            page,
            background: Some(tracedraw_core::Fill::Pattern(
                tracedraw_core::Pattern::Bitmap {
                    png: png.into(),
                    width_px: img.width(),
                    height_px: img.height(),
                    size_mm: size.width.max(size.height),
                    placement: Default::default(),
                },
            )),
        });
    }

    /// Place an RGBA image at the page centre at 96 dpi; returns the new shape.
    pub fn place_image(
        &mut self,
        img: image::RgbaImage,
        name: Option<String>,
    ) -> Option<tracedraw_core::ShapeId> {
        self.place_image_at(img, name, None)
    }

    /// Place an RGBA image at the page centre at `dpi` (horizontal,
    /// vertical), or 96 dpi when `None`; returns the new shape.
    pub fn place_image_at(
        &mut self,
        img: image::RgbaImage,
        name: Option<String>,
        dpi: Option<(f64, f64)>,
    ) -> Option<tracedraw_core::ShapeId> {
        let image = match PreparedImage::encode(img) {
            Ok(image) => image,
            Err(error) => {
                self.status = crate::i18n::trf("status.could_not_encode_image", &[("e", &error)]);
                return None;
            }
        };
        self.place_prepared_image(
            image,
            name,
            dpi,
            self.page_rect().center(),
            self.active_layer()?,
        )
    }

    /// Place a picture already encoded as the PNG a bitmap keeps (`w` by
    /// `h` pixels) at the page centre, as [`App::place_image_at`] does:
    /// a 1-bit, grayscale or indexed picture keeps its mode so (#3025).
    pub fn place_png_at(
        &mut self,
        png: Vec<u8>,
        w: u32,
        h: u32,
        name: Option<String>,
        dpi: Option<(f64, f64)>,
    ) -> Option<tracedraw_core::ShapeId> {
        let image = PreparedImage {
            png,
            width: w,
            height: h,
        };
        self.place_prepared_image(
            image,
            name,
            dpi,
            self.page_rect().center(),
            self.active_layer()?,
        )
    }

    /// Commit an already encoded image at its final centre in one undo step.
    pub(crate) fn place_prepared_image(
        &mut self,
        image: PreparedImage,
        name: Option<String>,
        dpi: Option<(f64, f64)>,
        center: Point,
        layer: tracedraw_core::LayerId,
    ) -> Option<tracedraw_core::ShapeId> {
        let PreparedImage {
            png,
            width: w,
            height: h,
        } = image;
        let (dpi_x, dpi_y) =
            dpi.unwrap_or((crate::image_dpi::DEFAULT_DPI, crate::image_dpi::DEFAULT_DPI));
        let mm_w = w as f64 * 25.4 / dpi_x;
        let mm_h = h as f64 * 25.4 / dpi_y;
        let c = center;
        let rect = Rect::new(
            c.x - mm_w / 2.0,
            c.y - mm_h / 2.0,
            c.x + mm_w / 2.0,
            c.y + mm_h / 2.0,
        );
        let id = self.engine.new_shape_id();
        let mut shape = Shape::new(
            id,
            ShapeKind::Bitmap {
                rect,
                width_px: w,
                height_px: h,
                png: png.into(),
                fx: None,
            },
        );
        shape.stroke = None;
        shape.name = name;
        self.run(Command::AddShape { layer, shape });
        self.select(vec![id]);
        let _ = Point::ZERO;
        Some(id)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shaping {
    Weld,
    Trim,
    Intersect,
    Simplify,
    FrontMinusBack,
    BackMinusFront,
    Boundary,
}

impl Shaping {
    pub const ALL: [Shaping; 7] = [
        Shaping::Weld,
        Shaping::Trim,
        Shaping::Intersect,
        Shaping::Simplify,
        Shaping::FrontMinusBack,
        Shaping::BackMinusFront,
        Shaping::Boundary,
    ];

    /// Whether the operation can leave its source objects or its target
    /// as they were (Weld, Trim and Intersect).
    pub fn can_leave_originals(self) -> bool {
        matches!(self, Shaping::Weld | Shaping::Trim | Shaping::Intersect)
    }

    /// What the menus and the property bar leave: Trim keeps the objects
    /// that cut, Intersect keeps both, the others replace them (Boundary
    /// draws around them and keeps them all).
    pub fn default_leave(self) -> (bool, bool) {
        match self {
            Shaping::Trim => (true, false),
            Shaping::Intersect | Shaping::Boundary => (true, true),
            _ => (false, false),
        }
    }

    /// The name kept in the preferences.
    pub fn id(self) -> &'static str {
        match self {
            Shaping::Weld => "weld",
            Shaping::Trim => "trim",
            Shaping::Intersect => "intersect",
            Shaping::Simplify => "simplify",
            Shaping::FrontMinusBack => "front_minus_back",
            Shaping::BackMinusFront => "back_minus_front",
            Shaping::Boundary => "boundary",
        }
    }

    pub fn from_id(id: &str) -> Shaping {
        Shaping::ALL
            .into_iter()
            .find(|s| s.id() == id)
            .unwrap_or(Shaping::Weld)
    }

    /// With one object selected it waits for a click on the target, as
    /// the other drawing programs do (#562).
    pub fn picks_target(self) -> bool {
        matches!(self, Shaping::Weld | Shaping::Trim | Shaping::Intersect)
    }

    /// Whether it can start with `selected` objects selected: enough of
    /// them, or one when it then waits for the target.
    pub fn ready(self, selected: usize) -> bool {
        selected >= self.needs() || (selected == 1 && self.picks_target())
    }

    /// How many objects it needs selected.
    pub fn needs(self) -> usize {
        match self {
            Shaping::Simplify | Shaping::Boundary => 1,
            _ => 2,
        }
    }
}

/// The objects of a group (groups inside opened), their transforms
/// composed with the group's so each `page_path` is in page space;
/// empty for anything but a group.
fn group_leaves(s: &Shape) -> Vec<Shape> {
    fn walk(s: &Shape, parent: tracedraw_core::geometry::Affine, out: &mut Vec<Shape>) {
        let t = parent * s.transform;
        match &s.kind {
            ShapeKind::Group { children } => children.iter().for_each(|c| walk(c, t, out)),
            _ => {
                let mut leaf = s.clone();
                leaf.transform = t;
                out.push(leaf);
            }
        }
    }
    let mut out = Vec::new();
    if let ShapeKind::Group { children } = &s.kind {
        children.iter().for_each(|c| walk(c, s.transform, &mut out));
    }
    out
}

/// What Simplify leaves of an object.
enum Simplified {
    /// Nothing changed (an open curve, or a group of them).
    Same,
    /// Nothing is left.
    Gone,
    Kind(ShapeKind),
}

/// What Simplify leaves of `s` (under `parent`, the identity for an
/// object of the layer): each of its objects, a group's in
/// [`group_leaves`] order, takes the next outline of `cuts` (page space;
/// `None` for an open curve, which stays as it is). Objects of a group
/// left with nothing go out of it.
fn simplified(
    s: &Shape,
    parent: tracedraw_core::geometry::Affine,
    cuts: &mut impl Iterator<Item = Option<tracedraw_core::BezPath>>,
) -> Simplified {
    let t = parent * s.transform;
    if let ShapeKind::Group { children } = &s.kind {
        let mut kept = Vec::new();
        let mut changed = false;
        for c in children {
            match simplified(c, t, cuts) {
                Simplified::Same => kept.push(c.clone()),
                Simplified::Gone => changed = true,
                Simplified::Kind(kind) => {
                    let mut c = c.clone();
                    c.kind = kind;
                    kept.push(c);
                    changed = true;
                }
            }
        }
        return if kept.is_empty() {
            Simplified::Gone
        } else if changed {
            Simplified::Kind(ShapeKind::Group { children: kept })
        } else {
            Simplified::Same
        };
    }
    let Some(p) = cuts.next().flatten() else {
        return Simplified::Same;
    };
    if p.elements().is_empty() {
        return Simplified::Gone;
    }
    let local = t.inverse() * p;
    Simplified::Kind(match &s.kind {
        // A clip frame's frame takes the outline left; what it holds
        // stays inside (#1748).
        ShapeKind::ClipFrame { frame, contents } => {
            let mut frame = (**frame).clone();
            frame.kind = ShapeKind::Path {
                path: frame.transform.inverse() * local,
                closed: true,
            };
            ShapeKind::ClipFrame {
                frame: Box::new(frame),
                contents: contents.clone(),
            }
        }
        _ => ShapeKind::Path {
            path: local,
            closed: true,
        },
    })
}

/// How close (mm) a piece of an open curve may lie to the edge of a
/// closed object and still count as running along it (#4207).
const EDGE_TOL: f64 = 0.02;

/// Whether a point of `seg` away from its ends lies further than `tol`
/// from every outline of `regions`.
fn leaves_the_edges(seg: kurbo::PathSeg, regions: &[tracedraw_core::BezPath], tol: f64) -> bool {
    use kurbo::ParamCurve;
    [0.25, 0.5, 0.75].iter().any(|&t| {
        let p = seg.eval(t);
        regions.iter().all(|r| {
            crate::canvas::nearest_on_path(r, p).is_none_or(|(_, d)| d > tol)
        })
    })
}

/// The parts of the open `line` outside the closed `regions` that do not
/// only run along their edges.
fn off_the_edges(
    line: &tracedraw_core::BezPath,
    regions: &[tracedraw_core::BezPath],
    tol: f64,
) -> tracedraw_core::BezPath {
    let mut out = tracedraw_core::BezPath::new();
    let mut end: Option<kurbo::Point> = None;
    for seg in line.segments() {
        if !leaves_the_edges(seg, regions, tol) {
            end = None;
            continue;
        }
        use kurbo::ParamCurve;
        let a = seg.start();
        if end.is_none_or(|e| (e - a).hypot() > 1e-9) {
            out.move_to(a);
        }
        match seg {
            kurbo::PathSeg::Line(l) => out.line_to(l.p1),
            kurbo::PathSeg::Quad(q) => out.quad_to(q.p1, q.p2),
            kurbo::PathSeg::Cubic(c) => out.curve_to(c.p1, c.p2, c.p3),
        }
        end = Some(seg.end());
    }
    out
}

/// Whether the open `line` runs only inside the closed `regions` or along
/// their edges (#4207).
fn line_within(line: &tracedraw_core::BezPath, regions: &[tracedraw_core::BezPath], tol: f64) -> bool {
    use tracedraw_core::shaping::{cut_open, Keep};
    if regions.is_empty() {
        return false;
    }
    let outside = cut_open(line, regions, Keep::Outside);
    off_the_edges(&outside, regions, tol).elements().is_empty()
}

/// The area an object covers on the page, as an outline read with the
/// even-odd rule, for the shaping operations: text and curves set to the
/// nonzero rule (#1919) without holes where their contours overlap, and
/// a group as the union of its objects. A group's outline is its
/// objects' outlines one after the other, so where two of them overlapped
/// the even-odd rule left a hole, and Weld, Trim and Intersect cut it
/// out of their results (#555).
pub(crate) fn shaping_area(s: &Shape) -> tracedraw_core::BezPath {
    use tracedraw_core::shaping::{nonzero_as_even_odd, overlay, overlay_with, FillRule, Op};
    let own = |s: &Shape| {
        if matches!(s.kind, ShapeKind::Text { .. }) || s.fill_rule == FillRule::NonZero {
            nonzero_as_even_odd(&s.page_path())
        } else {
            s.page_path()
        }
    };
    let leaves = group_leaves(s);
    if leaves.is_empty() {
        return own(s);
    }
    // Each object's area as clean contours (outer ones turning one way,
    // holes the other), so all of them together fill, with the nonzero
    // rule, what any of them covers: one pass instead of a weld for each.
    let empty = tracedraw_core::BezPath::new();
    let mut all = tracedraw_core::BezPath::new();
    for leaf in &leaves {
        let clean = overlay(&own(leaf), &empty, Op::Weld);
        all.extend(clean.elements().iter().copied());
    }
    overlay_with(&all, &empty, Op::Weld, FillRule::NonZero)
}

/// The area an object gives Create Boundary, and whether open curves
/// were part of it: an open curve covers no area of its own, so it gives
/// the band its outline draws (with the outline's width; a hairline or
/// no outline as a thin line), and a group gives what its objects give.
/// Open curves read as areas came out as a broken object that would not
/// fill (#2548).
fn boundary_area(s: &Shape) -> (tracedraw_core::BezPath, bool) {
    use tracedraw_core::shaping::{overlay, Op};
    let open = |s: &Shape| matches!(s.kind, ShapeKind::Path { closed: false, .. });
    let mut leaves = group_leaves(s);
    if leaves.is_empty() {
        leaves.push(s.clone());
    }
    // An object's effects that draw shapes of their own (a contour's
    // steps, a block shadow, an extrusion's faces) are part of what it
    // covers: the boundary goes round them too (#4831).
    if leaves.iter().any(|l| !l.effects.is_empty()) {
        leaves = leaves
            .into_iter()
            .flat_map(|l| {
                if l.effects.is_empty() {
                    return vec![l];
                }
                let ev = tracedraw_core::live::evaluate(&l);
                let mut main = ev.main;
                main.effects.clear();
                let mut out = ev.below;
                out.push(main);
                out.extend(ev.above);
                for o in &mut out {
                    o.effects.clear();
                }
                out
            })
            .collect();
    } else if !leaves.iter().any(open) {
        return (shaping_area(s), false);
    }
    let any_open = leaves.iter().any(open);
    let empty = tracedraw_core::BezPath::new();
    let mut all = tracedraw_core::BezPath::new();
    for leaf in &leaves {
        let area = if open(leaf) {
            let mut lined = leaf.clone();
            if lined.stroke.is_none() {
                lined.stroke = Some(tracedraw_core::Stroke::default());
            }
            crate::tools2::outline_object_path(&lined).unwrap_or_default()
        } else {
            shaping_area(leaf)
        };
        if area.elements().is_empty() {
            continue;
        }
        let clean = overlay(&area, &empty, Op::Weld);
        all = if all.elements().is_empty() {
            clean
        } else {
            overlay(&all, &clean, Op::Weld)
        };
    }
    (all, any_open)
}

/// What a picture target shows, for a shaping result to hold: the picture
/// itself, or what a cropped picture (a clip frame holding one) holds,
/// placed on the page. `None` for other objects.
fn picture_contents(s: &Shape) -> Option<Vec<Shape>> {
    match &s.kind {
        ShapeKind::Bitmap { .. } => Some(vec![s.clone()]),
        ShapeKind::ClipFrame { contents, .. }
            if contents
                .iter()
                .any(|c| matches!(c.kind, ShapeKind::Bitmap { .. })) =>
        {
            Some(
                contents
                    .iter()
                    .map(|c| {
                        let mut c = c.clone();
                        c.transform = s.transform * c.transform;
                        c
                    })
                    .collect(),
            )
        }
        _ => None,
    }
}

/// A clip frame's frame and what it holds, placed on the page, for a
/// shaping result to keep: the frame gives the result its fill and
/// outline and the contents stay inside it (#1745). `None` for other
/// objects.
fn clip_frame_parts(s: &Shape) -> Option<(Shape, Vec<Shape>)> {
    let ShapeKind::ClipFrame { frame, contents } = &s.kind else {
        return None;
    };
    let on_page = |c: &Shape| {
        let mut c = c.clone();
        c.transform = s.transform * c.transform;
        c
    };
    Some((on_page(frame), contents.iter().map(on_page).collect()))
}

impl App {
    /// The operation as the menus and the property bar do it (see
    /// `Shaping::default_leave`).
    pub fn shaping(&mut self, op: Shaping) {
        let (source, target) = op.default_leave();
        if self.shaping_on_group_members(op, source, target) {
            return;
        }
        self.begin_shaping(op, source, target);
    }

    /// The one selected object is a group of two or more objects that an
    /// operation needing two acts on: Weld, Trim,
    /// Intersect and the others from the menus or the property bar take
    /// the group's objects, as if they were selected with a marquee (the
    /// bottom one the target), instead of waiting for a target (#2306).
    fn shaping_group(&self, op: Shaping) -> Option<tracedraw_core::ShapeId> {
        if self.selection.len() != 1 || op.needs() < 2 {
            return None;
        }
        let s = self.selected_shapes().into_iter().next()?;
        let ShapeKind::Group { children } = &s.kind else {
            return None;
        };
        (children.len() >= 2 && !s.locked && !crate::dimensions::is_dimension(&s)).then_some(s.id)
    }

    /// Whether the menus and the property bar offer `op` for the
    /// selection: enough objects, or one group of them (#2306).
    pub fn shaping_ready(&self, op: Shaping) -> bool {
        op.ready(self.selection.len()) || self.shaping_group(op).is_some()
    }

    /// [`Self::shaping_group`]: ungroup and run `op` on the group's
    /// objects, one undo step. Nothing made (no overlap) leaves the group
    /// as it was. Whether the selection was such a group.
    fn shaping_on_group_members(
        &mut self,
        op: Shaping,
        leave_source: bool,
        leave_target: bool,
    ) -> bool {
        let Some(group) = self.shaping_group(op) else {
            return false;
        };
        let mark = self.engine.begin_group();
        let before = self.engine.revision();
        self.ungroup_selection();
        if self.engine.revision() == before || self.selection.len() < 2 {
            self.engine.end_group(mark, "Ungroup");
            return true;
        }
        let ungrouped = self.engine.revision();
        self.marquee_selection = Some(self.selection.clone());
        self.shaping_with(op, leave_source, leave_target);
        if self.engine.revision() == ungrouped {
            let status = std::mem::take(&mut self.status);
            let _ = self.engine.undo();
            self.engine.end_group(mark, "Ungroup");
            self.select(vec![group]);
            self.status = status;
            return true;
        }
        let label = self.engine.undo_label().unwrap_or("Weld");
        self.engine.end_group(mark, label);
        true
    }

    /// Start an operation: with two or more objects selected it runs at
    /// once (the last selected the target); Weld, Trim and Intersect with
    /// one selected wait for a click on the target, the selected object
    /// acting on it (#562).
    pub fn begin_shaping(&mut self, op: Shaping, leave_source: bool, leave_target: bool) {
        if self.selection.len() == 1 && op.picks_target() {
            self.pending_shaping = Some((op, leave_source, leave_target));
            self.status = crate::i18n::tr("status.click_shaping_target");
            return;
        }
        self.shaping_with(op, leave_source, leave_target);
    }

    /// The target of the waiting operation was clicked: the selection
    /// acts on it. A click on the selection itself or on nothing cancels.
    pub fn shaping_onto(&mut self, target: Option<tracedraw_core::ShapeId>) {
        let Some((op, leave_source, leave_target)) = self.pending_shaping.take() else {
            return;
        };
        let sources = self.selection.clone();
        let Some(target) = target.filter(|t| !sources.contains(t)) else {
            self.status = crate::i18n::tr("status.cancelled");
            return;
        };
        let rev = self.engine.revision();
        let mut picked = sources.clone();
        picked.push(target);
        self.select(picked);
        self.shaping_with(op, leave_source, leave_target);
        if self.engine.revision() == rev {
            // Nothing made (no overlap): the selection is as it was.
            let status = std::mem::take(&mut self.status);
            self.select(sources);
            self.status = status;
        }
    }

    /// Convention: the last selected object is the target and
    /// keeps its attributes; the other selected objects act on it. With
    /// `leave_source` the other objects stay, with `leave_target` the
    /// target stays (Weld, Trim and Intersect; Boundary keeps them all,
    /// the others replace them).
    pub fn shaping_with(&mut self, op: Shaping, leave_source: bool, leave_target: bool) {
        use tracedraw_core::shaping::{overlay, simplify, Op};
        let shapes = self.selected_shapes_target_last();
        if shapes.is_empty()
            || (shapes.len() < 2 && !matches!(op, Shaping::Simplify | Shaping::Boundary))
        {
            return;
        }
        // Z-order: lowest index first within the layer, objects of a
        // group by their place in it (#2640).
        let mut ordered = shapes.clone();
        ordered.sort_by_key(|s| self.z_key(s.id));
        // Options > Edit: with objects picked one by one, Trim can cut the
        // one picked first, so the one picked last cuts (#3898).
        let first_is_target = op == Shaping::Trim
            && self.settings.trim_last_cuts
            && self.marquee_selection.as_ref() != Some(&self.selection);
        let target = if first_is_target {
            shapes.first()
        } else {
            shapes.last()
        }
        .cloned()
        .unwrap_or_else(|| ordered[0].clone());
        // The object that keeps its attributes and is cut: the target, the
        // front one (Front Minus Back) or the back one (Back Minus Front).
        let kept = match op {
            Shaping::FrontMinusBack => ordered.last().cloned().unwrap_or(target.clone()),
            Shaping::BackMinusFront => ordered[0].clone(),
            _ => target.clone(),
        };
        // A curve marked open whose every part ends where it starts and
        // that is filled is a closed area like any other: it welds, trims
        // and is cut by its area (#4603).
        let open = |s: &Shape| open_curve(s);
        // Weld of open curves alone: there is no area to unite, so the
        // curves are joined end to end where their ends meet (Object >
        // Join Curves, with its gap setting) into one object, instead of
        // nothing happening (#1934).
        if matches!(op, Shaping::Weld) && shapes.len() >= 2 && shapes.iter().all(open) {
            self.weld_open_curves();
            return;
        }
        // Weld with an open curve as the target whose line runs only
        // inside the closed objects selected with it or along their edges
        // (a star drawn with the Pen whose areas Area Fill filled, all
        // selected): the line adds nothing to the area, so it goes with
        // the welded objects and the last closed one keeps its
        // attributes. It was the target, so its leftover pieces along the
        // edges came back as lines across the welded shape (#4207).
        let mut swallowed: Vec<tracedraw_core::ShapeId> = Vec::new();
        let kept = if matches!(op, Shaping::Weld) && open(&kept) {
            let regions: Vec<tracedraw_core::BezPath> = ordered
                .iter()
                .filter(|s| !open(s))
                .map(Shape::page_path)
                .collect();
            let closed_last = shapes.iter().rev().find(|s| !open(s)).cloned();
            match closed_last {
                Some(c) if line_within(&kept.page_path(), &regions, EDGE_TOL) => {
                    swallowed.push(kept.id);
                    ordered.retain(|s| s.id != kept.id);
                    c
                }
                _ => kept,
            }
        } else {
            kept
        };
        let subtracts = matches!(
            op,
            Shaping::Trim | Shaping::FrontMinusBack | Shaping::BackMinusFront
        );
        // An open curve that is cut (the target of Weld, Trim or
        // Intersect, the kept one of the Minus operations) is cut by the
        // closed objects and stays open (#828).
        let open_target = (op.picks_target() || subtracts) && open(&kept);
        // An open curve acting on a closed object: Trim and the Minus
        // operations split the object along it, into pieces (#1005);
        // Weld and Intersect leave it out, and it stays as it is.
        let mut slicers: Vec<tracedraw_core::BezPath> = Vec::new();
        let mut slicer_ids: Vec<tracedraw_core::ShapeId> = Vec::new();
        if op.picks_target() || subtracts {
            if subtracts && !open_target {
                for s in ordered.iter().filter(|s| s.id != kept.id && open(s)) {
                    slicers.push(s.page_path());
                    slicer_ids.push(s.id);
                }
            }
            ordered.retain(|s| s.id == kept.id || !open(s));
            if ordered.len() < 2 && slicers.is_empty() {
                self.status = crate::i18n::tr("status.shaping_open_cutter");
                return;
            }
        } else if op == Shaping::Simplify {
            // An open curve covers nothing and is not a region to cut.
            ordered.retain(|s| !open(s));
            if ordered.is_empty() {
                return;
            }
        }
        let target = kept;
        let mut used: Vec<tracedraw_core::ShapeId> = ordered.iter().map(|s| s.id).collect();
        used.extend(&slicer_ids);
        used.extend(&swallowed);
        // The area each object fills: text and a curve that fills nonzero
        // (#1919) as the even-odd outline of that area, so its overlaps
        // are not read as holes, and a group as what its objects cover
        // together (#555).
        let paths: Vec<tracedraw_core::BezPath> = ordered.iter().map(shaping_area).collect();
        let open_result = open_target.then(|| {
            use tracedraw_core::shaping::{cut_open, Keep};
            let regions: Vec<tracedraw_core::BezPath> = ordered
                .iter()
                .filter(|s| s.id != target.id)
                .map(Shape::page_path)
                .collect();
            let line = target.page_path();
            match op {
                Shaping::Intersect => cut_open(&line, &regions, Keep::Inside),
                Shaping::Weld => {
                    // The closed objects welded, with the curve's parts
                    // outside them, as one open curve.
                    let mut welded = regions
                        .iter()
                        .skip(1)
                        .fold(regions[0].clone(), |acc, p| overlay(&acc, p, Op::Weld));
                    // Not the pieces that only run along the edges of
                    // the welded objects (#4207).
                    let outside = cut_open(&line, &regions, Keep::Outside);
                    for el in off_the_edges(&outside, &regions, EDGE_TOL).elements() {
                        welded.push(*el);
                    }
                    welded
                }
                _ => cut_open(&line, &regions, Keep::Outside),
            }
        });
        let result = if let Some(r) = open_result {
            r
        } else {
            match op {
                Shaping::Weld => paths
                    .iter()
                    .skip(1)
                    .fold(paths[0].clone(), |acc, p| overlay(&acc, p, Op::Weld)),
                // The outer edge of everything selected, open curves by
                // the band their outline draws; where open curves close
                // round an area, it is filled: one solid object (#2548).
                Shaping::Boundary => {
                    let areas: Vec<(tracedraw_core::BezPath, bool)> =
                        ordered.iter().map(boundary_area).collect();
                    let any_open = areas.iter().any(|(_, o)| *o);
                    let welded = areas
                        .iter()
                        .map(|(p, _)| p)
                        .filter(|p| !p.elements().is_empty())
                        .fold(tracedraw_core::BezPath::new(), |acc, p| {
                            if acc.elements().is_empty() {
                                overlay(p, &tracedraw_core::BezPath::new(), Op::Weld)
                            } else {
                                overlay(&acc, p, Op::Weld)
                            }
                        });
                    // The outer edge alone, as a lasso round the
                    // objects: holes inside it (the cut-outs of a badge
                    // whose letters are holes) are not part of it (#6811).
                    // White Underbase keeps them.
                    if (any_open || !self.boundary_keeps_holes) && !welded.elements().is_empty() {
                        tracedraw_core::shaping::outer_cover(&welded, 0.0)
                    } else {
                        welded
                    }
                }
                Shaping::Intersect => paths
                    .iter()
                    .skip(1)
                    .fold(paths[0].clone(), |acc, p| overlay(&acc, p, Op::Intersect)),
                Shaping::Simplify => {
                    // Each object loses what is covered by objects above
                    // it, read by the area it fills (a curve filled with
                    // the nonzero rule, and text, have no holes where
                    // their contours overlap). The objects of a group are
                    // cut one by one and stay a group with their own
                    // fills: the group became one curve with no fill and a
                    // hole where its objects overlapped.
                    let mut leaves: Vec<Shape> = Vec::new();
                    for s in &ordered {
                        let l = group_leaves(s);
                        if l.is_empty() {
                            leaves.push(s.clone());
                        } else {
                            leaves.extend(l);
                        }
                    }
                    // An open curve covers nothing: it neither cuts nor is
                    // cut.
                    let areas: Vec<Option<tracedraw_core::BezPath>> = leaves
                        .iter()
                        .map(|l| (!open(l)).then(|| shaping_area(l)))
                        .collect();
                    let mut cuts = areas.iter().enumerate().map(|(i, a)| {
                        a.as_ref().map(|a| {
                            let mut p = a.clone();
                            for above in areas[i + 1..].iter().flatten() {
                                p = overlay(&p, above, Op::Trim);
                            }
                            simplify(&p)
                        })
                    });
                    let mut cmds = Vec::new();
                    for s in &ordered {
                        let kind = match simplified(
                            s,
                            tracedraw_core::geometry::Affine::IDENTITY,
                            &mut cuts,
                        ) {
                            Simplified::Same => continue,
                            Simplified::Kind(kind) => kind,
                            // An object covered all over keeps its place,
                            // with nothing left of its outline.
                            Simplified::Gone => ShapeKind::Path {
                                path: tracedraw_core::BezPath::new(),
                                closed: true,
                            },
                        };
                        cmds.push(Command::SetShapeKind { shape: s.id, kind });
                    }
                    let _ = self.engine.run_batch("Simplify", &cmds);
                    return;
                }
                Shaping::Trim => {
                    let mut p = shaping_area(&target);
                    for (s, cut) in ordered.iter().zip(&paths) {
                        if s.id != target.id {
                            p = overlay(&p, cut, Op::Trim);
                        }
                    }
                    p
                }
                Shaping::FrontMinusBack => {
                    let front = paths.last().cloned().unwrap_or_default();
                    paths
                        .iter()
                        .take(paths.len() - 1)
                        .fold(front, |acc, p| overlay(&acc, p, Op::Trim))
                }
                Shaping::BackMinusFront => paths
                    .iter()
                    .skip(1)
                    .fold(paths[0].clone(), |acc, p| overlay(&acc, p, Op::Trim)),
            }
        };
        if result.elements().is_empty() {
            self.status = crate::i18n::tr("status.shaping_empty");
            return;
        }
        // The open curves acting on it split what is left into pieces,
        // each an object of its own (#1005).
        let pieces: Vec<tracedraw_core::BezPath> = if slicers.is_empty() {
            Vec::new()
        } else {
            use tracedraw_core::shaping::slice_open;
            let whole = slice_open(&result, &[]).len();
            let pieces = slice_open(&result, &slicers);
            if pieces.len() > whole {
                pieces
            } else if ordered.len() < 2 {
                // Only open curves, none crossing it from edge to edge.
                self.status = crate::i18n::tr("status.shaping_open_no_cut");
                return;
            } else {
                Vec::new()
            }
        };
        let (leave_source, leave_target) = match op {
            Shaping::Boundary => (true, true),
            _ if op.can_leave_originals() => (leave_source, leave_target),
            _ => (false, false),
        };
        let attrs = match op {
            Shaping::FrontMinusBack => ordered.last().cloned().unwrap_or(target.clone()),
            Shaping::BackMinusFront => ordered[0].clone(),
            // Intersect of a plain object with a group of artwork: the
            // group's objects are what is kept, cut to the object, as
            // with the group as the target (#5153).
            Shaping::Intersect
                if pieces.is_empty()
                    && !open_target
                    && !matches!(
                        target.kind,
                        ShapeKind::Group { .. } | ShapeKind::ClipFrame { .. } | ShapeKind::Bitmap { .. }
                    ) =>
            {
                let groups: Vec<&Shape> = ordered
                    .iter()
                    .filter(|s| s.id != target.id && matches!(s.kind, ShapeKind::Group { .. }))
                    .collect();
                match groups[..] {
                    [g] if ordered.len() == 2 => g.clone(),
                    _ => target.clone(),
                }
            }
            _ => target.clone(),
        };
        let Some(layer) = self.active_layer() else {
            return;
        };
        let id = self.engine.new_shape_id();
        let leaves = group_leaves(&attrs);
        // Create Boundary only draws an outline round the selection: a
        // picture as target gave the picture cropped to it (#3253).
        let pictures = if op == Shaping::Boundary {
            None
        } else {
            picture_contents(&attrs)
        };
        // A clip frame keeps what it holds: the result is a clip frame
        // whose frame takes the result's shape with the frame's own fill
        // and outline; a Weld also gathers what every clip frame welded
        // into it holds, in their order (#1745 to #1750). Boundary keeps
        // every object as it is, so its outline holds nothing.
        let clip = if pictures.is_some() || open_target || op == Shaping::Boundary {
            None
        } else {
            let own = clip_frame_parts(&attrs).map(|(frame, _)| frame);
            let mut held = Vec::new();
            for s in &ordered {
                if s.id == attrs.id || op == Shaping::Weld {
                    if let Some((_, c)) = clip_frame_parts(s) {
                        held.extend(c);
                    }
                }
            }
            if own.is_some() || (!held.is_empty() && leaves.is_empty()) {
                Some((own, held))
            } else {
                None
            }
        };
        // The further pieces of a split object, after the first.
        let mut extra: Vec<Shape> = Vec::new();
        let shape = if let Some(contents) = pictures {
            // A picture keeps showing inside the result: its frame takes
            // the result's shape, as a crop with the Shape tool does
            // (#827).
            let path = if pieces.is_empty() {
                result
            } else {
                let mut all = tracedraw_core::BezPath::new();
                for p in &pieces {
                    all.extend(p.elements().iter().copied());
                }
                all
            };
            let mut frame = Shape::new(
                self.engine.new_shape_id(),
                ShapeKind::Path { path, closed: true },
            );
            frame.fill = tracedraw_core::Fill::None;
            frame.stroke = attrs
                .stroke
                .clone()
                .filter(|_| matches!(attrs.kind, ShapeKind::ClipFrame { .. }));
            let contents = contents
                .into_iter()
                .map(|c| {
                    let nid = self.engine.new_shape_id();
                    crate::app::reid_pub(c, nid, &mut self.engine)
                })
                .collect();
            let mut shape = Shape::new(
                id,
                ShapeKind::ClipFrame {
                    frame: Box::new(frame),
                    contents,
                },
            );
            shape.opacity = attrs.opacity;
            // Options asks for a new picture of the result's shape
            // instead of a clip frame (#4493).
            if self.settings.shaping_frees_pictures {
                App::free_framed_picture(&shape).unwrap_or(shape)
            } else {
                shape
            }
        } else if let Some((own, held)) = clip {
            let path = if pieces.is_empty() {
                result
            } else {
                let mut all = tracedraw_core::BezPath::new();
                for p in &pieces {
                    all.extend(p.elements().iter().copied());
                }
                all
            };
            let mut frame = Shape::new(
                self.engine.new_shape_id(),
                ShapeKind::Path { path, closed: true },
            );
            let look = own.as_ref().unwrap_or(&attrs);
            frame.fill = look.fill.for_result(look.transform, &frame.page_path());
            frame.stroke = look.stroke.clone();
            frame.opacity = look.opacity;
            let contents = held
                .into_iter()
                .map(|c| {
                    let nid = self.engine.new_shape_id();
                    crate::app::reid_pub(c, nid, &mut self.engine)
                })
                .collect();
            let mut shape = Shape::new(
                id,
                ShapeKind::ClipFrame {
                    frame: Box::new(frame),
                    contents,
                },
            );
            shape.opacity = attrs.opacity;
            shape
        } else if leaves.is_empty() {
            let mut paths = pieces.into_iter();
            let first = paths.next().unwrap_or(result);
            let piece = |id, path| {
                let mut shape = Shape::new(
                    id,
                    ShapeKind::Path {
                        path,
                        closed: !open_target,
                    },
                );
                // The result lies in page space: a mesh fill's nodes, kept
                // in the object's own space, go there with it, or the mesh
                // sat away from the result and its colour was lost (live
                // test of 0.41). A result the mesh does not cover takes its
                // mean colour.
                shape.fill = attrs.fill.for_result(attrs.transform, &shape.page_path());
                shape.stroke = attrs.stroke.clone();
                shape.opacity = attrs.opacity;
                shape
            };
            for path in paths {
                extra.push(piece(self.engine.new_shape_id(), path));
            }
            piece(id, first)
        } else if matches!(
            op,
            Shaping::Trim | Shaping::FrontMinusBack | Shaping::BackMinusFront
        ) {
            // A group keeping its attributes is cut object by object, each
            // keeping its own fill and outline, the pieces a group; the
            // result took the group's (none) and showed only in Wireframe
            // (#539).
            let cutters: Vec<tracedraw_core::BezPath> = ordered
                .iter()
                .zip(&paths)
                .filter(|(s, _)| s.id != attrs.id)
                .map(|(_, p)| p.clone())
                .collect();
            let mut children = Vec::new();
            for leaf in &leaves {
                let p = cutters
                    .iter()
                    .fold(leaf.page_path(), |acc, c| overlay(&acc, c, Op::Trim));
                if p.elements().is_empty() {
                    continue;
                }
                let parts = if slicers.is_empty() {
                    vec![p]
                } else {
                    tracedraw_core::shaping::slice_open(&p, &slicers)
                };
                for p in parts {
                    let mut piece = Shape::new(
                        self.engine.new_shape_id(),
                        ShapeKind::Path {
                            path: p,
                            closed: true,
                        },
                    );
                    piece.fill = leaf.fill.for_result(leaf.transform, &piece.page_path());
                    piece.stroke = leaf.stroke.clone();
                    piece.opacity = leaf.opacity;
                    children.push(piece);
                }
            }
            if children.is_empty() {
                self.status = crate::i18n::tr("status.shaping_empty");
                return;
            }
            Shape::new(id, ShapeKind::Group { children })
        } else if op == Shaping::Intersect && pieces.is_empty() {
            // Intersect with a group of artwork keeps the artwork: each of
            // its objects cut to the other objects, with its own fill and
            // outline, in its order, a clip frame keeping what it holds;
            // the result was one curve with the attributes of the group's
            // first object, the lettering and the clip frames' contents
            // lost (#5153).
            let cutter = ordered
                .iter()
                .zip(&paths)
                .filter(|(s, _)| s.id != attrs.id)
                .map(|(_, p)| p.clone())
                .reduce(|a, b| overlay(&a, &b, Op::Intersect))
                .unwrap_or_default();
            let mut children = Vec::new();
            for leaf in &leaves {
                if let Some((frame, contents)) = clip_frame_parts(leaf) {
                    let p = overlay(&shaping_area(&frame), &cutter, Op::Intersect);
                    if p.elements().is_empty() {
                        continue;
                    }
                    let mut f = Shape::new(
                        self.engine.new_shape_id(),
                        ShapeKind::Path {
                            path: p,
                            closed: true,
                        },
                    );
                    f.fill = frame.fill.for_result(frame.transform, &f.page_path());
                    f.stroke = frame.stroke.clone();
                    f.opacity = frame.opacity;
                    let contents = contents
                        .into_iter()
                        .map(|c| {
                            let nid = self.engine.new_shape_id();
                            crate::app::reid_pub(c, nid, &mut self.engine)
                        })
                        .collect();
                    let mut clip = Shape::new(
                        self.engine.new_shape_id(),
                        ShapeKind::ClipFrame {
                            frame: Box::new(f),
                            contents,
                        },
                    );
                    clip.opacity = leaf.opacity;
                    children.push(clip);
                    continue;
                }
                let p = overlay(&shaping_area(leaf), &cutter, Op::Intersect);
                if p.elements().is_empty() {
                    continue;
                }
                let mut piece = Shape::new(
                    self.engine.new_shape_id(),
                    ShapeKind::Path {
                        path: p,
                        closed: true,
                    },
                );
                piece.fill = leaf.fill.for_result(leaf.transform, &piece.page_path());
                piece.stroke = leaf.stroke.clone();
                piece.opacity = leaf.opacity;
                children.push(piece);
            }
            match children.len() {
                0 => {
                    self.status = crate::i18n::tr("status.shaping_empty");
                    return;
                }
                1 => {
                    let mut one = children.remove(0);
                    one.id = id;
                    one
                }
                _ => Shape::new(id, ShapeKind::Group { children }),
            }
        } else {
            // Weld and Intersect with a group: the attributes of its
            // first object with a fill (else its first).
            let first = leaves
                .iter()
                .find(|l| !matches!(l.fill, tracedraw_core::Fill::None))
                .unwrap_or(&leaves[0]);
            let mut shape = Shape::new(
                id,
                ShapeKind::Path {
                    path: result,
                    closed: true,
                },
            );
            shape.fill = first.fill.for_result(first.transform, &shape.page_path());
            shape.stroke = first.stroke.clone();
            shape.opacity = first.opacity;
            shape
        };
        // Create Boundary draws an outline around the selection, with no
        // fill: it took the target's fill, so the new
        // object covered what it was drawn around (#2640). The outline is
        // the target's, or a hairline when the target has none.
        let unfilled = |mut s: Shape| {
            if op == Shaping::Boundary {
                s.fill = tracedraw_core::Fill::None;
                if s.stroke.is_none() {
                    s.stroke = Some(tracedraw_core::Stroke::new(
                        tracedraw_core::Color::BLACK,
                        tracedraw_core::Stroke::HAIRLINE,
                    ));
                }
            }
            s
        };
        let shape = unfilled(shape);
        let extra: Vec<Shape> = extra.into_iter().map(unfilled).collect();
        let mut ids = vec![id];
        let mut cmds = vec![Command::AddShape { layer, shape }];
        for shape in extra {
            ids.push(shape.id);
            cmds.push(Command::AddShape { layer, shape });
        }
        let gone: Vec<_> = shapes
            .iter()
            .map(|s| s.id)
            .filter(|id| used.contains(id))
            .filter(|id| {
                if *id == target.id {
                    !leave_target
                } else {
                    !leave_source
                }
            })
            .collect();
        // Objects of one group (selected inside it): what is made stays in
        // the group where the kept object was, the others of the group
        // kept, instead of going on top of the layer (#2640).
        let group = self.shared_group(&used);
        if let Some(group) = group {
            let made: Vec<Shape> = cmds
                .iter()
                .filter_map(|c| match c {
                    Command::AddShape { shape, .. } => Some(shape.clone()),
                    _ => None,
                })
                .collect();
            if let Some(cmd) = self.regroup_command(group, &gone, target.id, made) {
                cmds = vec![cmd];
            } else if !gone.is_empty() {
                cmds.push(Command::DeleteShapes { shapes: gone });
            }
        } else if !gone.is_empty() {
            cmds.push(Command::DeleteShapes { shapes: gone });
        }
        let label = match op {
            Shaping::Weld => "Weld",
            Shaping::Trim => "Trim",
            Shaping::Intersect => "Intersect",
            Shaping::FrontMinusBack => "Front Minus Back",
            Shaping::BackMinusFront => "Back Minus Front",
            Shaping::Boundary => "Boundary",
            Shaping::Simplify => "Simplify",
        };
        if let Err(e) = self.engine.run_batch(label, &cmds) {
            self.status = e.to_string();
            return;
        }
        self.select(ids);
    }
}

impl App {
    pub fn set_shadow(&mut self, shadow: Option<tracedraw_core::Shadow>, collapse: bool) {
        if self.selection.is_empty() {
            return;
        }
        let shapes = self.selection.clone();
        // A drag or a field typed in again replaces the step it made, but
        // only that step: the same objects, nothing done since. A shadow
        // just given to another object was taken back when the next
        // object got one (#2890).
        let same_step = self.engine.at_recorded_step()
            && self.shadow_step.as_ref().is_some_and(|(step, ids)| {
                Some(*step) == self.engine.last_step_id() && *ids == shapes
            });
        if collapse && same_step && matches!(self.engine.undo_label(), Some("Drop Shadow")) {
            let _ = self.engine.undo();
        }
        self.run(Command::SetShadow {
            shapes: shapes.clone(),
            shadow,
        });
        self.shadow_step = self.engine.last_step_id().map(|step| (step, shapes));
    }
}

impl App {
    /// Tab / Shift+Tab: select the next or previous object in z-order.
    pub fn cycle_selection(&mut self, forward: bool) {
        let ids: Vec<tracedraw_core::ShapeId> = self
            .page_layers()
            .into_iter()
            .filter(|l| !l.locked)
            .flat_map(|l| &l.shapes)
            .filter(|s| !s.locked && !self.outside_clip_edit(s.id))
            .map(|s| s.id)
            .collect();
        if ids.is_empty() {
            return;
        }
        let current = self
            .selection
            .first()
            .and_then(|id| ids.iter().position(|i| i == id));
        let next = match current {
            None => {
                if forward {
                    ids.len() - 1
                } else {
                    0
                }
            }
            Some(i) => {
                if forward {
                    (i + ids.len() - 1) % ids.len()
                } else {
                    (i + 1) % ids.len()
                }
            }
        };
        self.select(vec![ids[next]]);
    }
}

/// A JPEG that is not CMYK and that its Exif orientation leaves as
/// stored, read once with the decoder a kept JPEG is read with, so its
/// pixels are the JPEG's own (#3914). `None` for any other file, and
/// for one larger than pictures may be.
fn plain_jpeg(bytes: &[u8]) -> Option<crate::bitmap_file::ReadPicture> {
    use image::metadata::Orientation;
    if !tracedraw_core::jpeg_source::is_jpeg(bytes) {
        return None;
    }
    let (orientation, w, h) = crate::files::picture_header(bytes)?;
    if orientation != Orientation::NoTransforms
        || u64::from(w) * u64::from(h) * 4 > crate::files::picture_decode_limit()
    {
        return None;
    }
    let (w, h, px) = tracedraw_core::jpeg_source::decode_rgba(bytes)?;
    Some(crate::bitmap_file::ReadPicture {
        rgba: image::RgbaImage::from_raw(w, h, px)?,
        planes: None,
        mode: crate::bitmap_file::file_mode(bytes),
    })
}

#[cfg(test)]
mod smoke_tests {
    use crate::app::App;
    use crate::tools::Tool;
    use tracedraw_core::{
        document::{ParagraphStyle, ShapeKind, TextSpan},
        geometry::{Point, Rect, Shape as _},
        TextAlign,
    };

    /// #5192: Align Text Baselines puts texts of different sizes on one
    /// baseline, whatever letters they hold (a "y" hangs below it), and
    /// Align Text Tops levels the tops of their first lines; the last
    /// selected text stays put; a rectangle goes by its bottom or top.
    #[test]
    fn texts_align_by_their_baselines_or_tops() {
        if tracedraw_text::fonts().families().is_empty() {
            return;
        }
        let mut app = App::headless();
        let mut text = |app: &mut App, s: &str, size: f64, at: Point| {
            app.new_shape(ShapeKind::Text {
                spans: vec![TextSpan::new(s, "Arial", size)],
                origin: at,
                frame: None,
                align: TextAlign::Left,
                para: ParagraphStyle::default(),
                on_path: None,
            })
            .expect("a text")
        };
        let small = text(&mut app, "yyy", 12.0, Point::new(20.0, 50.0));
        let big = text(&mut app, "ABC", 48.0, Point::new(80.0, 120.0));
        let line = |app: &App, id, top| {
            let s = app.doc().shape_on_page(id).expect("text");
            app.text_line_y(&s, top).expect("a line")
        };
        let base_big = line(&app, big, false);
        app.select(vec![small, big]);
        app.align_text_lines(false);
        assert!((line(&app, small, false) - base_big).abs() < 1e-6);
        assert!((line(&app, big, false) - base_big).abs() < 1e-9, "the target stays");
        app.undo();
        let top_big = line(&app, big, true);
        assert!(top_big > base_big, "the top line is above the baseline");
        app.select(vec![small, big]);
        app.align_text_lines(true);
        assert!((line(&app, small, true) - top_big).abs() < 1e-6);
        // A rectangle goes by its own bottom.
        let r = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(0.0, 0.0, 10.0, 10.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.select(vec![r, big]);
        app.align_text_lines(false);
        let rb = app.doc().shape_on_page(r).expect("rect").bounds().y0;
        assert!((rb - base_big).abs() < 1e-6, "{rb} {base_big}");
        // One object: nothing to line up with.
        app.select(vec![r]);
        app.align_text_lines(true);
        let rb2 = app.doc().shape_on_page(r).expect("rect").bounds().y0;
        assert!((rb2 - rb).abs() < 1e-12);
    }

    /// Arrange in Grid (#3489): different objects go into rows of the
    /// chosen number of cells, in the order they were selected, each at
    /// the centre of a cell as big as the biggest object; one undo step.
    #[test]
    fn arrange_in_grid_puts_different_objects_in_rows_and_columns() {
        let mut app = App::headless();
        let mut ids = Vec::new();
        for (i, (w, h)) in [(10.0, 10.0), (4.0, 6.0), (8.0, 2.0), (6.0, 8.0), (2.0, 2.0)]
            .into_iter()
            .enumerate()
        {
            let x = 30.0 * i as f64;
            let y = if i % 2 == 0 { 100.0 } else { 40.0 };
            ids.push(
                app.new_shape(ShapeKind::Rect {
                    rect: Rect::new(x, y, x + w, y + h),
                    radius: 0.0,
                    corners: None,
                })
                .expect("rect"),
            );
        }
        app.select(ids.clone());
        let steps = app.engine.history_labels().0.len();
        app.arrange_in_grid(2, 1.0, 3.0);
        assert_eq!(app.engine.history_labels().0.len(), steps + 1);
        let centre = |app: &App, id| {
            let b = app.doc().find_shape(id).expect("shape").bounds();
            (b.center().x, b.center().y)
        };
        // The selection's top left corner was (0, 110); cells 10 by 10.
        let near = |a: (f64, f64), b: (f64, f64)| {
            (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6
        };
        assert!(near(centre(&app, ids[0]), (5.0, 105.0)));
        assert!(near(centre(&app, ids[1]), (16.0, 105.0)));
        assert!(near(centre(&app, ids[2]), (5.0, 92.0)));
        assert!(near(centre(&app, ids[3]), (16.0, 92.0)));
        assert!(near(centre(&app, ids[4]), (5.0, 79.0)));
        app.undo();
        assert!(near(centre(&app, ids[4]), (121.0, 101.0)));
    }

    /// Back Minus Front with a group at the back: each of its objects is
    /// cut and keeps its own fill, the pieces a group; the result took the
    /// group's attributes (none) and showed only in Wireframe (#539).
    #[test]
    fn back_minus_front_with_a_group_keeps_each_objects_colours() {
        use tracedraw_core::{Color, Fill};
        let mut app = App::headless();
        let mut square = |app: &mut App, r: Rect, c: Color| {
            let id = app
                .new_shape(ShapeKind::Rect {
                    rect: r,
                    radius: 0.0,
                    corners: None,
                })
                .expect("rect");
            app.select(vec![id]);
            app.apply_fill(Fill::Solid(c));
            id
        };
        let orange = Color::rgb8(240, 130, 30);
        let grey = Color::rgb8(160, 190, 210);
        let blue = Color::rgb8(0, 150, 220);
        let a = square(&mut app, Rect::new(0.0, 0.0, 20.0, 20.0), orange);
        let b = square(&mut app, Rect::new(22.0, 0.0, 42.0, 20.0), grey);
        let c = square(&mut app, Rect::new(10.0, -6.0, 30.0, 14.0), blue);
        app.select(vec![a, b, c]);
        app.group_selection();
        let g = app.selection[0];
        // The front: a frame over their top halves, no fill of its own.
        let front = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(-5.0, 10.0, 50.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("front");
        app.select(vec![g, front]);
        app.shaping(crate::ops::Shaping::BackMinusFront);
        let result = app
            .doc()
            .find_shape(app.selection[0])
            .cloned()
            .expect("result");
        let ShapeKind::Group { children } = &result.kind else {
            panic!("a group: {:?}", result.kind);
        };
        let fills: Vec<Fill> = children.iter().map(|s| s.fill.clone()).collect();
        assert_eq!(
            fills,
            vec![Fill::Solid(orange), Fill::Solid(grey), Fill::Solid(blue)]
        );
        // Each piece below the front only.
        assert!(children
            .iter()
            .all(|s| s.page_path().bounding_box().y1 <= 10.0 + 1e-6));
        assert!(app.doc().find_shape(g).is_none() && app.doc().find_shape(front).is_none());
    }

    /// A live test of 0.41: Weld or Combine of objects with a mesh fill
    /// lost the colour. A result the mesh covers keeps the mesh, in its
    /// place on the page; one reaching past the mesh's grid takes its mean
    /// colour, as Combine does.
    #[test]
    fn weld_and_combine_keep_a_mesh_fill_or_its_mean_colour() {
        use tracedraw_core::{command::Command, Color, Fill, Mesh, Shape};
        let red = Color::rgb8(255, 0, 0);
        let blue = Color::rgb8(0, 0, 255);
        let meshed = |app: &mut App| {
            let layer = app.active_layer().expect("layer");
            let mut m = Mesh::new(Rect::new(0.0, 0.0, 20.0, 20.0), 1, 1, red);
            for n in m.nodes.iter_mut().filter(|n| n.pos.x > 10.0) {
                n.color = blue;
            }
            let mut s = Shape::new(
                app.engine.new_shape_id(),
                ShapeKind::Rect {
                    rect: Rect::new(0.0, 0.0, 20.0, 20.0),
                    radius: 0.0,
                    corners: None,
                },
            );
            s.fill = Fill::Mesh(m);
            s.transform = tracedraw_core::geometry::Affine::translate((100.0, 100.0));
            let id = s.id;
            app.run(Command::AddShape { layer, shape: s });
            id
        };
        let circle = |app: &mut App, r: Rect| {
            let id = app
                .new_shape(ShapeKind::Ellipse { rect: r, arc: None })
                .expect("circle");
            app.select(vec![id]);
            app.apply_fill(Fill::Solid(Color::BLACK));
            id
        };
        let colour_at = |app: &App, x: f64, y: f64| {
            let pm = tracedraw_render::render_page_image(app.doc(), app.page, 25.4).expect("page");
            let p = pm
                .pixel(x as u32, (pm.height() as f64 - y) as u32)
                .expect("pixel")
                .demultiply();
            (p.red(), p.green(), p.blue())
        };
        // Weld with a circle inside the square: the mesh, on the page.
        let mut app = App::headless();
        let sq = meshed(&mut app);
        let inner = circle(&mut app, Rect::new(105.0, 105.0, 110.0, 110.0));
        app.select(vec![inner, sq]);
        app.shaping(crate::ops::Shaping::Weld);
        let result = app.selected_shapes().first().cloned().expect("result");
        assert!(matches!(result.fill, Fill::Mesh(_)), "{:?}", result.fill);
        let (r, _, b) = colour_at(&app, 103.0, 110.0);
        assert!(r > 200 && b < 60, "{r} {b}");
        let (r, _, b) = colour_at(&app, 117.0, 110.0);
        assert!(b > 200 && r < 60, "{r} {b}");
        // Weld with a circle reaching out of it: the mesh's mean colour.
        let mut app = App::headless();
        let sq = meshed(&mut app);
        let out = circle(&mut app, Rect::new(115.0, 105.0, 130.0, 115.0));
        app.select(vec![out, sq]);
        app.shaping(crate::ops::Shaping::Weld);
        let result = app.selected_shapes().first().cloned().expect("result");
        let purple = Color::rgb8(128, 0, 128);
        assert_eq!(result.fill, Fill::Solid(purple));
        assert_eq!(colour_at(&app, 127.0, 110.0), (128, 0, 128));
        // Combine likewise, the meshed square on top giving its look.
        let mut app = App::headless();
        let other = circle(&mut app, Rect::new(140.0, 105.0, 150.0, 115.0));
        let sq = meshed(&mut app);
        app.select(vec![other, sq]);
        app.combine();
        let result = app.selected_shapes().first().cloned().expect("result");
        assert_eq!(result.fill, Fill::Solid(purple));
        assert_eq!(colour_at(&app, 145.0, 110.0), (128, 0, 128));
    }

    /// #5826: Combine gives the curve the look of the object picked last,
    /// as Weld does, wherever it lies; picked with a marquee, the bottom
    /// one's. Inside a group too.
    #[test]
    fn combine_takes_the_look_of_the_object_picked_last() {
        use tracedraw_core::{Color, Fill};
        let red = Fill::Solid(Color::rgb8(255, 0, 0));
        let blue = Fill::Solid(Color::rgb8(0, 0, 255));
        let two = |app: &mut App| {
            let mut ids = Vec::new();
            for (x, f) in [(10.0, &red), (40.0, &blue)] {
                let id = app
                    .new_shape(ShapeKind::Rect {
                        rect: Rect::new(x, 10.0, x + 20.0, 30.0),
                        radius: 0.0,
                        corners: None,
                    })
                    .expect("rectangle");
                app.select(vec![id]);
                app.apply_fill(f.clone());
                ids.push(id);
            }
            (ids[0], ids[1])
        };
        let fill_after = |app: &App| app.selected_shapes().first().map(|s| s.fill.clone());
        // The bottom (red) one picked last: red, though blue is on top.
        let mut app = App::headless();
        let (bottom, top) = two(&mut app);
        app.select(vec![top, bottom]);
        app.combine();
        assert_eq!(app.selection.len(), 1);
        assert_eq!(fill_after(&app), Some(red.clone()));
        // The top one picked last: blue.
        let mut app = App::headless();
        let (bottom, top) = two(&mut app);
        app.select(vec![bottom, top]);
        app.combine();
        assert_eq!(fill_after(&app), Some(blue.clone()));
        // A marquee: the bottom one's look, as Weld takes.
        let mut app = App::headless();
        let (bottom, top) = two(&mut app);
        app.select(vec![bottom, top]);
        app.marquee_selection = Some(app.selection.clone());
        app.combine();
        assert_eq!(fill_after(&app), Some(red.clone()));
        // Objects of one group, picked inside it.
        let mut app = App::headless();
        let (bottom, top) = two(&mut app);
        app.select(vec![bottom, top]);
        app.group_selection();
        app.select(vec![top, bottom]);
        app.combine();
        assert_eq!(fill_after(&app), Some(red));
    }

    /// The sequence a user runs through: draw one of everything, then
    /// group, ungroup, combine, break apart and convert to curves.
    #[test]
    fn group_ungroup_combine_break_convert_survives_mixed_objects() {
        let mut app = App::headless();
        app.tool = Tool::Rectangle;
        app.create_box_shape(Point::new(10.0, 200.0), Point::new(40.0, 230.0));
        app.tool = Tool::Ellipse;
        app.create_box_shape(Point::new(50.0, 200.0), Point::new(80.0, 230.0));
        app.tool = Tool::Polygon;
        app.create_box_shape(Point::new(90.0, 200.0), Point::new(120.0, 230.0));
        app.tool = Tool::GraphPaper;
        app.create_box_shape(Point::new(50.0, 150.0), Point::new(80.0, 180.0));
        app.tool = Tool::Spiral;
        let r = Rect::new(10.0, 150.0, 40.0, 180.0);
        let path = crate::tools2::spiral_path(
            r,
            app.spiral_revolutions,
            app.spiral_logarithmic,
            app.settings.spiral_expansion,
        );
        app.new_shape(ShapeKind::Path {
            path,
            closed: false,
        });
        let mut line = tracedraw_core::geometry::BezPath::new();
        line.move_to((10.0, 100.0));
        line.line_to((60.0, 80.0));
        app.new_shape(ShapeKind::Path {
            path: line,
            closed: false,
        });
        app.new_shape(ShapeKind::Text {
            spans: vec![TextSpan::new("Smoke test", "Arial", 24.0)],
            origin: Point::new(20.0, 50.0),
            frame: None,
            align: TextAlign::Left,
            para: ParagraphStyle::default(),
            on_path: None,
        });
        app.select_all();
        assert_eq!(app.selection.len(), 7);
        let render = |app: &App, step: &str| {
            let pm = tracedraw_render::render_page_image(app.doc(), app.page, 25.4);
            assert!(pm.is_some(), "render after {step}");
            eprintln!(
                "{step}: {} selected, {} objects",
                app.selection.len(),
                app.doc().pages[0]
                    .layers
                    .iter()
                    .map(|l| l.shapes.len())
                    .sum::<usize>()
            );
        };
        app.group_selection();
        render(&app, "group");
        app.ungroup_selection();
        render(&app, "ungroup");
        app.combine();
        render(&app, "combine");
        app.break_apart();
        render(&app, "break apart");
        app.convert_to_curves();
        render(&app, "convert");
        assert!(!app.selection.is_empty());
        for s in app.selected_shapes() {
            assert!(s.bounds().width().is_finite());
        }
    }

    #[test]
    fn page_frame_is_a_selected_rectangle_the_size_of_the_page() {
        let mut app = App::headless();
        app.add_page_frame();
        let size = app.page_size();
        let shapes = app.selected_shapes();
        assert_eq!(shapes.len(), 1);
        let b = shapes[0].bounds();
        assert!((b.width() - size.width).abs() < 1e-6);
        assert!((b.height() - size.height).abs() < 1e-6);
        assert!(b.x0.abs() < 1e-6 && b.y0.abs() < 1e-6);
    }

    /// The page frame goes behind every object already on the layer, as
    /// in CorelDRAW, and one undo takes it away (#2640).
    #[test]
    fn page_frame_goes_behind_the_drawing() {
        let mut app = App::headless();
        let rect = |x: f64| ShapeKind::Rect {
            rect: Rect::new(x, 10.0, x + 20.0, 30.0),
            radius: 0.0,
            corners: None,
        };
        let a = app.new_shape(rect(10.0)).expect("a");
        let b = app.new_shape(rect(40.0)).expect("b");
        app.select(Vec::new());
        app.add_page_frame();
        let frame = app.selection[0];
        let doc = app.doc();
        let (layer, idx) = doc.locate(frame).expect("frame");
        assert_eq!(idx, 0, "behind everything");
        let order = &doc.layer(layer).expect("layer").shapes;
        assert_eq!(order.len(), 3);
        assert_eq!(doc.locate(a).expect("a").1, 1);
        assert_eq!(doc.locate(b).expect("b").1, 2);
        app.undo();
        assert!(app.doc().find_shape(frame).is_none(), "one undo step");
        assert!(app.doc().find_shape(a).is_some());
    }

    #[test]
    fn save_bitmap_as_takes_the_selected_bitmaps_pixels() {
        let mut app = App::headless();
        assert_eq!(app.selected_bitmap_png(), None);
        let png = vec![0x89, b'P', b'N', b'G', 1, 2, 3];
        let id = app
            .new_shape(tracedraw_core::ShapeKind::Bitmap {
                rect: tracedraw_core::geometry::Rect::new(0.0, 0.0, 10.0, 10.0),
                width_px: 1,
                height_px: 1,
                png: png.clone().into(),
                fx: None,
            })
            .expect("bitmap");
        app.select(vec![id]);
        assert_eq!(app.selected_bitmap_png().as_deref(), Some(&png[..]));
        let other = app
            .new_shape(tracedraw_core::ShapeKind::Ellipse {
                rect: tracedraw_core::geometry::Rect::new(0.0, 0.0, 5.0, 5.0),
                arc: None,
            })
            .expect("ellipse");
        app.select(vec![other]);
        assert_eq!(app.selected_bitmap_png(), None);
    }

    #[test]
    fn shift_double_click_frames_the_selection() {
        let mut app = App::headless();
        let id = app
            .new_shape(tracedraw_core::ShapeKind::Ellipse {
                rect: tracedraw_core::geometry::Rect::new(10.0, 20.0, 50.0, 40.0),
                arc: None,
            })
            .expect("ellipse");
        app.select(vec![id]);
        let want = app.selection_bounds().expect("bounds");
        app.add_selection_frame();
        let shapes = app.selected_shapes();
        assert_eq!(shapes.len(), 1);
        assert!(matches!(
            shapes[0].kind,
            tracedraw_core::ShapeKind::Rect { .. }
        ));
        let b = shapes[0].bounds();
        assert!((b.x0 - want.x0).abs() < 1e-6 && (b.x1 - want.x1).abs() < 1e-6);
        assert!((b.y0 - want.y0).abs() < 1e-6 && (b.y1 - want.y1).abs() < 1e-6);
        // Nothing selected: the page frame.
        app.select(Vec::new());
        app.add_selection_frame();
        let size = app.page_size();
        let b = app.selected_shapes()[0].bounds();
        assert!((b.width() - size.width).abs() < 1e-6);
    }

    #[test]
    fn toolbox_groups_remember_the_last_tool_used() {
        let mut app = App::headless();
        let gi = crate::tools::GROUPS
            .iter()
            .position(|g| g.tools.contains(&Tool::Spiral))
            .expect("spiral is in a group");
        app.set_tool(Tool::Spiral);
        app.set_tool(Tool::Pick);
        assert_eq!(app.toolbox_last[gi], Tool::Spiral);
        app.sync_settings();
        let saved = app.settings.toolbox.clone();
        let mut other = App::headless();
        let mut s = other.settings.clone();
        s.toolbox = saved;
        other.apply_settings(s);
        assert_eq!(other.toolbox_last[gi], Tool::Spiral);
    }

    /// The tools the buttons show, saved one id per group in the order
    /// the groups had before the Variable Outline button moved from the
    /// bottom of the toolbox to under the brush tools, still land on the
    /// right groups: each id goes to the group that holds its tool.
    #[test]
    fn toolbox_picks_saved_in_the_old_group_order_still_apply() {
        let group_of = |t: Tool| {
            crate::tools::GROUPS
                .iter()
                .position(|g| g.tools.contains(&t))
                .expect("in a group")
        };
        let old_order = [
            "pick",
            "roughen",
            "knife",
            "pan",
            "bezier",
            "sketch",
            "three_point_rectangle",
            "three_point_ellipse",
            "star",
            "table",
            "callout",
            "anchor_editing",
            "blend",
            "transparency",
            "attributes_eyedropper",
            "mesh_fill",
            "variable_outline",
            "outline_color",
            "no_such_tool",
        ]
        .map(String::from);
        let mut app = App::headless();
        app.apply_toolbox_picks(&old_order);
        for (t, first) in [
            (Tool::Roughen, Tool::Shape),
            (Tool::Knife, Tool::Crop),
            (Tool::Pan, Tool::Zoom),
            (Tool::Bezier, Tool::Freehand),
            (Tool::Sketch, Tool::BrushStrokes),
            (Tool::ThreePointRectangle, Tool::Rectangle),
            (Tool::ThreePointEllipse, Tool::Ellipse),
            (Tool::Star, Tool::Polygon),
            (Tool::Table, Tool::Text),
            (Tool::Callout, Tool::ParallelDimension),
            (Tool::AnchorEditing, Tool::Connector),
            (Tool::Blend, Tool::DropShadow),
            (Tool::AttributesEyedropper, Tool::ColorEyedropper),
            (Tool::MeshFill, Tool::InteractiveFill),
            (Tool::OutlineColor, Tool::OutlinePen),
        ] {
            let gi = group_of(t);
            assert_eq!(gi, group_of(first));
            assert_eq!(app.toolbox_last[gi], t, "{t:?}");
        }
        assert_eq!(
            app.toolbox_last[group_of(Tool::VariableOutline)],
            Tool::VariableOutline
        );
        // Saved again, the list follows the groups' order now, and comes
        // back the same.
        app.sync_settings();
        let saved = app.settings.toolbox.clone();
        assert_eq!(saved.len(), crate::tools::GROUPS.len());
        assert_eq!(saved[group_of(Tool::VariableOutline)], "variable_outline");
        assert_eq!(saved[group_of(Tool::Rectangle)], "three_point_rectangle");
        let mut again = App::headless();
        again.apply_toolbox_picks(&saved);
        assert_eq!(again.toolbox_last, app.toolbox_last);
    }
}

/// How Break Apart cuts a text: its lines when it has more than one
/// (empty lines dropped), else its words, else its characters (spaces
/// dropped). Character ranges of the concatenated text, in order.
pub(crate) fn text_pieces(text: &str) -> Vec<(usize, usize)> {
    let chars: Vec<char> = text.chars().collect();
    let runs = |is_break: &dyn Fn(char) -> bool| -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        let mut start = None;
        for (i, c) in chars.iter().enumerate() {
            if is_break(*c) {
                if let Some(s) = start.take() {
                    out.push((s, i));
                }
            } else if start.is_none() {
                start = Some(i);
            }
        }
        if let Some(s) = start {
            out.push((s, chars.len()));
        }
        out
    };
    let lines = runs(&|c| c == '\n' || c == '\u{2028}' || c == '\r');
    if lines.len() > 1 {
        return lines;
    }
    let words = runs(&|c: char| c.is_whitespace());
    if words.len() > 1 {
        return words;
    }
    // A single word (or a run without spaces, like CJK text): characters.
    runs(&|c: char| c.is_whitespace())
        .into_iter()
        .flat_map(|(a, b)| (a..b).map(|i| (i, i + 1)))
        .collect()
}

#[cfg(test)]
mod curves_and_target_tests {
    use super::Shaping;
    use crate::app::App;
    use tracedraw_core::{
        document::TextSpan,
        geometry::{Affine, Rect},
        Color, Fill, Shape, ShapeId, ShapeKind, Stroke, Table,
    };

    fn leaves(s: &Shape, out: &mut Vec<Shape>) {
        match &s.kind {
            ShapeKind::Group { children } => children.iter().for_each(|c| leaves(c, out)),
            _ => out.push(s.clone()),
        }
    }

    fn ids(s: &Shape, out: &mut Vec<ShapeId>) {
        out.push(s.id);
        if let ShapeKind::Group { children } = &s.kind {
            children.iter().for_each(|c| ids(c, out));
        }
    }

    fn converted(app: &App, id: ShapeId) -> Vec<Shape> {
        let s = app.doc().find_shape(id).expect("still there").clone();
        assert!(matches!(s.kind, ShapeKind::Group { .. }), "{:?}", s.kind);
        let mut all = Vec::new();
        ids(&s, &mut all);
        let mut unique = all.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), all.len(), "every piece has its own id");
        assert!(!all.contains(&ShapeId(0)));
        let mut out = Vec::new();
        leaves(&s, &mut out);
        out
    }

    #[test]
    fn a_table_becomes_curves_with_its_cells_borders_and_text() {
        let mut app = App::headless();
        let border = Stroke::hairline(Color::BLACK);
        let mut t = Table::new(
            Rect::new(10.0, 10.0, 70.0, 30.0),
            2,
            2,
            Some(border.clone()),
        );
        let red = Fill::Solid(Color::rgb8(255, 0, 0));
        t.cell_fill = red.clone();
        t.cells[0].text = vec![TextSpan::new("Hello", "Sans", 12.0)];
        let id = app.new_shape(ShapeKind::Table(t)).expect("a table");
        app.select(vec![id]);
        assert!(app.can_convert_to_curves());
        app.convert_to_curves();
        let pieces = converted(&app, id);
        assert!(
            pieces
                .iter()
                .all(|s| matches!(s.kind, ShapeKind::Path { .. })),
            "{pieces:?}"
        );
        // Four cell fills, one text, one border.
        let fills = pieces.iter().filter(|s| s.fill == red).count();
        assert_eq!(fills, 4);
        let borders: Vec<_> = pieces
            .iter()
            .filter(|s| s.stroke.as_ref() == Some(&border))
            .collect();
        assert_eq!(borders.len(), 1);
        assert_eq!(borders[0].fill, Fill::None);
        assert_eq!(pieces.len(), 6, "{pieces:?}");
        // The group covers the table's cells.
        let b = app.doc().find_shape(id).expect("group").bounds();
        assert!(
            (b.x0 - 10.0).abs() < 1e-6 && (b.x1 - 70.0).abs() < 1e-6,
            "{b:?}"
        );
        app.undo();
        assert!(matches!(
            app.doc().find_shape(id).map(|s| &s.kind),
            Some(ShapeKind::Table(_))
        ));
    }

    #[test]
    fn a_symbol_instance_becomes_the_curves_of_its_symbol() {
        let mut app = App::headless();
        let a = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(20.0, 20.0, 40.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        let b = app
            .new_shape(ShapeKind::Ellipse {
                rect: Rect::new(50.0, 20.0, 60.0, 30.0),
                arc: None,
            })
            .expect("ellipse");
        app.select(vec![a, b]);
        app.create_symbol_from_selection();
        let inst = app.selection[0];
        app.run(tracedraw_core::Command::TransformShapes {
            shapes: vec![inst],
            transform: Affine::translate((5.0, 0.0)),
        });
        let before = app.doc().find_shape(inst).expect("instance").clone();
        let before = before.local_path_with(&app.doc().symbols).elements().len();
        app.convert_to_curves();
        let pieces = converted(&app, inst);
        assert_eq!(pieces.len(), 2, "{pieces:?}");
        assert!(pieces
            .iter()
            .all(|s| matches!(s.kind, ShapeKind::Path { .. })));
        let g = app.doc().find_shape(inst).expect("group").clone();
        assert_eq!(g.local_path().elements().len(), before);
        // Where the instance was: the rectangle moved with it.
        let bounds = g.bounds();
        assert!((bounds.x0 - 25.0).abs() < 1e-6, "{bounds:?}");
        assert!((bounds.x1 - 65.0).abs() < 1e-6, "{bounds:?}");
    }

    #[test]
    fn a_clip_frame_keeps_its_contents_as_curves() {
        let mut app = App::headless();
        let fid = app.engine.new_shape_id();
        let rid = app.engine.new_shape_id();
        let bid = app.engine.new_shape_id();
        let frame = Shape::new(
            fid,
            ShapeKind::Ellipse {
                rect: Rect::new(10.0, 10.0, 50.0, 40.0),
                arc: None,
            },
        );
        let mut inner = Shape::new(
            rid,
            ShapeKind::Rect {
                rect: Rect::new(0.0, 0.0, 30.0, 30.0),
                radius: 2.0,
                corners: None,
            },
        );
        inner.fill = Fill::Solid(Color::rgb8(0, 128, 0));
        let bitmap = Shape::new(
            bid,
            ShapeKind::Bitmap {
                rect: Rect::new(20.0, 20.0, 40.0, 30.0),
                width_px: 1,
                height_px: 1,
                png: Vec::new().into(),
                fx: None,
            },
        );
        let id = app
            .new_shape(ShapeKind::ClipFrame {
                frame: Box::new(frame),
                contents: vec![inner, bitmap],
            })
            .expect("a clip frame");
        app.select(vec![id]);
        assert!(app.can_convert_to_curves());
        app.convert_to_curves();
        let s = app.doc().find_shape(id).expect("still there").clone();
        let ShapeKind::ClipFrame { frame, contents } = &s.kind else {
            panic!("still a clip frame: {:?}", s.kind);
        };
        assert_eq!(frame.id, fid);
        assert!(matches!(frame.kind, ShapeKind::Path { .. }));
        assert_eq!(contents.len(), 2);
        assert_eq!(contents[0].id, rid);
        assert!(matches!(contents[0].kind, ShapeKind::Path { .. }));
        assert_eq!(contents[0].fill, Fill::Solid(Color::rgb8(0, 128, 0)));
        // A bitmap inside stays a bitmap.
        assert!(matches!(contents[1].kind, ShapeKind::Bitmap { .. }));
        // Converting again changes nothing, and the command is greyed.
        assert!(!app.can_convert_to_curves());
        let rev = app.engine.revision();
        app.convert_to_curves();
        assert_eq!(app.engine.revision(), rev);
    }

    /// An ellipse converts to one closed curve of four nodes, at its
    /// right, top, left and bottom, each smooth (#625).
    #[test]
    fn an_ellipse_becomes_a_closed_curve_of_four_nodes() {
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Ellipse {
                rect: Rect::new(10.0, 10.0, 70.0, 50.0),
                arc: None,
            })
            .expect("an ellipse");
        app.select(vec![id]);
        app.convert_to_curves();
        let Some(ShapeKind::Path { path, closed }) = app.doc().find_shape(id).map(|s| &s.kind)
        else {
            panic!("a curve");
        };
        assert!(*closed, "closed");
        let nodes = tracedraw_core::nodes::nodes(path);
        assert_eq!(nodes.len(), 4, "{path:?}");
        let at: Vec<_> = nodes.iter().map(|n| (n.pos.x, n.pos.y)).collect();
        assert_eq!(
            at,
            vec![(70.0, 30.0), (40.0, 50.0), (10.0, 30.0), (40.0, 10.0)]
        );
        for i in 0..4 {
            assert_eq!(
                tracedraw_core::nodes::node_type(path, nodes[i].index),
                tracedraw_core::nodes::NodeType::Symmetrical,
                "{path:?}"
            );
        }
    }

    #[test]
    fn a_bitmap_is_not_converted() {
        let mut app = App::headless();
        let img = image::RgbaImage::from_pixel(8, 8, image::Rgba([0, 0, 0, 255]));
        let id = app.place_image(img, None).expect("bitmap");
        assert!(!app.can_convert_to_curves());
        app.convert_to_curves();
        assert!(matches!(
            app.doc().find_shape(id).map(|s| &s.kind),
            Some(ShapeKind::Bitmap { .. })
        ));
        assert_eq!(app.status, crate::i18n::tr("status.bitmap_not_curves"));
    }

    /// A red rectangle under a blue one, overlapping.
    fn two_rects(app: &mut App) -> (ShapeId, ShapeId) {
        let mut add = |r: Rect, c: Color| {
            let id = app
                .new_shape(ShapeKind::Rect {
                    rect: r,
                    radius: 0.0,
                    corners: None,
                })
                .expect("rect");
            app.run(tracedraw_core::Command::SetFill {
                shapes: vec![id],
                fill: Fill::Solid(c),
            });
            id
        };
        let bottom = add(Rect::new(10.0, 10.0, 40.0, 40.0), Color::rgb8(255, 0, 0));
        let top = add(Rect::new(30.0, 30.0, 60.0, 60.0), Color::rgb8(0, 0, 255));
        (bottom, top)
    }

    fn result_fill(app: &App, gone: &[ShapeId]) -> Fill {
        let s = app
            .doc()
            .all_layers()
            .flat_map(|l| &l.shapes)
            .find(|s| !gone.contains(&s.id) && matches!(s.kind, ShapeKind::Path { .. }))
            .expect("a result")
            .clone();
        s.fill
    }

    /// The steps of #1745 to #1751: two rectangles, the second placed
    /// inside the first (a clip frame, red, holding a green rectangle), a
    /// circle drawn over its corner; the circle selected, then the clip
    /// frame (the target). Returns the app and the ids (clip, circle).
    fn clip_frame_and_circle() -> (App, ShapeId, ShapeId) {
        let mut app = App::headless();
        let add = |app: &mut App, kind: ShapeKind, c: Color| {
            let id = app.new_shape(kind).expect("shape");
            app.run(tracedraw_core::Command::SetFill {
                shapes: vec![id],
                fill: Fill::Solid(c),
            });
            id
        };
        let rect = |r: Rect| ShapeKind::Rect {
            rect: r,
            radius: 0.0,
            corners: None,
        };
        let frame = add(
            &mut app,
            rect(Rect::new(10.0, 10.0, 50.0, 50.0)),
            Color::rgb8(255, 0, 0),
        );
        let inner = add(
            &mut app,
            rect(Rect::new(20.0, 20.0, 40.0, 40.0)),
            Color::rgb8(0, 160, 0),
        );
        app.place_inside(vec![inner], frame);
        let circle = add(
            &mut app,
            ShapeKind::Ellipse {
                rect: Rect::new(40.0, 40.0, 70.0, 70.0),
                arc: None,
            },
            Color::rgb8(0, 0, 255),
        );
        app.select(vec![circle, frame]);
        (app, frame, circle)
    }

    /// #4734: inside a clip frame being edited, Align Left (L) and
    /// Center to Page (P) line a content up with the frame, not the page.
    #[test]
    fn align_inside_an_edited_clip_frame_takes_the_frame() {
        let (mut app, frame, _) = clip_frame_and_circle();
        app.select(vec![frame]);
        app.edit_clip_frame();
        assert!(app.editing_clip_contents());
        let inner = app.selection.clone();
        assert_eq!(inner.len(), 1);
        app.align(crate::ops::Align::Left);
        let b = app.doc().find_shape(inner[0]).expect("content").bounds();
        assert!((b.x0 - 10.0).abs() < 1e-6, "{b:?}");
        app.align(crate::ops::Align::CenterPage);
        let b = app.doc().find_shape(inner[0]).expect("content").bounds();
        assert!((b.center().x - 30.0).abs() < 1e-6 && (b.center().y - 30.0).abs() < 1e-6, "{b:?}");
    }

    /// The clip frames on the page with what each holds.
    fn clip_frames(app: &App) -> Vec<(Shape, Vec<Shape>)> {
        app.doc()
            .all_layers()
            .flat_map(|l| &l.shapes)
            .filter_map(|s| match &s.kind {
                ShapeKind::ClipFrame { frame, contents } => {
                    Some(((**frame).clone(), contents.clone()))
                }
                _ => None,
            })
            .collect()
    }

    /// The page box of what a clip frame holds.
    fn held_box(app: &App, clip: ShapeId) -> Rect {
        let s = app.doc().find_shape(clip).expect("the clip frame").clone();
        let ShapeKind::ClipFrame { contents, .. } = &s.kind else {
            panic!("not a clip frame: {:?}", s.kind);
        };
        use tracedraw_core::geometry::Shape as _;
        contents
            .iter()
            .map(|c| (s.transform * c.page_path()).bounding_box())
            .reduce(|a, b| a.union(b))
            .expect("contents")
    }

    fn red() -> Fill {
        Fill::Solid(Color::rgb8(255, 0, 0))
    }

    /// #1745 to #1750: Weld, Trim, Intersect, Simplify and Back Minus
    /// Front with a clip frame keep it a clip frame: its frame takes the
    /// new shape with its own red fill, and the green rectangle it holds
    /// stays inside, where it was. Before, the result was a curve with no
    /// fill and the contents were gone.
    #[test]
    fn shaping_a_clip_frame_keeps_what_it_holds() {
        let green = Rect::new(20.0, 20.0, 40.0, 40.0);
        let close = |a: Rect, b: Rect| {
            (a.x0 - b.x0).abs() < 1e-6
                && (a.y0 - b.y0).abs() < 1e-6
                && (a.x1 - b.x1).abs() < 1e-6
                && (a.y1 - b.y1).abs() < 1e-6
        };
        for (op, left) in [
            (Shaping::Weld, 1),
            (Shaping::Trim, 2),
            (Shaping::Intersect, 3),
            (Shaping::Simplify, 2),
            (Shaping::BackMinusFront, 1),
        ] {
            let (mut app, clip, circle) = clip_frame_and_circle();
            app.shaping(op);
            let all = app.doc().all_layers().flat_map(|l| &l.shapes).count();
            assert_eq!(all, left, "{op:?}");
            let frames = clip_frames(&app);
            assert!(!frames.is_empty(), "{op:?}: a clip frame");
            for (frame, held) in &frames {
                assert_eq!(frame.fill, red(), "{op:?}: the frame keeps its fill");
                assert_eq!(held.len(), 1, "{op:?}: and what it holds");
            }
            // The result (selected; Simplify changes the clip frame in
            // place) holds the green rectangle where it was.
            let result = if op == Shaping::Simplify {
                clip
            } else {
                app.selection[0]
            };
            assert!(close(held_box(&app, result), green), "{op:?}");
            assert_ne!(result, circle);
            // One undo brings the clip frame back as it was.
            app.undo();
            assert_eq!(clip_frames(&app).len(), 1, "{op:?}: undone");
            assert!(close(held_box(&app, clip), green));
        }
    }

    /// Weld gathers what the clip frames welded hold, even when the
    /// target is another object (its fill makes the frame's); Front Minus
    /// Back keeps the contents of a clip frame in front; Boundary leaves
    /// every object, the clip frame and its contents included, as it was
    /// and draws a plain outline.
    #[test]
    fn welding_into_another_object_and_the_other_operations() {
        let (mut app, clip, circle) = clip_frame_and_circle();
        app.select(vec![clip, circle]);
        app.shaping(Shaping::Weld);
        let frames = clip_frames(&app);
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].0.fill, Fill::Solid(Color::rgb8(0, 0, 255)));
        assert_eq!(frames[0].1.len(), 1);

        let (mut app, clip, circle) = clip_frame_and_circle();
        // The clip frame in front of the circle.
        let (layer, _) = app.doc().locate(clip).expect("clip");
        app.run(tracedraw_core::Command::Reorder {
            shape: clip,
            layer,
            index: 1,
        });
        assert_eq!(app.doc().locate(clip).map(|(_, i)| i).ok(), Some(1));
        app.select(vec![circle, clip]);
        app.shaping(Shaping::FrontMinusBack);
        let frames = clip_frames(&app);
        assert_eq!(frames.len(), 1, "the clip frame in front is kept");
        assert_eq!(frames[0].1.len(), 1);

        let (mut app, clip, _) = clip_frame_and_circle();
        app.shaping(Shaping::Boundary);
        let shapes: Vec<Shape> = app
            .doc()
            .all_layers()
            .flat_map(|l| l.shapes.clone())
            .collect();
        assert_eq!(shapes.len(), 3);
        assert_eq!(
            clip_frames(&app).len(),
            1,
            "the boundary is a plain outline"
        );
        assert!(app.doc().find_shape(clip).is_some(), "the clip frame stays");
    }

    /// #1005: Trim with an open line across a circle cuts the circle in
    /// two along the line, two pieces with the circle's fill and outline
    /// whose areas add up to the circle's; the line stays. Two lines make
    /// three pieces, a line that ends inside cuts nothing and says so, a
    /// closed object and a line together cut and split, and Back Minus
    /// Front splits the back object along a line in front.
    #[test]
    fn open_curves_split_closed_targets_into_pieces() {
        use tracedraw_core::geometry::{BezPath, Shape as _};
        let red = Fill::Solid(Color::rgb8(255, 0, 0));
        let line_at = |app: &mut App, pts: &[(f64, f64)]| {
            let mut p = BezPath::new();
            p.move_to(pts[0]);
            for q in &pts[1..] {
                p.line_to(*q);
            }
            app.new_shape(ShapeKind::Path {
                path: p,
                closed: false,
            })
            .expect("line")
        };
        let circle_app = || {
            let mut app = App::headless();
            let circle = app
                .new_shape(ShapeKind::Ellipse {
                    rect: Rect::new(30.0, 30.0, 70.0, 70.0),
                    arc: None,
                })
                .expect("circle");
            app.run(tracedraw_core::Command::SetFill {
                shapes: vec![circle],
                fill: red.clone(),
            });
            (app, circle)
        };
        let pieces = |app: &App| -> Vec<Shape> {
            app.selection
                .iter()
                .map(|id| app.doc().shape_on_page(*id).expect("piece").clone())
                .collect()
        };
        let area = |s: &Shape| s.page_path().area().abs();
        // The issue: a slanted line past the outline at both ends.
        let (mut app, circle) = circle_app();
        let full = area(app.doc().find_shape(circle).expect("circle"));
        let stroke = app.doc().find_shape(circle).expect("circle").stroke.clone();
        let line = line_at(&mut app, &[(20.0, 35.0), (80.0, 75.0)]);
        app.select(vec![line, circle]);
        app.shaping(Shaping::Trim);
        let got = pieces(&app);
        assert_eq!(got.len(), 2, "{:?}", app.status);
        for p in &got {
            assert!(matches!(p.kind, ShapeKind::Path { closed: true, .. }));
            assert_eq!(p.fill, red);
            assert_eq!(p.stroke, stroke);
            assert!(area(p) > 100.0 && area(p) < full - 100.0, "{}", area(p));
        }
        let sum: f64 = got.iter().map(area).sum();
        assert!((sum - full).abs() < 1e-3, "{sum} against {full}");
        assert!(app.doc().find_shape(circle).is_none(), "the circle is cut");
        assert!(app.doc().find_shape(line).is_some(), "the line stays");
        // One undo step brings the circle back.
        app.undo();
        assert!(app.doc().find_shape(circle).is_some());
        // A horizontal line through the centre: two equal halves.
        let (mut app, circle) = circle_app();
        let line = line_at(&mut app, &[(20.0, 50.0), (80.0, 50.0)]);
        app.select(vec![line, circle]);
        app.shaping(Shaping::Trim);
        let got = pieces(&app);
        assert_eq!(got.len(), 2);
        for p in &got {
            assert!((area(p) - full / 2.0).abs() < 1e-3, "{}", area(p));
        }
        // Two lines: three pieces.
        let (mut app, circle) = circle_app();
        let a = line_at(&mut app, &[(20.0, 45.0), (80.0, 45.0)]);
        let b = line_at(&mut app, &[(20.0, 55.0), (80.0, 55.0)]);
        app.select(vec![a, b, circle]);
        app.shaping(Shaping::Trim);
        let got = pieces(&app);
        assert_eq!(got.len(), 3);
        let sum: f64 = got.iter().map(area).sum();
        assert!((sum - full).abs() < 1e-3);
        // A line that ends inside: nothing cut, a message.
        let (mut app, circle) = circle_app();
        let line = line_at(&mut app, &[(20.0, 50.0), (50.0, 50.0)]);
        let before = app.doc().clone();
        app.select(vec![line, circle]);
        app.shaping(Shaping::Trim);
        assert_eq!(app.doc().pages, before.pages);
        assert_eq!(app.status, crate::i18n::tr("status.shaping_open_no_cut"));
        // A 40 by 20 rectangle, a closed square taking 10 by 10 off a
        // corner and a polyline cutting another 10 by 10 corner off: two
        // pieces, 100 and 600 mm2.
        let mut app = App::headless();
        let rect = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(0.0, 0.0, 40.0, 20.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        let square = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(30.0, 10.0, 50.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("square");
        let poly = line_at(&mut app, &[(-10.0, 10.0), (10.0, 10.0), (10.0, 30.0)]);
        app.select(vec![square, poly, rect]);
        app.shaping(Shaping::Trim);
        let mut areas: Vec<f64> = pieces(&app).iter().map(area).collect();
        areas.sort_by(f64::total_cmp);
        assert_eq!(areas.len(), 2, "{areas:?}");
        assert!((areas[0] - 100.0).abs() < 1e-6, "{areas:?}");
        assert!((areas[1] - 600.0).abs() < 1e-6, "{areas:?}");
        // Back Minus Front: the circle at the back, a line in front.
        let (mut app, circle) = circle_app();
        let line = line_at(&mut app, &[(20.0, 50.0), (80.0, 50.0)]);
        app.select(vec![circle, line]);
        app.shaping(Shaping::BackMinusFront);
        let got = pieces(&app);
        assert_eq!(got.len(), 2);
        assert!(got.iter().all(|p| p.fill == red));
        assert!(app.doc().find_shape(line).is_none());
        assert!(app.doc().find_shape(circle).is_none());
    }

    /// #828: an open line as the target of Trim, Intersect and Weld is
    /// cut by the closed rectangle and stays open (Trim keeps the parts
    /// outside, Intersect the part inside, Weld the rectangle with the
    /// parts outside); an open line acting on a closed target in Weld or
    /// Intersect does not cut it, and says so.
    #[test]
    fn open_targets_are_cut_and_open_cutters_leave_shapes_alone() {
        use tracedraw_core::geometry::{BezPath, Shape as _};
        let setup = || {
            let mut app = App::headless();
            let rect = app
                .new_shape(ShapeKind::Rect {
                    rect: Rect::new(20.0, 40.0, 60.0, 60.0),
                    radius: 0.0,
                    corners: None,
                })
                .expect("rect");
            let mut p = BezPath::new();
            p.move_to((0.0, 50.0));
            p.line_to((80.0, 50.0));
            let line = app
                .new_shape(ShapeKind::Path {
                    path: p,
                    closed: false,
                })
                .expect("line");
            (app, rect, line)
        };
        let path_of = |app: &App| -> (BezPath, bool) {
            let s = app.doc().shape_on_page(app.selection[0]).expect("result");
            let closed = matches!(s.kind, ShapeKind::Path { closed: true, .. });
            (s.page_path(), closed)
        };
        let length = |p: &BezPath| -> f64 {
            use tracedraw_core::geometry::ParamCurveArclen as _;
            p.segments().map(|s| s.arclen(1e-6)).sum()
        };
        // Trim: the line target keeps its two parts outside, 40 mm.
        let (mut app, rect, line) = setup();
        app.select(vec![rect, line]);
        app.shaping(Shaping::Trim);
        let (p, closed) = path_of(&app);
        assert!(!closed);
        assert!((length(&p) - 40.0).abs() < 1e-6, "{p:?}");
        assert!(
            app.doc().find_shape(line).is_none(),
            "the target is replaced"
        );
        assert!(app.doc().find_shape(rect).is_some(), "the cutter stays");
        // Intersect: the part inside.
        let (mut app, rect, line) = setup();
        app.select(vec![rect, line]);
        app.shaping(Shaping::Intersect);
        let (p, closed) = path_of(&app);
        assert!(!closed);
        let b = p.bounding_box();
        assert!(
            (b.x0 - 20.0).abs() < 1e-6 && (b.x1 - 60.0).abs() < 1e-6,
            "{b:?}"
        );
        // Weld: the rectangle's outline and the parts outside, open.
        let (mut app, rect, line) = setup();
        app.select(vec![rect, line]);
        app.shaping(Shaping::Weld);
        let (p, closed) = path_of(&app);
        assert!(!closed);
        assert!((length(&p) - (40.0 + 120.0)).abs() < 0.1, "{}", length(&p));
        // An open line acting on the rectangle in Weld or Intersect:
        // nothing cut, a message (Trim splits it, #1005).
        for op in [Shaping::Weld, Shaping::Intersect] {
            let (mut app, rect, line) = setup();
            let before = app.doc().clone();
            app.select(vec![line, rect]);
            app.shaping(op);
            assert_eq!(app.doc().pages, before.pages);
            assert_eq!(app.status, crate::i18n::tr("status.shaping_open_cutter"));
        }
        // With a closed cutter as well, the open one takes no part and
        // stays.
        let (mut app, rect, line) = setup();
        let small = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(50.0, 45.0, 70.0, 55.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.select(vec![line, small, rect]);
        app.shaping(Shaping::Weld);
        assert!(app.doc().find_shape(line).is_some(), "the open line stays");
        let (p, closed) = path_of(&app);
        assert!(closed);
        let b = p.bounding_box();
        assert!(
            (b.x1 - 70.0).abs() < 1e-6 && (b.y0 - 40.0).abs() < 1e-6,
            "{b:?}"
        );
    }

    #[test]
    fn trim_can_cut_the_object_picked_first() {
        let blue = Fill::Solid(Color::rgb8(0, 0, 255));
        let red = Fill::Solid(Color::rgb8(255, 0, 0));
        // Off by default: the object picked last is cut.
        let mut app = App::headless();
        let (bottom, top) = two_rects(&mut app);
        app.select(vec![bottom, top]);
        app.shaping_with(Shaping::Trim, false, false);
        assert_eq!(result_fill(&app, &[]), blue);
        // On: the one picked last cuts the one picked first.
        let mut app = App::headless();
        app.settings.trim_last_cuts = true;
        let (bottom, top) = two_rects(&mut app);
        app.select(vec![bottom, top]);
        app.shaping_with(Shaping::Trim, false, false);
        assert_eq!(result_fill(&app, &[]), red);
        // Weld keeps its rule.
        let mut app = App::headless();
        app.settings.trim_last_cuts = true;
        let (bottom, top) = two_rects(&mut app);
        app.select(vec![bottom, top]);
        app.shaping_with(Shaping::Weld, false, false);
        assert_eq!(result_fill(&app, &[]), blue);
    }

    #[test]
    fn shaping_targets_the_last_clicked_object_but_the_bottom_one_of_a_marquee() {
        let blue = Fill::Solid(Color::rgb8(0, 0, 255));
        let red = Fill::Solid(Color::rgb8(255, 0, 0));
        for op in [Shaping::Trim, Shaping::Weld, Shaping::Intersect] {
            // Picked one by one: the one picked last is the target.
            let mut app = App::headless();
            let (bottom, top) = two_rects(&mut app);
            app.select(vec![bottom, top]);
            app.shaping_with(op, false, false);
            assert_eq!(result_fill(&app, &[]), blue, "{op:?} clicked");

            let mut app = App::headless();
            let (bottom, top) = two_rects(&mut app);
            app.select(vec![top, bottom]);
            app.shaping_with(op, false, false);
            assert_eq!(result_fill(&app, &[]), red, "{op:?} clicked in reverse");

            // Marquee: the bottom-most object is the target.
            let mut app = App::headless();
            let (bottom, top) = two_rects(&mut app);
            app.select(Vec::new());
            app.select_in_region(
                crate::select_region::Region::Rect(Rect::new(0.0, 0.0, 70.0, 70.0)),
                false,
                false,
            );
            assert_eq!(app.selection, vec![bottom, top]);
            app.shaping_with(op, false, false);
            assert_eq!(result_fill(&app, &[]), red, "{op:?} marquee");
        }
        // A marquee selection changed by a click no longer counts.
        let mut app = App::headless();
        let (bottom, top) = two_rects(&mut app);
        app.select_in_region(
            crate::select_region::Region::Rect(Rect::new(0.0, 0.0, 70.0, 70.0)),
            false,
            false,
        );
        app.select(vec![bottom, top]);
        assert_eq!(
            app.selected_shapes_target_last().last().map(|s| s.id),
            Some(top)
        );
    }

    #[test]
    fn join_curves_keeps_the_bottom_curve_of_a_marquee() {
        let mut app = App::headless();
        let line = |app: &mut App, a: (f64, f64), b: (f64, f64)| {
            let mut p = tracedraw_core::BezPath::new();
            p.move_to(a);
            p.line_to(b);
            app.new_shape(ShapeKind::Path {
                path: p,
                closed: false,
            })
            .expect("a line")
        };
        let a = line(&mut app, (100.0, 100.0), (108.0, 100.0));
        let b = line(&mut app, (110.0, 102.0), (110.0, 110.0));
        app.select(Vec::new());
        app.select_in_region(
            crate::select_region::Region::Rect(Rect::new(90.0, 90.0, 120.0, 120.0)),
            false,
            false,
        );
        app.join_settings.gap = 5.0;
        assert_eq!(app.join_curves(), 1);
        assert_eq!(app.selection, vec![a]);
        assert!(app.doc().find_shape(b).is_none());
    }

    /// #4603: a filled curve marked open whose every part ends where it
    /// starts welds as the closed area it draws, in either order: before,
    /// as the target it stayed open with the other's parts stuck on, and
    /// as the source nothing happened.
    #[test]
    fn a_filled_curve_marked_open_but_ending_where_it_starts_welds() {
        let square = |x: f64, y: f64| {
            let mut p = tracedraw_core::BezPath::new();
            p.move_to((x, y));
            p.line_to((x + 40.0, y));
            p.line_to((x + 40.0, y + 40.0));
            p.line_to((x, y + 40.0));
            p.line_to((x, y));
            p
        };
        for open_last in [false, true] {
            let mut app = App::headless();
            let layer = app.active_layer().expect("layer");
            let a = app.engine.new_shape_id();
            let mut green = Shape::new(
                a,
                ShapeKind::Path {
                    path: square(100.0, 100.0),
                    closed: false,
                },
            );
            green.fill = Fill::Solid(Color::rgb8(0, 160, 0));
            app.run(tracedraw_core::Command::AddShape {
                layer,
                shape: green,
            });
            let b = app
                .new_shape(ShapeKind::Rect {
                    rect: Rect::new(120.0, 120.0, 160.0, 160.0),
                    radius: 0.0,
                    corners: None,
                })
                .expect("rect");
            assert!(!crate::ops::open_curve(app.doc().find_shape(a).expect("a")));
            app.select(if open_last { vec![b, a] } else { vec![a, b] });
            app.shaping(Shaping::Weld);
            let shapes: Vec<_> = app.doc().all_layers().flat_map(|l| l.shapes.clone()).collect();
            assert_eq!(shapes.len(), 1, "open last {open_last}: {}", app.status);
            let area = tracedraw_core::geometry::Shape::area(&shapes[0].page_path()).abs();
            assert!((area - (3200.0 - 400.0)).abs() < 1.0, "open last {open_last}: {area}");
            assert!(matches!(shapes[0].kind, ShapeKind::Path { closed: true, .. }));
        }
    }

    /// #1934: Weld of open curves alone joins the ends that meet or
    /// nearly meet into one path; curves whose ends meet nothing still
    /// become one object, a subpath each, as Combine makes them. Combine
    /// keeps open curves open.
    #[test]
    fn weld_and_combine_of_open_curves_make_one_path() {
        use tracedraw_core::geometry::PathEl;
        let line = |app: &mut App, a: (f64, f64), b: (f64, f64)| {
            let mut p = tracedraw_core::BezPath::new();
            p.move_to(a);
            p.line_to(b);
            app.new_shape(ShapeKind::Path {
                path: p,
                closed: false,
            })
            .expect("a line")
        };
        let count = |app: &App| {
            app.doc()
                .all_layers()
                .map(|l| l.shapes.len())
                .sum::<usize>()
        };
        let result = |app: &App| -> (tracedraw_core::BezPath, bool) {
            let s = app.selected_shapes()[0].clone();
            match &s.kind {
                ShapeKind::Path { closed, .. } => (s.page_path(), *closed),
                other => panic!("not a curve: {other:?}"),
            }
        };
        let moves = |p: &tracedraw_core::BezPath| {
            p.elements()
                .iter()
                .filter(|e| matches!(e, PathEl::MoveTo(_)))
                .count()
        };
        // Ends on the same point, ends 0.5 mm apart: one open path.
        for gap in [0.0, 0.5] {
            let mut app = App::headless();
            let a = line(&mut app, (100.0, 100.0), (120.0, 100.0));
            let b = line(&mut app, (120.0 + gap, 100.0), (120.0 + gap, 130.0));
            let c = line(&mut app, (120.0 + gap, 130.0), (100.0, 130.0));
            app.select(vec![a, b, c]);
            app.shaping(Shaping::Weld);
            assert_eq!(count(&app), 1, "gap {gap}");
            let (path, closed) = result(&app);
            assert_eq!(moves(&path), 1, "gap {gap}: one path {path:?}");
            assert!(!closed);
            let nodes = tracedraw_core::nodes::nodes(&path);
            assert_eq!(nodes.len(), 4, "gap {gap}: {nodes:?}");
            // One undo brings the three lines back.
            app.undo();
            assert_eq!(count(&app), 3);
        }
        // Lines far apart: one object of two open subpaths.
        let mut app = App::headless();
        let a = line(&mut app, (100.0, 100.0), (120.0, 100.0));
        let b = line(&mut app, (100.0, 150.0), (120.0, 150.0));
        app.select(vec![a, b]);
        app.shaping(Shaping::Weld);
        assert_eq!(count(&app), 1);
        let (path, closed) = result(&app);
        assert_eq!(moves(&path), 2);
        assert!(!closed);
        // Combine: one open curve, a subpath each.
        let mut app = App::headless();
        let a = line(&mut app, (100.0, 100.0), (120.0, 100.0));
        let b = line(&mut app, (120.0, 100.0), (120.0, 130.0));
        app.select(vec![a, b]);
        app.combine();
        assert_eq!(count(&app), 1);
        let (path, closed) = result(&app);
        assert_eq!(moves(&path), 2);
        assert!(!closed, "combined open curves stay open");
    }

    /// Combine of objects picked from the top down (Shift+click on the
    /// top one first): the result is selected. The selection named the
    /// last one picked, which Combine took away, so nothing was selected.
    #[test]
    fn combine_selects_the_result_whatever_the_picking_order() {
        let mut app = App::headless();
        let rect = |app: &mut App, x: f64| {
            app.new_shape(ShapeKind::Rect {
                rect: Rect::new(x, 10.0, x + 20.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect")
        };
        let bottom = rect(&mut app, 10.0);
        let middle = rect(&mut app, 40.0);
        let top = rect(&mut app, 70.0);
        app.select(vec![top, middle, bottom]);
        app.combine();
        assert_eq!(app.selection, vec![top], "the result, on top");
        assert!(app.doc().find_shape(top).is_some());
        assert_eq!(app.selected_shapes().len(), 1);
    }

    /// #1324, discussion #2415: Convert to Curves on a group (menu, right
    /// click or Ctrl+Q) turns everything inside into curves, nested groups
    /// too, and the group stays a group with the same objects, as in
    /// CorelDRAW. Before it was greyed and did nothing.
    #[test]
    fn a_group_converts_whole_and_stays_a_group() {
        let mut app = App::headless();
        let text = app
            .new_shape(ShapeKind::Text {
                spans: vec![TextSpan::new("AB", "Arial", 24.0)],
                origin: tracedraw_core::geometry::Point::new(20.0, 100.0),
                frame: None,
                align: tracedraw_core::TextAlign::Left,
                para: Default::default(),
                on_path: None,
            })
            .expect("a text");
        let rect = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(20.0, 20.0, 40.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        let ellipse = app
            .new_shape(ShapeKind::Ellipse {
                rect: Rect::new(50.0, 20.0, 60.0, 30.0),
                arc: None,
            })
            .expect("ellipse");
        app.select(vec![rect, ellipse]);
        app.group_selection();
        let inner = app.selection[0];
        app.select(vec![text, inner]);
        app.group_selection();
        let group = app.selection[0];
        assert_eq!(app.selection, vec![group]);
        assert!(app.can_convert_to_curves(), "the command is not greyed");
        app.convert_to_curves();
        let s = app.doc().find_shape(group).expect("still there").clone();
        assert!(matches!(s.kind, ShapeKind::Group { .. }), "{:?}", s.kind);
        let mut all = Vec::new();
        ids(&s, &mut all);
        for id in [text, inner, rect, ellipse] {
            assert!(all.contains(&id), "{id:?} kept its id");
        }
        assert!(matches!(
            app.doc().find_shape(inner).map(|s| &s.kind),
            Some(ShapeKind::Group { .. })
        ));
        let mut pieces = Vec::new();
        leaves(&s, &mut pieces);
        assert_eq!(pieces.len(), 3, "{pieces:?}");
        assert!(pieces
            .iter()
            .all(|p| matches!(p.kind, ShapeKind::Path { .. })));
        // One undo step brings the group back as it was.
        assert!(!app.can_convert_to_curves());
        app.engine.undo().expect("undo");
        assert!(matches!(
            app.doc().find_shape(text).map(|s| &s.kind),
            Some(ShapeKind::Text { .. })
        ));
        assert!(app.can_convert_to_curves());
    }

    /// A group of curves only has nothing to convert: the command stays
    /// greyed and running it changes nothing.
    #[test]
    fn a_group_of_curves_has_nothing_to_convert() {
        let mut app = App::headless();
        let a = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(20.0, 20.0, 40.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        let b = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(50.0, 20.0, 60.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.select(vec![a, b]);
        app.convert_to_curves();
        app.group_selection();
        assert!(!app.can_convert_to_curves());
        let rev = app.engine.revision();
        app.convert_to_curves();
        assert_eq!(app.engine.revision(), rev);
    }
}

/// Whether `path` is the file of a picture dragged in from another
/// program (#2349, `vendor/winit/src/picture_drop.rs`).
fn is_dropped_picture(path: &std::path::Path) -> bool {
    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    {
        crate::winit_picture_drop::is_dropped_picture(path)
    }
    #[cfg(any(target_arch = "wasm32", target_os = "android"))]
    {
        let _ = path;
        false
    }
}

/// Whether shaping treats `s` as an open curve: a curve not closed, unless
/// it is filled and each of its parts ends where it starts, which draws
/// and fills as closed shapes (a curve from another file can be marked
/// open that way, #4603).
pub(crate) fn open_curve(s: &Shape) -> bool {
    use tracedraw_core::geometry::PathEl;
    let ShapeKind::Path {
        closed: false,
        path,
    } = &s.kind
    else {
        return false;
    };
    if matches!(s.fill, tracedraw_core::Fill::None) {
        return true;
    }
    let mut start = None;
    let mut last = None;
    let mut ends_meet = true;
    let mut check = |start: Option<tracedraw_core::geometry::Point>,
                     last: Option<tracedraw_core::geometry::Point>| {
        if let (Some(a), Some(b)) = (start, last) {
            if a.distance(b) > 1e-3 {
                ends_meet = false;
            }
        }
    };
    for el in path.elements() {
        match el {
            PathEl::MoveTo(p) => {
                check(start, last);
                start = Some(*p);
                last = Some(*p);
            }
            PathEl::LineTo(p) => last = Some(*p),
            PathEl::QuadTo(_, p) => last = Some(*p),
            PathEl::CurveTo(_, _, p) => last = Some(*p),
            PathEl::ClosePath => last = start,
        }
    }
    check(start, last);
    !ends_meet
}

/// How many times bigger a text turned by `b` is than one turned by `a`
/// (#5574): `Some(k)` when `b`'s turn is `a`'s scaled evenly by `k` (the
/// same rotation and slant, sized apart), so its letters can take `k`
/// into their size; `None` otherwise.
pub(crate) fn text_scale_ratio(a: &[f64; 6], b: &[f64; 6]) -> Option<f64> {
    let na = a[..4].iter().map(|v| v * v).sum::<f64>().sqrt();
    let nb = b[..4].iter().map(|v| v * v).sum::<f64>().sqrt();
    if !(na > 1e-12 && nb > 1e-12) {
        return None;
    }
    let k = nb / na;
    let even = a[..4]
        .iter()
        .zip(&b[..4])
        .all(|(a, b)| (a * k - b).abs() < 1e-6 * nb.max(1.0));
    (even && k.is_finite() && k > 0.0).then_some(k)
}

/// The scale that makes `area` as large as `page` lets it, in proportion
/// (#6181); none for an area or page without size.
pub(crate) fn fit_scale(area: Rect, page: Rect) -> Option<f64> {
    let (w, h) = (area.width(), area.height());
    let k = match (w > 1e-9, h > 1e-9) {
        (true, true) => (page.width() / w).min(page.height() / h),
        (true, false) => page.width() / w,
        (false, true) => page.height() / h,
        (false, false) => return None,
    };
    (k.is_finite() && k > 0.0).then_some(k)
}
