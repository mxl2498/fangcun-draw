//! Paragraph text frames with the Pick tool: scaling a paragraph text with
//! the handles (or the property bar's size and scale) changes its frame and
//! the text flows anew in it, the letters keeping their size; turning,
//! slanting, mirroring and moving act on the whole text as before. While
//! a handle is dragged the text flows anew in the frame it would get, so
//! the outline shows the lines the release makes (#1327). Frames show as
//! dashed lines (Text > Show Text Frames). See docs/behavior/text.md.

use crate::app::App;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use tracedraw_core::document::text_outline::TextRequest;
use tracedraw_core::geometry::{Affine, BezPath, Point, Rect, Size};
use tracedraw_core::{Command, Shape, ShapeId, ShapeKind, TextSpan};

/// The longest a text's layout may take, in seconds, for it to flow anew
/// in its frame on every frame of a drag: a quarter of a 60 Hz frame, so
/// the drag keeps its pace with the rest of the frame's work. A text that
/// takes longer three times in a row shows its frame only, and flows on
/// release, until the drawing changes.
pub const LIVE_REFLOW_BUDGET: f64 = 0.004;

/// How many layouts in a row may take longer than the budget before a
/// text stops flowing live.
pub const LIVE_REFLOW_OVER: u32 = 3;

/// The longest text (in bytes of UTF-8) whose glyphs a drag shapes to
/// flow it live, when the text engine has not kept them: a few
/// milliseconds of shaping.
pub const LIVE_SHAPE_BYTES: usize = 4000;

/// The frame of a paragraph text made as tall as its lines (#5339):
/// laid out in a frame of the same width and room to spare, the bottom
/// of its last line gives the height, one line at least; the top edge
/// stays where it was (the origin is the frame's bottom left). None
/// when the height would not change, or for vertical text.
pub fn grown_frame(
    spans: &[TextSpan],
    origin: Point,
    frame: Size,
    align: tracedraw_core::TextAlign,
    para: &tracedraw_core::ParagraphStyle,
) -> Option<(Point, Size)> {
    if !(frame.width > 0.0 && frame.height.is_finite()) || para.vertical {
        return None;
    }
    // A plain frame the text fits in: its own layout, the one the outline
    // and the caret share, gives the lines a taller frame would (#6077:
    // every keystroke laid the text out again in a tall frame, uncached).
    if let Some(need) = fitted_height(spans, frame, align, para) {
        return grown_to(spans, origin, frame, need);
    }
    tall_frame(spans, origin, frame, align, para)
}

/// The height of a frame `frame` as tall as its lines, from the text's
/// own shared layout: for a frame laid from the top in one column with
/// nothing wrapping into it, no baseline grid and no fitting, that the
/// text fits in. The lines are then those of any taller frame. None
/// otherwise.
fn fitted_height(
    spans: &[TextSpan],
    frame: Size,
    align: tracedraw_core::TextAlign,
    para: &tracedraw_core::ParagraphStyle,
) -> Option<f64> {
    let plain = para.vertical_align == tracedraw_core::document::VerticalAlign::Top
        && para.columns <= 1
        && para.column_widths.is_empty()
        && !para.fit_to_frame
        && !para.type_block
        && para.baseline_grid_mm == 0.0
        && para.inside.is_none()
        && para.flow == Default::default();
    if !plain {
        return None;
    }
    let layout = tracedraw_text::fonts().layout_shared(&TextRequest {
        spans,
        frame: Some(frame),
        align,
        para,
        on_path: None,
    });
    if layout.vertical || layout.overflow || layout.lines.is_empty() {
        return None;
    }
    Some(lines_height(&layout.lines))
}

/// The depth below the frame's top of the bottom of its lowest line.
fn lines_height(lines: &[tracedraw_text::LineBox]) -> f64 {
    lines
        .iter()
        .map(|l| l.descent - l.baseline)
        .fold(0.0f64, f64::max)
}

/// The frame `frame` made `need` tall (one line of the first size at
/// least), its top edge kept; None when its height would not change.
fn grown_to(spans: &[TextSpan], origin: Point, frame: Size, need: f64) -> Option<(Point, Size)> {
    let size_mm = spans.first().map_or(12.0, |s| s.size_pt) * 25.4 / 72.0;
    let need = need.max(size_mm * 1.2);
    if !need.is_finite() || (need - frame.height).abs() < 1e-3 {
        return None;
    }
    let top = origin.y + frame.height;
    Some((Point::new(origin.x, top - need), Size::new(frame.width, need)))
}

/// [`grown_frame`] by laying the text out in a frame of the same width
/// and room to spare.
fn tall_frame(
    spans: &[TextSpan],
    origin: Point,
    frame: Size,
    align: tracedraw_core::TextAlign,
    para: &tracedraw_core::ParagraphStyle,
) -> Option<(Point, Size)> {
    let tall = Size::new(frame.width, frame.height.max(1.0) * 4.0 + 10_000.0);
    // Laid from the top, wherever the text sits in its frame.
    let para = tracedraw_core::ParagraphStyle {
        vertical_align: tracedraw_core::document::VerticalAlign::Top,
        ..para.clone()
    };
    let req = TextRequest {
        spans,
        frame: Some(tall),
        align,
        para: &para,
        on_path: None,
    };
    let layout = tracedraw_text::fonts().layout(&req);
    if layout.vertical {
        return None;
    }
    grown_to(spans, origin, frame, lines_height(&layout.lines))
}

impl App {
    /// Fit the frame of the paragraph text `id` to its text (#5477): as
    /// tall as its lines, its top edge and width kept, in one undo step.
    /// False when `id` is no paragraph text, is a linked frame, or its
    /// frame fits already.
    pub fn fit_frame_to_text(&mut self, id: ShapeId) -> bool {
        if self.is_linked_frame(id) {
            return false;
        }
        let Some(s) = self.doc().find_shape(id).cloned() else {
            return false;
        };
        let ShapeKind::Text {
            spans,
            origin,
            frame: Some(frame),
            align,
            para,
            on_path,
        } = s.kind
        else {
            return false;
        };
        let Some((origin, frame)) = grown_frame(&spans, origin, frame, align, &para) else {
            return false;
        };
        let kind = ShapeKind::Text {
            spans,
            origin,
            frame: Some(frame),
            align,
            para,
            on_path,
        };
        let before = self.engine.revision();
        self.run(Command::SetShapeKind { shape: id, kind });
        self.engine.revision() != before
    }
}

/// A paragraph text flowed in the frame a drag would give it.
#[derive(Debug, Clone)]
pub struct LiveFrame {
    /// The frame laid out (the text's own space).
    pub frame: Size,
    /// The letters' outline, page space, as the release places them.
    pub outline: BezPath,
    /// The lines that show in the frame.
    #[cfg(test)]
    pub lines: usize,
    /// The text does not fit (and has no frame to flow on into).
    pub overflow: bool,
}

/// Live layouts of paragraph texts whose frames are being dragged: one
/// layout per text and frame size (a frame draws them all from the same
/// one, so there is at most one layout a frame), kept per document
/// revision and font generation.
#[derive(Debug)]
pub struct LiveReflow {
    key: (u64, u64),
    /// [`LIVE_REFLOW_BUDGET`] (tests change it; below zero the live
    /// reflow is off, the frame following alone as before).
    pub budget: f64,
    frames: HashMap<ShapeId, Rc<LiveFrame>>,
    /// Layouts made per text: the first one shapes the glyphs, which the
    /// text engine keeps, so it does not count against the budget.
    layouts: HashMap<ShapeId, u32>,
    /// Layouts in a row per text that took longer than the budget: one
    /// alone may be the machine busy with something else.
    over: HashMap<ShapeId, u32>,
    /// Texts whose layout took longer than [`LIVE_REFLOW_BUDGET`].
    slow: HashSet<ShapeId>,
}

impl Default for LiveReflow {
    fn default() -> Self {
        LiveReflow {
            key: (0, 0),
            budget: LIVE_REFLOW_BUDGET,
            frames: HashMap::new(),
            layouts: HashMap::new(),
            over: HashMap::new(),
            slow: HashSet::new(),
        }
    }
}

impl LiveReflow {
    /// Layouts made so far for `id` in this revision (for tests).
    #[cfg(test)]
    pub fn layouts_of(&self, id: ShapeId) -> u32 {
        self.layouts.get(&id).copied().unwrap_or(0)
    }
}

/// The lines of a text's layout that show in its frame.
#[cfg(test)]
pub fn shown_lines(layout: &tracedraw_text::TextLayout) -> usize {
    layout
        .lines
        .iter()
        .filter(|l| l.start_char < layout.fitted_chars)
        .count()
}

/// A paragraph text frame as shown on screen.
#[derive(Debug, Clone, PartialEq)]
pub struct ShownFrame {
    pub id: tracedraw_core::ShapeId,
    /// The frame flows into another (its tab shows a link).
    pub linked: bool,
    /// Another frame flows into this one (its top tab shows a link).
    pub receives: bool,
    /// Page-space corners, the frame's lower left first.
    pub corners: [Point; 4],
    /// The text is selected or being edited.
    pub chosen: bool,
    /// The text is being edited (its frame is drawn black).
    pub editing: bool,
    /// The text does not fit (drawn red, with a tab below).
    pub overflow: bool,
    /// The frame holds no text, none flows into it and it is not being
    /// edited: the screen shows a hint in it (#2524).
    pub empty_hint: bool,
    /// Options > Text: the frame's edge drawn along the outline of the
    /// shape its lines stay inside (#6381), page space, one point list
    /// for each part of the outline; none draws the box.
    pub outline: Option<Vec<Vec<Point>>>,
}

/// The factors of an axis-aligned scale by positive amounts (with any
/// move), else `None`.
fn axis_scale(a: Affine) -> Option<(f64, f64)> {
    let [sx, b, c, sy, e, f] = a.as_coeffs();
    let finite = [sx, b, c, sy, e, f].iter().all(|v| v.is_finite());
    (finite && b.abs() < 1e-12 && c.abs() < 1e-12 && sx > 1e-9 && sy > 1e-9).then_some((sx, sy))
}

/// The page-space box of a paragraph text's frame.
fn frame_box(s: &Shape) -> Option<Rect> {
    let c = s.text_frame_corners()?;
    Some(
        c.iter()
            .skip(1)
            .fold(Rect::from_points(c[0], c[0]), |r, p| r.union_pt(*p)),
    )
}

/// The factors of an axis-aligned transform (with any move), mirrored or
/// not, else `None`.
fn axis_factors(a: Affine) -> Option<(f64, f64)> {
    let [sx, b, c, sy, e, f] = a.as_coeffs();
    let finite = [sx, b, c, sy, e, f].iter().all(|v| v.is_finite());
    (finite && b.abs() < 1e-12 && c.abs() < 1e-12 && sx.abs() > 1e-9 && sy.abs() > 1e-9)
        .then_some((sx, sy))
}

/// The text kind of `s` (a paragraph text whose transform is an axis-
/// aligned scale, mirrored or not) with its frame made the image of its
/// page-space frame under `t`, and the transform it takes. A `t` that
/// mirrors (a handle dragged past the opposite side, a Mirror button)
/// mirrors the text about the new frame's middle, its letters keeping
/// their size: they were scaled with the frame, upside down, and a text
/// mirrored so took every later drag as a scale of its letters (#6785).
fn resized_frame(s: &Shape, t: Affine) -> Option<(ShapeKind, Affine)> {
    axis_factors(s.transform)?;
    let (sx, sy) = axis_factors(t)?;
    let ShapeKind::Text {
        spans,
        align,
        para,
        on_path: None,
        frame: Some(_),
        ..
    } = &s.kind
    else {
        return None;
    };
    let old = frame_box(s)?;
    let new = Rect::from_points(t * Point::new(old.x0, old.y0), t * Point::new(old.x1, old.y1));
    let c = new.center().to_vec2();
    let mirror = Affine::translate(c)
        * Affine::scale_non_uniform(sx.signum(), sy.signum())
        * Affine::translate(-c);
    let transform = mirror * s.transform;
    let inv = transform.inverse();
    let local = Rect::from_points(inv * Point::new(new.x0, new.y0), inv * Point::new(new.x1, new.y1));
    let kind = ShapeKind::Text {
        spans: spans.clone(),
        origin: Point::new(local.x0, local.y0),
        frame: Some(Size::new(local.width().max(0.5), local.height().max(0.5))),
        align: *align,
        para: para.clone(),
        on_path: None,
    };
    Some((kind, transform))
}

/// The text kind [`resized_frame`] gives `s`.
fn resized_kind(s: &Shape, t: Affine) -> Option<ShapeKind> {
    resized_frame(s, t).map(|(kind, _)| kind)
}

/// `s` as [`resized_frame`] leaves it: its new frame and transform.
fn resized_shape(s: &Shape, t: Affine) -> Option<Shape> {
    let (kind, transform) = resized_frame(s, t)?;
    let mut out = s.clone();
    out.kind = kind;
    out.transform = transform;
    Some(out)
}

/// The table kind of `s` (a table whose transform is an axis-aligned
/// scale) resized to the image of its page-space box under `t`: the rows
/// and columns grow or shrink in proportion, and the cells' text keeps its
/// size, spacing and margins, as paragraph text does (#2433).
fn resized_table(s: &Shape, t: Affine) -> Option<ShapeKind> {
    axis_scale(s.transform)?;
    let ShapeKind::Table(table) = &s.kind else {
        return None;
    };
    let w: f64 = table.col_widths.iter().sum();
    let h: f64 = table.row_heights.iter().sum();
    if !(w > 1e-9 && h > 1e-9) {
        return None;
    }
    // The grid, local space: from the left edge, down from the top edge.
    let grid = Rect::new(
        table.rect.x0,
        table.rect.y1 - h,
        table.rect.x0 + w,
        table.rect.y1,
    );
    let to_new = t * s.transform;
    let page = Rect::from_points(
        to_new * Point::new(grid.x0, grid.y0),
        to_new * Point::new(grid.x1, grid.y1),
    );
    let back = s.transform.inverse();
    let new = Rect::from_points(
        back * Point::new(page.x0, page.y0),
        back * Point::new(page.x1, page.y1),
    );
    let (kx, ky) = (new.width() / w, new.height() / h);
    if !(kx.is_finite() && ky.is_finite() && kx > 0.0 && ky > 0.0) {
        return None;
    }
    let mut table = table.clone();
    for c in &mut table.col_widths {
        *c = (*c * kx).max(0.1);
    }
    for r in &mut table.row_heights {
        *r = (*r * ky).max(0.1);
    }
    let w: f64 = table.col_widths.iter().sum();
    let h: f64 = table.row_heights.iter().sum();
    table.rect = Rect::new(new.x0, new.y1 - h, new.x0 + w, new.y1);
    Some(ShapeKind::Table(table))
}

/// The kind of `s` (a text fitted to a path) with its letters scaled by
/// the scale `t` instead of the text and its path (#2962): the path stays
/// where it is, so the text stays on the curve it was fitted to, bigger or
/// smaller, as far from it in proportion. A side handle stretches each
/// letter along the line, wider or taller (#4442); a corner scales them
/// both ways.
fn resized_fitted_text(s: &Shape, t: Affine) -> Option<ShapeKind> {
    let (sx, sy) = axis_scale(t)?;
    let ShapeKind::Text {
        spans,
        origin,
        frame,
        align,
        para,
        on_path: Some(on_path),
    } = &s.kind
    else {
        return None;
    };
    let ok = |k: f64| k.is_finite() && k > 1e-6;
    if !(ok(sx) && ok(sy)) || ((sx - 1.0).abs() < 1e-9 && (sy - 1.0).abs() < 1e-9) {
        return None;
    }
    // The distance changes the baseline's length (round a circle, with
    // its radius): the offset goes with it, so the text keeps its place
    // along the path instead of drifting round it (#6760).
    let mut on_path = on_path.clone();
    let distance = on_path.distance * sy;
    on_path.set_distance(distance);
    Some(ShapeKind::Text {
        spans: scale_letters(spans, sx, sy),
        origin: *origin,
        frame: *frame,
        align: *align,
        para: para.clone(),
        on_path: Some(on_path),
    })
}

/// The kind `t` gives `s` in place of a scale: a paragraph text's new
/// frame, a table's new rows and columns, or a fitted text's letters.
fn resized_any(s: &Shape, t: Affine) -> Option<ShapeKind> {
    resized_kind(s, t)
        .or_else(|| resized_table(s, t))
        .or_else(|| resized_fitted_text(s, t))
}

/// A drag of a side handle with Alt held: paragraph texts and tables
/// take the scale in their letters as well as in their frames, so their
/// lines stay as they are, stretched (#1553).
pub fn glyph_scale_drag(d: &crate::app::Drag) -> bool {
    matches!(d, crate::app::Drag::Scale { handle, mods, .. } if mods.free && !handle.is_corner())
}

/// `spans` with their letters scaled by `sx` across and `sy` up (#1553):
/// the size and baseline shift by `sy`, the character width by the rest
/// of `sx`.
fn scale_letters(spans: &[TextSpan], sx: f64, sy: f64) -> Vec<TextSpan> {
    spans
        .iter()
        .map(|sp| {
            let mut sp = sp.clone();
            sp.size_pt *= sy;
            sp.baseline_shift_pt *= sy;
            let w = sp.width_pct * sx / sy;
            sp.width_pct = if w.is_finite() {
                w.clamp(1.0, 1000.0)
            } else {
                sp.width_pct
            };
            sp
        })
        .collect()
}

/// `kind` (a paragraph text or table just resized by `t`) with its
/// letters scaled by `t` too; line spacing set in points follows.
fn with_scaled_letters(kind: ShapeKind, t: Affine) -> ShapeKind {
    let Some((sx, sy)) = axis_scale(t) else {
        return kind;
    };
    match kind {
        ShapeKind::Text {
            spans,
            origin,
            frame,
            align,
            mut para,
            on_path,
        } => {
            if para.leading_unit == tracedraw_core::LeadingUnit::Points {
                para.leading_pct *= sy;
            }
            ShapeKind::Text {
                spans: scale_letters(&spans, sx, sy),
                origin,
                frame,
                align,
                para,
                on_path,
            }
        }
        ShapeKind::Table(mut table) => {
            for c in &mut table.cells {
                c.text = scale_letters(&c.text, sx, sy);
            }
            ShapeKind::Table(table)
        }
        other => other,
    }
}

impl App {
    /// `t` (page space) resizes table `id` instead of scaling it (see
    /// [`resized_table`]): `t` an axis-aligned scale by positive amounts
    /// that is not just a move.
    pub fn resizes_table(&self, id: ShapeId, t: Affine) -> bool {
        // While a side handle is dragged with Alt the letters stretch
        // with the frame: it shows as a plain scale (#1553).
        if glyph_scale_drag(&self.drag) {
            return false;
        }
        let Some((sx, sy)) = axis_scale(t) else {
            return false;
        };
        if (sx - 1.0).abs() < 1e-9 && (sy - 1.0).abs() < 1e-9 {
            return false;
        }
        self.doc()
            .shape(id)
            .ok()
            .is_some_and(|(_, s)| resized_table(s, t).is_some())
    }

    /// `t` (page space) resizes the frame of `id` instead of scaling it: a
    /// paragraph text lying on a layer, neither turned nor slanted, and `t`
    /// an axis-aligned scale by positive amounts that is not just a move.
    pub fn resizes_text_frame(&self, id: ShapeId, t: Affine) -> bool {
        // While a side handle is dragged with Alt the letters stretch
        // with the frame: it shows as a plain scale (#1553).
        if glyph_scale_drag(&self.drag) {
            return false;
        }
        let Some((sx, sy)) = axis_factors(t) else {
            return false;
        };
        if (sx - 1.0).abs() < 1e-9 && (sy - 1.0).abs() < 1e-9 {
            return false;
        }
        self.doc()
            .shape(id)
            .ok()
            .is_some_and(|(_, s)| resized_kind(s, t).is_some())
    }

    /// Text `id`, fitted to a path, as the scale `t` leaves it when
    /// [`App::resizes_fitted_text`]: its letters scaled on the path it
    /// stays on, for the drag outline to show what the release makes
    /// (#5929: the outline showed the text and its path scaled, away from
    /// the curve the text stays on).
    pub fn fitted_text_after(&self, id: ShapeId, t: Affine) -> Option<Shape> {
        let (_, s) = self.doc().shape(id).ok()?;
        let kind = resized_fitted_text(s, t)?;
        let mut out = s.clone();
        out.kind = kind;
        Some(out)
    }

    /// `t` (page space) scales the letters of text `id`, fitted to a path,
    /// instead of the text and its path (#2962): `t` an axis-aligned
    /// scale by positive amounts, and no other kind of object among
    /// `shapes` (a curve scaled along with its text takes the text with
    /// it, as before).
    pub fn resizes_fitted_text(&self, id: ShapeId, t: Affine, shapes: &[ShapeId]) -> bool {
        let fitted = |id: &ShapeId| {
            self.doc().shape(*id).ok().is_some_and(|(_, s)| {
                matches!(
                    s.kind,
                    ShapeKind::Text {
                        on_path: Some(_),
                        ..
                    }
                )
            })
        };
        fitted(&id)
            && shapes.iter().all(fitted)
            && self
                .doc()
                .shape(id)
                .ok()
                .is_some_and(|(_, s)| resized_fitted_text(s, t).is_some())
    }

    /// Apply `t` to the selection as one undo step: paragraph texts that
    /// take it as a new frame get it so, texts fitted to a path take it in
    /// their letters, the rest are transformed. Returns false when none of
    /// these was involved (the caller transforms as usual).
    pub(crate) fn transform_with_frames(&mut self, shapes: &[ShapeId], t: Affine) -> bool {
        let frames: Vec<ShapeId> = shapes
            .iter()
            .copied()
            .filter(|id| {
                self.resizes_text_frame(*id, t)
                    || self.resizes_table(*id, t)
                    || self.resizes_fitted_text(*id, t, shapes)
            })
            .collect();
        if frames.is_empty() {
            return false;
        }
        let mut cmds = Vec::new();
        let others: Vec<ShapeId> = shapes
            .iter()
            .copied()
            .filter(|id| !frames.contains(id))
            .collect();
        if !others.is_empty() {
            cmds.push(Command::TransformShapes {
                shapes: others,
                transform: t,
            });
        }
        for id in &frames {
            let Ok((_, s)) = self.doc().shape(*id) else {
                continue;
            };
            let fitted = matches!(
                s.kind,
                ShapeKind::Text {
                    on_path: Some(_),
                    ..
                }
            );
            // A mirroring resize mirrors the text too (#6785), before its
            // new frame, which counts in the mirrored text's own space.
            if let Some((_, turned)) = resized_frame(s, t).filter(|(_, tr)| *tr != s.transform) {
                cmds.push(Command::TransformShapes {
                    shapes: vec![*id],
                    transform: turned * s.transform.inverse(),
                });
            }
            if let Some(kind) = resized_any(s, t) {
                let kind = if self.glyph_scale && !fitted {
                    with_scaled_letters(kind, t)
                } else {
                    kind
                };
                cmds.push(Command::SetShapeKind { shape: *id, kind });
            }
            // A frame's symmetry goes with it, as an object's does in a
            // transform (not the one being edited).
            if self.symmetry_edit != Some(*id)
                && s.effect_stack()
                    .iter()
                    .any(|(e, _)| matches!(e, tracedraw_core::live::Effect::Symmetry { .. }))
            {
                let mut moved = s.clone();
                moved.carry_effects(t);
                cmds.push(Command::SetEffectStack {
                    shape: *id,
                    effects: moved.effects,
                    parked: moved.parked_effects,
                });
            }
        }
        if let Err(e) = self.run_batch_keeping_lines("Transform", &cmds) {
            self.status = e.to_string();
        }
        true
    }

    /// The text of paragraph frame `id` flowed anew in the frame `t`
    /// gives it while a handle is dragged, laid out at most once per frame
    /// size; `None` when `t` does not resize its frame, or when its layout
    /// is too slow for a frame ([`LIVE_REFLOW_BUDGET`]): then the frame
    /// follows alone and the text flows on release, as before (#1327).
    pub fn live_frame(&self, id: ShapeId, t: Affine) -> Option<Rc<LiveFrame>> {
        if !self.resizes_text_frame(id, t) {
            return None;
        }
        let s = self.doc().find_shape(id)?;
        let kind = resized_kind(s, t)?;
        let ShapeKind::Text {
            spans,
            origin,
            frame: Some(frame),
            align,
            para,
            ..
        } = &kind
        else {
            return None;
        };
        let key = (self.engine.revision(), tracedraw_text::fonts().generation());
        let mut live = self.live_reflow.borrow_mut();
        if live.key != key {
            *live = LiveReflow {
                key,
                budget: live.budget,
                ..Default::default()
            };
        }
        if live.budget < 0.0 || live.slow.contains(&id) {
            return None;
        }
        if let Some(f) = live.frames.get(&id).filter(|f| f.frame == *frame) {
            return Some(f.clone());
        }
        // A frame of a linked chain keeps what fits of its text and of
        // the frames after it, as the release flows it (a copy dragged
        // off with a right click is not linked).
        let next = self.next_frame(id).filter(|_| !self.drag_copy);
        let flowing: Vec<TextSpan>;
        let spans = if next.is_some() {
            let chain = self.chain_of(id);
            let at = chain.iter().position(|c| *c == id).unwrap_or(0);
            flowing = spans
                .iter()
                .cloned()
                .chain(chain.iter().skip(at + 1).flat_map(|c| {
                    match self.doc().find_shape(*c).map(|s| &s.kind) {
                        Some(ShapeKind::Text { spans, .. }) => spans.clone(),
                        _ => Vec::new(),
                    }
                }))
                .collect();
            &flowing
        } else {
            spans
        };
        let req = TextRequest {
            spans,
            frame: Some(*frame),
            align: *align,
            para,
            on_path: None,
        };
        let fonts = tracedraw_text::fonts();
        // Shaping a long text anew would hold the drag up at its start:
        // only a short one is shaped here (the page's picture shaped the
        // text when it was drawn, and the text engine keeps that).
        if live.layouts.get(&id).is_none()
            && !fonts.is_shaped(&req)
            && spans.iter().map(|s| s.text.len()).sum::<usize>() > LIVE_SHAPE_BYTES
        {
            live.slow.insert(id);
            return None;
        }
        let started = web_time::Instant::now();
        let layout = fonts.layout_fitted(&req);
        let took = started.elapsed().as_secs_f64();
        let count = {
            let n = live.layouts.entry(id).or_insert(0);
            *n += 1;
            *n
        };
        let over = if count > 1 && took > live.budget {
            let n = live.over.entry(id).or_insert(0);
            *n += 1;
            *n
        } else {
            live.over.remove(&id);
            0
        };
        if over >= LIVE_REFLOW_OVER {
            log::debug!("text {id:?} takes {took:.4} s to lay out: it flows on release");
            live.slow.insert(id);
            live.frames.remove(&id);
            return None;
        }
        let place = resized_frame(s, t).map_or(s.transform, |(_, tr)| tr)
            * tracedraw_core::document::text_layout_shift(
                *origin,
                Some(*frame),
                false,
                para.columns_from_right(),
            );
        let f = Rc::new(LiveFrame {
            frame: *frame,
            #[cfg(test)]
            lines: shown_lines(&layout),
            overflow: layout.overflow && next.is_none(),
            outline: place * layout.path,
        });
        live.frames.insert(id, f.clone());
        Some(f)
    }

    /// Paragraph text `s` does not fit its frame (the last frame of a
    /// linked chain included); cached per document revision.
    pub fn text_overflows(&self, s: &Shape) -> bool {
        // Keyed by the text's own content (spans, frame, align, paragraph
        // incl. its flow, on-path), not by the document revision: a
        // revision bump used to clear the whole cache and re-lay out every
        // shown frame on each keystroke. Unchanged frames keep their hit;
        // a wrap change reaches the flow and thus the key.
        // The kind's text streams into the hasher (no string made for
        // each frame shown), with the font generation and the default
        // tab step, which move the letters too (#4941).
        use std::hash::Hasher;
        use std::io::Write as _;
        struct Feed<'h>(&'h mut std::collections::hash_map::DefaultHasher);
        impl std::io::Write for Feed<'_> {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                self.0.write(b);
                Ok(b.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let _ = write!(Feed(&mut h), "{:?}", s.kind);
        h.write_u64(tracedraw_text::fonts().generation());
        h.write_u64(tracedraw_core::default_tab_step().to_bits());
        let key = h.finish();
        let mut cache = self.overflow_cache.borrow_mut();
        if let Some((k, v)) = cache.get(&s.id) {
            if *k == key {
                return *v;
            }
        }
        let v = match &s.kind {
            ShapeKind::Text {
                spans,
                frame: Some(f),
                align,
                para,
                on_path: None,
                ..
            } => {
                let req = tracedraw_core::document::text_outline::TextRequest {
                    spans,
                    frame: Some(*f),
                    align: *align,
                    para,
                    on_path: None,
                };
                // From the outline or measure the font cache keeps: a
                // text drawn already is not laid out again (#4941).
                tracedraw_text::fonts().overflow_cached(&req)
            }
            _ => false,
        };
        // One entry let go at a time past the limit: clearing them all at
        // 4,000 made a page of 10,000 shown frames lay every frame out
        // again on each change of selection (#4941).
        while cache.len() >= OVERFLOW_KEPT {
            let Some(k) = cache.keys().next().copied() else { break };
            cache.remove(&k);
        }
        cache.insert(s.id, (key, v));
        v
    }

    /// The paragraph text frames to show, in page space, each with whether
    /// it is chosen (selected or edited): every frame on the page with
    /// Text > Show Text Frames, else those of the selected texts and the
    /// text being edited; the selected frames being dragged take `preview`
    /// (resized for a scale, else moved, turned or slanted with the
    /// selection).
    pub fn shown_text_frames(&self, preview: Option<Affine>) -> Vec<ShownFrame> {
        self.shown_text_frames_in(preview, None)
    }

    /// [`App::shown_text_frames`] reaching `seen` (page space) when given:
    /// a frame wholly outside it is left out before its overflow is
    /// worked out, so a page of many frames zoomed into a few pans
    /// without laying out the rest (#5466).
    /// The outline of the shape a paragraph frame's lines stay inside
    /// (Put Text Inside Shape, `ParagraphStyle::inside`), on the page and
    /// flattened, moved by `preview` while the frame is dragged (#6381).
    /// None for a frame with no such shape, or one that is gone.
    pub(crate) fn inside_shape_outline(
        &self,
        s: &Shape,
        preview: Option<Affine>,
    ) -> Option<Vec<Vec<Point>>> {
        let ShapeKind::Text { para, frame: Some(_), .. } = &s.kind else {
            return None;
        };
        let host = self.doc().find_shape(para.inside?)?;
        let mut path = host.page_path();
        if let Some(t) = preview {
            path = t * path;
        }
        let mut parts: Vec<Vec<Point>> = Vec::new();
        tracedraw_core::geometry::flatten(&path, 0.05, &mut |el| {
            use tracedraw_core::geometry::PathEl;
            match el {
                PathEl::MoveTo(p) => parts.push(vec![p]),
                PathEl::LineTo(p) => {
                    if let Some(last) = parts.last_mut() {
                        last.push(p);
                    }
                }
                PathEl::ClosePath => {
                    if let Some(last) = parts.last_mut() {
                        if let Some(&first) = last.first() {
                            last.push(first);
                        }
                    }
                }
                _ => {}
            }
        });
        parts.retain(|p| p.len() > 1);
        (!parts.is_empty()).then_some(parts)
    }

    pub fn shown_text_frames_in(&self, preview: Option<Affine>, seen: Option<Rect>) -> Vec<ShownFrame> {
        let editing = self.text_edit.as_ref().map(|te| te.shape);
        if !self.settings.show_text_frames && editing.is_none() && self.selection.is_empty() {
            return Vec::new();
        }
        let isolated = self.symbol_edit_index().is_some();
        let mut out = Vec::new();
        self.for_canvas_marker(true, |s| {
            if isolated && self.outside_clip_edit(s.id) {
                return;
            }
            let Some(mut c) = s.text_frame_corners() else {
                return;
            };
            let selected = self.selection.contains(&s.id);
            let chosen = selected || editing == Some(s.id);
            if !(self.settings.show_text_frames || chosen) {
                return;
            }
            // A frame being resized tells whether its text fits as it
            // flows in it now.
            let mut live = None;
            if let Some(t) = preview.filter(|t| selected && self.resizes_text_frame(s.id, *t)) {
                if let Some(moved) = resized_shape(s, t) {
                    c = moved.text_frame_corners().unwrap_or(c);
                }
                live = self.live_frame(s.id, t);
            } else if let Some(t) = preview.filter(|_| selected) {
                c = c.map(|p| t * p);
            }
            if let Some(seen) = seen {
                let mut b = Rect::from_points(c[0], c[0]);
                for p in &c[1..] {
                    b = b.union_pt(*p);
                }
                if !b.overlaps(seen) {
                    return;
                }
            }
            let receives = self.prev_frame(s.id).is_some();
            let empty = matches!(&s.kind, ShapeKind::Text { spans, .. }
                if spans.iter().all(|sp| sp.text.is_empty()));
            let outline = if self.settings.frame_follows_shape {
                self.inside_shape_outline(s, preview.filter(|_| selected))
            } else {
                None
            };
            out.push(ShownFrame {
                id: s.id,
                linked: self.next_frame(s.id).is_some(),
                receives,
                empty_hint: empty && !receives && editing != Some(s.id),
                corners: c,
                chosen,
                editing: editing == Some(s.id),
                overflow: live.map_or_else(|| self.text_overflows(s), |l| l.overflow),
                outline,
            });
        });
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paragraph(app: &mut App) -> ShapeId {
        // The real text engine, so the words wrap in the frame.
        tracedraw_text::install();
        app.start_text(Point::new(20.0, 20.0), Some(Size::new(60.0, 30.0)));
        for c in "Some words to flow in the frame".chars() {
            app.text_insert(&c.to_string());
        }
        let id = app.selection[0];
        app.finish_text();
        app.select(vec![id]);
        id
    }

    /// A frame the text fits in takes its height from the text's own
    /// shared layout (#6077), the height laying it out in a tall frame
    /// gives: growing, shrinking and staying, several widths, sizes and
    /// alignments.
    #[test]
    fn a_fitted_frame_grows_as_a_tall_layout_says() {
        tracedraw_text::install();
        let words = "Some words to flow in the frame on many lines, then more";
        let para = tracedraw_core::ParagraphStyle::default();
        let mut checked = 0;
        for (n, width) in [(8, 30.0), (20, 45.0), (40, 25.0), (57, 80.0)] {
            for size in [9.0, 14.0] {
                for align in [tracedraw_core::TextAlign::Left, tracedraw_core::TextAlign::Center] {
                    let text: String = words.chars().take(n).collect();
                    let spans = [TextSpan::new(text, "Sans", size)];
                    for height in [4.0, 30.0, 200.0] {
                        let origin = Point::new(10.0, 100.0);
                        let frame = Size::new(width, height);
                        let tall = tall_frame(&spans, origin, frame, align, &para);
                        let got = grown_frame(&spans, origin, frame, align, &para);
                        if fitted_height(&spans, frame, align, &para).is_some() {
                            checked += 1;
                        }
                        match (got, tall) {
                            (None, None) => {}
                            (Some((o1, f1)), Some((o2, f2))) => {
                                assert!((o1 - o2).hypot() < 1e-9 && (f1.height - f2.height).abs() < 1e-9,
                                    "{n} {width} {size} {height}: {f1:?} {f2:?}");
                            }
                            other => panic!("{n} {width} {size} {height}: {other:?}"),
                        }
                    }
                }
            }
        }
        assert!(checked > 10, "the shared layout was used: {checked}");
    }

    /// Options > Text > Frames grow with their text (#5339): typing into
    /// a frame takes it to the height of its lines, its top edge and
    /// width kept; off, the frame keeps its size.
    #[test]
    fn a_frame_grows_and_shrinks_with_its_text_when_asked() {
        for on in [false, true] {
            let mut app = App::headless();
            tracedraw_text::install();
            app.settings.text_frames_grow = on;
            app.start_text(Point::new(20.0, 20.0), Some(Size::new(30.0, 8.0)));
            for c in "Some words to flow in the frame on many lines".chars() {
                app.text_insert(&c.to_string());
            }
            let id = app.selection[0];
            let (top_left, size) = frame_of(&app, id);
            let corners = app.doc().find_shape(id).and_then(|s| s.text_frame_corners());
            let top = corners.map(|c| c[3].y.max(c[0].y)).expect("corners");
            if on {
                assert!(size.height > 8.0 + 1.0, "grown: {size:?}");
                assert!((size.width - 30.0).abs() < 1e-9);
                assert!(!app.text_overflows(app.doc().find_shape(id).expect("text")));
                // Deleting the words shrinks it back, the top staying.
                for _ in 0..40 {
                    app.text_delete_backward();
                }
                let (_, small) = frame_of(&app, id);
                assert!(small.height < size.height, "{small:?} {size:?}");
                let c2 = app.doc().find_shape(id).and_then(|s| s.text_frame_corners());
                let top2 = c2.map(|c| c[3].y.max(c[0].y)).expect("corners");
                assert!((top2 - top).abs() < 1e-6, "top kept: {top} {top2}");
            } else {
                assert!((size.height - 8.0).abs() < 1e-9, "kept: {size:?}");
            }
            let _ = top_left;
        }
    }

    /// #5477: fitting a frame to its text makes a tall frame as short as
    /// its lines, top and width kept, in one undo step; a second fit does
    /// nothing.
    #[test]
    fn a_frame_fits_its_text_in_one_step() {
        let mut app = App::headless();
        tracedraw_text::install();
        app.start_text(Point::new(20.0, 20.0), Some(Size::new(60.0, 120.0)));
        for c in "A few words".chars() {
            app.text_insert(&c.to_string());
        }
        let id = app.selection[0];
        app.finish_text();
        let (_, before) = frame_of(&app, id);
        let top = |app: &App| {
            app.doc()
                .find_shape(id)
                .and_then(|s| s.text_frame_corners())
                .map(|c| c[3].y.max(c[0].y))
                .expect("corners")
        };
        let t0 = top(&app);
        let undo = app.engine.history_labels().0.len();
        assert!(app.fit_frame_to_text(id));
        let (_, after) = frame_of(&app, id);
        assert!(after.height < before.height / 4.0, "{after:?}");
        assert!((after.width - before.width).abs() < 1e-9);
        assert!((top(&app) - t0).abs() < 1e-6);
        assert_eq!(app.engine.history_labels().0.len(), undo + 1);
        assert!(!app.fit_frame_to_text(id), "fits already");
    }

    #[test]
    fn canvas_marker_index_tracks_visibility_and_document_changes() {
        let mut app = App::headless();
        let id = paragraph(&mut app);
        let marked = |app: &App| {
            let mut ids = Vec::new();
            app.for_canvas_marker(true, |shape| ids.push(shape.id));
            ids
        };
        assert_eq!(marked(&app), vec![id]);
        assert_eq!(marked(&app), vec![id]);
        app.run(tracedraw_core::Command::SetVisible { shapes: vec![id], visible: false });
        assert!(marked(&app).is_empty());
        app.engine.undo().expect("undo visibility");
        assert_eq!(marked(&app), vec![id]);
        let mut doc = app.doc().clone();
        doc.page_mut(app.page).expect("page").layers[0].shapes.clear();
        app.engine = tracedraw_core::Engine::new(doc);
        assert!(marked(&app).is_empty());
    }

    /// #6076: typing in a paragraph frame keeps every object in its slot,
    /// so the index of frames and empty clip frames is not built again
    /// for each key; adding an object builds it again.
    #[test]
    fn typing_keeps_the_canvas_marker_index() {
        let mut app = App::headless();
        let id = paragraph(&mut app);
        let marked = |app: &App| {
            let mut ids = Vec::new();
            app.for_canvas_marker(true, |shape| ids.push(shape.id));
            ids
        };
        assert_eq!(marked(&app), vec![id]);
        let builds = crate::canvas::MARKER_BUILDS.with(|n| n.get());
        for ch in ["x", "y", "z"] {
            let mut kind = app.doc().find_shape(id).expect("text").kind.clone();
            let ShapeKind::Text { spans, .. } = &mut kind else {
                panic!("text");
            };
            spans[0].text.push_str(ch);
            app.run(tracedraw_core::Command::SetShapeKind { shape: id, kind });
            assert_eq!(marked(&app), vec![id]);
        }
        assert_eq!(crate::canvas::MARKER_BUILDS.with(|n| n.get()), builds);
        let more = paragraph(&mut app);
        assert_eq!(marked(&app), vec![id, more]);
        assert_eq!(crate::canvas::MARKER_BUILDS.with(|n| n.get()), builds + 1);
    }

    /// An empty paragraph text frame shows a hint on screen, until it
    /// holds text or is being edited; a frame with text shows none
    /// (#2524).
    #[test]
    fn an_empty_frame_shows_a_hint_until_it_has_text() {
        let mut app = App::headless();
        let shape = app
            .new_shape(ShapeKind::Rect {
                rect: kurbo::Rect::new(10.0, 10.0, 90.0, 50.0),
                radius: 0.0,
                corners: None,
            })
            .expect("shape");
        app.select(vec![shape]);
        app.object_to_text_frame();
        let empty = app.selection[0];
        let hint = |app: &App, id: ShapeId| {
            app.shown_text_frames(None)
                .into_iter()
                .find(|f| f.id == id)
                .expect("frame shown")
                .empty_hint
        };
        assert!(hint(&app, empty), "an empty frame");
        // Not picked either: Show Text Frames is on at first.
        app.select(Vec::new());
        assert!(hint(&app, empty), "an empty frame not selected");
        let full = paragraph(&mut app);
        assert!(!hint(&app, full), "a frame with text");
        assert!(hint(&app, empty));
        // The hint has words in every language.
        assert_ne!(
            crate::i18n::tr("canvas.empty_text_frame_hint"),
            "canvas.empty_text_frame_hint"
        );
    }

    fn frame_of(app: &App, id: ShapeId) -> (Point, Size) {
        match app.doc().shape(id).map(|(_, s)| s.kind.clone()) {
            Ok(ShapeKind::Text {
                origin,
                frame: Some(f),
                ..
            }) => (origin, f),
            other => panic!("not paragraph text: {other:?}"),
        }
    }

    /// A table scaled with the Pick tool (handles, or the property bar's
    /// size) gets wider and taller rows and columns; its transform stays
    /// as it was, so the cells' text keeps its size, spacing and margins
    /// (#2433).
    #[test]
    fn scaling_a_table_resizes_its_cells_and_keeps_the_text() {
        let mut app = App::headless();
        let mut t = tracedraw_core::Table::new(Rect::new(10.0, 10.0, 130.0, 40.0), 3, 4, None);
        t.col_widths = vec![20.0, 40.0, 30.0, 30.0];
        t.cells[0].text = vec![TextSpan::new("Cell", "Arial", 10.0)];
        let id = app.new_shape(ShapeKind::Table(t.clone())).expect("table");
        app.select(vec![id]);
        // Twice as wide and half as tall again, from the lower left.
        let t2 = Affine::translate((10.0, 10.0))
            * Affine::scale_non_uniform(2.0, 1.5)
            * Affine::translate((-10.0, -10.0));
        app.transform_selection(t2);
        let s = app.doc().shape(id).expect("shape").1.clone();
        assert_eq!(s.transform, Affine::IDENTITY);
        let ShapeKind::Table(n) = &s.kind else {
            panic!("table");
        };
        assert_eq!(n.col_widths, vec![40.0, 80.0, 60.0, 60.0]);
        assert_eq!(n.row_heights, vec![15.0, 15.0, 15.0]);
        assert_eq!(n.rect, Rect::new(10.0, 10.0, 250.0, 55.0));
        assert_eq!(n.cells[0].text[0].size_pt, 10.0);
        assert_eq!(n.cell_margins(), t.cell_margins());
        // One undo step back to the table as it was.
        app.undo();
        let s = app.doc().shape(id).expect("shape").1.clone();
        assert_eq!(s.kind, ShapeKind::Table(t));
        // A turn still turns the whole table.
        let turn = Affine::rotate(0.5);
        app.transform_selection(turn);
        let s = app.doc().shape(id).expect("shape").1.clone();
        assert_eq!(s.transform, turn);
    }

    #[test]
    fn scaling_paragraph_text_resizes_its_frame_and_keeps_the_letters() {
        let mut app = App::headless();
        let id = paragraph(&mut app);
        let size_before = match app.doc().shape(id).map(|(_, s)| s.kind.clone()) {
            Ok(ShapeKind::Text { spans, .. }) => spans[0].size_pt,
            _ => panic!("text"),
        };
        // The frame counts in the bounds, empty space and all.
        let b = app.selection_bounds().expect("bounds");
        assert!(
            (b.width() - 60.0).abs() < 1e-6 && (b.height() - 30.0).abs() < 1e-6,
            "{b:?}"
        );
        // Twice as wide from the left edge: the frame doubles, the letters
        // stay, the transform stays the identity.
        let t = Affine::translate((20.0, 0.0))
            * Affine::scale_non_uniform(2.0, 1.0)
            * Affine::translate((-20.0, 0.0));
        app.transform_selection(t);
        let (origin, f) = frame_of(&app, id);
        assert!((f.width - 120.0).abs() < 1e-6 && (f.height - 30.0).abs() < 1e-6);
        assert!((origin.x - 20.0).abs() < 1e-6 && (origin.y - 20.0).abs() < 1e-6);
        let s = app.doc().shape(id).expect("shape").1.clone();
        assert_eq!(s.transform, Affine::IDENTITY);
        match &s.kind {
            ShapeKind::Text { spans, .. } => assert_eq!(spans[0].size_pt, size_before),
            _ => panic!("text"),
        }
        // One undo step brings the old frame back.
        app.undo();
        assert!((frame_of(&app, id).1.width - 60.0).abs() < 1e-6);
        // A turn still turns the whole text; a move moves it.
        let turn = Affine::rotate(0.3);
        app.select(vec![id]);
        app.transform_selection(turn);
        let s = app.doc().shape(id).expect("shape").1.clone();
        assert_eq!(s.transform, turn);
        // Once turned, a scale scales the text as a whole.
        assert!(!app.resizes_text_frame(id, Affine::scale(2.0)));
    }

    /// #6785: a corner dragged past the opposite side mirrors a
    /// paragraph text with its frame, the letters keeping their size (they
    /// were scaled with it, upside down); the mirrored text then takes
    /// every later drag as a new frame, its letters still as they were.
    #[test]
    fn a_frame_dragged_past_its_other_side_mirrors_and_keeps_the_letters() {
        let mut app = App::headless();
        let id = paragraph(&mut app);
        let size = |app: &App| match app.doc().shape(id).map(|(_, s)| s.kind.clone()) {
            Ok(ShapeKind::Text { spans, .. }) => spans[0].size_pt,
            _ => panic!("text"),
        };
        let before = size(&app);
        // The bottom right corner dragged up and left past the top left
        // one, to half the size: the frame is 30 x 15 above and left of
        // where it was.
        let flip = Affine::translate((20.0, 20.0))
            * Affine::scale(-0.5)
            * Affine::translate((-20.0, -20.0));
        assert!(app.resizes_text_frame(id, flip));
        app.transform_selection(flip);
        assert_eq!(size(&app), before, "the letters keep their size");
        let s = app.doc().shape(id).expect("shape").1.clone();
        let [a, _, _, d, _, _] = s.transform.as_coeffs();
        assert!(a < 0.0 && d < 0.0, "mirrored both ways: {:?}", s.transform);
        let b = frame_box(&s).expect("frame");
        assert!(
            (b.x0 - -10.0).abs() < 1e-6 && (b.y0 - 5.0).abs() < 1e-6,
            "{b:?}"
        );
        assert!((b.width() - 30.0).abs() < 1e-6 && (b.height() - 15.0).abs() < 1e-6, "{b:?}");
        // Dragged back out to twice that: the frame follows, the letters
        // stay.
        let grow = Affine::translate((-10.0, 5.0)) * Affine::scale(2.0) * Affine::translate((10.0, -5.0));
        assert!(app.resizes_text_frame(id, grow));
        app.transform_selection(grow);
        assert_eq!(size(&app), before, "still the same letters");
        let b = frame_box(&app.doc().shape(id).expect("shape").1.clone()).expect("frame");
        assert!((b.width() - 60.0).abs() < 1e-6 && (b.height() - 30.0).abs() < 1e-6, "{b:?}");
        // One undo step each.
        app.undo();
        app.undo();
        let s = app.doc().shape(id).expect("shape").1.clone();
        assert_eq!(s.transform, Affine::IDENTITY);
        assert!((frame_of(&app, id).1.width - 60.0).abs() < 1e-6);
    }

    /// A side handle dragged with Alt stretches a paragraph text's
    /// letters with its frame (#1553): across, the character width takes
    /// the scale; up and down, the size does, the width giving it back so
    /// the letters keep their width. The lines stay as they were. A table
    /// does the same to its cells' text. While dragging, the frame shows
    /// as a plain scale.
    #[test]
    fn alt_on_a_side_handle_stretches_the_letters_with_the_frame() {
        let mut app = App::headless();
        let id = paragraph(&mut app);
        let spans = |app: &App| match app.doc().shape(id).map(|(_, s)| s.kind.clone()) {
            Ok(ShapeKind::Text { spans, .. }) => spans,
            _ => panic!("text"),
        };
        let size = spans(&app)[0].size_pt;
        let lines = |app: &App| match app.doc().find_shape(id).map(|s| &s.kind) {
            Some(ShapeKind::Text {
                spans,
                frame: Some(f),
                align,
                para,
                ..
            }) => tracedraw_text::fonts()
                .layout(&TextRequest {
                    spans,
                    frame: Some(*f),
                    align: *align,
                    para,
                    on_path: None,
                })
                .lines
                .len(),
            _ => panic!("paragraph text"),
        };
        let lines_before = lines(&app);
        let b = app.selection_bounds().expect("bounds");
        // The drag, Alt held on the right side: shown as a scale.
        let drag = crate::app::Drag::Scale {
            handle: crate::app::Handle::E,
            anchor: Point::new(b.x0, b.center().y),
            start_bounds: b,
            current: Point::new(b.x0 + 2.0 * b.width(), b.center().y),
            grab: tracedraw_core::geometry::Vec2::ZERO,
            mods: crate::app::HandleMods {
                from_center: false,
                steps: false,
                free: true,
                even: false,
            },
            snapped: (false, false),
            flat: (false, false),
            start_geometry: None,
            frame: None,
        };
        assert!(glyph_scale_drag(&drag));
        let t = app.preview_transform_of(&drag).expect("a scale");
        app.drag = drag;
        assert!(!app.resizes_text_frame(id, t));
        app.drag = crate::app::Drag::None;
        assert!(app.resizes_text_frame(id, t));
        // Released: the frame and the letters twice as wide.
        app.glyph_scale = true;
        app.transform_selection(t);
        app.glyph_scale = false;
        let (_, f) = frame_of(&app, id);
        assert!((f.width - 120.0).abs() < 1e-6, "{f:?}");
        let sp = spans(&app);
        assert!(sp.iter().all(|s| (s.width_pct - 200.0).abs() < 1e-9));
        assert!(sp.iter().all(|s| s.size_pt == size));
        assert_eq!(lines(&app), lines_before);
        // Half as tall from the top: the size halves, the width doubles
        // back up so the letters keep their width.
        app.select(vec![id]);
        let b = app.selection_bounds().expect("bounds");
        let t = Affine::translate((0.0, b.y0))
            * Affine::scale_non_uniform(1.0, 0.5)
            * Affine::translate((0.0, -b.y0));
        app.glyph_scale = true;
        app.transform_selection(t);
        app.glyph_scale = false;
        let sp = spans(&app);
        assert!(sp.iter().all(|s| (s.size_pt - size / 2.0).abs() < 1e-9));
        assert!(sp.iter().all(|s| (s.width_pct - 400.0).abs() < 1e-9));
        assert!((frame_of(&app, id).1.height - 15.0).abs() < 1e-6);
        // A table's cells.
        let mut table = tracedraw_core::Table::new(Rect::new(10.0, 10.0, 130.0, 40.0), 2, 2, None);
        table.cells[0].text = vec![TextSpan::new("Cell", "Arial", 10.0)];
        let tid = app.new_shape(ShapeKind::Table(table)).expect("table");
        app.select(vec![tid]);
        let t = Affine::translate((10.0, 0.0))
            * Affine::scale_non_uniform(0.5, 1.0)
            * Affine::translate((-10.0, 0.0));
        app.glyph_scale = true;
        app.transform_selection(t);
        app.glyph_scale = false;
        let Ok(ShapeKind::Table(n)) = app.doc().shape(tid).map(|(_, s)| s.kind.clone()) else {
            panic!("table");
        };
        assert!((n.cells[0].text[0].width_pct - 50.0).abs() < 1e-9);
        assert_eq!(n.cells[0].text[0].size_pt, 10.0);
        // Without Alt the letters stay as they were.
        app.transform_selection(t);
        let Ok(ShapeKind::Table(n)) = app.doc().shape(tid).map(|(_, s)| s.kind.clone()) else {
            panic!("table");
        };
        assert!((n.cells[0].text[0].width_pct - 50.0).abs() < 1e-9);
    }

    /// A frame being resized lays its text out once per frame size (the
    /// canvas asks for it twice a frame), and a text whose layout takes
    /// longer than the budget goes back to flowing on release (#1327).
    #[test]
    fn the_live_reflow_lays_out_once_per_size_and_gives_way_to_a_slow_text() {
        let mut app = App::headless();
        let id = paragraph(&mut app);
        // A budget no layout here reaches, until the test lowers it: on a
        // busy machine the first layouts could pass the real one and
        // count against the text before the slow part begins.
        app.live_reflow.borrow_mut().budget = 1.0;
        let narrow = |k: f64| {
            Affine::translate((20.0, 0.0))
                * Affine::scale_non_uniform(k, 1.0)
                * Affine::translate((-20.0, 0.0))
        };
        let a = app.live_frame(id, narrow(0.5)).expect("flowed");
        let again = app.live_frame(id, narrow(0.5)).expect("flowed");
        assert!(Rc::ptr_eq(&a, &again));
        assert_eq!(app.live_reflow.borrow().layouts_of(id), 1);
        assert!(app.shown_text_frames(Some(narrow(0.5)))[0].chosen);
        assert_eq!(app.live_reflow.borrow().layouts_of(id), 1, "one a size");
        let wide = app.live_frame(id, narrow(2.0)).expect("flowed");
        assert!(wide.lines < a.lines, "{} {}", wide.lines, a.lines);
        assert_eq!(app.live_reflow.borrow().layouts_of(id), 2);
        // A move or a turn is no frame resize.
        assert!(app.live_frame(id, Affine::translate((5.0, 0.0))).is_none());
        // Slower than the budget: the frame follows alone from then on.
        app.live_reflow.borrow_mut().budget = 0.0;
        assert!(
            app.live_frame(id, narrow(0.7)).is_some(),
            "once may be chance"
        );
        assert!(app.live_frame(id, narrow(0.6)).is_some());
        assert!(app.live_frame(id, narrow(0.8)).is_none());
        assert!(app.live_frame(id, narrow(0.5)).is_none());
        // The drawing changed: tried again.
        app.live_reflow.borrow_mut().budget = 1.0;
        app.transform_selection(narrow(0.9));
        assert!(app.live_frame(id, narrow(0.5)).is_some());
    }

    /// #5828: a frame dragged while its text cannot flow live (too long
    /// to lay out at each step) shows the frame following alone, not the
    /// letters squashed or stretched with it, which the release does not
    /// make.
    #[test]
    fn a_frame_dragged_without_live_reflow_shows_the_frame_not_squashed_letters() {
        let mut app = App::headless();
        let id = paragraph(&mut app);
        app.live_reflow.borrow_mut().budget = -1.0;
        let s = app.doc().find_shape(id).cloned().expect("text");
        let b = s.text_frame_corners().expect("frame");
        // The bottom edge dragged up to half the height.
        let top = b[2].y;
        let t = Affine::translate((0.0, top))
            * Affine::scale_non_uniform(1.0, 0.5)
            * Affine::translate((0.0, -top));
        assert!(app.live_frame(id, t).is_none());
        let paths = crate::canvas::transform_outline_paths(&app, &s, t);
        assert_eq!(paths.len(), 1);
        let r = tracedraw_core::geometry::Shape::bounding_box(&paths[0]);
        let want = Rect::from_points(t * b[0], t * b[2]);
        assert!(
            (r.x0 - want.x0).abs() < 1e-6
                && (r.y0 - want.y0).abs() < 1e-6
                && (r.x1 - want.x1).abs() < 1e-6
                && (r.y1 - want.y1).abs() < 1e-6,
            "{r:?} {want:?}"
        );
        assert_eq!(paths[0].elements().len(), 5, "the frame's four sides");
    }

    /// #5828: a short text imported from a file comes in a frame as tall
    /// as its lines, at the top of the page's text area, not one filling
    /// the page.
    #[test]
    fn a_short_imported_text_comes_in_a_frame_as_tall_as_its_lines() {
        tracedraw_text::install();
        let dir = std::env::temp_dir().join(format!("td5828-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("short.txt");
        std::fs::write(&path, "A few words.\nAnd a second line.").expect("file");
        let mut app = App::headless();
        app.import_text_file(&path);
        let id = app.selection[0];
        let s = app.doc().find_shape(id).cloned().expect("text");
        let Some(c) = s.text_frame_corners() else {
            panic!("a paragraph text");
        };
        let page = app.page_rect();
        let height = c[2].y - c[0].y;
        assert!(height > 5.0 && height < 30.0, "{height} mm tall");
        assert!((c[2].y - (page.y1 - 20.0)).abs() < 1e-6, "top at the margin");
        assert!((c[1].x - c[0].x - (page.width() - 40.0)).abs() < 1e-6);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A frame of a linked chain flowed live takes the text of the frames
    /// after it that fits, as the release flows it, and does not show
    /// red for the rest, which flows on.
    #[test]
    fn a_linked_frame_flows_live_with_the_text_after_it() {
        let mut app = App::headless();
        tracedraw_text::install();
        let mk = |app: &mut App, text: &str, y: f64| {
            app.new_shape(ShapeKind::Text {
                spans: vec![tracedraw_core::TextSpan::new(text, "DejaVu Sans", 12.0)],
                origin: Point::new(20.0, y),
                frame: Some(Size::new(40.0, 12.0)),
                align: tracedraw_core::TextAlign::Left,
                para: Default::default(),
                on_path: None,
            })
            .expect("frame")
        };
        let a = mk(
            &mut app,
            "one two three four five six seven eight nine ten eleven twelve",
            100.0,
        );
        let b = mk(&mut app, "", 50.0);
        assert!(app.link_frames(a, b));
        assert_eq!(app.next_frame(a), Some(b), "{}", app.status);
        app.select(vec![a]);
        // Twice as tall from the top: more lines of the chain's text.
        let t = Affine::translate((0.0, 100.0))
            * Affine::scale_non_uniform(1.0, 2.0)
            * Affine::translate((0.0, -100.0));
        let live = app.live_frame(a, t).expect("flowed");
        assert!(!live.overflow);
        app.transform_selection(t);
        let s = app.doc().find_shape(a).expect("a").clone();
        let ShapeKind::Text {
            spans,
            frame,
            align,
            para,
            ..
        } = &s.kind
        else {
            panic!("text");
        };
        let after = tracedraw_text::fonts().layout(&TextRequest {
            spans,
            frame: *frame,
            align: *align,
            para,
            on_path: None,
        });
        assert_eq!(live.lines, shown_lines(&after));
        assert_eq!(live.outline, s.page_path());
    }

    #[test]
    fn a_frame_too_small_for_its_text_overflows() {
        let mut app = App::headless();
        let id = paragraph(&mut app);
        let s = app.doc().shape(id).expect("shape").1.clone();
        assert!(!app.text_overflows(&s));
        // A tenth of the height: the words no longer fit.
        app.transform_selection(Affine::scale_non_uniform(1.0, 0.1));
        let s = app.doc().shape(id).expect("shape").1.clone();
        assert!(app.text_overflows(&s));
        assert!(app.shown_text_frames(None)[0].overflow);
    }

    #[test]
    fn the_frame_being_edited_is_drawn_black_and_a_selected_one_blue() {
        let mut app = App::headless();
        app.settings.autocorrect.enabled = false;
        tracedraw_text::install();
        app.start_text(Point::new(20.0, 20.0), Some(Size::new(60.0, 30.0)));
        app.text_insert("Words");
        let f = app.shown_text_frames(None);
        assert!(f[0].editing && f[0].chosen);
        assert_eq!(crate::canvas::text_frame_color(&f[0]), egui::Color32::BLACK);
        let id = app.selection[0];
        app.finish_text();
        app.select(vec![id]);
        let f = app.shown_text_frames(None);
        assert!(!f[0].editing && f[0].chosen);
        assert_eq!(
            crate::canvas::text_frame_color(&f[0]),
            crate::theme::Tokens::SELECTION
        );
        // The selected characters' shade is a see-through grey.
        let [r, g, b, a] = crate::canvas::TEXT_SELECTION.to_array();
        assert!(r == g && g == b && a > 0 && a < 255);
        // Plain to see on the white page: a mid grey there (#632).
        let on_white = 255.0 * (1.0 - a as f32 / 255.0) + r as f32;
        assert!(on_white < 170.0, "{on_white}");
    }

    #[test]
    fn frames_show_dashed_and_follow_a_scale_being_dragged() {
        let mut app = App::headless();
        let id = paragraph(&mut app);
        assert!(app.settings.show_text_frames);
        assert_eq!(app.shown_text_frames(None).len(), 1);
        let t = Affine::scale_non_uniform(1.5, 1.0);
        let c = app.shown_text_frames(Some(t));
        assert!((c[0].corners[1].x - 120.0).abs() < 1e-6, "{c:?}");
        assert!(c[0].chosen && !c[0].overflow);
        // Off: only the selected text's frame.
        app.settings.show_text_frames = false;
        assert_eq!(app.shown_text_frames(None).len(), 1);
        app.select(Vec::new());
        assert!(app.shown_text_frames(None).is_empty());
        assert!(app.doc().shape(id).is_ok());
    }

    /// #5466: only the frames reaching the window are worked out and
    /// drawn; one wholly outside it is left out, one crossing its edge
    /// stays.
    #[test]
    fn frames_outside_the_window_are_left_out() {
        let mut app = App::headless();
        paragraph(&mut app);
        app.finish_text();
        app.select(Vec::new());
        assert_eq!(app.shown_text_frames(None).len(), 1);
        // The frame is 20..80 x 20..50 mm.
        let away = Rect::new(200.0, 200.0, 300.0, 300.0);
        assert!(app.shown_text_frames_in(None, Some(away)).is_empty());
        let crossing = Rect::new(70.0, 0.0, 150.0, 30.0);
        assert_eq!(app.shown_text_frames_in(None, Some(crossing)).len(), 1);
    }

    /// #4941: past 4,000 frames the overflow answers are all kept, so a
    /// page of many shown frames is not laid out again on every change of
    /// selection; a frame whose text changes is asked again.
    #[test]
    fn thousands_of_shown_frames_keep_their_overflow() {
        tracedraw_text::install();
        let app = App::headless();
        let family = tracedraw_text::fonts().families().first().cloned().expect("a font");
        let shapes: Vec<Shape> = (0..5000u64)
            .map(|k| {
                Shape::new(
                    tracedraw_core::id::ShapeId(1_000_000 + k),
                    ShapeKind::Text {
                        spans: vec![tracedraw_core::TextSpan::new(
                            &format!("{k} words one two three four five six seven eight nine"),
                            &family,
                            if k % 2 == 0 { 2.0 } else { 24.0 },
                        )],
                        origin: Point::new(0.0, 0.0),
                        frame: Some(Size::new(20.0, 10.0)),
                        align: tracedraw_core::TextAlign::Left,
                        para: Default::default(),
                        on_path: None,
                    },
                )
            })
            .collect();
        let first: Vec<bool> = shapes.iter().map(|s| app.text_overflows(s)).collect();
        assert_eq!(app.overflow_cache.borrow().len(), shapes.len());
        assert!(first[0] != first[1], "small fits, huge overflows");
        let again: Vec<bool> = shapes.iter().map(|s| app.text_overflows(s)).collect();
        assert_eq!(first, again);
        let mut grown = shapes[0].clone();
        if let ShapeKind::Text { spans, .. } = &mut grown.kind {
            spans[0].size_pt = 24.0;
        }
        assert!(app.text_overflows(&grown));
    }
}

/// How many texts' overflow [`App::text_overflows`] keeps (#4941).
const OVERFLOW_KEPT: usize = 64_000;
