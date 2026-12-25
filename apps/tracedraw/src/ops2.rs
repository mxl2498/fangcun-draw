//! Operations added with the full menu structure: page numbers, order
//! relative to another object, effects on the stack, bitmap effects and
//! tracing, text conversions, scripts, palettes.

use crate::app::App;
use crate::corners::JoinKind;
use crate::i18n::{tr, trf};
use tracedraw_core::{
    document::{Shape, ShapeKind},
    geometry::{Affine, BezPath, Point, Rect, Shape as _, Size},
    live::Effect,
    text_path::path_for_text_at,
    Color, Command, Fill, LeadingUnit, ShapeId, Stroke, TextSpan,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageNumberWhere {
    Active,
    All,
    Odd,
    Even,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaseMode {
    Sentence,
    Lower,
    Upper,
    Title,
    Toggle,
}

/// State of a symbol definition edited on its own clean sheet: the
/// symbol's index, the page instance it was opened from (when opened
/// from one), the sheet placement applied to the definition's objects,
/// and the view and selection to come back to on Finish or Cancel.
#[derive(Debug, Clone, PartialEq)]
pub struct SymbolEdit {
    pub index: usize,
    pub instance: Option<ShapeId>,
    pub placement: Affine,
    pub return_zoom: f32,
    pub return_origin: egui::Pos2,
    pub return_selection: Vec<ShapeId>,
    /// Edited where the instance stands, the drawing around it shown
    /// (#5088), not on a clean sheet.
    pub in_place: bool,
}

/// An undo step that began (`begins`) or finished editing the contents
/// of the clip frame `frame` (or of `symbol`), with the objects that
/// were on the page besides it (see [`App::clip_edit_contents`]).
#[derive(Debug, Clone, PartialEq)]
pub struct ClipEditMark {
    /// The drawing's engine (step ids are its own).
    pub engine: u64,
    pub step: u64,
    pub frame: ShapeId,
    pub outside: std::collections::HashSet<ShapeId>,
    pub begins: bool,
    pub symbol: Option<SymbolEdit>,
}

/// Repeat Copies docker state.
#[derive(Debug, Clone, PartialEq)]
pub struct StepRepeat {
    pub copies: u32,
    pub dx: f64,
    pub dy: f64,
    /// 0 = offset, 1 = spacing between copies (uses object size).
    pub mode_x: u8,
    pub mode_y: u8,
    /// Copies are made across / up and down (#2572): with one of them
    /// off the copies go along the other axis only.
    pub use_x: bool,
    pub use_y: bool,
    /// Copies across and down at once (#4230): `copies` across and
    /// `copies_down` down, a grid with the selection in its corner.
    /// Needs both axes on.
    pub grid: bool,
    pub copies_down: u32,
    /// The copies go to the left (else right) and up (else down) of the
    /// selection; the distances typed are taken that way (#2572).
    pub left: bool,
    pub up: bool,
    /// Fill page (#1255): the selection tiled over the page instead of
    /// `copies` copies one after another (see [`crate::fill_page`]).
    pub fill: bool,
    /// Fill an area of the page (`area`, mm in page space) rather than
    /// the whole page.
    pub area_custom: bool,
    pub area: Rect,
    /// Room kept clear inside the page or area: left, right, top,
    /// bottom (mm); one value for all four while `margins_same`.
    pub margins: [f64; 4],
    pub margins_same: bool,
    /// The gap between copies across and down (mm); one value for both
    /// while `gap_same`.
    pub gap: (f64, f64),
    pub gap_same: bool,
    /// How far every second row moves right (mm, 0 for none).
    pub row_shift: f64,
    /// 0 as the selection stands, 1 turned a quarter turn, 2 whichever
    /// fits more.
    pub turn: u8,
    /// Trim marks at every cut line outside the copies, `mark_length`
    /// long, starting `mark_offset` from them (mm).
    pub marks: bool,
    pub mark_length: f64,
    pub mark_offset: f64,
}

impl StepRepeat {
    /// Whether the copies go across and down at once (#4230).
    pub fn is_grid(&self) -> bool {
        self.grid && self.use_x && self.use_y
    }

    /// How far each copy lies from the selection, `step` apart: one
    /// after another, or with [`StepRepeat::is_grid`] a grid of
    /// `copies` + 1 across and `copies_down` + 1 down, the selection the
    /// first place of it, row by row.
    pub fn offsets(&self, step: tracedraw_core::geometry::Vec2) -> Vec<tracedraw_core::geometry::Vec2> {
        use tracedraw_core::geometry::Vec2;
        let across = self.copies.clamp(1, 999);
        if !self.is_grid() {
            return (1..=across).map(|k| step * k as f64).collect();
        }
        let down = self.copies_down.clamp(1, 999);
        (0..=down)
            .flat_map(|j| (0..=across).map(move |i| (i, j)))
            .filter(|&(i, j)| i > 0 || j > 0)
            .map(|(i, j)| Vec2::new(step.x * i as f64, step.y * j as f64))
            .collect()
    }
}

impl Default for StepRepeat {
    fn default() -> Self {
        StepRepeat {
            copies: 1,
            dx: 6.35,
            dy: 0.0,
            mode_x: 0,
            mode_y: 0,
            use_x: true,
            use_y: true,
            grid: false,
            copies_down: 1,
            left: false,
            up: false,
            fill: false,
            area_custom: false,
            area: Rect::new(0.0, 0.0, 210.0, 297.0),
            margins: [0.0; 4],
            margins_same: true,
            gap: (0.0, 0.0),
            gap_same: true,
            row_shift: 0.0,
            turn: 0,
            marks: false,
            mark_length: 3.0,
            mark_offset: 0.0,
        }
    }
}

/// Align and Distribute docker: what to align to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AlignTo {
    #[default]
    ActiveObject,
    PageEdge,
    PageCenter,
    Grid,
}

impl AlignTo {
    /// The name kept in the preferences.
    pub fn id(self) -> &'static str {
        match self {
            AlignTo::ActiveObject => "active",
            AlignTo::PageEdge => "page_edge",
            AlignTo::PageCenter => "page_center",
            AlignTo::Grid => "grid",
        }
    }

    /// The target a name stands for (the active object for an unknown
    /// name).
    pub fn from_id(id: &str) -> AlignTo {
        match id {
            "page_edge" => AlignTo::PageEdge,
            "page_center" => AlignTo::PageCenter,
            "grid" => AlignTo::Grid,
            _ => AlignTo::ActiveObject,
        }
    }
}

/// What Copy Properties From copies, ticked in its dialog (all at
/// first).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CopyProperties {
    pub outline_pen: bool,
    pub outline_color: bool,
    pub fill: bool,
    pub text: bool,
    /// The width and the height of the object clicked, each target
    /// stretched about its centre to them (#3825); off at first.
    pub width: bool,
    pub height: bool,
    /// The drop shadow and the effects (contour, extrusion, bevel, lens,
    /// distortion and the others but a blend), each carried to the
    /// target's box (#4492); off at first.
    pub effects: bool,
}

impl Default for CopyProperties {
    fn default() -> Self {
        CopyProperties {
            outline_pen: true,
            outline_color: true,
            fill: true,
            text: true,
            width: false,
            height: false,
            effects: false,
        }
    }
}

impl CopyProperties {
    /// Something is ticked.
    pub fn any(self) -> bool {
        self.outline_pen
            || self.outline_color
            || self.fill
            || self.text
            || self.width
            || self.height
            || self.effects
    }
}

/// The height a paragraph frame `width` wide needs to hold `spans`: from
/// the frame's top to the bottom of its last line, measured in a frame
/// too tall to overflow, lines from the top.
fn text_flow_height(
    spans: &[tracedraw_core::document::TextSpan],
    width: f64,
    align: tracedraw_core::document::TextAlign,
    para: &tracedraw_core::document::ParagraphStyle,
) -> Option<f64> {
    let mut para = para.clone();
    para.vertical_align = tracedraw_core::document::VerticalAlign::Top;
    let req = tracedraw_core::document::text_outline::TextRequest {
        spans,
        frame: Some(Size::new(width, 1.0e5)),
        align,
        para: &para,
        on_path: None,
    };
    let layout = tracedraw_text::fonts().layout(&req);
    let h = -layout.bounds.y0;
    (h.is_finite() && h > 0.0 && !layout.overflow && layout.glyphs > 0).then_some(h + 0.01)
}

impl App {
    /// The bounds of everything drawn on the current page (its layers'
    /// objects, effects included), page mm.
    pub fn drawing_bounds(&self) -> Option<tracedraw_core::geometry::Rect> {
        self.page_drawing_bounds(self.page)
    }

    /// What the current page's objects draw, in page mm: their visual
    /// bounds with the drop shadows, outer shadows, glows and blurs that
    /// reach past them (#2891: the backdrop shown while the view moves
    /// cut a shadow cast past the page off at the page's edge).
    pub fn drawing_reach_bounds(&self) -> Option<tracedraw_core::geometry::Rect> {
        let doc = self.doc();
        let page = doc.page(self.page).ok()?;
        page.layers
            .iter()
            .flat_map(|l| l.shapes.iter())
            .filter(|s| s.visible)
            .map(|s| {
                let mut b = self.visual_bounds(s);
                let r = effects_reach(s);
                if r > 0.0 {
                    b = b.inflate(r, r);
                }
                match shadow_reach(s, Affine::IDENTITY) {
                    Some(sh) => b.union(sh),
                    None => b,
                }
            })
            .reduce(|a, b| a.union(b))
    }

    /// As [`Self::drawing_bounds`], for the page `page`.
    pub fn page_drawing_bounds(
        &self,
        page: tracedraw_core::PageId,
    ) -> Option<tracedraw_core::geometry::Rect> {
        let doc = self.doc();
        let page = doc.page(page).ok()?;
        page.layers
            .iter()
            .flat_map(|l| l.shapes.iter())
            .filter(|s| s.visible)
            .map(|s| self.visual_bounds(s))
            .reduce(|a, b| a.union(b))
    }

    /// Page > Fit Page to Selection: the current page takes the size
    /// of the selection's bounds and the page's objects move so the
    /// selection sits on the page from its bottom-left corner; one undo
    /// step. Nothing happens without a selection.
    pub fn fit_page_to_selection(&mut self) {
        if let Some(b) = self.selection_bounds() {
            self.fit_pages_to(&[(self.page, b)], "Fit Page to Selection");
        }
    }

    /// Page > Fit Page to Drawing: as [`Self::fit_page_to_selection`],
    /// for everything on the page.
    pub fn fit_page_to_drawing(&mut self) {
        self.fit_page_to_drawing_with_margin(0.0);
    }

    /// The page Autofit Page would make while its popup is open (#594):
    /// the drawing's bounds with the margin around them. The popup sets
    /// it each frame; one set more than a frame before `frame` is stale.
    pub fn autofit_preview_rect(&self, frame: u64) -> Option<tracedraw_core::geometry::Rect> {
        let (margin, set) = self.autofit_preview?;
        if frame.saturating_sub(set) > 1 {
            return None;
        }
        let m = if margin.is_finite() {
            margin.max(0.0)
        } else {
            0.0
        };
        self.drawing_bounds().map(|b| b.inflate(m, m))
    }

    /// The property bar's Autofit Page: [`Self::fit_page_to_drawing`]
    /// with `margin` mm left free around the drawing on every side.
    pub fn fit_page_to_drawing_with_margin(&mut self, margin: f64) {
        self.autofit_pages(margin, false);
    }

    /// The property bar's Autofit Page with the page bar's scope: the
    /// current page, or with All Pages on every page, each fitted to its
    /// own drawing with `margin` mm around it (#1393). Pages with nothing
    /// drawn keep their size. One undo step.
    pub fn autofit_pages(&mut self, margin: f64, all: bool) {
        let margin = if margin.is_finite() {
            margin.max(0.0)
        } else {
            0.0
        };
        let pages: Vec<tracedraw_core::PageId> = if all {
            self.doc().pages.iter().map(|p| p.id).collect()
        } else {
            vec![self.page]
        };
        let fits: Vec<_> = pages
            .into_iter()
            .filter_map(|p| {
                self.page_drawing_bounds(p)
                    .map(|b| (p, b.inflate(margin, margin)))
            })
            .collect();
        if fits.is_empty() {
            if all {
                self.status = crate::i18n::tr("status.fit_page_nothing");
            }
            return;
        }
        self.fit_pages_to(&fits, "Fit Page to Drawing");
    }

    /// The commands that give `page` the size `size` about its centre:
    /// the new size, and the page's objects moved by half of what the
    /// page grew or shrank, so what sat in the middle of the page stays
    /// in the middle (#2356). Nothing when the page already has the size.
    pub fn resize_page_cmds(
        &self,
        page: tracedraw_core::PageId,
        size: tracedraw_core::geometry::Size,
    ) -> Vec<Command> {
        use tracedraw_core::geometry::{Affine, Vec2};
        let Ok(p) = self.doc().page(page) else {
            return Vec::new();
        };
        let shift = Vec2::new(
            (size.width - p.size.width) / 2.0,
            (size.height - p.size.height) / 2.0,
        );
        if !shift.x.is_finite() || !shift.y.is_finite() || shift.hypot() < 1e-9 {
            return Vec::new();
        }
        let shapes: Vec<ShapeId> = p
            .layers
            .iter()
            .flat_map(|l| l.shapes.iter().map(|s| s.id))
            .collect();
        let mut cmds = vec![Command::ResizePage { page, size }];
        if !shapes.is_empty() {
            cmds.push(Command::TransformShapes {
                shapes,
                transform: Affine::translate(shift),
            });
        }
        cmds
    }

    /// Resize `pages` to `size`, each about its centre, as one undo step.
    pub fn resize_pages_about_centre(
        &mut self,
        pages: &[tracedraw_core::PageId],
        size: tracedraw_core::geometry::Size,
        label: &'static str,
    ) {
        let cmds: Vec<Command> = pages
            .iter()
            .flat_map(|&page| self.resize_page_cmds(page, size))
            .collect();
        if cmds.is_empty() {
            return;
        }
        let old = self.page_size();
        if let Err(e) = self.engine.run_batch(label, &cmds) {
            self.status = e.to_string();
            return;
        }
        // The page in use with its new size fills the window, centred,
        // as a new drawing of that size opens (#4896). A page only turned
        // (Portrait, Landscape) keeps the zoom (#3434).
        let turned =
            (old.width - size.height).abs() < 1e-6 && (old.height - size.width).abs() < 1e-6;
        if pages.contains(&self.page) && !turned {
            if self.multipage && self.canvas_rect.is_positive() {
                let page = self.page_rect();
                self.view.fit(page, self.canvas_rect);
            } else {
                self.fit_pending = true;
            }
        }
    }

    /// Size each page to its rectangle and move the page's objects so the
    /// rectangle's bottom-left corner is the page's; one undo step for
    /// all of them. A page whose rectangle is empty or not a number keeps
    /// its size; when every one is, nothing happens and the status says
    /// so.
    fn fit_pages_to(
        &mut self,
        fits: &[(tracedraw_core::PageId, tracedraw_core::geometry::Rect)],
        label: &'static str,
    ) {
        use tracedraw_core::geometry::{Affine, Size, Vec2};
        let mut cmds = Vec::new();
        for &(page, b) in fits {
            if !(b.width().is_finite() && b.height().is_finite())
                || b.width() < 0.1
                || b.height() < 0.1
            {
                continue;
            }
            let shapes: Vec<ShapeId> = self
                .doc()
                .page(page)
                .map(|p| {
                    p.layers
                        .iter()
                        .flat_map(|l| l.shapes.iter().map(|s| s.id))
                        .collect()
                })
                .unwrap_or_default();
            cmds.push(Command::ResizePage {
                page,
                size: Size::new(b.width(), b.height()),
            });
            let shift = Vec2::new(-b.x0, -b.y0);
            if shift.hypot() > 1e-9 && !shapes.is_empty() {
                cmds.push(Command::TransformShapes {
                    shapes,
                    transform: Affine::translate(shift),
                });
            }
            // The guidelines move with the objects, so each stays where
            // it was on the drawing (#6852): they stayed in their place on
            // the page, and with the drawing past the left or bottom edge
            // they no longer met what they were placed on. Margin and
            // bleed guidelines keep following the page edges.
            if shift.hypot() > 1e-9 {
                let size = Size::new(b.width(), b.height());
                let moved = |guides: &[tracedraw_core::document::Guide]| -> Vec<tracedraw_core::document::Guide> {
                    guides
                        .iter()
                        .map(|g| {
                            let mut g = g.clone();
                            if g.anchor.is_some() {
                                g.refit(size);
                            } else {
                                g.line = shifted_guide(g.line, shift);
                            }
                            g
                        })
                        .collect()
                };
                if let Ok(p) = self.doc().page(page) {
                    if !p.guides.is_empty() {
                        cmds.push(Command::SetGuides {
                            page,
                            guides: moved(&p.guides),
                        });
                    }
                }
                // Those every page shows, when this is the only page.
                if self.doc().pages.len() == 1 && !self.doc().master_guides.is_empty() {
                    cmds.push(Command::SetMasterGuides {
                        guides: moved(&self.doc().master_guides),
                    });
                }
            }
        }
        if cmds.is_empty() {
            self.status = crate::i18n::tr("status.fit_page_nothing");
            return;
        }
        if let Err(e) = self.engine.run_batch(label, &cmds) {
            self.status = e.to_string();
        }
    }

    // ----- layout ----------------------------------------------------------------

    /// Page > Insert Page Number: an artistic text "1", "2"... on the
    /// chosen pages (bottom centre), named "page-number". With a master
    /// layer active it is one field on that layer that shows the number
    /// of each page it is drawn on (#807); for all, odd or even pages a
    /// master layer showing on those pages is made to hold it (#1709).
    pub fn insert_page_number(&mut self, where_: PageNumberWhere) {
        let pages: Vec<(usize, tracedraw_core::PageId)> = self
            .doc()
            .pages
            .iter()
            .enumerate()
            .map(|(i, p)| (i, p.id))
            .collect();
        let count = pages.len();
        let active = self.page;
        let master = self
            .active_layer()
            .and_then(|l| self.doc().master.iter().find(|m| m.id == l))
            .map(|m| m.id);
        // All, odd or even pages with no master layer active: a master
        // layer of its own showing on those pages, in front, holding one
        // field that shows each page's number, as one undo step (#1709).
        if master.is_none() && where_ != PageNumberWhere::Active {
            let scope = match where_ {
                PageNumberWhere::Odd => tracedraw_core::MasterScope::Odd,
                PageNumberWhere::Even => tracedraw_core::MasterScope::Even,
                _ => tracedraw_core::MasterScope::All,
            };
            let first = self.page_numbers.first_page.max(1) - 1;
            let i = (first..pages.len())
                .chain(0..first)
                .find(|i| scope.applies(*i))
                .unwrap_or(0);
            let Some(size) = pages
                .get(i)
                .and_then(|(_, p)| self.doc().page(*p).ok())
                .map(|p| p.size)
            else {
                return;
            };
            let name = tr("docker.page_numbers_layer");
            if let Err(e) = self.engine.run_batch(
                "Insert Page Number",
                &[Command::AddMasterLayer { name, scope }],
            ) {
                self.status = e.to_string();
                return;
            }
            let Some(layer) = self.doc().master.last().map(|l| l.id) else {
                return;
            };
            let mut s = self.page_number_text(i, size);
            s.page_number = Some(self.page_numbers.field());
            for cmd in [
                Command::SetLayerInFront {
                    layer,
                    in_front: true,
                },
                Command::AddShape { layer, shape: s },
            ] {
                if let Err(e) = self.engine.amend(&cmd) {
                    self.status = e.to_string();
                    return;
                }
            }
            self.objects_master_closed = false;
            return;
        }
        let mut cmds = Vec::new();
        if let Some(layer) = master {
            let Ok(master_layer) = self.doc().layer(layer) else {
                return;
            };
            // The field lines up as on the page in view, or on the first
            // page the layer shows on when that is not one of them.
            let i = pages
                .iter()
                .position(|(_, p)| *p == active)
                .filter(|i| self.doc().layer_shows_on(master_layer, *i) && self.page_numbers.field().numbers_in(*i, count))
                .or_else(|| {
                    let first = self.page_numbers.first_page.max(1) - 1;
                    (first..pages.len())
                        .chain(0..first)
                        .find(|i| self.doc().layer_shows_on(master_layer, *i))
                })
                .unwrap_or(0);
            let size = pages
                .get(i)
                .and_then(|(_, p)| self.doc().page(*p).ok())
                .map(|p| p.size);
            if let Some(size) = size {
                let mut s = self.page_number_text(i, size);
                s.page_number = Some(self.page_numbers.field());
                cmds.push(Command::AddShape { layer, shape: s });
            }
        }
        for (i, pid) in pages.into_iter().filter(|_| master.is_none()) {
            let wanted = match where_ {
                PageNumberWhere::Active => pid == active,
                PageNumberWhere::All => true,
                PageNumberWhere::Odd => i % 2 == 0,
                PageNumberWhere::Even => i % 2 == 1,
            };
            // Covers and other pages before the first numbered page get
            // no number (#2127).
            if !wanted || !self.page_numbers.field().numbers_in(i, count) {
                continue;
            }
            let Ok(page) = self.doc().page(pid) else {
                continue;
            };
            let Some(layer) = page.layers.last().map(|l| l.id) else {
                continue;
            };
            let size = page.size;
            let s = self.page_number_text(i, size);
            cmds.push(Command::AddShape { layer, shape: s });
        }
        if !cmds.is_empty() {
            if let Err(e) = self.engine.run_batch("Insert Page Number", &cmds) {
                self.status = e.to_string();
            }
        }
    }

    /// The page number text for the page at `i` of `size`, placed as the
    /// page number settings say.
    fn page_number_text(&mut self, i: usize, size: tracedraw_core::geometry::Size) -> Shape {
        let id = self.engine.new_shape_id();
        let count = self.doc().pages.len();
        let pn = &self.page_numbers;
        let text = pn.field().label_in(i, count);
        let em = pn.size_pt * 25.4 / 72.0;
        let margin = 10.0;
        // Outer corner: left on even (left-hand) pages, right on odd pages.
        let left_page = i % 2 == 1;
        let (origin, align) = match pn.position {
            1 | 3 => {
                let y = if pn.position == 1 {
                    margin
                } else {
                    size.height - margin - em
                };
                if left_page {
                    (Point::new(margin, y), tracedraw_core::TextAlign::Left)
                } else {
                    (
                        Point::new(size.width - margin, y),
                        tracedraw_core::TextAlign::Right,
                    )
                }
            }
            2 => (
                Point::new(size.width / 2.0, size.height - margin - em),
                tracedraw_core::TextAlign::Center,
            ),
            _ => (
                Point::new(size.width / 2.0, margin),
                tracedraw_core::TextAlign::Center,
            ),
        };
        let mut s = Shape::new(
            id,
            ShapeKind::Text {
                spans: vec![TextSpan::new(text, self.text_font.clone(), pn.size_pt)],
                origin,
                frame: None,
                align,
                para: Default::default(),
                on_path: None,
            },
        );
        s.name = Some("page-number".into());
        s.fill = Fill::Solid(Color::BLACK);
        s.stroke = None;
        s
    }

    // ----- order -------------------------------------------------------------------

    pub fn reverse_order(&mut self) {
        if self.selection.len() < 2 {
            return;
        }
        let shapes = self.selection.clone();
        self.run(Command::ReverseOrder { shapes });
    }

    /// Finish Object > Order > In Front Of / Behind after the click.
    pub fn order_relative_to(&mut self, reference: ShapeId, in_front: bool) {
        let shapes: Vec<ShapeId> = self
            .selection
            .iter()
            .copied()
            .filter(|s| *s != reference)
            .collect();
        if shapes.is_empty() {
            return;
        }
        self.run(Command::OrderRelative {
            shapes,
            reference,
            in_front,
        });
    }

    pub fn ungroup_all(&mut self) {
        // Repeat ungroup until no selected object is a group (or a clip
        // frame whose frame is one, #1605).
        for _ in 0..64 {
            let groups: Vec<ShapeId> = self
                .selected_shapes()
                .iter()
                .filter(|s| matches!(s.kind, ShapeKind::Group { .. }) || s.is_clip_frame_of_group())
                .map(|s| s.id)
                .collect();
            if groups.is_empty() {
                break;
            }
            let before = self.top_level_ids();
            let mut new_sel: Vec<ShapeId> = self
                .selection
                .iter()
                .copied()
                .filter(|s| !groups.contains(s))
                .collect();
            for g in &groups {
                // A clip frame stays, as the first of its pieces.
                if self
                    .doc()
                    .find_shape(*g)
                    .is_some_and(Shape::is_clip_frame_of_group)
                {
                    new_sel.push(*g);
                }
            }
            for g in groups {
                let children: Vec<ShapeId> = self
                    .doc()
                    .find_shape(g)
                    .and_then(|s| match &s.kind {
                        ShapeKind::Group { children } => {
                            Some(children.iter().map(|c| c.id).collect())
                        }
                        _ => None,
                    })
                    .unwrap_or_default();
                self.run(Command::Ungroup { group: g });
                new_sel.extend(children);
            }
            // The pieces a clip frame came apart into; a group's objects
            // are new on the layer too and already taken, each id once.
            for id in self.added_top_level_ids(&before) {
                if !new_sel.contains(&id) {
                    new_sel.push(id);
                }
            }
            self.selection = new_sel;
        }
    }

    // ----- effects on the stack ------------------------------------------------------

    /// Effects > Merge Shapes: the selected objects grouped (or the one
    /// selected group) and given a live Offset Path that joins them into
    /// one outline with rounded necks where they come near each other
    /// (metaballs), in the paint of the bottom object. Moving an object
    /// of the group later changes the merge; the smoothing is set in the
    /// Effects panel, which opens.
    pub fn merge_shapes(&mut self) {
        let sel = self.selected_shapes();
        // A merged group with other objects: they join its merge, rather
        // than a new merge holding the old one (#4348).
        if sel.len() >= 2 {
            if let Some(group) = sel.iter().find(|s| is_merge_group(s)).map(|s| s.id) {
                let shapes: Vec<ShapeId> = sel
                    .iter()
                    .map(|s| s.id)
                    .filter(|id| *id != group)
                    .collect();
                self.run(Command::PlaceInGroup { shapes, group });
                self.select(vec![group]);
                self.open_docker(crate::app::DockerTab::Effects);
                return;
            }
        }
        let one_group = sel.len() == 1 && matches!(sel[0].kind, ShapeKind::Group { .. });
        // Grouping and the effect are one step: Undo left the objects
        // grouped, and took a second Undo to have them as they were.
        let mark = self.engine.begin_group();
        if sel.len() >= 2 {
            self.group_selection();
        } else if !one_group {
            self.engine.end_group(mark, "Merge Shapes");
            return;
        }
        // Smoothing from the size of the parts: a quarter of the smallest.
        let smallest = self
            .selected_shapes()
            .first()
            .and_then(|g| match &g.kind {
                ShapeKind::Group { children } => children
                    .iter()
                    .map(|c| {
                        let b = c.bounds();
                        b.width().min(b.height())
                    })
                    .filter(|v| v.is_finite() && *v > 0.0)
                    .min_by(f64::total_cmp),
                _ => None,
            })
            .unwrap_or(20.0);
        let smooth = (smallest * 0.25).clamp(0.5, 100.0);
        self.push_effect(
            Effect::OffsetPath {
                distance: 0.0,
                smooth,
                join: tracedraw_core::shaping::Join::Round,
                merge: true,
            },
            true,
        );
        self.engine.end_group(mark, "Merge Shapes");
        self.open_docker(crate::app::DockerTab::Effects);
    }

    /// The innermost merged group (Merge Shapes) holding `id`, if any.
    pub fn merge_group_of(&self, id: ShapeId) -> Option<ShapeId> {
        let doc = self.doc();
        doc.ancestors(id)
            .into_iter()
            .rev()
            .find(|g| doc.find_shape(*g).is_some_and(is_merge_group))
    }

    /// Add or replace a live effect on the selected objects.
    pub fn push_effect(&mut self, effect: Effect, replace_same_kind: bool) {
        let shapes = self.selected_shapes();
        let ids: Vec<ShapeId> = shapes.iter().map(|s| s.id).collect();
        let mut cmds = Vec::new();
        for s in shapes {
            let mut effects = s.effects.clone();
            let same = |e: &Effect| std::mem::discriminant(e) == std::mem::discriminant(&effect);
            match effects.iter().position(same).filter(|_| replace_same_kind) {
                // Replaced where it was, so the effects keep their order.
                Some(i) => {
                    effects[i] = effect.clone();
                    let mut first = true;
                    effects.retain(|e| {
                        if !same(e) {
                            return true;
                        }
                        std::mem::replace(&mut first, false)
                    });
                }
                None => effects.push(effect.clone()),
            }
            cmds.push(Command::SetEffects {
                shape: s.id,
                effects,
            });
        }
        if cmds.is_empty() {
            return;
        }
        // A slider dragged or a field typed in a panel or on the bar: the
        // changes of one effect on the same objects, with nothing else in
        // between, are one undo step.
        let key = (
            self.engine.revision(),
            ids,
            format!("{:?}", std::mem::discriminant(&effect)),
        );
        if replace_same_kind
            && self.engine.undo_label() == Some("Effect")
            && self.effect_edit_step.as_ref() == Some(&key)
        {
            let _ = self.engine.undo();
        }
        if let Err(e) = self.engine.run_batch("Effect", &cmds) {
            self.status = e.to_string();
            return;
        }
        self.effect_edit_step = Some((self.engine.revision(), key.1, key.2));
    }

    /// The first selected object's inner shadow: its offset and its
    /// style (#2473).
    pub fn selected_inner_shadow_at(
        &self,
    ) -> Option<(tracedraw_core::geometry::Vec2, crate::app::InnerShadowStyle)> {
        self.selected_shapes().first().and_then(|s| {
            s.effects.iter().find_map(|e| match e {
                Effect::InnerShadow {
                    offset,
                    color,
                    opacity,
                    blur,
                    merge,
                    spread,
                } => Some((
                    *offset,
                    crate::app::InnerShadowStyle {
                        color: *color,
                        opacity: *opacity,
                        blur: *blur,
                        merge: *merge,
                        spread: *spread,
                    },
                )),
                _ => None,
            })
        })
    }

    /// The style of the first selected object's inner shadow.
    pub fn selected_inner_shadow(&self) -> Option<crate::app::InnerShadowStyle> {
        self.selected_inner_shadow_at().map(|(_, s)| s)
    }

    pub fn remove_effects_of_kind(&mut self, like: &Effect) {
        let shapes = self.selected_shapes();
        let mut cmds = Vec::new();
        for s in shapes {
            let effects: Vec<Effect> = s
                .effects
                .iter()
                .filter(|e| std::mem::discriminant(*e) != std::mem::discriminant(like))
                .cloned()
                .collect();
            if effects.len() != s.effects.len() {
                cmds.push(Command::SetEffects {
                    shape: s.id,
                    effects,
                });
            }
        }
        if !cmds.is_empty() {
            if let Err(e) = self.engine.run_batch("Clear Effect", &cmds) {
                self.status = e.to_string();
            }
        }
    }

    /// Object > Clear Effect: remove every live effect, shadow and opacity.
    pub fn clear_effects(&mut self) {
        let shapes = self.selected_shapes();
        let mut cmds = Vec::new();
        for s in shapes {
            if !s.effects.is_empty() {
                cmds.push(Command::SetEffects {
                    shape: s.id,
                    effects: Vec::new(),
                });
            }
            if s.shadow.is_some() {
                cmds.push(Command::SetShadow {
                    shapes: vec![s.id],
                    shadow: None,
                });
            }
            if s.opacity < 1.0 {
                cmds.push(Command::SetOpacity {
                    shapes: vec![s.id],
                    opacity: 1.0,
                });
            }
        }
        if !cmds.is_empty() {
            if let Err(e) = self.engine.run_batch("Clear Effect", &cmds) {
                self.status = e.to_string();
            }
        }
    }

    /// The scale factors the property bar shows, in percent: for one
    /// selected object, how far its transformation has stretched it each
    /// way from the size it was drawn or imported at; 100% for several
    /// objects or none. The fields stayed at 100% after any scaling
    /// (#2693).
    ///
    /// Measured from the size made 100% with
    /// [`set_scale_as_100`](Self::set_scale_as_100) when it was (#2761).
    pub fn scale_shown(&self) -> (f64, f64) {
        self.scale_shown_with(None)
    }

    /// [`Self::scale_shown`] with `live` (the move, scale or turn being
    /// dragged) applied, so the bar reads the size before the release
    /// (#4468).
    pub fn scale_shown_with(&self, live: Option<Affine>) -> (f64, f64) {
        // Asked each frame: more than one object shows 100% without a
        // copy of each.
        if self.selection.len() != 1 {
            return (100.0, 100.0);
        }
        let shapes = self.selected_shapes();
        let [s] = shapes.as_slice() else {
            return (100.0, 100.0);
        };
        let moved;
        let s = match live {
            Some(t) => {
                let mut c = s.clone();
                c.transform = t * c.transform;
                moved = c;
                &moved
            }
            None => s,
        };
        let Some((sx, sy)) = transform_scale(s) else {
            return (100.0, 100.0);
        };
        let (bx, by) = scale_base(s).unwrap_or((1.0, 1.0));
        (sx / bx * 100.0, sy / by * 100.0)
    }

    /// The property bar's 100% button: the selected objects' sizes as
    /// they are now become 100% in the scale fields, so a later scaling
    /// reads from them, not from the size each was drawn at (#2761). One
    /// Undo step. Kept in each object's data (`scale.base`).
    pub fn set_scale_as_100(&mut self) {
        let changes: Vec<(ShapeId, Vec<(String, String)>)> = self
            .selected_shapes()
            .iter()
            .filter_map(|s| {
                let (sx, sy) = transform_scale(s)?;
                let mut data = s.data.clone();
                data.retain(|(k, _)| k != SCALE_BASE_KEY);
                if (sx - 1.0).abs() > 1e-9 || (sy - 1.0).abs() > 1e-9 {
                    data.push((SCALE_BASE_KEY.into(), format!("{sx} {sy}")));
                }
                (data != s.data).then_some((s.id, data))
            })
            .collect();
        if changes.is_empty() {
            return;
        }
        let mark = self.engine.begin_group();
        for (shape, data) in changes {
            self.run(Command::SetObjectData { shape, data });
        }
        self.engine.end_group(mark, "Scale 100%");
    }

    /// Effects > Flatten Effects: bake the stack into ordinary objects.
    pub fn flatten_effects(&mut self) {
        self.flatten_effects_with(false);
    }

    /// Break Contour, Blend or Extrude Group Apart (Ctrl+K, the docker's
    /// Break apart): as Flatten Effects, the steps then grouped beside the
    /// object.
    pub fn break_effect_groups(&mut self) {
        self.flatten_effects_with(true);
    }

    fn flatten_effects_with(&mut self, group_steps: bool) {
        let shapes = self.selected_shapes();
        let selected: std::collections::HashSet<tracedraw_core::ShapeId> =
            shapes.iter().map(|s| s.id).collect();
        let mut cmds = Vec::new();
        let mut new_sel = Vec::new();
        let mut grouped = Vec::new();
        for mut s in shapes {
            // The drop shadow becomes a bitmap of its own just behind the
            // object, as Break Drop Shadow Apart makes it: an object with
            // a shadow and nothing else flattened to nothing (#2674).
            if !group_steps && s.shadow.is_some_and(|sh| sh.opacity > 0.0) {
                if let Ok((layer, _)) = self.doc().shape(s.id) {
                    let layer = layer.id;
                    if let Some(bitmap) = self.shadow_bitmap(&s) {
                        let new_id = bitmap.id;
                        cmds.extend([
                            Command::AddShape {
                                layer,
                                shape: bitmap,
                            },
                            Command::OrderRelative {
                                shapes: vec![new_id],
                                reference: s.id,
                                in_front: false,
                            },
                            Command::SetShadow {
                                shapes: vec![s.id],
                                shadow: None,
                            },
                        ]);
                        new_sel.push(new_id);
                        s.shadow = None;
                    }
                }
            }
            // The objects of a group are flattened inside it, the group
            // staying a group: their effects and shadows did nothing when
            // the group was flattened (#2674).
            if let (false, ShapeKind::Group { children }) = (group_steps, &s.kind) {
                let mut changed = false;
                let mut flat = Vec::new();
                for c in children {
                    let parts = self.flattened_member(c);
                    changed |= parts.len() != 1 || parts[0] != *c;
                    flat.extend(parts);
                }
                if changed {
                    let kind = ShapeKind::Group { children: flat };
                    cmds.push(Command::SetShapeKind {
                        shape: s.id,
                        kind: kind.clone(),
                    });
                    s.kind = kind;
                }
            }
            // A vector object with bitmap effects becomes the bitmap of its
            // picture, in its place.
            if let Some(pic) = s.picture() {
                let id = vec![s.id];
                cmds.extend([
                    Command::SetShapeKind {
                        shape: s.id,
                        kind: pic.kind,
                    },
                    Command::SetFill {
                        shapes: id.clone(),
                        fill: tracedraw_core::Fill::None,
                    },
                    Command::SetStroke {
                        shapes: id.clone(),
                        stroke: None,
                    },
                    Command::SetExtraPaint {
                        shapes: id.clone(),
                        fills: Vec::new(),
                        strokes: Vec::new(),
                        looks: None,
                    },
                    Command::SetShadow {
                        shapes: id.clone(),
                        shadow: None,
                    },
                    Command::SetEffectStack {
                        shape: s.id,
                        effects: Vec::new(),
                        parked: Vec::new(),
                    },
                    Command::SetOpacity {
                        shapes: id,
                        opacity: 1.0,
                    },
                    Command::SetRasterFx {
                        shape: s.id,
                        fx: None,
                    },
                ]);
                new_sel.push(s.id);
                continue;
            }
            // A bitmap's effects become its pixels.
            if let ShapeKind::Bitmap {
                rect,
                width_px,
                height_px,
                png,
                fx: Some(_),
            } = &s.kind
            {
                cmds.push(Command::SetShapeKind {
                    shape: s.id,
                    kind: ShapeKind::Bitmap {
                        rect: *rect,
                        width_px: *width_px,
                        height_px: *height_px,
                        png: png.clone(),
                        fx: None,
                    },
                });
            }
            if s.effects.is_empty() {
                new_sel.push(s.id);
                continue;
            }
            let Ok((layer, _)) = self.doc().shape(s.id) else {
                continue;
            };
            let layer = layer.id;
            // The nearest object above it that stays where it is: the
            // pieces go back right behind it, in the object's place in the
            // stack, instead of on top of the layer (#4948).
            let above = self.doc().locate(s.id).ok().and_then(|(l, i)| {
                let shapes = &self.doc().layer(l).ok()?.shapes;
                shapes[i + 1..]
                    .iter()
                    .map(|o| o.id)
                    .find(|id| !selected.contains(id))
            });
            let mut parts =
                tracedraw_core::live::break_apart(&s, || self.engine.new_shape_id());
            // Options > Edit: a rectangle's or ellipse's contour steps
            // come out as rectangles or ellipses (#6331).
            if self.settings.contour_keep_shapes {
                keep_contour_shapes(&s, &mut parts);
            }
            cmds.push(Command::DeleteShapes { shapes: vec![s.id] });
            let mut steps = Vec::new();
            let mut added = Vec::new();
            for p in parts {
                if p.id == s.id {
                    new_sel.push(p.id);
                } else {
                    steps.push(p.id);
                }
                added.push(p.id);
                cmds.push(Command::AddShape { layer, shape: p });
            }
            if let Some(reference) = above {
                cmds.push(Command::OrderRelative {
                    shapes: added,
                    reference,
                    in_front: false,
                });
            }
            // The steps (contour rings, blend steps, extrusion faces) come
            // out as one group beside the object, so they move together
            // (#424).
            match steps.len() {
                0 => {}
                n if n == 1 || !group_steps => new_sel.extend(steps),
                _ => {
                    cmds.push(Command::Group {
                        shapes: steps.clone(),
                    });
                    grouped.push(steps[0]);
                }
            }
        }
        if !cmds.is_empty() {
            if let Err(e) = self.engine.run_batch("Flatten Effects", &cmds) {
                self.status = e.to_string();
            }
            // Each group of steps, found by a step it holds.
            for step in grouped {
                let group = self
                    .page_layers()
                    .into_iter()
                    .flat_map(|l| l.shapes.iter())
                    .find(|g| match &g.kind {
                        ShapeKind::Group { children } => children.iter().any(|c| c.id == step),
                        _ => false,
                    })
                    .map(|g| g.id);
                new_sel.extend(group);
            }
            self.selection = new_sel;
        }
    }

    /// An object inside a group as Flatten Effects leaves it, with the
    /// objects that come out of it, bottom first: its shadow as a bitmap
    /// behind it, a group's objects flattened in turn, bitmap effects as
    /// its picture and live effects as plain objects. The object itself
    /// alone when it has none of these.
    fn flattened_member(&mut self, c: &Shape) -> Vec<Shape> {
        let mut out = Vec::new();
        let mut c = c.clone();
        if c.shadow.is_some_and(|sh| sh.opacity > 0.0) {
            if let Some(bitmap) = self.shadow_bitmap(&c) {
                out.push(bitmap);
                c.shadow = None;
            }
        }
        if let ShapeKind::Group { children } = &c.kind {
            let mut flat = Vec::new();
            for k in children.clone() {
                flat.extend(self.flattened_member(&k));
            }
            c.kind = ShapeKind::Group { children: flat };
        }
        if let Some(pic) = c.picture() {
            out.push(pic);
            return out;
        }
        if let ShapeKind::Bitmap { fx, .. } = &mut c.kind {
            *fx = None;
        }
        if c.effects.is_empty() {
            out.push(c);
        } else {
            out.extend(tracedraw_core::live::break_apart(&c, || {
                self.engine.new_shape_id()
            }));
        }
        out
    }

    /// Object > Symmetry > Create New Symmetry (Alt+S): one vertical mirror
    /// line at the right edge of the selection. Several selected objects
    /// become one symmetry group (grouped first), so they are mirrored
    /// together and each can still be picked inside it with Ctrl+click.
    /// One undo step.
    pub fn create_symmetry(&mut self) {
        let mut shapes = self.selected_shapes();
        if shapes.is_empty() {
            // Nothing selected: an empty symmetry, its mirror line down
            // the middle of the page, straight into editing it; what is
            // drawn then joins it (#2995).
            self.create_empty_symmetry();
            return;
        }
        let Some(b) = self.selection_bounds() else {
            return;
        };
        let center = Point::new(b.x1, b.center().y);
        let mut first = true;
        if shapes.len() > 1 {
            let ids: Vec<ShapeId> = shapes.iter().map(|s| s.id).collect();
            if let Err(e) = self
                .engine
                .run_with_label(&Command::Group { shapes: ids }, "Symmetry")
            {
                self.status = e.to_string();
                return;
            }
            first = false;
            let Some(g) = self.newest_group() else {
                return;
            };
            self.selection = vec![g];
            shapes = self.selected_shapes();
        }
        for s in shapes {
            let mut effects = s.effects.clone();
            effects.retain(|e| !matches!(e, Effect::Symmetry { .. }));
            effects.push(Effect::Symmetry {
                center,
                angle: 90.0,
                lines: 1,
                rotate: false,
            });
            let cmd = Command::SetEffects {
                shape: s.id,
                effects,
            };
            let r = if first {
                first = false;
                self.engine.run_with_label(&cmd, "Symmetry")
            } else {
                self.engine.amend(&cmd)
            };
            if let Err(e) = r {
                self.status = e.to_string();
            }
        }
        // Straight into editing it, as Edit Symmetry does.
        self.edit_symmetry();
    }

    /// Object > Symmetry > Create New Symmetry with nothing selected
    /// (#2995): an empty symmetry group on the active layer, mirroring
    /// about a vertical line through the page's centre, in editing. A
    /// symmetry finished with nothing drawn in it goes away.
    fn create_empty_symmetry(&mut self) {
        let Some(layer) = self.active_layer() else {
            return;
        };
        let center = self.page_rect().center();
        let id = self.engine.new_shape_id();
        let mut g = Shape::new(
            id,
            ShapeKind::Group {
                children: Vec::new(),
            },
        );
        g.fill = Fill::None;
        g.stroke = None;
        g.name = Some("Symmetry".into());
        g.effects.push(Effect::Symmetry {
            center,
            angle: 90.0,
            lines: 1,
            rotate: false,
        });
        if let Err(e) = self
            .engine
            .run_with_label(&Command::AddShape { layer, shape: g }, "Symmetry")
        {
            self.status = e.to_string();
            return;
        }
        self.selection = vec![id];
        self.edit_symmetry();
    }

    /// The group added last on the page's layers (the one a Group
    /// command just made).
    fn newest_group(&self) -> Option<ShapeId> {
        self.page_layers()
            .into_iter()
            .flat_map(|l| &l.shapes)
            .filter(|s| matches!(s.kind, ShapeKind::Group { .. }))
            .max_by_key(|s| s.id)
            .map(|g| g.id)
    }

    /// Objects made while a symmetry is edited (drawn, pasted,
    /// duplicated) join it: the symmetry group takes them in (an object
    /// that was alone with the symmetry becomes a group of it and them,
    /// the symmetry moving to the group). Folded into the step that made
    /// the objects, so one Undo takes both back. The new objects stay
    /// selected, inside the group.
    pub fn join_symmetry(&mut self, ids: &[ShapeId]) {
        let Some(g) = self.symmetry_editing() else {
            return;
        };
        let ids: Vec<ShapeId> = ids
            .iter()
            .copied()
            .filter(|id| self.doc().top_level_of(*id).is_some_and(|t| t != g))
            .collect();
        if ids.is_empty() {
            return;
        }
        let Some(group) = self.doc().find_shape(g).cloned() else {
            return;
        };
        let symmetry: Vec<Effect> = group
            .effects
            .iter()
            .filter(|e| matches!(e, Effect::Symmetry { .. }))
            .cloned()
            .collect();
        let mut members: Vec<ShapeId> = Vec::new();
        let mut cmds: Vec<Command> = Vec::new();
        match &group.kind {
            ShapeKind::Group { children } => {
                // The members come out of the group and into a new one
                // with the newcomers; the group itself goes.
                members.extend(children.iter().map(|c| c.id));
                cmds.push(Command::Ungroup { group: g });
            }
            _ => {
                // The lone object keeps its other effects; the symmetry
                // moves to the group of it and the newcomers.
                members.push(g);
                let rest: Vec<Effect> = group
                    .effects
                    .iter()
                    .filter(|e| !matches!(e, Effect::Symmetry { .. }))
                    .cloned()
                    .collect();
                cmds.push(Command::SetEffects {
                    shape: g,
                    effects: rest,
                });
            }
        }
        // A copy of the lone object came with a symmetry of its own: it
        // goes, the group's mirrors the copy (two would mirror it twice).
        for id in &ids {
            if let Some(n) = self.doc().find_shape(*id) {
                if n.effects
                    .iter()
                    .any(|e| matches!(e, Effect::Symmetry { .. }))
                {
                    cmds.push(Command::SetEffects {
                        shape: *id,
                        effects: n
                            .effects
                            .iter()
                            .filter(|e| !matches!(e, Effect::Symmetry { .. }))
                            .cloned()
                            .collect(),
                    });
                }
            }
        }
        members.extend(ids.iter().copied());
        cmds.push(Command::Group { shapes: members });
        for cmd in &cmds {
            if let Err(e) = self.engine.amend(cmd) {
                self.status = e.to_string();
                return;
            }
        }
        let Some(new) = self.newest_group() else {
            return;
        };
        if let Err(e) = self.engine.amend(&Command::SetEffects {
            shape: new,
            effects: symmetry,
        }) {
            self.status = e.to_string();
        }
        self.symmetry_edit = Some(new);
        self.selection = ids;
    }

    /// Object > Symmetry > Edit Symmetry (Alt+E): the symmetry editing
    /// mode for the first selected object with a symmetry. The original is
    /// outlined in red, its mirror lines show across the window and the
    /// symmetry bar (Finish, mirror lines, centre, angle) floats at the
    /// top left of the drawing window.
    pub fn edit_symmetry(&mut self) {
        if let Some((id, ..)) = self.selected_symmetry() {
            self.symmetry_edit = Some(id);
            // Measured from now on without the copies (as picked).
            self.visual_cache.borrow_mut().1.clear();
            self.select(vec![id]);
            self.status = tr("status.editing_symmetry");
        }
    }

    /// Object > Symmetry > Finish Editing Symmetry (Alt+Shift+E), and the
    /// symmetry bar's Finish. The symmetry is then selected as one object:
    /// the object picked inside it while editing stayed selected, so the
    /// next drag moved that object alone, as if inside a group.
    pub fn finish_symmetry_edit(&mut self) {
        self.symmetry_turning = false;
        self.symmetry_step = None;
        *self.symmetry_doc.borrow_mut() = None;
        if let Some(id) = self.symmetry_edit.take() {
            self.status.clear();
            // An empty symmetry (#2995) finished with nothing drawn in it
            // goes, in the step that made it when nothing came between.
            let empty = self
                .doc()
                .find_shape(id)
                .is_some_and(|s| matches!(&s.kind, ShapeKind::Group { children } if children.is_empty()));
            if empty {
                if let Err(e) = self.engine.amend(&Command::DeleteShapes { shapes: vec![id] }) {
                    self.status = e.to_string();
                }
                self.selection.retain(|s| *s != id);
            }
            self.raster.borrow_mut().invalidate();
            // Nothing of the editing stays. The boxes measured while it was
            // edited are the object's own (without the copies): measured
            // again. A group of the symmetry entered by a double click on a
            // member, or the Shape tool that switched to, would still pick
            // a member instead of the whole.
            self.visual_cache.borrow_mut().1.clear();
            let inside = self
                .focus_target()
                .is_some_and(|f| f == id || self.doc().ancestors(f).contains(&id));
            if inside {
                self.exit_focus();
            }
            if self.tool == crate::tools::Tool::Shape {
                self.set_tool(crate::tools::Tool::Pick);
            }
            if self.doc().find_shape(id).is_some() {
                self.select(vec![id]);
            }
        }
    }

    /// The object whose symmetry is being edited, while it still has one;
    /// the mode ends when it is gone or lost its symmetry. A group
    /// remade by an Undo (see [`App::join_symmetry`]) hands the mode to
    /// the page's symmetry object when there is one alone.
    pub fn symmetry_editing(&mut self) -> Option<ShapeId> {
        let id = self.symmetry_edit?;
        let has = |s: &tracedraw_core::Shape| {
            s.effects
                .iter()
                .any(|e| matches!(e, Effect::Symmetry { .. }))
        };
        if self.doc().find_shape(id).is_some_and(has) {
            return Some(id);
        }
        let mut with: Vec<ShapeId> = self
            .page_layers()
            .into_iter()
            .flat_map(|l| &l.shapes)
            .filter(|s| has(s))
            .map(|s| s.id)
            .collect();
        if with.len() == 1 {
            let only = with.remove(0);
            self.symmetry_edit = Some(only);
            return Some(only);
        }
        self.symmetry_edit = None;
        None
    }

    /// Object > Symmetry > Break Symmetry Link (Alt+X): the copies become
    /// objects of their own, no longer following the original.
    pub fn break_symmetry_link(&mut self) {
        self.finish_symmetry_edit();
        self.flatten_effects();
    }

    /// The symmetry effect of the first selected object.
    pub fn selected_symmetry(&self) -> Option<(ShapeId, Point, f64, u8)> {
        self.selected_rc().iter().find_map(|s| {
            s.effects.iter().find_map(|e| match e {
                Effect::Symmetry {
                    center,
                    angle,
                    lines,
                    ..
                } => Some((s.id, *center, *angle, *lines)),
                _ => None,
            })
        })
    }

    /// Object > Symmetry > Remove Symmetry: the copies disappear.
    pub fn remove_symmetry(&mut self) {
        for s in self.selected_shapes() {
            if !s
                .effects
                .iter()
                .any(|e| matches!(e, Effect::Symmetry { .. }))
            {
                continue;
            }
            let effects = s
                .effects
                .iter()
                .filter(|e| !matches!(e, Effect::Symmetry { .. }))
                .cloned()
                .collect();
            self.run(Command::SetEffects {
                shape: s.id,
                effects,
            });
        }
    }

    /// Object > Add Perspective: a perspective effect with the corners at
    /// the bounding box (edit them with the Shape tool).
    pub fn add_perspective(&mut self) {
        // One step for the whole selection: it was a step an object.
        let mark = self.engine.begin_group();
        for s in self.selected_shapes() {
            let b = s.local_path().bounding_box();
            let corners = [
                Point::new(b.x0, b.y0),
                Point::new(b.x1, b.y0),
                Point::new(b.x1, b.y1),
                Point::new(b.x0, b.y1),
            ];
            let mut effects = s.effects.clone();
            effects.retain(|e| !matches!(e, Effect::Perspective { .. }));
            effects.push(Effect::Perspective { corners });
            self.run(Command::SetEffects {
                shape: s.id,
                effects,
            });
        }
        self.engine.end_group(mark, "Add Perspective");
        self.set_tool(crate::tools::Tool::Shape);
    }

    /// Some selected object has transparency: uniform (an opacity under
    /// 100 %) or a fountain, pattern or texture mask.
    pub fn can_clear_transparency(&self) -> bool {
        self.selected_shapes().iter().any(|s| {
            s.opacity < 1.0
                || s.effects
                    .iter()
                    .any(|e| matches!(e, Effect::Transparency { .. }))
        })
    }

    /// Remove any transparency from the selection (the Transparency
    /// tool's Clear Transparency, its kind list's None), one undo step;
    /// objects without transparency are left as they are.
    pub fn clear_transparency(&mut self) {
        let mut cmds = Vec::new();
        for s in self.selected_shapes() {
            if s.effects
                .iter()
                .any(|e| matches!(e, Effect::Transparency { .. }))
            {
                let effects: Vec<Effect> = s
                    .effects
                    .iter()
                    .filter(|e| !matches!(e, Effect::Transparency { .. }))
                    .cloned()
                    .collect();
                cmds.push(Command::SetEffects {
                    shape: s.id,
                    effects,
                });
            }
            if s.opacity < 1.0 {
                cmds.push(Command::SetOpacity {
                    shapes: vec![s.id],
                    opacity: 1.0,
                });
            }
        }
        if cmds.is_empty() {
            return;
        }
        if let Err(e) = self.engine.run_batch("Clear Transparency", &cmds) {
            self.status = e.to_string();
        }
    }

    /// Object > Apply Uniform Transparency (#3622): the selected objects
    /// (bitmaps and groups too) get a uniform transparency over fill and
    /// outline in the Normal merge mode, at the amount last used (50% at
    /// first); one undo step.
    pub fn apply_uniform_transparency(&mut self) {
        use crate::mixed::TransparencyField as F;
        let last = self.transparency_default.amount;
        let amount = if last > 0.0 && last <= 100.0 {
            last
        } else {
            50.0
        };
        let set = crate::effects_ui::TransparencySettings {
            kind: 0,
            amount,
            merge: tracedraw_core::live::MergeMode::Normal,
            target: 2,
            ..Default::default()
        };
        self.patch_transparency(&set, &[F::Kind, F::Amount, F::Merge, F::Target]);
    }

    /// Object > Clip to Frame > Edit Contents: take the contents out so they can
    /// be moved and edited; Finish Editing puts them back in the frame.
    pub fn edit_clip_frame(&mut self) {
        let Some(clip) = self
            .selected_shapes()
            .into_iter()
            .find(|s| matches!(s.kind, ShapeKind::ClipFrame { .. }))
        else {
            return;
        };
        let ShapeKind::ClipFrame { contents, .. } = &clip.kind else {
            return;
        };
        // A clip frame among the contents of the one being edited: it is
        // edited inside that one, which is edited again when it finishes
        // (#4110: the outer one's editing was dropped, its contents left
        // loose on the page). A clip frame among a symbol's objects is
        // edited the same way, the symbol's editing waiting (#6916).
        if let Some((edited, _)) = &self.clip_frame_edit {
            let in_symbol = self.symbol_edit.is_some() && self.symbol_edit_index().is_some();
            if !(self.editing_clip_contents() || in_symbol)
                || *edited == clip.id
                || self.outside_clip_edit(clip.id)
            {
                return;
            }
            if in_symbol {
                self.symbol_edit_outer = self.symbol_edit.take();
            }
            if let Some((f, o)) = self.clip_frame_edit.take() {
                let shell = self.clip_edit_shell.take();
                self.clip_edit_outer.push((f, o, shell));
            }
        }
        let ids: Vec<ShapeId> = contents.iter().map(|c| c.id).collect();
        // What is on the page besides: everything else that comes along
        // while editing (the members of a content ungrouped, objects
        // drawn or pasted) is contents too (#537).
        let outside: std::collections::HashSet<ShapeId> = self
            .page_layers()
            .iter()
            .flat_map(|l| &l.shapes)
            .map(|s| s.id)
            .filter(|id| *id != clip.id)
            .collect();
        let before = self.engine.last_step_id();
        // Its effects (an envelope over it all), shadow and opacity stay
        // with the clip frame, not with the frame that comes out: kept
        // aside and given back when the editing ends (#4070: the
        // envelope was lost as soon as a content was clicked in the
        // Objects docker).
        // A clip frame inside a group keeps its look: it stays in the
        // group, empty, while its contents are edited (#4792).
        let nested = self.doc().top_level_of(clip.id) != Some(clip.id);
        self.clip_edit_shell = (!nested).then(|| clip.clone());
        self.run(Command::ExtractContents { clip: clip.id });
        self.mark_clip_edit_step(before, clip.id, &outside, true);
        self.clip_frame_edit = Some((clip.id, outside));
        self.select(ids);
        self.status = tr("status.editing_clip_frame");
    }

    /// Note the step just run (when one was) as the one that began
    /// (`begins`) or finished editing `frame`'s contents.
    fn mark_clip_edit_step(
        &mut self,
        before: Option<u64>,
        frame: ShapeId,
        outside: &std::collections::HashSet<ShapeId>,
        begins: bool,
    ) {
        self.record_edit_step(before, frame, outside, begins, None);
    }

    fn mark_symbol_edit_step(
        &mut self,
        before: Option<u64>,
        frame: ShapeId,
        outside: &std::collections::HashSet<ShapeId>,
        begins: bool,
        symbol: SymbolEdit,
    ) {
        self.record_edit_step(before, frame, outside, begins, Some(symbol));
    }

    fn record_edit_step(
        &mut self,
        before: Option<u64>,
        frame: ShapeId,
        outside: &std::collections::HashSet<ShapeId>,
        begins: bool,
        symbol: Option<SymbolEdit>,
    ) {
        let Some(step) = self.engine.last_step_id().filter(|s| Some(*s) != before) else {
            return;
        };
        // Marks of steps gone from the history (undone and replaced, or
        // too old) are of no more use.
        let engine = &self.engine;
        self.clip_edit_marks
            .retain(|m| m.engine != engine.instance() || engine.step_in_effect(m.step));
        self.clip_edit_marks.push(ClipEditMark {
            engine: engine.instance(),
            step,
            frame,
            outside: outside.clone(),
            begins,
            symbol,
        });
    }

    /// After undo (`undone`) or redo of `step`: undoing the step that
    /// began editing a clip frame's contents leaves the edit, with the
    /// frame as it was; redoing it enters the edit again. Undoing the
    /// step that finished the edit goes back into it, redoing it leaves.
    /// So undo inside the edit never reaches the drawing behind it while
    /// the edit still shows (#851).
    pub fn clip_edit_across(&mut self, step: Option<u64>, undone: bool) {
        let Some(step) = step else {
            return;
        };
        let engine = self.engine.instance();
        let Some(mark) = self
            .clip_edit_marks
            .iter()
            .find(|m| m.engine == engine && m.step == step)
            .cloned()
        else {
            return;
        };
        if mark.symbol.is_none() && self.doc().find_shape(mark.frame).is_none() {
            return;
        }
        if mark.begins != undone {
            // A layer move may have changed the current page since the edit
            // finished. Restore its page before finding extracted contents.
            if mark.symbol.is_none() {
                if let Some(top) = self.doc().top_level_of(mark.frame) {
                    if let Some(index) = self.doc().pages.iter().position(|page| {
                        page.layers
                            .iter()
                            .any(|layer| layer.shapes.iter().any(|s| s.id == top))
                    }) {
                        if self.page_index() != index {
                            self.goto_page(index);
                        }
                    }
                }
            }
            // Back into a clip frame inside the one being edited (#4110),
            // or among the objects of the symbol being edited (#6916).
            let in_symbol = self.symbol_edit.is_some();
            if mark.symbol.is_none() && (self.editing_clip_contents() || in_symbol) {
                if let Some((f, o)) = self.clip_frame_edit.take().filter(|(f, _)| *f != mark.frame) {
                    if in_symbol {
                        self.symbol_edit_outer = self.symbol_edit.take();
                    }
                    self.clip_edit_outer.push((f, o, None));
                }
            }
            self.clip_frame_edit = Some((mark.frame, mark.outside));
            self.symbol_edit = mark.symbol;
            let contents = self.clip_edit_contents();
            self.select(contents);
            if self.symbol_edit_index().is_some() {
                self.fit_symbol_edit_view();
                self.status = tr("status.editing_symbol");
            } else {
                self.status = tr("status.editing_clip_frame");
            }
        } else {
            let prev = self.symbol_edit.take();
            self.clip_frame_edit = None;
            // Out of a clip frame inside another: editing the one round it
            // again (#4110).
            if mark.symbol.is_none() && prev.is_none() && self.resume_outer_edit() {
                self.select(vec![mark.frame]);
                return;
            }
            if let Some(se) = mark.symbol.or(prev) {
                self.restore_symbol_edit_view(&se);
            } else {
                self.select(vec![mark.frame]);
            }
        }
    }

    /// The object is out of reach while a clip frame's contents are
    /// edited: the frame itself and everything that was on the page
    /// besides it (#851).
    pub fn outside_clip_edit(&self, id: ShapeId) -> bool {
        match &self.clip_frame_edit {
            Some((frame, outside)) => id == *frame || outside.contains(&id),
            None => false,
        }
    }

    /// A Ctrl+click at `p` while a clip frame's contents are edited
    /// leaves the edit when it is off the contents (#1337: there was no
    /// way out but the bar's Finish). A plain click there only empties
    /// the selection, the objects outside staying out of reach (#851).
    pub fn ctrl_click_finishes_clip_edit(&self, p: Point) -> bool {
        // Only the contents can be hit while editing.
        self.clip_frame_edit.is_some() && self.hit_test(p).is_none()
    }

    /// Object > Clip to Frame > Finish Editing Contents: place the (surviving) contents
    /// back inside the frame.
    /// Object > Clip to Frame > Extract Contents: every selected clip
    /// frame's contents come out as objects of their own, each frame
    /// staying, empty.
    pub fn extract_clip_contents(&mut self) {
        let clips: Vec<ShapeId> = self
            .selected_shapes()
            .iter()
            .filter(|s| matches!(s.kind, ShapeKind::ClipFrame { .. }))
            .map(|s| s.id)
            .collect();
        // The contents come out selected, ready to move or edit; the
        // empty frame kept the selection, so an arrow key moved it and
        // left the contents behind (#6944).
        let contents: Vec<ShapeId> = clips
            .iter()
            .filter_map(|c| match self.doc().find_shape(*c).map(|s| &s.kind) {
                Some(ShapeKind::ClipFrame { contents, .. }) => {
                    Some(contents.iter().map(|s| s.id).collect::<Vec<_>>())
                }
                _ => None,
            })
            .flatten()
            .collect();
        for clip in clips {
            if self.settings.extract_frees_frame {
                self.extract_freeing_frame(clip);
            } else {
                self.extract_keeping_frame(clip);
            }
        }
        let out: Vec<ShapeId> = contents
            .into_iter()
            .filter(|id| self.doc().find_shape(*id).is_some())
            .collect();
        if !out.is_empty() {
            self.select(out);
        }
    }

    /// Extract Contents with Options > Clip Frames "Extract Contents
    /// gives back the plain shape" on (#6564): the contents come out and
    /// the frame goes back to the plain object it was made from, in one
    /// undo step.
    pub fn extract_freeing_frame(&mut self, clip: ShapeId) {
        if !matches!(
            self.doc().find_shape(clip).map(|s| &s.kind),
            Some(ShapeKind::ClipFrame { .. })
        ) {
            return;
        }
        if let Err(e) = self
            .engine
            .run_batch("Extract Contents", &[Command::ExtractContents { clip }])
        {
            self.status = e.to_string();
        }
    }

    /// Extract Contents of one clip frame: its contents come out and the
    /// frame stays a clip frame, empty and ready for new contents, in one
    /// undo step. The bare command gives back the plain object the frame
    /// was made from, so an extracted frame took no drop any more (#2703).
    pub fn extract_keeping_frame(&mut self, clip: ShapeId) {
        if !matches!(
            self.doc().find_shape(clip).map(|s| &s.kind),
            Some(ShapeKind::ClipFrame { .. })
        ) {
            return;
        }
        let cmds = [
            Command::ExtractContents { clip },
            Command::PlaceInside {
                contents: Vec::new(),
                frame: clip,
            },
        ];
        if let Err(e) = self.engine.run_batch("Extract Contents", &cmds) {
            self.status = e.to_string();
        }
    }

    /// A clip frame's contents are being edited (not a symbol's objects,
    /// which finish from the Symbol menu).
    pub fn editing_clip_contents(&self) -> bool {
        self.clip_frame_edit.is_some() && self.symbol_edit_index().is_none()
    }

    /// The key for Edit Contents and Finish Editing: into the selected
    /// clip frame, or out of the one being edited.
    pub fn toggle_clip_frame_edit(&mut self) {
        if self.editing_clip_contents() {
            // A clip frame among the contents picked: into it (#4110).
            let edited = self.clip_frame_edit.as_ref().map(|(f, _)| *f);
            let inner = self.selected_shapes().iter().any(|s| {
                matches!(s.kind, ShapeKind::ClipFrame { .. }) && Some(s.id) != edited
            });
            if inner {
                self.edit_clip_frame();
            } else {
                self.finish_clip_frame_edit();
            }
        } else if self.clip_frame_edit.is_none() || self.symbol_edit.is_some() {
            // A clip frame among a symbol's objects: into it (#6916).
            self.edit_clip_frame();
        }
    }

    /// Finish editing the contents of the clip frame edited now; when it
    /// is inside another one being edited, that one is edited again, the
    /// finished clip frame selected among its contents (#4110).
    pub fn finish_clip_frame_edit(&mut self) {
        let nested = self.editing_clip_contents() && !self.clip_edit_outer.is_empty();
        self.finish_clip_frame_edit_level();
        if nested {
            self.resume_outer_edit();
        }
    }

    /// Back to editing the level round the clip frame just left (#4110):
    /// the clip frame round it, or the symbol among whose objects it is
    /// (#6916). `false` when there is none to go back to.
    fn resume_outer_edit(&mut self) -> bool {
        let Some((frame, outside, shell)) = self.clip_edit_outer.pop() else {
            self.symbol_edit_outer = None;
            return false;
        };
        let symbol = if self.clip_edit_outer.is_empty() {
            self.symbol_edit_outer.take()
        } else {
            None
        };
        // A symbol's own level has no frame on the page.
        if symbol.is_none() && self.doc().find_shape(frame).is_none() {
            self.clip_edit_outer.clear();
            self.symbol_edit_outer = None;
            return false;
        }
        self.clip_frame_edit = Some((frame, outside));
        self.clip_edit_shell = shell;
        if let Some(se) = symbol {
            self.symbol_edit = Some(se);
            self.status = tr("status.editing_symbol");
        } else {
            self.status = tr("status.editing_clip_frame");
        }
        true
    }

    fn finish_clip_frame_edit_level(&mut self) {
        let contents = self.clip_edit_contents();
        let Some((frame, outside)) = self.clip_frame_edit.take() else {
            return;
        };
        if let Some(se) = self.symbol_edit.take() {
            self.finish_symbol_edit(frame, se, contents, outside);
            return;
        }
        if self.doc().find_shape(frame).is_none() {
            return;
        }
        if let Some(ShapeKind::SymbolInstance { index }) =
            self.doc().find_shape(frame).map(|s| &s.kind)
        {
            let se = SymbolEdit {
                index: *index,
                instance: Some(frame),
                placement: self
                    .doc()
                    .shape_on_page(frame)
                    .map(|s| s.transform)
                    .unwrap_or(Affine::IDENTITY),
                return_zoom: self.view.zoom,
                return_origin: self.view.origin,
                return_selection: vec![frame],
                in_place: false,
            };
            self.finish_symbol_edit(frame, se, contents, outside);
            return;
        }
        if contents.is_empty() {
            return;
        }
        let before = self.engine.last_step_id();
        self.place_inside(contents, frame);
        if let Some(shell) = self.clip_edit_shell.take().filter(|s| s.id == frame) {
            self.give_back_clip_look(&shell);
        }
        self.mark_clip_edit_step(before, frame, &outside, false);
        self.select(vec![frame]);
    }

    /// The clip frame `frame`, just made again from its edited contents,
    /// takes back the look `shell` (the clip frame before the editing)
    /// had: effects, shadow, opacity, name and the rest, in the space of
    /// its old transform so an envelope bends it as before. Part of the
    /// step that put the contents back.
    fn give_back_clip_look(&mut self, shell: &tracedraw_core::Shape) {
        let has_look = !shell.effects.is_empty()
            || shell.shadow.is_some()
            || shell.opacity < 1.0
            || shell.raster_fx.is_some();
        if !has_look {
            return;
        }
        let Some(now) = self.doc().find_shape(shell.id).cloned() else {
            return;
        };
        let ShapeKind::ClipFrame { frame, contents } = now.kind else {
            return;
        };
        // Frame and contents moved from the new clip frame's space into
        // the old one's.
        let m = shell.transform.inverse() * now.transform;
        let mut frame = frame;
        frame.transform_by(m);
        let contents = contents
            .into_iter()
            .map(|mut c| {
                c.transform_by(m);
                c
            })
            .collect();
        let mut back = shell.clone();
        // A picture its bitmap effects made is made again from what it
        // holds now (its source no longer matches).
        back.kind = ShapeKind::ClipFrame { frame, contents };
        let _ = self.engine.amend(&Command::ReplaceShapes {
            replacements: vec![(shell.id, back)],
        });
    }

    /// The contents of the clip frame being edited: the page's objects
    /// that were not there besides it when editing began, so a content
    /// ungrouped stays in as its members, and objects drawn or pasted
    /// meanwhile go in (#537).
    pub fn clip_edit_contents(&self) -> Vec<ShapeId> {
        let Some((frame, outside)) = &self.clip_frame_edit else {
            return Vec::new();
        };
        self.page_layers()
            .iter()
            .flat_map(|l| &l.shapes)
            .map(|s| s.id)
            .filter(|id| id != frame && !outside.contains(id))
            .collect()
    }

    /// The clip frame bar's Select Contents: the frame's contents become
    /// the selection (as Ctrl+click picks them), with their round
    /// handles.
    pub fn select_clip_contents(&mut self, clip: ShapeId) {
        let ids: Vec<ShapeId> = match self.doc().find_shape(clip).map(|s| &s.kind) {
            Some(ShapeKind::ClipFrame { contents, .. }) => contents.iter().map(|c| c.id).collect(),
            _ => Vec::new(),
        };
        if !ids.is_empty() {
            self.select(ids);
        }
    }

    /// The clip frame bar's Fit Contents: the contents moved (and
    /// scaled) to the frame's box as `mode` says; one undo step.
    pub fn fit_clip_contents(&mut self, clip: ShapeId, mode: crate::ui::clip_bar::FitContents) {
        self.fit_clips_contents(&[clip], mode);
    }

    /// Fit Contents on each of `clips` (Object > Clip to Frame, #1299):
    /// every frame's contents fitted to its own box, one undo step for
    /// them all. Ids that are not clip frames are left alone.
    pub fn fit_clips_contents(
        &mut self,
        clips: &[ShapeId],
        mode: crate::ui::clip_bar::FitContents,
    ) {
        let commands: Vec<Command> = clips
            .iter()
            .filter_map(|clip| self.fit_contents_command(*clip, mode))
            .collect();
        if commands.is_empty() {
            return;
        }
        if let Err(e) = self.engine.run_batch("Fit Contents", &commands) {
            self.status = e.to_string();
        }
    }

    /// The command that fits `clip`'s contents as `mode` says, `None`
    /// when it is not a clip frame, is empty or fits already.
    fn fit_contents_command(
        &self,
        clip: ShapeId,
        mode: crate::ui::clip_bar::FitContents,
    ) -> Option<Command> {
        let ShapeKind::ClipFrame { contents, .. } = &self.doc().find_shape(clip)?.kind else {
            return None;
        };
        let frame_bounds = self
            .doc()
            .shape_on_page(clip)
            .map(|c| c.bounds())
            .unwrap_or_default();
        let ids: Vec<ShapeId> = contents.iter().map(|c| c.id).collect();
        let contents_bounds = ids
            .iter()
            .filter_map(|id| self.doc().shape_on_page(*id).map(|s| s.bounds()))
            .reduce(|a, b| a.union(b))?;
        let t = fit_contents_transform(contents_bounds, frame_bounds, mode);
        (t != Affine::IDENTITY).then_some(Command::TransformShapes {
            shapes: ids,
            transform: t,
        })
    }

    /// What the renderer draws in full while the rest fades: the object
    /// in focus (focus mode), the contents of a clip frame edit (the
    /// frame fades with the rest), or a symbol's objects alone on a
    /// clean sheet (visibility 0 skips the page background and every
    /// other object, #981).
    pub fn render_focus(&self) -> Option<(Vec<ShapeId>, f32)> {
        if self.clip_frame_edit.is_some() {
            // A clip frame among a symbol's objects: on the symbol's clean
            // sheet the drawing stays hidden (#6916).
            if let Some(se) = &self.symbol_edit_outer {
                let shown = if se.in_place { self.focus_visibility() } else { 0.0 };
                return Some((self.clip_edit_contents(), shown));
            }
            // A symbol edited in place shows the drawing around it as it
            // is (#5088).
            if self.symbol_edit_in_place() {
                return None;
            }
            if self.symbol_edit_index().is_some() {
                return Some((self.clip_edit_contents(), 0.0));
            }
            // The frame fades with everything else (at 0 % visibility
            // only its dashed outline shows), so the contents show over
            // it whole (#4375).
            return Some((self.clip_edit_contents(), self.focus_visibility()));
        }
        self.focus_target()
            .map(|id| (vec![id], self.focus_visibility()))
    }

    /// The clip frame under `p` (page) that is not part of the selection
    /// being moved, for a drop into it.
    pub fn frame_under_pointer(&self, p: Point) -> Option<ShapeId> {
        // Without a clip frame on the page there is nothing to drop on;
        // this runs every frame of a move, so the hit test below (which
        // asks each object for its top-level object) is skipped.
        let frames = self
            .page_layers()
            .iter()
            .flat_map(|l| &l.shapes)
            .any(|s| matches!(s.kind, ShapeKind::ClipFrame { .. }));
        if !frames && !self.drop_new_frame {
            return None;
        }
        let doc = self.doc();
        let moved = |id: ShapeId| {
            self.selection.contains(&id)
                || doc
                    .top_level_of(id)
                    .is_some_and(|t| self.selection.contains(&t))
        };
        let hit = self.hit_test_where(p, moved)?;
        let top = doc.top_level_of(hit)?;
        let s = doc.find_shape(top)?;
        // With W held, any closed object on the page: it becomes a clip
        // frame holding the selection, as a drop on its row in the
        // Objects panel makes it (#4227).
        let new_frame =
            self.drop_new_frame && !s.locked && crate::draw_inside::is_closed_shape(s);
        (matches!(s.kind, ShapeKind::ClipFrame { .. }) || new_frame).then_some(top)
    }

    /// `id` is a clip frame that holds nothing.
    pub fn clip_frame_is_empty(&self, id: ShapeId) -> bool {
        matches!(
            self.doc().find_shape(id).map(|s| &s.kind),
            Some(ShapeKind::ClipFrame { contents, .. }) if contents.is_empty()
        )
    }

    /// The selection dropped on a clip frame with K held: the frame's
    /// contents give way to it (they are deleted); one undo step.
    pub fn replace_clip_contents(&mut self, contents: Vec<ShapeId>, frame: ShapeId) {
        let old: Vec<ShapeId> = match self.doc().find_shape(frame).map(|s| &s.kind) {
            Some(ShapeKind::ClipFrame { contents, .. }) => contents.iter().map(|c| c.id).collect(),
            _ => return,
        };
        let mut cmds = Vec::new();
        if !old.is_empty() {
            cmds.push(Command::ExtractContents { clip: frame });
            cmds.push(Command::DeleteShapes { shapes: old });
        }
        cmds.push(Command::PlaceInside { contents, frame });
        if let Err(e) = self.engine.run_batch("Place Inside Frame", &cmds) {
            self.status = format!("ClipFrame: {e}");
        }
        self.select(vec![frame]);
    }

    /// Whether a clip frame's contents move with the frame (the default).
    pub fn clip_frame_locked(&self, id: ShapeId) -> bool {
        self.doc()
            .find_shape(id)
            .map(|s| {
                !s.data
                    .iter()
                    .any(|(k, v)| k == "clip_frame.unlocked" && v == "1")
            })
            .unwrap_or(true)
    }

    /// Object > Clip to Frame > Lock Contents to Frame: toggle for the selected clips.
    pub fn toggle_clip_frame_lock(&mut self) {
        for s in self.selected_shapes() {
            if !matches!(s.kind, ShapeKind::ClipFrame { .. }) {
                continue;
            }
            let locked = self.clip_frame_locked(s.id);
            let mut data = s.data.clone();
            data.retain(|(k, _)| k != "clip_frame.unlocked");
            if locked {
                data.push(("clip_frame.unlocked".into(), "1".into()));
            }
            self.run(Command::SetObjectData { shape: s.id, data });
        }
    }

    /// Object > Clip Frame > Opacity Mask and Invert Mask: the selected
    /// clip frames as opacity masks (`on`), inverted or not, or as hard
    /// clips again; one undo step.
    pub fn set_opacity_masks(&mut self, on: bool, invert: bool) {
        let cmds: Vec<Command> = self
            .selected_shapes()
            .iter()
            .filter(|s| matches!(s.kind, ShapeKind::ClipFrame { .. }))
            .map(|s| Command::SetOpacityMask {
                shape: s.id,
                mask: on.then_some(tracedraw_core::document::OpacityMask { invert }),
            })
            .collect();
        if cmds.is_empty() {
            return;
        }
        if let Err(e) = self.engine.run_batch("Opacity Mask", &cmds) {
            self.status = e.to_string();
        }
    }

    /// Object > Group > Draw as One and Members Hide Those Beneath: each
    /// selected group's look with `as_one` and `knockout` set where
    /// given; one undo step.
    pub fn set_group_looks(&mut self, as_one: Option<bool>, knockout: Option<bool>) {
        let cmds: Vec<Command> = self
            .selected_shapes()
            .iter()
            .filter(|s| matches!(s.kind, ShapeKind::Group { .. }))
            .map(|s| {
                let mut look = s.group_look.unwrap_or_default();
                if let Some(v) = as_one {
                    look.as_one = v;
                }
                if let Some(v) = knockout {
                    look.knockout = v;
                }
                Command::SetGroupLook {
                    shape: s.id,
                    look: Some(look),
                }
            })
            .collect();
        if cmds.is_empty() {
            return;
        }
        if let Err(e) = self.engine.run_batch("Group Look", &cmds) {
            self.status = e.to_string();
        }
        self.raster.borrow_mut().invalidate();
    }

    /// After moving unlocked clip frames by `t`, keep their contents in place.
    pub fn compensate_unlocked_clip_frames(&mut self, ids: &[ShapeId], t: Affine) {
        let inv = t.inverse();
        for id in ids {
            if self.clip_frame_locked(*id) {
                continue;
            }
            let Some(s) = self.doc().find_shape(*id).cloned() else {
                continue;
            };
            let ShapeKind::ClipFrame { frame, contents } = s.kind else {
                continue;
            };
            // The clip already carries t * T; contents need T^-1 t^-1 T applied.
            let new_t = s.transform;
            let old_t = inv * new_t;
            let fix = new_t.inverse() * old_t;
            let contents = contents
                .into_iter()
                .map(|mut c| {
                    c.absorb(fix);
                    c
                })
                .collect();
            self.run(Command::SetShapeKind {
                shape: *id,
                kind: ShapeKind::ClipFrame { frame, contents },
            });
        }
    }

    /// Object > Create > Arrowhead: one selected closed curve becomes a custom
    /// arrowhead, listed in the Outline editors and kept in the settings.
    pub fn create_arrowhead_from_selection(&mut self) {
        let shapes = self.selected_shapes();
        let [s] = shapes.as_slice() else {
            self.status = tr("status.arrowhead_needs_curve");
            return;
        };
        let path = s.page_path();
        if path.elements().len() < 3 {
            self.status = tr("status.arrowhead_needs_curve");
            return;
        }
        let n = self.settings.custom_arrowheads.len() + 1;
        let name = s
            .name
            .clone()
            .unwrap_or_else(|| trf("docker.custom_arrowhead_n", &[("n", &n.to_string())]));
        let head = tracedraw_core::Arrowhead::from_shape_path(&path, name);
        if matches!(head, tracedraw_core::Arrowhead::None) {
            self.status = tr("status.arrowhead_needs_curve");
            return;
        }
        self.settings.custom_arrowheads.push(head);
        self.save_settings();
        self.status = tr("status.arrowhead_created");
    }

    /// Text > Align to Baseline Grid: toggle for the selected paragraph frames.
    pub fn toggle_baseline_grid(&mut self) {
        let g = self.doc().metadata.grid.baseline_spacing.max(0.1);
        for s in self.text_shapes() {
            if let ShapeKind::Text { frame: Some(_), .. } = &s.kind {
                self.edit_paragraph_style(s.id, |p| {
                    p.baseline_grid_mm = if p.baseline_grid_mm > 0.0 { 0.0 } else { g };
                });
            }
        }
    }

    /// Object > Create > Vector Pattern Fill: the selected objects become a
    /// vector tile, set as the default fill for new objects.
    pub fn create_vector_pattern_from_selection(&mut self) {
        let shapes = self.selected_shapes();
        if shapes.is_empty() {
            return;
        }
        let fill = Fill::Pattern(tracedraw_core::Pattern::vector_from_shapes(&shapes));
        self.set_default_properties(tracedraw_core::DefaultKind::Graphic, |p| p.fill = fill);
        self.status = tr("status.pattern_created");
    }

    /// The selected objects become a vector pattern fill that the pattern
    /// lists offer, without changing the default fill: the objects drawn
    /// next keep their own fill (the Shape Generator's Make Pattern Fill,
    /// #4901). False with nothing selected.
    pub fn make_vector_pattern_from_selection(&mut self) -> bool {
        let shapes = self.selected_shapes();
        if shapes.is_empty() {
            return false;
        }
        let fill = Fill::Pattern(tracedraw_core::Pattern::vector_from_shapes(&shapes));
        self.made_patterns.retain(|f| *f != fill);
        self.made_patterns.push(fill);
        self.status = tr("status.pattern_made");
        true
    }

    /// Edit > Copy Properties From (Ctrl+Shift+A): the dialog that asks
    /// what to copy; its OK waits for a click on the object to copy from
    /// (#1345).
    pub fn open_copy_properties(&mut self) {
        if self.selection.is_empty() {
            return;
        }
        self.dialog = crate::ui::dialogs::Dialog::CopyProperties(self.copy_properties_choice);
    }

    /// The dialog's OK: remember the boxes and wait for the click.
    pub fn start_copy_properties(&mut self, choice: CopyProperties) {
        self.copy_properties_choice = choice;
        if choice.any() {
            self.pending_copy_properties = true;
            self.status = tr("status.click_source_object");
        }
    }

    /// Copy Fill on the Interactive Fill bar (#2471): the next click
    /// picks the object whose fill the selected objects take.
    pub fn start_copy_fill(&mut self) {
        if self.selection.is_empty() {
            return;
        }
        self.pending_copy_fill = true;
        self.status = tr("status.click_fill_source");
    }

    /// The selected objects, other than `source` and `src`, take the fill
    /// `src` shows (a colour, a gradient with its stops and angle, a
    /// pattern, a texture, a mesh fitted to each object), one undo step
    /// (#2471). `src` is the object clicked, inside the group or clip
    /// frame `source` or `source` itself.
    pub fn copy_fill_from_shape(&mut self, source: ShapeId, src: &Shape) {
        let targets: Vec<Shape> = self
            .selected_shapes()
            .into_iter()
            .filter(|s| s.id != source && s.id != src.id)
            .collect();
        self.give_fill(src, &targets);
    }

    /// `targets` take the fill `src` shows, one undo step "Copy Fill".
    fn give_fill(&mut self, src: &Shape, targets: &[Shape]) {
        if targets.is_empty() {
            return;
        }
        let fill = crate::copy_props::shown_fill(src);
        let cmds = crate::copy_props::fill_commands(&fill, src, targets);
        if cmds.is_empty() {
            return;
        }
        if let Err(e) = self.engine.run_batch("Copy Fill", &cmds) {
            self.status = e.to_string();
        }
    }

    /// The object a fill dragged from the Interactive Fill bar's swatch
    /// would go to at `at` (screen): the one under the pointer, inside it
    /// or on its outline, other than the object it came from (#2523).
    pub fn fill_swatch_target(&self, at: egui::Pos2, from: ShapeId) -> Option<ShapeId> {
        use crate::color_drop::ColorTarget;
        match self.color_target(at) {
            ColorTarget::Fill(id) | ColorTarget::Outline(id) if id != from => Some(id),
            _ => None,
        }
    }

    /// Drop the fill of `src`, dragged from the Interactive Fill bar's
    /// swatch, on the object at `at` (screen): it takes the whole fill,
    /// one undo step, and the selection stays as it was (#2523). False
    /// when nothing took it.
    pub fn drop_swatch_fill(&mut self, src: &Shape, at: egui::Pos2) -> bool {
        let Some(id) = self.fill_swatch_target(at, src.id) else {
            return false;
        };
        let Some(target) = self.doc().find_shape(id).cloned() else {
            return false;
        };
        self.give_fill(src, &[target]);
        true
    }

    /// Copy Properties From: the properties ticked in its dialog
    /// (outline pen, outline colour, fill, text) from `source` to the
    /// other selected objects, one undo step. A group gives the
    /// properties of its frontmost object (see
    /// [`App::copy_properties_from_shape`]).
    pub fn copy_properties_from(&mut self, source: ShapeId) {
        let Some(src) = self.doc().find_shape(source).cloned() else {
            return;
        };
        let shown = crate::copy_props::properties_source(&src);
        self.copy_properties_from_shape(source, &shown);
    }

    /// Copy Properties From with `src` the object the properties are
    /// read from: the one clicked inside the group or clip frame
    /// `source`, or `source` itself (#1550: copying from a group took
    /// the fill and outline away, a group having none of its own).
    pub fn copy_properties_from_shape(&mut self, source: ShapeId, src: &Shape) {
        use crate::copy_props::{
            clear_character_outlines, fill_commands, kind_after, shown_fill, shown_stroke,
            with_character_format,
        };
        let c = self.copy_properties_choice;
        let targets: Vec<Shape> = self
            .selected_shapes()
            .into_iter()
            .filter(|s| s.id != source && s.id != src.id)
            .collect();
        if targets.is_empty() {
            return;
        }
        let src_stroke = shown_stroke(src);
        let mut cmds = Vec::new();
        if c.fill {
            cmds.extend(fill_commands(&shown_fill(src), src, &targets));
        }
        if c.outline_pen && c.outline_color {
            cmds.extend(clear_character_outlines(&targets));
        }
        for t in &targets {
            let stroke = match (c.outline_pen, c.outline_color) {
                (false, false) => continue,
                (true, true) => src_stroke.clone(),
                // The pen (width, style, ends, corners) with the target's
                // own colour.
                (true, false) => match (&src_stroke, &t.stroke) {
                    (Some(s), Some(own)) => Some(Stroke {
                        color: own.color,
                        fill: own.fill.clone(),
                        ..s.clone()
                    }),
                    (s, _) => s.clone(),
                },
                // The colour on the target's own pen.
                (false, true) => match (&src_stroke, &t.stroke) {
                    (Some(s), Some(own)) => Some(Stroke {
                        color: s.color,
                        fill: s.fill.clone(),
                        ..own.clone()
                    }),
                    (Some(s), None) => Some(s.clone()),
                    (None, own) => own.clone(),
                },
            };
            if stroke != t.stroke {
                cmds.push(Command::SetStroke {
                    shapes: vec![t.id],
                    stroke,
                });
            }
        }
        if c.text {
            if let ShapeKind::Text { spans: from, .. } = &src.kind {
                if let Some(f) = from.iter().find(|sp| !sp.text.is_empty()).or(from.first()) {
                    for t in &targets {
                        // The kind as the commands above left it (the
                        // characters' own colours let go).
                        let now = kind_after(&cmds, t);
                        let mut kind = now.clone();
                        if let ShapeKind::Text { spans, .. } = &mut kind {
                            for sp in spans.iter_mut() {
                                *sp = with_character_format(sp, f);
                            }
                            if kind != now {
                                cmds.push(Command::SetShapeKind { shape: t.id, kind });
                            }
                        }
                    }
                }
            }
        }
        // The drop shadow and the effects (#4492): the targets' own go,
        // the source's take their place, carried to each target's box.
        // A blend joins two objects of its own and is left alone.
        if c.effects {
            use crate::copy_effect::carried;
            use tracedraw_core::live::Effect;
            let is_blend = |e: &Effect| matches!(e, Effect::Blend { .. });
            let from: Vec<(Effect, bool)> = src
                .effect_stack()
                .into_iter()
                .filter(|(e, _)| !is_blend(e))
                .collect();
            for t in &targets {
                if t.shadow != src.shadow {
                    cmds.push(Command::SetShadow {
                        shapes: vec![t.id],
                        shadow: src.shadow,
                    });
                }
                let own = t.effect_stack();
                let mut stack: Vec<(Effect, bool)> =
                    own.iter().filter(|(e, _)| is_blend(e)).cloned().collect();
                stack.extend(from.iter().map(|(e, on)| (carried(e, src, t), *on)));
                if stack != own {
                    let (effects, parked) = Shape::split_stack(stack);
                    cmds.push(Command::SetEffectStack {
                        shape: t.id,
                        effects,
                        parked,
                    });
                }
            }
        }
        // The size: each target stretched about the centre of its box to
        // the width and/or height of the object clicked (#3825).
        if c.width || c.height {
            let from = self
                .doc()
                .find_shape(source)
                .map(|s| s.page_path().bounding_box())
                .filter(|b| b.is_finite());
            if let Some(from) = from {
                for t in &targets {
                    let b = t.page_path().bounding_box();
                    if !b.is_finite() {
                        continue;
                    }
                    let sx = if c.width && b.width() > 1e-9 {
                        from.width() / b.width()
                    } else {
                        1.0
                    };
                    let sy = if c.height && b.height() > 1e-9 {
                        from.height() / b.height()
                    } else {
                        1.0
                    };
                    if (sx - 1.0).abs() < 1e-12 && (sy - 1.0).abs() < 1e-12 {
                        continue;
                    }
                    let mid = b.center();
                    cmds.push(Command::TransformShapes {
                        shapes: vec![t.id],
                        transform: Affine::translate(mid.to_vec2())
                            * Affine::scale_non_uniform(sx, sy)
                            * Affine::translate(-mid.to_vec2()),
                    });
                }
            }
        }
        if cmds.is_empty() {
            return;
        }
        if let Err(e) = self.engine.run_batch("Copy Properties", &cmds) {
            self.status = e.to_string();
        }
    }

    /// Object > Fit Objects to Path: the last selected object is the path;
    /// the others are placed along it with the Fit Objects to Path panel's
    /// settings (#1027), with the copies the panel asks for (#1091,
    /// #1196). Copies go into their original's layer and, with the
    /// objects placed, become the selection.
    pub fn fit_objects_to_path(&mut self) {
        let shapes = self.selected_shapes();
        self.fit_shapes_to_path(&shapes, Vec::new());
    }

    /// Fit existing or newly inserted sources using one atomic command batch.
    pub(crate) fn fit_shapes_to_path(&mut self, shapes: &[Shape], mut cmds: Vec<Command>) -> bool {
        let plan = self.fit_path_plan(shapes);
        if plan.is_empty() {
            return false;
        }
        let mut placed = Vec::with_capacity(plan.len());
        let mut copied = false;
        for p in &plan {
            if !p.copy {
                cmds.push(Command::TransformShapes {
                    shapes: vec![p.source],
                    transform: p.transform,
                });
                placed.push(p.source);
                continue;
            }
            let Some(src) = shapes.iter().find(|s| s.id == p.source) else {
                continue;
            };
            let top = self
                .doc()
                .ancestors(src.id)
                .first()
                .copied()
                .unwrap_or(src.id);
            let Some(layer) = self
                .doc()
                .locate(top)
                .ok()
                .map(|(l, _)| l)
                .or_else(|| cmds.iter().find_map(|c| match c {
                    Command::AddShape { layer, shape } if shape.id == src.id => Some(*layer),
                    _ => None,
                }))
                .or_else(|| self.active_layer())
            else {
                continue;
            };
            let id = self.engine.new_shape_id();
            let mut c = crate::app::reid_pub(src.clone(), id, &mut self.engine);
            c.transform_by(p.transform);
            cmds.push(Command::AddShape { layer, shape: c });
            placed.push(id);
            copied = true;
        }
        // Group all objects: the ones placed that are not inside a group
        // already, in the same step (#1091).
        let grouped: Vec<ShapeId> = placed
            .iter()
            .copied()
            .filter(|id| {
                !shapes.iter().any(|s| s.id == *id) || self.doc().ancestors(*id).is_empty()
            })
            .collect();
        let group = self.fit_path.group && grouped.len() >= 2;
        if group {
            cmds.push(Command::Group {
                shapes: grouped.clone(),
            });
        }
        if let Err(e) = self.engine.run_batch("Fit Objects to Path", &cmds) {
            self.status = e.to_string();
            return false;
        }
        // Live: the path keeps the fit, which follows it from now on.
        if self.fit_path.live {
            self.link_live_fit(shapes, &plan, &placed);
        }
        if group {
            if let Some(g) = self.doc().ancestors(grouped[0]).first().copied() {
                self.select(vec![g]);
                return true;
            }
        }
        if copied {
            self.select(placed);
        }
        true
    }

    /// [`crate::fit_path::fit_to_path_plan_with`] for `shapes` with the panel's settings and the
    /// centres of rotation moved with the Pick tool.
    fn fit_path_plan(&self, shapes: &[Shape]) -> Vec<crate::fit_path::Placement> {
        let pivot = |s: &Shape| {
            self.pivots
                .single
                .get(&s.id)
                .map(|local| s.transform * *local)
        };
        crate::fit_path::fit_to_path_plan_with(shapes, &self.fit_path, &pivot)
    }

    /// The Fit Objects to Path panel for the objects selected now: values
    /// set for other objects (or in another drawing) are not carried
    /// over; the panel starts again from the defaults, with no preview
    /// until a value is entered (#1136).
    pub fn fit_path_follow_selection(&mut self) {
        let drawing = self.docs.get(self.active_doc).map(|d| d.drawing);
        let same = self
            .fit_path_for
            .as_ref()
            .is_some_and(|(d, sel)| *d == drawing && *sel == self.selection);
        if !same {
            self.fit_path = FitPathSettings::default();
            self.fit_path_edited = false;
            self.fit_path_for = Some((drawing, self.selection.clone()));
        }
    }

    /// The outlines the selected objects (and the copies) would have
    /// after [`Self::fit_objects_to_path`], for the panel's preview; empty
    /// when the selection cannot be fitted or is too large to preview
    /// cheaply, and until a value was entered for these objects (#1136).
    /// Worked out again only when the settings, the selection or the
    /// drawing change; past [`FIT_PREVIEW_OUTLINES`] objects each shows
    /// as its box.
    pub fn fit_objects_to_path_preview(&mut self) -> &[BezPath] {
        if !self.fit_path_edited || self.selection.len() < 2 || self.selection.len() > 200 {
            self.fit_path_preview = None;
            return &[];
        }
        let key = FitPreviewKey {
            settings: self.fit_path,
            revision: self.engine.revision(),
            drawing: self.docs.get(self.active_doc).map(|d| d.drawing),
            selection: self.selection.clone(),
        };
        if self
            .fit_path_preview
            .as_ref()
            .is_none_or(|(k, _)| *k != key)
        {
            let shapes = self.selected_shapes();
            let plan = self.fit_path_plan(&shapes);
            let boxes = plan.len() > FIT_PREVIEW_OUTLINES;
            let paths = plan
                .into_iter()
                .filter_map(|p| {
                    let s = shapes.iter().find(|s| s.id == p.source)?;
                    Some(if boxes {
                        p.transform * kurbo::Shape::to_path(&s.bounds(), 0.1)
                    } else {
                        p.transform * s.page_path()
                    })
                })
                .collect();
            self.fit_path_preview = Some((key, paths));
        }
        self.fit_path_preview
            .as_ref()
            .map_or(&[], |(_, p)| p.as_slice())
    }

    /// The Join Curves docker: join the open ends of the selected curves
    /// (and the open subpaths inside them) that lie within the gap
    /// tolerance, nearest first, with the chosen joint. The result takes
    /// the place and properties of the curve selected last. Returns the
    /// number of joints made.
    pub fn join_curves(&mut self) -> usize {
        self.join_selected_curves(false)
    }

    /// Weld of open curves alone (#1934): their ends that meet, or lie
    /// within the Join Curves gap, are joined as [`App::join_curves`]
    /// joins them, and the curves become one object either way, the
    /// parts whose ends meet nothing as subpaths of it (as welding
    /// closed objects apart from each other gives one object).
    pub fn weld_open_curves(&mut self) -> usize {
        self.join_selected_curves(true)
    }

    fn join_selected_curves(&mut self, weld: bool) -> usize {
        let shapes: Vec<Shape> = self
            .selected_shapes_target_last()
            .into_iter()
            .filter(|s| matches!(s.kind, ShapeKind::Path { .. }))
            // Join Curves joins open ends: a closed curve selected along
            // with the open ones has none and stays the object it is; it
            // became part of the joined curve before (#5648).
            .filter(|s| weld || !tracedraw_core::nodes::all_closed(&s.page_path()))
            .collect();
        let Some(last) = shapes.last() else {
            if !weld {
                self.status = tr("status.join_gap_too_small");
            }
            return 0;
        };
        let keep = last.id;
        let keep_transform = last.transform;
        let paths: Vec<BezPath> = shapes.iter().map(|s| s.page_path()).collect();
        let j = self.join_settings;
        let mode = match j.mode {
            JoinKind::Extend => tracedraw_core::join::JoinMode::Extend,
            JoinKind::Chamfer => tracedraw_core::join::JoinMode::Chamfer,
            JoinKind::Fillet => tracedraw_core::join::JoinMode::Fillet(j.radius),
            JoinKind::Bezier => tracedraw_core::join::JoinMode::Bezier,
        };
        let (joined, n) = tracedraw_core::join::join_curves(&paths, mode, j.gap);
        if n == 0 && !(weld && shapes.len() > 1) {
            self.status = tr("status.join_gap_too_small");
            return 0;
        }
        let closed = joined
            .elements()
            .iter()
            .filter(|e| matches!(e, kurbo::PathEl::MoveTo(_)))
            .count()
            == joined
                .elements()
                .iter()
                .filter(|e| matches!(e, kurbo::PathEl::ClosePath))
                .count();
        let others: Vec<ShapeId> = shapes
            .iter()
            .map(|s| s.id)
            .filter(|id| *id != keep)
            .collect();
        // The joined outline is in page space: the kept curve's transform
        // goes back to none (its effects stay where they are).
        let mut cmds = vec![
            Command::TransformShapes {
                shapes: vec![keep],
                transform: keep_transform.inverse(),
            },
            Command::SetShapeKind {
                shape: keep,
                kind: ShapeKind::Path {
                    path: joined,
                    closed,
                },
            },
        ];
        cmds.extend(self.effects_as_now(keep));
        if !others.is_empty() {
            cmds.push(Command::DeleteShapes { shapes: others });
        }
        let label = if weld { "Weld" } else { "Join Curves" };
        if let Err(e) = self.engine.run_batch(label, &cmds) {
            self.status = e.to_string();
            return 0;
        }
        self.selection = vec![keep];
        n
    }

    pub fn toggle_overprint(&mut self, fill: bool) {
        let shapes = self.selected_shapes();
        if shapes.is_empty() {
            return;
        }
        let current = if fill {
            shapes.iter().any(|s| s.overprint_fill)
        } else {
            shapes.iter().any(|s| s.overprint_outline)
        };
        let ids: Vec<ShapeId> = shapes.iter().map(|s| s.id).collect();
        self.run(Command::SetOverprint {
            shapes: ids,
            fill: fill.then_some(!current),
            outline: (!fill).then_some(!current),
        });
    }

    // ----- bitmaps -------------------------------------------------------------------

    pub(crate) fn bitmap_shapes(
        &self,
    ) -> Vec<(ShapeId, Rect, u32, u32, tracedraw_core::SharedBytes)> {
        self.selected_shapes()
            .into_iter()
            .filter_map(|s| match s.kind {
                ShapeKind::Bitmap {
                    rect,
                    width_px,
                    height_px,
                    png,
                    fx: _,
                } => Some((s.id, rect, width_px, height_px, png)),
                _ => None,
            })
            .collect()
    }

    pub(crate) fn replace_bitmap(&mut self, id: ShapeId, rect: Rect, img: &image::RgbaImage) {
        let Some(png) = crate::bitmap_fx::encode(img) else {
            return;
        };
        self.run(Command::SetShapeKind {
            shape: id,
            kind: ShapeKind::Bitmap {
                rect,
                width_px: img.width(),
                height_px: img.height(),
                png: png.into(),
                fx: None,
            },
        });
    }

    pub fn set_bitmap_mode(&mut self, mode: crate::bitmap_fx::ColorMode) {
        // RGB and CMYK are the bitmap's colour mode: the same conversion
        // as Tools > Convert Colors on the selected bitmaps (#1254).
        let to = match mode {
            crate::bitmap_fx::ColorMode::Rgb => {
                Some(tracedraw_core::color_convert::ColorTarget::Rgb)
            }
            crate::bitmap_fx::ColorMode::Cmyk => {
                Some(tracedraw_core::color_convert::ColorTarget::Cmyk)
            }
            crate::bitmap_fx::ColorMode::Grayscale
            | crate::bitmap_fx::ColorMode::Paletted
            | crate::bitmap_fx::ColorMode::Lab
            | crate::bitmap_fx::ColorMode::BlackWhite => None,
        };
        if let Some(to) = to {
            let shapes: Vec<ShapeId> = self.bitmap_shapes().into_iter().map(|b| b.0).collect();
            if shapes.is_empty() {
                return;
            }
            // A grayscale, indexed or Lab bitmap made RGB is stored with
            // three channels and no mark again, so it reads as RGB (#2330,
            // #2605, #2607).
            if mode == crate::bitmap_fx::ColorMode::Rgb {
                let cmds: Vec<Command> = self
                    .selected_shapes()
                    .iter()
                    .filter(|s| !s.cmyk_bitmap)
                    .filter_map(|s| {
                        let ShapeKind::Bitmap { png, .. } = &s.kind else {
                            return None;
                        };
                        if !crate::bitmap_fx::png_is_gray(png)
                            && !crate::bitmap_fx::png_is_paletted(png)
                            && !crate::bitmap_fx::png_is_lab(png)
                        {
                            return None;
                        }
                        let img = crate::bitmap_fx::decode(png)?;
                        bitmap_with_png(s, crate::bitmap_fx::encode(&img)?)
                    })
                    .collect();
                if !cmds.is_empty() {
                    if let Err(e) = self.engine.run_batch("RGB Color", &cmds) {
                        self.status = e.to_string();
                    }
                }
                if !self.selected_shapes().iter().any(|s| s.cmyk_bitmap) {
                    return;
                }
            }
            self.convert_colors(&crate::ui::convert_colors::ConvertColorsState {
                to,
                whole: false,
                spots: false,
            });
            return;
        }
        // Grayscale (8-bit) converts the bitmaps: their pixels stored as
        // one grey channel (with alpha when they have it), no longer CMYK
        // nor keeping ink channels, so the status bar and the Mode menu
        // show them grayscale. The pixels only turned grey before, the
        // picture staying RGB or CMYK (#2330). Lab Color goes the same
        // way: the pixels through Lab and back, the PNG marked Lab; the
        // pixels went through Lab and nothing else changed (#2605).
        match mode {
            crate::bitmap_fx::ColorMode::Lab => self.recode_bitmaps("Lab Color", |img, _| {
                crate::bitmap_fx::encode_lab(&crate::bitmap_modes::lab_mode(img))
            }),
            crate::bitmap_fx::ColorMode::Paletted => {
                let s = crate::bitmap_modes::PalettedSettings::default();
                self.paletted_bitmaps(&s);
            }
            crate::bitmap_fx::ColorMode::BlackWhite => {
                self.black_and_white_bitmaps(&Default::default());
            }
            _ => self.recode_bitmaps("Grayscale", |img, _| {
                crate::bitmap_fx::encode_gray(&crate::bitmap_fx::convert_mode(img, mode))
            }),
        }
    }

    /// Image > Mode > Indexed (8-bit): every selected bitmap takes the
    /// colours of its palette and is stored as an indexed PNG, so it is an
    /// indexed bitmap, no longer RGB or CMYK; one undo step. A bitmap
    /// left with more than 256 colours (its see-through levels counted)
    /// stayed RGB (#2607): its soft edges are now made clear or opaque so
    /// it is an indexed bitmap all the same (#3539).
    pub fn paletted_bitmaps(&mut self, settings: &crate::bitmap_modes::PalettedSettings) {
        self.recode_bitmaps("Paletted", |img, _| {
            let out = crate::bitmap_modes::paletted(img, settings);
            crate::bitmap_fx::encode_indexed_fitted(&out)
        });
    }

    /// Image > Mode > Black and White (1-bit): every selected bitmap made
    /// black and white by `settings` (a halftone screen at the bitmap's
    /// own resolution) and stored as a 1-bit bitmap, no longer RGB or
    /// CMYK; one undo step. It stayed an RGB picture before (#2922).
    pub fn black_and_white_bitmaps(&mut self, settings: &crate::bitmap_modes::BwSettings) {
        self.recode_bitmaps("Black and White", |img, dpi| {
            // A 1-bit bitmap holds no transparency: a see-through one was
            // stored as grayscale (#3539). It goes onto white paper first,
            // as Convert to Bitmap's black and white does (#3204).
            let on_white = crate::bitmap_fx::flatten_on_white(img);
            crate::bitmap_fx::encode_bw(&crate::bitmap_modes::black_and_white(
                &on_white, settings, dpi,
            ))
        });
    }

    /// Store each selected bitmap as the PNG `recode` makes of its pixels
    /// (and its resolution, dots per inch), no longer CMYK nor keeping ink
    /// channels; one undo step `label`.
    fn recode_bitmaps(
        &mut self,
        label: &'static str,
        recode: impl Fn(&image::RgbaImage, f32) -> Option<Vec<u8>>,
    ) {
        let mut cmds = Vec::new();
        for s in self.selected_shapes() {
            let ShapeKind::Bitmap {
                png,
                rect,
                width_px,
                ..
            } = &s.kind
            else {
                continue;
            };
            let Some(img) = crate::bitmap_fx::decode(png) else {
                continue;
            };
            let dpi = (*width_px as f64 / (rect.width().abs().max(1e-6) / 25.4)) as f32;
            let Some(cmd) = recode(&img, dpi).and_then(|g| bitmap_with_png(&s, g)) else {
                continue;
            };
            cmds.push(cmd);
            if s.cmyk_bitmap || s.picture_inks.is_some() {
                cmds.push(Command::SetPictureInks {
                    shape: s.id,
                    cmyk: false,
                    inks: None,
                });
            }
        }
        if !cmds.is_empty() {
            if let Err(e) = self.engine.run_batch(label, &cmds) {
                self.status = e.to_string();
            }
        }
    }

    /// Image > Bitmap Padding > Custom: grow every
    /// selected bitmap's canvas to `pw` by `ph` percent of its size (100
    /// or more), centred, with transparent margins; one undo step. The
    /// bitmap keeps its resolution, so it grows on the page too.
    pub fn inflate_bitmaps_by(&mut self, pw: f64, ph: f64) {
        let mut cmds = Vec::new();
        for (id, rect, w, h, png) in self.bitmap_shapes() {
            let Some(img) = crate::bitmap_fx::decode(&png) else {
                continue;
            };
            let grow = |n: u32, pct: f64| -> u32 {
                let pct = if pct.is_finite() {
                    pct.clamp(100.0, 1000.0)
                } else {
                    100.0
                };
                ((n as f64 * pct / 100.0).round() as u32).max(n)
            };
            let (nw, nh) = (grow(w, pw), grow(h, ph));
            if (nw, nh) == (w, h) {
                continue;
            }
            let out = crate::bitmap_fx::inflate_to(&img, nw, nh);
            let Some(png) = crate::bitmap_fx::encode(&out) else {
                continue;
            };
            let (mx, my) = (
                rect.width() / w.max(1) as f64,
                rect.height() / h.max(1) as f64,
            );
            let (left, top) = ((nw - w) / 2, (nh - h) / 2);
            let x0 = rect.x0 - left as f64 * mx;
            let y0 = rect.y0 - top as f64 * my;
            cmds.push(Command::SetShapeKind {
                shape: id,
                kind: ShapeKind::Bitmap {
                    rect: Rect::new(x0, y0, x0 + nw as f64 * mx, y0 + nh as f64 * my),
                    width_px: nw,
                    height_px: nh,
                    png: png.into(),
                    fx: None,
                },
            });
        }
        if cmds.is_empty() {
            return;
        }
        if let Err(e) = self.engine.run_batch("Inflate Bitmap", &cmds) {
            self.status = e.to_string();
        }
    }

    /// The Color Mask docker's Apply: hide (or keep only) the colours of
    /// the slots in use in the selected bitmaps. True when a bitmap changed.
    pub fn apply_bitmap_mask(&mut self) -> bool {
        let slots = self.mask.active();
        if slots.is_empty() {
            return false;
        }
        let hide = self.mask.hide;
        let mut changed = false;
        for (id, rect, _, _, png) in self.bitmap_shapes() {
            let Some(img) = crate::bitmap_fx::decode(&png) else {
                continue;
            };
            let out = crate::bitmap_fx::mask_bitmap(&img, &slots, hide);
            self.replace_bitmap(id, rect, &out);
            changed = true;
        }
        changed
    }

    /// "Select colours from bitmap": fill the slots with the colours the
    /// first selected bitmap uses most, each in use.
    pub fn mask_colors_from_bitmap(&mut self) -> bool {
        let Some((_, _, _, _, png)) = self.bitmap_shapes().into_iter().next() else {
            return false;
        };
        let Some(img) = crate::bitmap_fx::decode(&png) else {
            return false;
        };
        let colors = crate::bitmap_fx::main_colors(&img, crate::bitmap_fx::MASK_SLOTS);
        for (slot, c) in self.mask.slots.iter_mut().zip(colors) {
            slot.on = true;
            slot.color = Color::rgb8(c[0], c[1], c[2]);
        }
        true
    }

    /// Object > Convert to Bitmap: rasterise the selection at `dpi`.
    /// Rasterise the selection: PNG bytes, pixel size and the bounds in page space.
    pub fn render_selection_png(
        &self,
        dpi: f64,
        transparent: bool,
    ) -> Option<(Vec<u8>, u32, u32, Rect)> {
        self.render_selection_png_with(dpi, transparent, true)
    }

    /// [`App::render_selection_png`] with or without smoothed edges.
    pub fn render_selection_png_with(
        &self,
        dpi: f64,
        transparent: bool,
        anti_alias: bool,
    ) -> Option<(Vec<u8>, u32, u32, Rect)> {
        let bounds = self.selection_bounds()?;
        self.render_selection_area_png(dpi, transparent, anti_alias, bounds)
    }

    /// The area `bounds` (page space) of the selection drawn alone into a
    /// PNG at `dpi`: [`App::render_selection_png_with`] for an area that
    /// may be larger than the selection's box.
    fn render_selection_area_png(
        &self,
        dpi: f64,
        transparent: bool,
        anti_alias: bool,
        bounds: Rect,
    ) -> Option<(Vec<u8>, u32, u32, Rect)> {
        let tmp = self.selection_alone(bounds)?;
        let (png, w, h) = render_alone_png(&tmp, dpi, transparent, anti_alias)?;
        Some((png, w, h, bounds))
    }

    /// The selection alone in a document of its own whose page is the
    /// area `bounds` (page space), moved so the area's corner is the
    /// page's: what [`render_alone_png`] draws, also on another thread
    /// (the picture a copy offers, #2288). `None` with nothing selected.
    pub fn selection_alone(&self, bounds: Rect) -> Option<tracedraw_core::Document> {
        let shapes = self.selected_shapes();
        if shapes.is_empty() {
            return None;
        }
        // Render only the selection: a temporary document with those shapes.
        let mut tmp = tracedraw_core::Document::new(
            "tmp",
            Size::new(bounds.width().max(0.1), bounds.height().max(0.1)),
        );
        tmp.symbols = self.doc().symbols.clone();
        let l = tmp.pages[0].layers[0].id;
        for s in &shapes {
            let mut c = s.clone();
            c.transform_by(Affine::translate((-bounds.x0, -bounds.y0)));
            if let Ok(layer) = tmp.layer_mut(l) {
                layer.shapes.push(c);
            }
        }
        Some(tmp)
    }

    #[cfg(test)]
    pub fn convert_to_bitmap(&mut self, dpi: f64, transparent: bool) {
        self.convert_to_bitmap_with(&crate::bitmap_modes::ConvertOptions {
            dpi,
            transparent,
            ..Default::default()
        });
    }

    /// The area Convert to Bitmap renders, the whole of what the
    /// selection draws: a drop shadow reaches past the objects' box and
    /// was cut off at it (#2351), and so did a thick outline, its outer
    /// half or all of it (#2369), and a Gaussian blur, a glow or an outer
    /// shadow at the edge of the box with a transparent background
    /// (#4979). The dialog works its size out from it.
    pub fn convert_to_bitmap_area(&self) -> Option<Rect> {
        let shapes = self.selected_shapes();
        self.selection_bounds().map(|b| {
            shapes
                .iter()
                .filter_map(|s| shadow_reach(s, Affine::IDENTITY))
                .chain(
                    shapes
                        .iter()
                        .filter_map(|s| outline_area(s, Affine::IDENTITY)),
                )
                .chain(shapes.iter().filter_map(|s| {
                    let r = effects_reach(s);
                    (s.visible && r > 0.0).then(|| self.visual_bounds(s).inflate(r, r))
                }))
                .chain(
                    shapes
                        .iter()
                        .filter_map(|s| picture_reach(s, Affine::IDENTITY)),
                )
                .fold(b, |a, r| a.union(r))
        })
    }

    /// Image > Convert to Bitmap: the selection becomes one bitmap with
    /// the dialog's resolution, colour mode, dithering, anti-aliasing,
    /// background and overprint, in one undo step.
    pub fn convert_to_bitmap_with(&mut self, o: &crate::bitmap_modes::ConvertOptions) {
        let shapes = self.selected_shapes();
        let Some(layer) = self.active_layer() else {
            return;
        };
        let dpi = if o.dpi.is_finite() {
            o.dpi.clamp(36.0, 2400.0)
        } else {
            300.0
        };
        let Some(area) = self.convert_to_bitmap_area() else {
            return;
        };
        let dpi = convert_dpi(area, dpi, o.mode);
        let Some(tmp) = self.selection_alone(area) else {
            return;
        };
        let Some((png, w, h)) = render_alone_png(&tmp, dpi, o.keeps_transparency(), o.anti_alias)
        else {
            return;
        };
        let bounds = area;
        // The colour mode asked for (#1777): a grayscale picture is stored
        // as a grayscale PNG; a CMYK one shows its pixels as the inks
        // print them and is marked CMYK, as Image > Mode > CMYK does
        // (#1254).
        use crate::bitmap_modes::ConvertMode;
        let mut inks = None;
        let png = match o.mode {
            ConvertMode::Rgb => png,
            mode => match crate::bitmap_fx::decode(&png).and_then(|img| match mode {
                // A CMYK bitmap keeps the inks the objects print with
                // beside its screen pixels, and shows the pixels those
                // inks print: taken back from the screen pixels, a red of
                // C0 M100 Y100 came out C2 M99 Y96 (#2381).
                ConvertMode::Cmyk => match ink_planes(&tmp, dpi, o.anti_alias, w, h)
                    .and_then(|planes| cmyk_picture(&img, planes))
                {
                    Some((png, planes)) => {
                        inks = Some(Box::new(tracedraw_core::picture_inks::PictureInks::cmyk(
                            &png,
                            planes.into(),
                        )));
                        Some(png)
                    }
                    None => crate::bitmap_fx::encode(&crate::bitmap_fx::through_cmyk(&img)),
                },
                ConvertMode::Grayscale => {
                    crate::bitmap_fx::encode_gray(&crate::bitmap_modes::convert_pixels(&img, o))
                }
                // Indexed: a PNG with a palette (#2607), also with a
                // see-through background, whose soft edges made it RGB
                // (#3504).
                ConvertMode::Paletted => {
                    let out = crate::bitmap_modes::convert_pixels(&img, o);
                    crate::bitmap_fx::encode_indexed_fitted(&out)
                }
                // Black and white: a 1-bit bitmap (#2922).
                ConvertMode::BlackWhite => {
                    crate::bitmap_fx::encode_bw(&crate::bitmap_modes::convert_pixels(&img, o))
                }
                _ => crate::bitmap_fx::encode(&crate::bitmap_modes::convert_pixels(&img, o)),
            }) {
                Some(p) => p,
                None => return,
            },
        };
        let id = self.engine.new_shape_id();
        let mut bitmap = Shape::new(
            id,
            ShapeKind::Bitmap {
                rect: bounds,
                width_px: w,
                height_px: h,
                png: png.into(),
                fx: None,
            },
        );
        bitmap.fill = Fill::None;
        bitmap.stroke = None;
        bitmap.overprint_fill = o.overprint_black;
        bitmap.cmyk_bitmap = o.mode == ConvertMode::Cmyk;
        bitmap.picture_inks = inks;
        let ids: Vec<ShapeId> = shapes.iter().map(|s| s.id).collect();
        let mut cmds = vec![
            Command::DeleteShapes {
                shapes: ids.clone(),
            },
            Command::AddShape {
                layer,
                shape: bitmap,
            },
        ];
        // The picture takes the place of the topmost object it was made
        // of, not the top of the layer: put there, its shadow covered the
        // objects that were above the selection (#2220).
        if let Some((at_layer, index)) = self.stack_place_of(&ids) {
            cmds.push(Command::Reorder {
                shape: id,
                layer: at_layer,
                index,
            });
        }
        if let Err(e) = self.engine.run_batch("Convert to Bitmap", &cmds) {
            self.status = e.to_string();
        }
        self.selection = vec![id];
    }

    /// Object > Flatten Transparency: the selected objects become one
    /// opaque bitmap of how they look over what lies beneath them (at 300
    /// dpi, shaped like them), in their place in the stack; the objects
    /// beneath stay. One undo step. For printers and files that cannot mix
    /// transparency.
    pub fn flatten_transparency(&mut self) {
        let shapes = self.selected_shapes();
        let Some(layer) = self.active_layer() else {
            return;
        };
        let Some(area) = self.convert_to_bitmap_area() else {
            return;
        };
        let Some(alone) = self.selection_alone(area) else {
            return;
        };
        let ids: Vec<ShapeId> = shapes.iter().map(|s| s.id).collect();
        // What lies beneath: the objects on the page's visible layers
        // below the topmost selected one, with the selection on top.
        let doc = self.doc();
        let tops: Vec<ShapeId> = ids
            .iter()
            .map(|id| doc.ancestors(*id).first().copied().unwrap_or(*id))
            .collect();
        let mut tmp = alone.clone();
        let l = tmp.pages[0].layers[0].id;
        let mut beneath = Vec::new();
        let mut below_top = Vec::new();
        for lay in self.page_layers() {
            for sh in &lay.shapes {
                if tops.contains(&sh.id) {
                    beneath.append(&mut below_top);
                } else if lay.visible {
                    below_top.push(sh.clone());
                }
            }
        }
        let dpi = 300.0;
        if let Ok(tl) = tmp.layer_mut(l) {
            let mut all: Vec<Shape> = beneath
                .into_iter()
                .filter(|s| self.visual_bounds(s).overlaps(area))
                .map(|mut c| {
                    c.transform_by(Affine::translate((-area.x0, -area.y0)));
                    c
                })
                .collect();
            all.append(&mut tl.shapes);
            tl.shapes = all;
        }
        let Some((whole, w, h)) = render_alone_png(&tmp, dpi, false, true) else {
            return;
        };
        // The selection's shape: drawn alone without its transparency.
        let mut solid = alone;
        for lay in &mut solid.pages[0].layers {
            for sh in &mut lay.shapes {
                sh.opacity = 1.0;
                sh.effects
                    .retain(|e| !matches!(e, Effect::Transparency { .. }));
            }
        }
        let Some((mask, _, _)) = render_alone_png(&solid, dpi, true, true) else {
            return;
        };
        let (Some(mut img), Some(mask)) = (
            crate::bitmap_fx::decode(&whole),
            crate::bitmap_fx::decode(&mask),
        ) else {
            return;
        };
        if img.dimensions() != mask.dimensions() {
            return;
        }
        // Only where the selection draws.
        for (px, m) in img.pixels_mut().zip(mask.pixels()) {
            px.0[3] = m.0[3];
        }
        let Some(png) = crate::bitmap_fx::encode(&img) else {
            return;
        };
        let id = self.engine.new_shape_id();
        let mut bitmap = Shape::new(
            id,
            ShapeKind::Bitmap {
                rect: area,
                width_px: w,
                height_px: h,
                png: png.into(),
                fx: None,
            },
        );
        bitmap.fill = Fill::None;
        bitmap.stroke = None;
        let mut cmds = vec![
            Command::DeleteShapes {
                shapes: ids.clone(),
            },
            Command::AddShape {
                layer,
                shape: bitmap,
            },
        ];
        if let Some((at_layer, index)) = self.stack_place_of(&ids) {
            cmds.push(Command::Reorder {
                shape: id,
                layer: at_layer,
                index,
            });
        }
        if let Err(e) = self.engine.run_batch("Flatten Transparency", &cmds) {
            self.status = e.to_string();
            return;
        }
        self.selection = vec![id];
    }

    /// Where an object that replaces `ids` goes in the stack: the layer of
    /// the topmost of them (each counted by its object on the layer, the
    /// group or clip frame it is in), at the place it has once `ids` are
    /// deleted: above the objects that stay under it. `None` when none of
    /// them is on the current page.
    fn stack_place_of(&self, ids: &[ShapeId]) -> Option<(tracedraw_core::LayerId, usize)> {
        let doc = self.doc();
        let tops: Vec<ShapeId> = ids
            .iter()
            .map(|id| doc.ancestors(*id).first().copied().unwrap_or(*id))
            .collect();
        let mut best: Option<(usize, usize)> = None;
        let layers = self.page_layers();
        for (li, l) in layers.iter().enumerate() {
            for (i, s) in l.shapes.iter().enumerate() {
                if tops.contains(&s.id) {
                    best = Some((li, i));
                }
            }
        }
        let (li, i) = best?;
        let l = layers.get(li)?;
        let top = l.shapes.get(i)?;
        // The objects that stay below it; the top object itself stays
        // too when only some of its contents were taken.
        let below = l
            .shapes
            .iter()
            .take(i)
            .filter(|s| !ids.contains(&s.id))
            .count();
        let stays = usize::from(!ids.contains(&top.id));
        Some((l.id, below + stays))
    }

    /// Object > Create > Pattern Fill: the selection becomes a bitmap pattern
    /// tile, set as the default fill for new objects.
    pub fn create_pattern_from_selection(&mut self) {
        let Some((png, width_px, height_px, bounds)) = self.render_selection_png(300.0, true)
        else {
            return;
        };
        let fill = Fill::Pattern(tracedraw_core::style::Pattern::Bitmap {
            png: png.into(),
            width_px,
            height_px,
            size_mm: bounds.width().max(0.1),
            placement: tracedraw_core::style::PatternPlacement::with_object(),
        });
        self.set_default_properties(tracedraw_core::DefaultKind::Graphic, |p| p.fill = fill);
        self.status = tr("status.pattern_created");
    }

    // ----- tracing ---------------------------------------------------------------------

    /// Image > Trace > Automatic: the preset and choices of Options > Global >
    /// Bitmap Tracing.
    pub fn quick_trace(&mut self) {
        let prefs = &self.settings.tracing;
        let preset = prefs.quick_preset;
        let settings = prefs.settings(preset);
        self.trace_bitmaps_in_background(&settings, None);
        self.last_trace = Some((preset, settings));
    }

    /// Image > Trace > Quick Silhouette Trace (#4720): for each selected
    /// picture with see-through pixels, one black curve covering exactly
    /// what shows (its holes open), laid just above the picture and
    /// selected, so an outline or a contour can go round it. One undo
    /// step; pictures without transparency are left alone and the status
    /// line says so.
    pub fn quick_silhouette_trace(&mut self) {
        let mut cmds = Vec::new();
        let mut made = Vec::new();
        for s in self.selected_shapes() {
            let ShapeKind::Bitmap { rect, png, .. } = &s.kind else {
                continue;
            };
            let Some(blocky) = tracedraw_core::alpha_outline::opaque_outline(png, *rect) else {
                continue;
            };
            // Traced as Line Art traces a black shape on white, smooth
            // and with few nodes (#4911): the pixel outline stepped
            // along every edge. That outline stays when the trace gives
            // nothing.
            let path = smooth_silhouette(png, *rect).unwrap_or(blocky);
            let id = self.engine.new_shape_id();
            let mut curve = Shape::new(id, ShapeKind::Path { path, closed: true });
            curve.transform = s.transform;
            curve.fill = Fill::Solid(tracedraw_core::Color::BLACK);
            curve.stroke = None;
            curve.name = Some(tr("trace.silhouette_name"));
            match self.doc().shape(s.id).map(|(l, _)| l.id) {
                Ok(layer) => {
                    cmds.push(Command::AddShape { layer, shape: curve });
                    cmds.push(Command::OrderRelative {
                        shapes: vec![id],
                        reference: s.id,
                        in_front: true,
                    });
                }
                Err(_) => {
                    let Some(layer) = self.active_layer() else {
                        continue;
                    };
                    cmds.push(Command::AddShape { layer, shape: curve });
                }
            }
            made.push(id);
        }
        if made.is_empty() {
            self.status = tr("trace.silhouette_none");
            return;
        }
        if let Err(e) = self.engine.run_batch("Quick Silhouette Trace", &cmds) {
            self.status = e.to_string();
            return;
        }
        self.select(made);
    }

    /// The Trace dialog on `preset` (Centerline and Outline Trace).
    pub fn open_trace(&mut self, preset: crate::trace::Preset) {
        self.dialog = crate::ui::dialogs::Dialog::Trace(crate::ui::dialogs::TraceState::new(
            preset,
            &self.settings.tracing,
        ));
    }

    /// Repeat Last Trace: the selected bitmaps traced as the last trace
    /// was, without the dialog.
    pub fn repeat_last_trace(&mut self) {
        if let Some((_, settings)) = self.last_trace.clone() {
            self.trace_bitmaps_in_background(&settings, None);
        }
    }

    /// Open Last Trace Settings: the Trace dialog with the last trace's
    /// preset and settings.
    pub fn open_last_trace_settings(&mut self) {
        let Some((preset, settings)) = self.last_trace.clone() else {
            return;
        };
        let st = crate::ui::dialogs::TraceState::with_settings(preset, settings);
        self.dialog = crate::ui::dialogs::Dialog::Trace(st);
    }

    pub fn trace_bitmaps(&mut self, settings: &crate::trace::Settings) {
        self.trace_bitmaps_using(settings, None);
    }

    /// [`trace_bitmaps`](Self::trace_bitmaps) with `ready`, the trace of
    /// one of the bitmaps made already (the dialog's live preview of the
    /// whole picture): that bitmap is not traced again.
    pub fn trace_bitmaps_using(
        &mut self,
        settings: &crate::trace::Settings,
        ready: Option<(ShapeId, std::sync::Arc<Vec<crate::trace::Traced>>, f64)>,
    ) {
        let enlarge = self.settings.tracing.enlarge;
        let mut done = Vec::new();
        for (id, rect, w, h, png) in self.bitmap_shapes() {
            let (traced, stroke_px): (Vec<crate::trace::Traced>, f64) = match &ready {
                Some((rid, t, px)) if *rid == id => (t.as_ref().clone(), *px),
                _ => {
                    let Some(img) = crate::bitmap_fx::decode(&png) else {
                        continue;
                    };
                    // Traced as the dialog's preview traces it (enlarged
                    // first when asked, see `upscale.rs`).
                    crate::trace_preview::trace_placed(&img, settings, enlarge, None)
                        .unwrap_or((Vec::new(), 1.0))
                }
            };
            done.push(crate::trace_job::TracedBitmap {
                shape: id,
                rect,
                w,
                h,
                traced,
                stroke_px,
            });
        }
        self.place_traces(settings, done);
    }

    /// Place the curves of traced bitmaps, one group over each bitmap, as
    /// one undo step ("Trace Bitmap"), and select them. A bitmap gone or
    /// changed meanwhile is left out.
    pub fn place_traces(
        &mut self,
        settings: &crate::trace::Settings,
        done: Vec<crate::trace_job::TracedBitmap>,
    ) {
        if done.is_empty() {
            return;
        }
        let Some(layer) = self.active_layer() else {
            return;
        };
        let mut cmds = Vec::new();
        let mut new_sel = Vec::new();
        for crate::trace_job::TracedBitmap {
            shape: id,
            rect,
            w,
            h,
            traced,
            stroke_px,
        } in done
        {
            let Ok((_, src)) = self.doc().shape(id) else {
                continue;
            };
            let transform = src.transform;
            let engine = &mut self.engine;
            let children = traced_shapes(settings, traced, w, h, rect, stroke_px, &mut || {
                engine.new_shape_id()
            });
            if children.is_empty() {
                continue;
            }
            let gid = self.engine.new_shape_id();
            let mut group = Shape::new(gid, ShapeKind::Group { children });
            group.transform = transform;
            group.name = Some(tr("trace.result_name"));
            cmds.push(Command::AddShape {
                layer,
                shape: group,
            });
            new_sel.push(gid);
            if settings.delete_original {
                cmds.push(Command::DeleteShapes { shapes: vec![id] });
            }
        }
        if !cmds.is_empty() {
            if let Err(e) = self.engine.run_batch("Trace Bitmap", &cmds) {
                self.status = e.to_string();
            }
            self.selection = new_sel;
        }
    }

    // ----- text ------------------------------------------------------------------------

    pub fn text_shapes(&self) -> Vec<Shape> {
        self.selected_shapes()
            .into_iter()
            .filter(|s| matches!(s.kind, ShapeKind::Text { .. }))
            .collect()
    }

    /// Text > Edit Text (Ctrl+Shift+T, the text bar's button, the object's
    /// menu): the Edit Text dialog with the first selected text's
    /// characters (#355). A double click edits the text in place instead.
    pub fn open_edit_text_dialog(&mut self) {
        self.edit_text_chain = None;
        if let Some(s) = self.text_shapes().first() {
            if !matches!(s.kind, ShapeKind::Text { .. }) {
                return;
            }
            self.finish_text();
            // Linked frames: the whole chain's text in one box (#5497).
            if self.settings.edit_text_whole_chain {
                if let Some((head, all)) = self.whole_chain_text(s.id) {
                    let mut s = s.clone();
                    s.id = head;
                    if let ShapeKind::Text { spans, .. } = &mut s.kind {
                        *spans = all;
                    }
                    self.edit_text_chain = Some(head);
                    self.open_edit_text_on(&s);
                    return;
                }
            }
            let s = s.clone();
            self.open_edit_text_on(&s);
        }
    }

    fn open_edit_text_on(&mut self, s: &Shape) {
        {
            let ShapeKind::Text { spans, .. } = &s.kind else {
                return;
            };
            let ink = match &s.fill {
                tracedraw_core::Fill::Solid(c) => Some(*c),
                _ => None,
            };
            self.dialog = crate::ui::dialogs::Dialog::EditText {
                shape: s.id,
                text: tracedraw_core::spans_text(spans),
                spans: spans.clone(),
                ink,
                align: match &s.kind {
                    ShapeKind::Text { align, .. } => *align,
                    _ => Default::default(),
                },
            };
            // Editing a text puts the properties docker into its text
            // mode, as the property panel does for the object being
            // edited, with the character section open.
            self.show_dockers = true;
            self.docker_tab = crate::app::DockerTab::Properties;
            self.settings.properties_closed.retain(|s| s != "character");
        }
    }

    /// The text object `id` gets the characters `text`, as one undo step
    /// ("Edit Text"): the characters before and after the part that
    /// changed keep their own formatting, and the new part takes the
    /// formatting of the character before it.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn set_text_content(&mut self, id: ShapeId, text: &str) {
        let Some(ShapeKind::Text { spans, .. }) = self.doc().find_shape(id).map(|s| s.kind.clone())
        else {
            return;
        };
        let mut spans = spans;
        retext_keeping_styles(&mut spans, text);
        self.set_text_spans(id, spans);
    }

    /// OK in the Edit Text box: its characters and the alignment set in
    /// it (#3270), as one undo step "Edit Text".
    pub fn set_edit_text(
        &mut self,
        id: ShapeId,
        spans: Vec<TextSpan>,
        align: tracedraw_core::TextAlign,
    ) {
        if self.edit_text_chain.take() == Some(id) && self.is_linked_frame(id) {
            self.set_chain_text(id, spans, align);
            return;
        }
        let Some(ShapeKind::Text {
            spans: old,
            origin,
            frame,
            align: old_align,
            para,
            on_path,
        }) = self.doc().find_shape(id).map(|s| s.kind.clone())
        else {
            return;
        };
        if align == old_align {
            self.set_text_spans(id, spans);
            return;
        }
        let spans = tracedraw_core::document::merge_equal_spans(spans);
        let spans = if spans.is_empty() { old } else { spans };
        let kind = ShapeKind::Text {
            spans,
            origin,
            frame,
            align,
            para,
            on_path,
        };
        if let Err(e) = self
            .engine
            .run_with_label(&Command::SetShapeKind { shape: id, kind }, "Edit Text")
        {
            self.status = e.to_string();
        }
    }

    /// The text object `id` gets the characters and formatting `spans`,
    /// as one undo step ("Edit Text", #2366); nothing when they are the
    /// same.
    pub fn set_text_spans(&mut self, id: ShapeId, spans: Vec<TextSpan>) {
        let Some(ShapeKind::Text {
            spans: old,
            origin,
            frame,
            align,
            para,
            on_path,
        }) = self.doc().find_shape(id).map(|s| s.kind.clone())
        else {
            return;
        };
        let spans = tracedraw_core::document::merge_equal_spans(spans);
        if spans.is_empty() || tracedraw_core::document::merge_equal_spans(old) == spans {
            return;
        }
        let kind = ShapeKind::Text {
            spans,
            origin,
            frame,
            align,
            para,
            on_path,
        };
        if let Err(e) = self
            .engine
            .run_with_label(&Command::SetShapeKind { shape: id, kind }, "Edit Text")
        {
            self.status = e.to_string();
            return;
        }
        if self.is_linked_frame(id) {
            self.reflow_chain(id);
        }
    }

    /// A double click on a text: start in-place editing of the selected text.
    pub fn edit_selected_text(&mut self) {
        if let Some(s) = self.text_shapes().first() {
            let id = s.id;
            self.set_tool(crate::tools::Tool::Text);
            self.begin_text_edit(id);
        }
    }

    /// Insert a string at the caret of the text being edited.
    pub fn insert_text(&mut self, code: &str) {
        if self.text_edit.is_some() {
            self.text_insert(code);
        }
    }

    /// Text > Convert: artistic to paragraph text or back. The letters stay
    /// where they were: the new text is moved so its first letter lands
    /// on the old one's place, in the text's own space. A frame is as
    /// large as the text's own box (not its box on the page, which a
    /// turned, scaled or moved text no longer matches) plus 2 mm; the
    /// frame's place came from the box on the page and moved texts that
    /// had a transform of their own away (#1238).
    pub fn toggle_text_kind(&mut self) {
        use tracedraw_core::document::text_glyph_layout;
        // The pen position of the first glyph, in the text's own space.
        let first_letter = |kind: &ShapeKind| {
            text_glyph_layout(kind)
                .and_then(|l| l.glyphs.first().map(|g| g.transform * Point::ZERO))
        };
        // Every selected text in one undo step (#6486): sixteen lines
        // made paragraph text took sixteen Undos to bring back.
        let mut cmds = Vec::new();
        for s in self.text_shapes() {
            let ShapeKind::Text {
                spans,
                origin,
                frame,
                align,
                para,
                on_path,
            } = s.kind.clone()
            else {
                continue;
            };
            // Out of its frame a paragraph text keeps the lines the frame
            // gave it (#6901): it ran on in one long line.
            let spans = match frame {
                Some(_) => tracedraw_core::document::spans_broken_at_wrapped_lines(&s.kind)
                    .unwrap_or(spans),
                None => spans,
            };
            let local = s.local_path().bounding_box();
            let local = if local.width().is_finite() && local.height().is_finite() {
                local
            } else {
                Rect::from_origin_size(origin, (0.0, 0.0))
            };
            let new_frame = match frame {
                Some(_) => None,
                None => {
                    // The frame height must be at least the typographic line
                    // height (including leading), not just the glyph bounding
                    // box.  When the frame is shorter than the text flow the
                    // layout marks the text as overflowed and disables
                    // vertical alignment, even though a single line fits
                    // visually.  Compute the line height for the first span.
                    const MM_PER_PT: f64 = 25.4 / 72.0;
                    let size_pt = spans.first().map(|s| s.size_pt).unwrap_or(12.0);
                    let line_mm = match para.leading_unit {
                        LeadingUnit::PercentCharHeight => {
                            para.leading_pct / 100.0 * size_pt * 1.2 * MM_PER_PT
                        }
                        LeadingUnit::Points => para.leading_pct * MM_PER_PT,
                        LeadingUnit::PercentPointSize => {
                            para.leading_pct / 100.0 * size_pt * MM_PER_PT
                        }
                    };
                    let width = local.width().max(10.0) + 2.0;
                    // As tall as the lines laid out in it: from the top of
                    // the first line to the bottom of the last (its
                    // descent), no empty band under the text; the glyph
                    // box plus a line of room left one.
                    let fitted = (!para.vertical && on_path.is_none())
                        .then(|| text_flow_height(&spans, width, align, &para))
                        .flatten();
                    let height =
                        fitted.unwrap_or_else(|| local.height().max(line_mm).max(5.0) + 2.0);
                    Some(Size::new(width, height))
                }
            };
            // A first guess from the box, then the first letter's place.
            let guess = match (frame, new_frame) {
                (None, Some(f)) => Point::new(local.x0, local.y1 + 1.0 - f.height),
                (Some(_), None) => Point::new(
                    local.x0,
                    local.y1
                        - spans
                            .first()
                            .map(|s| s.size_pt * 25.4 / 72.0)
                            .unwrap_or(5.0),
                ),
                _ => origin,
            };
            let make = |origin: Point| ShapeKind::Text {
                spans: spans.clone(),
                origin,
                frame: new_frame,
                align,
                para: para.clone(),
                on_path: on_path.clone(),
            };
            let new_origin = match (first_letter(&s.kind), first_letter(&make(guess))) {
                (Some(was), Some(now)) => guess + (was - now),
                _ => guess,
            };
            cmds.push(Command::SetShapeKind {
                shape: s.id,
                kind: make(new_origin),
            });
        }
        if cmds.len() == 1 {
            self.run(cmds.remove(0));
        } else if !cmds.is_empty() {
            if let Err(e) = self.engine.run_batch("Convert Text", &cmds) {
                self.status = e.to_string();
            }
        }
    }

    /// The selected texts Join Lines into Paragraph takes: artistic text,
    /// not on a path nor vertical, at least two.
    pub fn joinable_text_lines(&self) -> Vec<Shape> {
        let lines: Vec<Shape> = self
            .text_shapes()
            .into_iter()
            .filter(|s| {
                matches!(&s.kind, ShapeKind::Text { frame: None, on_path: None, para, .. }
                    if !para.vertical)
            })
            .collect();
        if lines.len() < 2 {
            Vec::new()
        } else {
            lines
        }
    }

    /// Text > Join Lines into Paragraph (#599): the selected lines of
    /// artistic text (a PDF's text comes one object per line) become one
    /// paragraph text in a frame as wide as the widest line, the lines in
    /// reading order (top to bottom) joined by spaces, so typing flows the
    /// words on to the next lines. The first baseline stays where it was
    /// and the lines keep their spacing (the usual distance between their
    /// baselines, in points); a gap of more than half again as much starts
    /// a new paragraph. The lines must be turned and sized alike. One undo
    /// step; the paragraph comes out selected.
    pub fn join_text_lines(&mut self) {
        use tracedraw_core::document::text_outline::TextRequest;
        let lines = self.joinable_text_lines();
        let Some(first) = lines.first() else {
            return;
        };
        let doc = self.doc();
        let parent = doc.parent_transform(first.id).unwrap_or(Affine::IDENTITY);
        let base = first.transform;
        let linear = |a: Affine| {
            let c = a.as_coeffs();
            [c[0], c[1], c[2], c[3]]
        };
        let alike = |a: Affine, b: Affine| {
            let (a, b) = (linear(a), linear(b));
            let scale = a.iter().fold(1e-9_f64, |m, v| m.max(v.abs()));
            a.iter().zip(b).all(|(x, y)| (x - y).abs() <= scale * 1e-6)
        };
        let to_base = base.inverse();
        // Each line in the first line's own space: where its first
        // baseline starts, its right end, and its text.
        struct Line {
            start: Point,
            right: f64,
            spans: Vec<TextSpan>,
        }
        let mut found: Vec<Line> = Vec::new();
        for s in &lines {
            let same_parent = doc
                .parent_transform(s.id)
                .is_some_and(|p| (p.as_coeffs()) == parent.as_coeffs());
            if !same_parent || !alike(s.transform, base) {
                self.status = tr("status.join_lines_unlike");
                return;
            }
            let Some((layout, to_parent)) =
                crate::text_editing::layout_of_text_shape(s, Affine::IDENTITY)
            else {
                continue;
            };
            let Some(&(bx, by)) = layout.baselines.first() else {
                continue;
            };
            let ShapeKind::Text { spans, .. } = &s.kind else {
                continue;
            };
            let m = to_base * to_parent;
            found.push(Line {
                start: m * Point::new(bx, by),
                right: (m * Point::new(layout.bounds.x1, by)).x,
                spans: spans.clone(),
            });
        }
        if found.len() < 2 {
            return;
        }
        found.sort_by(|a, b| {
            b.start
                .y
                .total_cmp(&a.start.y)
                .then(a.start.x.total_cmp(&b.start.x))
        });
        let gaps: Vec<f64> = found
            .windows(2)
            .map(|w| w[0].start.y - w[1].start.y)
            .filter(|g| *g > 1e-6)
            .collect();
        let mut sorted = gaps.clone();
        sorted.sort_by(f64::total_cmp);
        let size_mm = found[0]
            .spans
            .first()
            .map(|s| s.size_pt * tracedraw_text::PT_MM)
            .unwrap_or(5.0);
        let leading = sorted
            .get(sorted.len() / 2)
            .copied()
            .unwrap_or(size_mm * 1.2);
        let mut spans: Vec<TextSpan> = Vec::new();
        for (i, line) in found.iter().enumerate() {
            if i > 0 {
                let gap = found[i - 1].start.y - line.start.y;
                let sep = if gap > leading * 1.5 { "\n" } else { " " };
                if let Some(last) = spans.last_mut() {
                    if !last.text.ends_with(char::is_whitespace) {
                        last.text.push_str(sep);
                    }
                }
            }
            spans.extend(line.spans.iter().cloned());
        }
        let left = found.iter().map(|l| l.start.x).fold(f64::MAX, f64::min);
        let right = found.iter().map(|l| l.right).fold(f64::MIN, f64::max);
        // A little room so the lines this program measured still fit.
        let width = ((right - left) * 1.02 + 0.5).max(5.0);
        let ShapeKind::Text { align, para, .. } = &first.kind else {
            return;
        };
        let mut para = para.clone();
        para.leading_unit = tracedraw_core::LeadingUnit::Points;
        para.leading_pct = leading / tracedraw_text::PT_MM;
        let top_base = found[0].start.y;
        let low_base = found.iter().map(|l| l.start.y).fold(f64::MAX, f64::min);
        // Room for the lines there are and two more as the text grows.
        let height = (top_base - low_base) + size_mm + leading * 2.0;
        let frame = Size::new(width, height);
        let laid = tracedraw_text::fonts().layout(&TextRequest {
            spans: &spans,
            frame: Some(frame),
            align: *align,
            para: &para,
            on_path: None,
        });
        // The first baseline where the top line's was.
        let (bx, by) = laid.baselines.first().copied().unwrap_or((0.0, -size_mm));
        let origin = Point::new(left - bx, top_base - by - height);
        let kind = ShapeKind::Text {
            spans,
            origin,
            frame: Some(frame),
            align: *align,
            para,
            on_path: None,
        };
        let keep = first.id;
        let rest: Vec<ShapeId> = lines.iter().skip(1).map(|s| s.id).collect();
        let cmds = vec![
            Command::SetShapeKind { shape: keep, kind },
            Command::DeleteShapes { shapes: rest },
        ];
        match self.engine.run_batch("Join Lines into Paragraph", &cmds) {
            Ok(()) => self.selection = vec![keep],
            Err(e) => self.status = e.to_string(),
        }
    }

    pub fn fit_text_to_frame(&mut self) {
        for s in self.text_shapes() {
            if let ShapeKind::Text { frame: Some(_), .. } = &s.kind {
                self.edit_paragraph_style(s.id, |p| p.fit_to_frame = !p.fit_to_frame);
            }
        }
    }

    /// The characters the paragraph settings act on in text `id`: the
    /// selection (or the caret) while it is being edited, else the
    /// characters chosen with the Shape tool; `None`, every paragraph,
    /// when the whole object is selected.
    pub fn paragraph_range(&self, id: ShapeId) -> Option<(usize, usize)> {
        if let Some(te) = &self.text_edit {
            return (te.shape == id).then(|| te.selection());
        }
        // The characters chosen with the Shape tool: from the first to
        // the last (#1662).
        let chosen = self.chosen_chars(id);
        let first = chosen.iter().min()?;
        let last = chosen.iter().max()?;
        Some((*first, last + 1))
    }

    /// The alignment and paragraph style the paragraph controls show for a
    /// text: the paragraph at the caret (the first selected one) while it
    /// is being edited, else its first paragraph. `None` for other shapes.
    pub fn paragraph_style_of(
        &self,
        s: &Shape,
    ) -> Option<(tracedraw_core::TextAlign, tracedraw_core::ParagraphStyle)> {
        let ShapeKind::Text {
            spans, align, para, ..
        } = &s.kind
        else {
            return None;
        };
        let index = self.paragraph_range(s.id).map_or(0, |(a, _)| {
            tracedraw_core::paragraphs::paragraph_of(spans, a)
        });
        let f = tracedraw_core::paragraphs::paragraph_format(spans, *align, para, index);
        let mut p = para.clone();
        let a = f.apply_to(&mut p);
        Some((a, p))
    }

    /// Give text `id` the paragraph style `para`, as edited from what
    /// [`App::paragraph_style_of`] showed: the frame settings (columns,
    /// fitting, baseline grid, vertical alignment, background) go to the
    /// object, the paragraph settings that changed to the paragraphs of
    /// [`App::paragraph_range`] (each keeps the others). One undo step.
    pub fn set_paragraph_style(&mut self, id: ShapeId, para: tracedraw_core::ParagraphStyle) {
        let Some(s) = self.doc().find_shape(id).cloned() else {
            return;
        };
        let Some((align, old)) = self.paragraph_style_of(&s) else {
            return;
        };
        let mut kind = s.kind.clone();
        if let ShapeKind::Text { para: own, .. } = &mut kind {
            own.columns = para.columns;
            own.gutter = para.gutter;
            own.column_widths = para.column_widths.clone();
            own.column_gutters = para.column_gutters.clone();
            own.columns_right_to_left = para.columns_right_to_left;
            own.fit_to_frame = para.fit_to_frame;
            own.type_block = para.type_block;
            own.baseline_grid_mm = para.baseline_grid_mm;
            own.vertical_align = para.vertical_align;
            own.vertical = para.vertical;
            own.vertical_columns = para.vertical_columns;
            own.frame_fill = para.frame_fill.clone();
        }
        let before = tracedraw_core::ParagraphFormat::of(align, &old);
        let after = tracedraw_core::ParagraphFormat::of(align, &para);
        if before != after {
            tracedraw_core::paragraphs::edit_paragraph_formats(
                &mut kind,
                self.paragraph_range(id),
                |f| f.take_changes(&before, &after),
            );
        }
        if kind != s.kind {
            self.run(Command::SetShapeKind { shape: id, kind });
        }
    }

    /// Change the paragraph style of text `id` with `f`, starting from
    /// what [`App::paragraph_style_of`] shows (see
    /// [`App::set_paragraph_style`]).
    pub fn edit_paragraph_style(
        &mut self,
        id: ShapeId,
        f: impl FnOnce(&mut tracedraw_core::ParagraphStyle),
    ) {
        let Some(s) = self.doc().find_shape(id).cloned() else {
            return;
        };
        let Some((_, mut p)) = self.paragraph_style_of(&s) else {
            return;
        };
        f(&mut p);
        self.set_paragraph_style(id, p);
    }

    /// Text > Bullets On/Off (Ctrl+Shift+L, #3593): bullets on or off for
    /// the paragraphs at the caret of the paragraph text being edited,
    /// else for every paragraph of the selected paragraph text. On when
    /// the first of them has none, off when it has them. The bullet
    /// itself stays as it was set (its character, font, size, indent), so
    /// a text with a bullet of its own gets it back, and one that never
    /// had one gets the default bullet. Nothing happens without paragraph
    /// text.
    /// Whether the paragraphs Text > Bullets On/Off would change have
    /// bullets now: its menu row says Remove Bullets or Add Bullets
    /// (#4570). `None` with no paragraph text to change.
    pub fn bullets_shown(&self) -> Option<bool> {
        let first = match &self.text_edit {
            Some(te) => self.doc().find_shape(te.shape).cloned(),
            None => self.selected_shapes().into_iter().next(),
        }
        .filter(|s| matches!(s.kind, ShapeKind::Text { frame: Some(_), .. }))?;
        Some(
            self.paragraph_style_of(&first)
                .is_some_and(|(_, p)| p.bullets),
        )
    }

    pub fn toggle_bullets(&mut self) {
        let targets: Vec<Shape> = match &self.text_edit {
            Some(te) => self
                .doc()
                .find_shape(te.shape)
                .cloned()
                .into_iter()
                .collect(),
            None => self.selected_shapes(),
        }
        .into_iter()
        .filter(|s| matches!(s.kind, ShapeKind::Text { frame: Some(_), .. }))
        .collect();
        let Some(first) = targets.first() else {
            return;
        };
        let on = !self
            .paragraph_style_of(first)
            .is_some_and(|(_, p)| p.bullets);
        for s in targets {
            self.edit_paragraph_style(s.id, |p| p.bullets = on);
        }
    }

    /// Text > Increase List Level and Decrease List Level (#3685): the
    /// paragraphs with bullets at the caret of the paragraph text being
    /// edited, else every paragraph with bullets of the selected
    /// paragraph text, go one list level deeper or back up, each from its
    /// own level. A number takes the next numbering of 1, a, i and a
    /// symbol the next plain bullet, so the levels show apart.
    pub fn change_list_level(&mut self, deeper: bool) {
        let targets: Vec<Shape> = match &self.text_edit {
            Some(te) => self
                .doc()
                .find_shape(te.shape)
                .cloned()
                .into_iter()
                .collect(),
            None => self.selected_shapes(),
        }
        .into_iter()
        .filter(|s| matches!(s.kind, ShapeKind::Text { frame: Some(_), .. }))
        .collect();
        for s in targets {
            let range = self.paragraph_range(s.id);
            let mut kind = s.kind.clone();
            tracedraw_core::paragraphs::edit_paragraph_formats(&mut kind, range, |f| {
                if f.bullets {
                    f.bullet.change_level(&mut f.bullet_char, deeper);
                }
            });
            if kind != s.kind {
                self.run(Command::SetShapeKind { shape: s.id, kind });
            }
        }
    }

    /// The vertical alignment the text property bar shows (#3543): that
    /// of the first paragraph text in a frame among the text being edited
    /// or the selected texts; `None` with no such text.
    pub fn frame_text_vertical_align(&self) -> Option<tracedraw_core::VerticalAlign> {
        if self.table_edit.is_some() {
            return self.active_cell_vertical_align();
        }
        self.hyphenation_targets().iter().find_map(|id| {
            match &self.doc().find_shape(*id)?.kind {
                ShapeKind::Text {
                    frame: Some(_),
                    para,
                    ..
                } => Some(para.vertical_align),
                _ => None,
            }
        })
    }

    /// Set the vertical alignment in the frame of the text being edited,
    /// or of every selected paragraph text, from the text property bar
    /// (#3543), as the Text docker does for one text. One undo step.
    pub fn set_frame_text_vertical_align(&mut self, v: tracedraw_core::VerticalAlign) {
        // Table cells being edited: theirs (#3859).
        if self.table_edit.is_some() {
            self.set_cells_vertical_align(v);
            return;
        }
        let mut cmds = Vec::new();
        for id in self.hyphenation_targets() {
            let Some(s) = self.doc().find_shape(id) else {
                continue;
            };
            let mut kind = s.kind.clone();
            if let ShapeKind::Text {
                frame: Some(_),
                para,
                ..
            } = &mut kind
            {
                if para.vertical_align != v {
                    para.vertical_align = v;
                    cmds.push(Command::SetShapeKind { shape: id, kind });
                }
            }
        }
        if cmds.is_empty() {
            return;
        }
        if let Err(e) = self.engine.run_batch("Vertical Alignment", &cmds) {
            self.status = format!("Vertical Alignment: {e}");
        }
    }

    /// The texts Text > Use Hyphenation acts on: the one being edited,
    /// else the selected ones.
    fn hyphenation_targets(&self) -> Vec<ShapeId> {
        if let Some(te) = &self.text_edit {
            return vec![te.shape];
        }
        self.selected_shapes()
            .iter()
            .filter(|s| matches!(s.kind, ShapeKind::Text { .. }))
            .map(|s| s.id)
            .collect()
    }

    /// Whether Text > Use Hyphenation shows checked: the text being
    /// edited, or every selected text, hyphenates; with no text, whether
    /// new text does (#470).
    pub fn uses_hyphenation(&self) -> bool {
        let ids = self.hyphenation_targets();
        if ids.is_empty() {
            return self.text_hyphenation;
        }
        ids.iter().all(|id| {
            self.doc()
                .find_shape(*id)
                .and_then(|s| self.paragraph_style_of(s))
                .is_some_and(|(_, p)| p.hyphenate)
        })
    }

    /// Text > Use Hyphenation: the selected texts hyphenate (or stop, when
    /// they all did), as in the reference program; before, only text made
    /// afterwards did, so turning it on for a selected text changed
    /// nothing (#255). While a text is edited it is that text's setting
    /// (#470); with no text selected, the setting new text takes.
    pub fn toggle_use_hyphenation(&mut self) {
        let ids = self.hyphenation_targets();
        if ids.is_empty() {
            self.text_hyphenation = !self.text_hyphenation;
            return;
        }
        let on = !self.uses_hyphenation();
        for id in ids {
            self.edit_paragraph_style(id, |p| p.hyphenate = on);
        }
    }

    /// Whether any selected object wraps paragraph text, and the wrap
    /// style of the first one.
    pub fn wrap_state(&self) -> (bool, tracedraw_core::TextWrap) {
        *self.from_selection("wrap_state", |shapes| {
            (
                shapes.iter().any(|s| s.wrap_text),
                shapes.first().map(|s| s.wrap_style).unwrap_or_default(),
            )
        })
    }

    /// Wrap paragraph text around the selected objects with this style,
    /// keeping the offset of the first one.
    pub fn set_wrap_style(
        &mut self,
        mode: tracedraw_core::WrapMode,
        side: tracedraw_core::WrapSide,
    ) {
        let (_, current) = self.wrap_state();
        let style = tracedraw_core::TextWrap {
            mode,
            side,
            ..current
        };
        let shapes = self.selection.clone();
        self.run(Command::SetWrapStyle { shapes, style });
    }

    /// Wrap paragraph text around the selected objects this far from them
    /// (mm), keeping the style of the first one.
    pub fn set_wrap_offset(&mut self, offset: f64) {
        let (_, current) = self.wrap_state();
        let style = tracedraw_core::TextWrap {
            offset: offset.max(0.0),
            ..current
        };
        let shapes = self.selection.clone();
        self.run(Command::SetWrapStyle { shapes, style });
    }

    /// Align the paragraphs of the selected text: those of the selection
    /// while a text is edited, else every paragraph of every selected
    /// text object. One undo step.
    pub fn apply_text_align(&mut self, a: tracedraw_core::TextAlign) {
        self.text_align = a;
        // Table cells being edited: their text lines up in the cells
        // (#6172); the buttons left them as they were.
        if self.table_edit.is_some() {
            self.set_cells_align(a);
            return;
        }
        let doc = self.doc();
        let mut cmds: Vec<Command> = Vec::new();
        for s in self
            .selected_shapes()
            .iter()
            .filter(|s| matches!(s.kind, ShapeKind::Text { .. }))
        {
            let mut kind = s.kind.clone();
            // Text typed at a point lines up as a whole; paragraph text
            // takes the alignment in the paragraphs at the caret.
            let point_text = matches!(
                &s.kind,
                ShapeKind::Text {
                    frame: None,
                    on_path: None,
                    ..
                }
            );
            let range = if point_text {
                None
            } else {
                self.paragraph_range(s.id)
            };
            tracedraw_core::paragraphs::edit_paragraph_formats(&mut kind, range, |f| f.align = a);
            if kind == s.kind {
                continue;
            }
            // Text typed at a point lines up about that point, so a new
            // alignment would move it: it moves back so the reference
            // point of the X and Y fields stays where it was. Text in a
            // frame or on a path keeps its frame or path; its lines
            // realign inside.
            let shift = if point_text {
                let before = s.bounds();
                let mut after = s.clone();
                after.kind = kind.clone();
                let after = after.bounds();
                let o = self.object_origin;
                let d = crate::ui::propbar::origin_point(before, o)
                    - crate::ui::propbar::origin_point(after, o);
                // The move in the object's parent's space (a group's).
                let parent = doc.parent_transform(s.id).unwrap_or(Affine::IDENTITY);
                let inv = parent.inverse();
                let local = inv * (Point::ZERO + d) - inv * Point::ZERO;
                (local.hypot() > 1e-9 && local.x.is_finite() && local.y.is_finite())
                    .then_some(local)
            } else {
                None
            };
            cmds.push(Command::SetShapeKind { shape: s.id, kind });
            if let Some(v) = shift {
                cmds.push(Command::TransformShapes {
                    shapes: vec![s.id],
                    transform: Affine::translate(v),
                });
            }
        }
        if !cmds.is_empty() {
            if let Err(e) = self.engine.run_batch("Text Alignment", &cmds) {
                self.status = e.to_string();
            }
        }
    }

    /// Text > Fit Text to Path from the menu: a text and a path selected
    /// go together at once; otherwise the next click picks the path.
    pub fn begin_fit_text_to_path(&mut self) {
        // A text being typed is finished first, so it goes on the path as
        // typed and the typing does not carry on into a stale layout.
        self.finish_text();
        let shapes = self.selected_shapes();
        let texts = shapes
            .iter()
            .filter(|s| matches!(s.kind, ShapeKind::Text { .. }))
            .count();
        if texts > 0 && texts < shapes.len() {
            self.fit_text_to_path();
            return;
        }
        self.pending_text_path = true;
        self.status = crate::i18n::tr("status.click_text_path");
    }

    /// The path picked for Fit Text to Path: the selected text goes on it,
    /// or with no text selected a new empty text starts on it, ready to
    /// type. On a closed path the text is centred on the point of the
    /// path nearest to `at` (the click), else on its highest point.
    pub fn fit_text_to_picked_path(&mut self, path_id: ShapeId, at: Option<Point>) {
        self.text_onto_path(path_id, at, false);
    }

    /// [`Self::fit_text_to_picked_path`]; with `begin` a new text on a
    /// closed path begins at `at` instead of being centred there (the
    /// Text tool clicked on the path).
    fn text_onto_path(&mut self, path_id: ShapeId, at: Option<Point>, begin: bool) {
        // Nested paths too (#3864), in page space.
        let Some(curve) = self.doc().shape_on_page(path_id) else {
            return;
        };
        if matches!(curve.kind, ShapeKind::Text { .. }) {
            self.status = crate::i18n::tr("status.click_text_path");
            self.pending_text_path = true;
            return;
        }
        let text = self
            .selected_shapes()
            .iter()
            .find(|s| s.id != path_id && matches!(s.kind, ShapeKind::Text { .. }))
            .map(|s| s.id);
        if let Some(t) = text {
            self.selection = vec![t, path_id];
            self.fit_text_to_path_at(at);
            return;
        }
        self.finish_text();
        self.bar_to_new_text_style();
        let (path, closed) = path_for_text_at(&curve.page_path(), at);
        let (align, offset) = if begin && closed && at.is_some() {
            (tracedraw_core::TextAlign::Left, 0.0)
        } else {
            placement_on(&path, closed, self.text_align)
        };
        let span = TextSpan {
            bold: self.text_bold,
            italic: self.text_italic,
            ..TextSpan::new("", self.text_font.clone(), self.text_size_pt)
        };
        let para = tracedraw_core::ParagraphStyle {
            hyphenate: self.text_hyphenation,
            ..Default::default()
        };
        let clean_rev = self.engine.revision();
        if let Some(id) = self.new_shape(ShapeKind::Text {
            spans: vec![span],
            origin: Point::ZERO,
            frame: None,
            align,
            para,
            on_path: Some(tracedraw_core::TextOnPath {
                path,
                offset,
                distance: 0.0,
                mirror: false,
                ..Default::default()
            }),
        }) {
            self.note_text_path_source(id, path_id);
            self.text_edit = Some(crate::app::TextEdit::at_end(id, 0));
            self.select(vec![id]);
            self.note_fresh_text_edit(id, clean_rev);
        }
    }

    /// Text > Fit Text to Path: select a text and a curve.
    pub fn fit_text_to_path(&mut self) {
        self.fit_text_to_path_at(None);
    }

    /// Fit the selected text to the selected curve; on a closed curve the
    /// text is centred on the point nearest to `at`, else on its highest
    /// point, and as far from the curve as `at` is (as the preview while
    /// picking the curve showed it).
    fn fit_text_to_path_at(&mut self, at: Option<Point>) {
        let shapes = self.selected_shapes();
        let Some(text) = shapes
            .iter()
            .find(|s| matches!(s.kind, ShapeKind::Text { .. }))
        else {
            return;
        };
        let Some(curve) = shapes
            .iter()
            .find(|s| !matches!(s.kind, ShapeKind::Text { .. }))
        else {
            return;
        };
        let Some((kind, transform)) = crate::text_path::fit(text, curve, at) else {
            return;
        };
        // Fitted again just as it was: no step that undoes nothing.
        if kind == text.kind && transform == text.transform {
            self.selection = vec![text.id];
            return;
        }
        let (text_id, curve_id) = (text.id, curve.id);
        let before = self.engine.revision();
        let mut cmds = vec![Command::SetShapeKind {
            shape: text_id,
            kind,
        }];
        // A squeezed text's squeeze went into its letters (#3485): the
        // transform keeps the rest.
        if transform != text.transform {
            cmds.push(Command::TransformShapes {
                shapes: vec![text_id],
                transform: transform * text.transform.inverse(),
            });
        }
        // The text and its path as one group, when the options say so
        // (#4826): both must lie on the same layer, outside any group.
        let group = self.settings.group_text_on_path
            && self.text_and_path_groupable(text_id, curve_id);
        if group {
            cmds.push(Command::Group {
                shapes: vec![curve_id, text_id],
            });
        }
        if let Err(e) = self.engine.run_batch("Fit Text to Path", &cmds) {
            self.status = e.to_string();
        }
        // Where the text came from, for Follow Path (#3571).
        if self.engine.revision() != before {
            self.note_text_path_source(text_id, curve_id);
        }
        let grouped = group
            .then(|| self.doc().top_level_of(text_id))
            .flatten();
        self.selection = vec![grouped.unwrap_or(text_id)];
    }

    /// The fitted text and its path lie on one layer, outside any group,
    /// so Fit Text to Path can group them (#4826).
    fn text_and_path_groupable(&self, text: ShapeId, curve: ShapeId) -> bool {
        let doc = self.doc();
        let (Ok((a, _)), Ok((b, _))) = (doc.shape(text), doc.shape(curve)) else {
            return false;
        };
        a.id == b.id
    }

    /// The path whose outline is at `p` (within 4 screen pixels) that
    /// the Text tool would start a text on: not a text, a picture or a
    /// group.
    pub fn text_tool_path_at(&self, p: Point) -> Option<ShapeId> {
        let tolerance = 4.0 / f64::from(self.view.zoom).max(1e-6);
        let id = self.hit_test(p)?;
        let (_, top) = self.doc().shape(id).ok()?;
        // A path inside a group or a clip frame is reached as it is drawn
        // (#3864): the group itself is not a path.
        let s = if matches!(
            top.kind,
            ShapeKind::Group { .. } | ShapeKind::ClipFrame { .. }
        ) {
            self.leaf_of(id, p)?
        } else {
            top.clone()
        };
        if matches!(
            s.kind,
            ShapeKind::Text { .. }
                | ShapeKind::Bitmap { .. }
                | ShapeKind::Group { .. }
                | ShapeKind::ClipFrame { .. }
        ) {
            return None;
        }
        let path = s.page_path();
        let near = path.segments().any(|seg| {
            kurbo::ParamCurveNearest::nearest(&seg, p, 1e-3).distance_sq <= tolerance * tolerance
        });
        near.then_some(s.id)
    }

    /// With Options > Text > "A Text tool click inside a closed shape
    /// types inside it" on (D#3238), the closed shape whose inside is at
    /// `p`, away from its outline (there the text goes along the path):
    /// the topmost such object on the page, filled or not, that is not a
    /// text, a picture, a group or a clip frame.
    pub fn text_tool_inside_at(&self, p: Point) -> Option<ShapeId> {
        use tracedraw_core::geometry::Shape as _;
        if !self.settings.text_click_inside_shape || self.text_tool_path_at(p).is_some() {
            return None;
        }
        // Over a text a click edits that text.
        if self.hit_test(p).is_some_and(|h| {
            matches!(self.doc().find_shape(h).map(|s| &s.kind), Some(ShapeKind::Text { .. }))
        }) {
            return None;
        }
        let page = self.page_rect();
        let slack = 0.01 * page.width().max(page.height());
        let covers_page = |b: tracedraw_core::geometry::Rect| {
            b.x0 <= page.x0 + slack
                && b.y0 <= page.y0 + slack
                && b.x1 >= page.x1 - slack
                && b.y1 >= page.y1 - slack
        };
        for layer in self.page_layers().iter().rev() {
            if !layer.visible || layer.locked {
                continue;
            }
            for s in layer.shapes.iter().rev() {
                if !s.visible
                    || s.locked
                    || matches!(
                        s.kind,
                        ShapeKind::Text { .. }
                            | ShapeKind::Bitmap { .. }
                            | ShapeKind::Group { .. }
                            | ShapeKind::ClipFrame { .. }
                            | ShapeKind::Table(_)
                    )
                {
                    continue;
                }
                if !s.bounds().contains(p) {
                    continue;
                }
                // A background covering the whole page is no shape to type
                // in (#6749): a click on it starts a plain text as before.
                if covers_page(s.bounds()) {
                    continue;
                }
                let path = s.page_path();
                let closed = path
                    .elements()
                    .iter()
                    .any(|e| matches!(e, tracedraw_core::geometry::PathEl::ClosePath));
                if closed && path.winding(p) != 0 {
                    return Some(s.id);
                }
            }
        }
        None
    }

    /// The Text tool clicked inside a closed shape (D#3238, with the
    /// option on): typing goes on in the text already put inside it, or
    /// in a new paragraph frame the size of the shape whose lines keep
    /// inside its outline, as Put Text Inside Shape makes it. True when
    /// it did.
    pub fn start_text_inside_shape_at(&mut self, p: Point) -> bool {
        let Some(id) = self.text_tool_inside_at(p) else {
            return false;
        };
        let held = self.page_layers().iter().flat_map(|l| l.shapes.iter()).find_map(|s| {
            matches!(&s.kind, ShapeKind::Text { frame: Some(_), para, .. } if para.inside == Some(id))
                .then_some(s.id)
        });
        if let Some(text) = held {
            if self.text_edit.as_ref().is_some_and(|t| t.shape == text) {
                return true;
            }
            if self.text_edit.is_some() {
                self.finish_text();
            }
            self.begin_text_edit(text);
            return true;
        }
        let Some(room) = self.doc().shape_on_page(id).map(|s| {
            use tracedraw_core::geometry::Shape as _;
            s.page_path().bounding_box()
        }) else {
            return false;
        };
        if !(room.width() > 0.0 && room.height() > 0.0) {
            return false;
        }
        self.start_text_in(
            Point::new(room.x0, room.y0),
            Some(tracedraw_core::geometry::Size::new(room.width(), room.height())),
            Some(id),
        );
        true
    }

    /// The Text tool clicked on the outline of a path (not a text): a new
    /// text starts on that path. True when it did.
    pub fn start_text_on_path_at(&mut self, p: Point) -> bool {
        let Some(id) = self.text_tool_path_at(p) else {
            return false;
        };
        self.selection.clear();
        self.text_onto_path(id, Some(p), true);
        true
    }

    /// Text > Straighten Text on text fitted to a path: it comes off the
    /// path, unrotated, where the path's text began.
    pub fn straighten_text(&mut self) {
        for s in self.text_shapes() {
            let ShapeKind::Text {
                spans,
                origin,
                frame,
                align,
                para,
                on_path: Some(_),
            } = s.kind.clone()
            else {
                continue;
            };
            let mut cmds = vec![
                Command::SetShapeKind {
                    shape: s.id,
                    kind: ShapeKind::Text {
                        spans,
                        origin,
                        frame,
                        align,
                        para,
                        on_path: None,
                    },
                },
                Command::TransformShapes {
                    shapes: vec![s.id],
                    transform: Affine::translate(s.bounds().origin().to_vec2())
                        * s.transform.inverse(),
                },
            ];
            cmds.extend(self.effects_as_now(s.id));
            if let Err(e) = self.engine.run_batch("Straighten Text", &cmds) {
                self.status = e.to_string();
            }
        }
    }

    /// Text > Change Case on the selected texts, all of them in one undo
    /// step; texts already in that case are left alone, and when none
    /// changes there is no step to undo. Each text was a step of its own,
    /// and a text already in the case still gave an Undo that did nothing.
    pub fn change_case(&mut self, mode: CaseMode) {
        // Characters selected in the text being edited: only those
        // change (#3762). The whole text changed.
        if let Some(te) = self.text_edit.clone().filter(|te| te.has_selection()) {
            let (from, to) = te.selection();
            let Some(s) = self.doc().find_shape(te.shape).cloned() else {
                return;
            };
            let ShapeKind::Text {
                mut spans,
                origin,
                frame,
                align,
                para,
                on_path,
            } = s.kind
            else {
                return;
            };
            let before = tracedraw_core::spans_text(&spans);
            change_case_in_range(&mut spans, from, to, mode);
            if tracedraw_core::spans_text(&spans) == before {
                return;
            }
            let len = tracedraw_core::spans_char_count(&spans);
            self.run(Command::SetShapeKind {
                shape: s.id,
                kind: ShapeKind::Text {
                    spans,
                    origin,
                    frame,
                    align,
                    para,
                    on_path,
                },
            });
            if let Some(te) = self.text_edit.as_mut() {
                te.caret = te.caret.min(len);
                te.anchor = te.anchor.min(len);
            }
            return;
        }
        let mut cmds = Vec::new();
        for s in self.text_shapes() {
            let ShapeKind::Text {
                mut spans,
                origin,
                frame,
                align,
                para,
                on_path,
            } = s.kind.clone()
            else {
                continue;
            };
            let runs: Vec<&str> = spans.iter().map(|sp| sp.text.as_str()).collect();
            let changed = apply_case_runs(&runs, mode);
            if changed.iter().map(String::as_str).eq(runs.iter().copied()) {
                continue;
            }
            for (sp, text) in spans.iter_mut().zip(changed) {
                sp.text = text;
            }
            cmds.push(Command::SetShapeKind {
                shape: s.id,
                kind: ShapeKind::Text {
                    spans,
                    origin,
                    frame,
                    align,
                    para,
                    on_path,
                },
            });
        }
        match cmds.len() {
            0 => {}
            1 => self.run(cmds.remove(0)),
            _ => {
                if let Err(e) = self.run_batch_keeping_lines("Edit Object", &cmds) {
                    log::warn!("change case: {e}");
                }
            }
        }
    }

    /// Apply the property bar text style (font, size, bold, italic) to
    /// every selected text object (the alignment goes through
    /// [`App::apply_text_align`]).
    pub fn apply_text_style(&mut self) {
        // With table cells selected, their text takes the style.
        if self.table_edit.is_some() {
            self.cells_apply_text_style();
            return;
        }
        // While editing with a selection, only the selected characters
        // change, and only in what the bar changed from the character it
        // shows (a new size keeps the selection's fonts).
        if self.text_edit.as_ref().is_some_and(|te| te.has_selection()) {
            let shown = self.text_span_at_caret();
            // The bar shows the size as seen; the characters keep it before
            // the text's own scale.
            let scale = self
                .text_edit
                .as_ref()
                .map_or(1.0, |te| self.text_scale(te.shape));
            let (font, size, bold, italic, underline) = (
                self.text_font.clone(),
                self.text_size_pt / scale,
                self.text_bold,
                self.text_italic,
                self.text_underline,
            );
            let strike = self.text_strikethrough;
            let differs = |f: &dyn Fn(&TextSpan) -> bool| shown.as_ref().is_none_or(f);
            let set_font = differs(&|s| s.font_family != font);
            let set_size = differs(&|s| ((s.size_pt - size) * scale).abs() > 0.005);
            let set_bold = differs(&|s| s.bold != bold);
            let set_italic = differs(&|s| s.italic != italic);
            let set_underline = differs(&|s| s.underline.is_on() != underline);
            let set_strike = differs(&|s| s.strikethrough.is_on() != strike);
            self.text_apply_style(move |sp| {
                if set_font {
                    sp.font_family = font.clone();
                }
                if set_size {
                    sp.size_pt = size;
                }
                if set_bold {
                    sp.bold = bold;
                }
                if set_italic {
                    sp.italic = italic;
                }
                if set_underline {
                    sp.underline = underline.into();
                }
                if set_strike {
                    sp.strikethrough = strike.into();
                }
            });
            return;
        }
        // While editing with the caret alone in a text that has
        // characters, what the bar changed is kept for the characters
        // typed next there, the rest of the text as it is (#4822).
        if let Some(te) = self.text_edit.as_ref().filter(|te| !te.has_selection()) {
            let caret = te.caret;
            let scale = self.text_scale(te.shape);
            let has_chars = self
                .edit_spans()
                .is_some_and(|sp| sp.iter().any(|s| s.char_count() > 0));
            if has_chars {
                let base = te
                    .typing
                    .as_ref()
                    .filter(|(at, _)| *at == caret)
                    .map(|(_, s)| s.clone())
                    .or_else(|| self.text_span_at_caret());
                if let Some(mut style) = base {
                    style.font_family = self.text_font.clone();
                    if ((style.size_pt * scale) - self.text_size_pt).abs() > 0.005 {
                        style.size_pt = self.text_size_pt / scale;
                    }
                    style.bold = self.text_bold;
                    style.italic = self.text_italic;
                    style.underline = self.text_underline.into();
                    style.strikethrough = self.text_strikethrough.into();
                    if let Some(te) = self.text_edit.as_mut() {
                        te.typing = Some((caret, style));
                    }
                    return;
                }
            }
        }
        let selected = self.selected_shapes();
        // The fields the bar shows were read from one text object (the
        // first selected); only those changed since go to every selected
        // text, so a new font keeps each text's own size, weight and slant
        // (#1304). Without such a reading, every field applies.
        let shown = self.text_shown.clone().filter(|t| {
            selected
                .iter()
                .find(|s| matches!(s.kind, ShapeKind::Text { .. }))
                .is_some_and(|s| s.id == t.shape)
        });
        let changed = |f: &dyn Fn(&crate::app::TextShown) -> bool| shown.as_ref().is_none_or(f);
        let set_font = changed(&|t| t.font.as_ref() != Some(&self.text_font));
        let set_size = changed(&|t| {
            t.size_pt
                .is_none_or(|v| (v - self.text_size_pt).abs() > 0.005)
        });
        let set_bold = changed(&|t| t.bold != Some(self.text_bold));
        let set_italic = changed(&|t| t.italic != Some(self.text_italic));
        let set_underline = changed(&|t| t.underline != Some(self.text_underline));
        let set_strike = changed(&|t| t.strikethrough != Some(self.text_strikethrough));
        let cmds: Vec<Command> = selected
            .iter()
            .filter_map(|s| match &s.kind {
                ShapeKind::Text {
                    spans,
                    origin,
                    frame,
                    align,
                    para,
                    on_path,
                } => {
                    // The bar's size is the size as seen: before the text's
                    // own scale it is smaller (or larger). A size the bar
                    // shows unchanged leaves each character's as it was.
                    let scale = self.text_scale(s.id);
                    // The characters chosen with the Shape tool, else all
                    // of them (#1662).
                    let chosen = self.chosen_chars(s.id);
                    let spans = crate::text_nodes::apply_to_chars(spans, &chosen, |sp| {
                        if set_font {
                            sp.font_family = self.text_font.clone();
                        }
                        if set_size && (sp.size_pt * scale - self.text_size_pt).abs() > 0.005 {
                            sp.size_pt = self.text_size_pt / scale;
                        }
                        if set_bold {
                            sp.bold = self.text_bold;
                        }
                        if set_italic {
                            sp.italic = self.text_italic;
                        }
                        // A styled line stays while the button shows it
                        // on (#1209).
                        if set_underline && sp.underline.is_on() != self.text_underline {
                            sp.underline = self.text_underline.into();
                        }
                        if set_strike && sp.strikethrough.is_on() != self.text_strikethrough {
                            sp.strikethrough = self.text_strikethrough.into();
                        }
                    });
                    Some(Command::SetShapeKind {
                        shape: s.id,
                        kind: ShapeKind::Text {
                            spans,
                            origin: *origin,
                            frame: *frame,
                            align: *align,
                            para: para.clone(),
                            on_path: on_path.clone(),
                        },
                    })
                }
                _ => None,
            })
            .collect();
        if !cmds.is_empty() {
            if let Err(e) = self.engine.run_batch("Text Style", &cmds) {
                self.status = e.to_string();
            }
        }
    }

    pub fn apply_text_font(&mut self, family: &str) {
        self.text_font = family.to_string();
        self.apply_text_style();
    }

    // ----- scripts -----------------------------------------------------------------------

    pub fn run_script_file(&mut self) {
        crate::files::Dialog::new()
            .add_filter("JavaScript (*.js)", &["js"])
            .pick_file(self, |app, path| {
                match crate::files::read_to_string(&path) {
                    Ok(src) => app.run_script(&src),
                    Err(e) => app.status = format!("{}: {e}", path.display()),
                }
            });
    }

    pub fn run_script(&mut self, src: &str) {
        // A script converted from a macro runs on the macros' object
        // model, as a macro (docs/behavior/vba.md, "Converting macros").
        if src.trim_start().starts_with(tracedraw_vba::convert::JS_MARKER) {
            match tracedraw_vba::convert::js_run_name(src) {
                Some(name) => self.run_macro_js(src, &name, "Scripts".into()),
                None => self.scripts_output.push(tr("convert.nothing_to_run")),
            }
            return;
        }
        // A script that asks the user for a value runs on a thread of its
        // own, which waits for the input box (#4139).
        if !crate::files::WEB && crate::scripting::vba_run::asks_user(src) {
            if self.macros.run.is_some() {
                self.status = tr("macros.already_running");
                return;
            }
            match crate::scripting::vba_run::start_script(self, src, None, None, "Scripts".into())
            {
                Ok(run) => {
                    self.macros.run = Some(run);
                    self.macros.applied = None;
                }
                Err(e) => self.scripts_output.push(format!("Error: {e}")),
            }
            return;
        }
        let result = crate::scripting::run(self, src);
        match result {
            Ok(out) => {
                self.scripts_output.extend(out);
                self.status = tr("status.script_done");
            }
            Err(e) => {
                self.scripts_output.push(format!("Error: {e}"));
                self.status = trf("status.script_error", &[("e", &e.to_string())]);
            }
        }
    }

    pub fn toggle_recording(&mut self) {
        match self.recording.take() {
            Some(cmds) => {
                let views = std::mem::take(&mut self.recorded_lines);
                let script = crate::scripting::commands_and_views_to_script(&cmds, &views);
                self.script_source = script;
                self.show_dockers = true;
                self.docker_tab = crate::app::DockerTab::Scripts;
                self.status = tr("status.recording_stopped");
            }
            None => {
                self.recording = Some(Vec::new());
                self.recorded_lines.clear();
                self.status = tr("status.recording");
            }
        }
    }

    // ----- palettes -----------------------------------------------------------------------

    /// Window > Color Palettes, the Palette Manager's tick: show palette
    /// `i` in a bar of its own, or close its bar. The default bar's
    /// palette gives way to the first palette bar's (whose bar closes);
    /// the last palette shown stays.
    pub fn toggle_palette(&mut self, i: usize) {
        let Some(p) = self.palettes.get(i) else {
            return;
        };
        let id = crate::settings::palette_id(p);
        // The default bar closed: its palette is not on screen, so the
        // tick shows it again rather than giving the bar to the next
        // palette (#4827: the default palette closed, a tick on it put
        // the other palette in its place).
        if self.visible_palettes.first() == Some(&i) && !self.settings.palette.show_palette {
            self.settings.palette.show_palette = true;
            self.settings.save();
            return;
        }
        if self.visible_palettes.first() == Some(&i) {
            let Some(k) = self
                .settings
                .palette_bars
                .iter()
                .position(|b| b.palette != crate::settings::DOCUMENT_PALETTE)
            else {
                return;
            };
            let bar = self.settings.palette_bars.remove(k);
            self.settings.main_palette = bar.palette;
        } else if let Some(k) = self
            .settings
            .palette_bars
            .iter()
            .position(|b| b.palette == id)
        {
            self.settings.palette_bars.remove(k);
        } else {
            self.open_palette_bar(&id);
            return;
        }
        self.rebuild_palette();
    }

    /// Open the palette `id` ([`crate::settings::palette_id`], or
    /// [`crate::settings::DOCUMENT_PALETTE`]) in a bar of its own, where
    /// the default palette is docked (at the bottom while that floats),
    /// with its swatch size. A palette shown already is not opened twice.
    pub fn open_palette_bar(&mut self, id: &str) {
        let in_default_bar = self
            .visible_palettes
            .first()
            .and_then(|i| self.palettes.get(*i))
            .is_some_and(|p| crate::settings::palette_id(p) == id);
        // The default bar's palette while that bar is closed: the bar
        // opens again (#4827).
        if in_default_bar && !self.settings.palette.show_palette {
            self.settings.palette.show_palette = true;
            self.settings.save();
            return;
        }
        let shown = self.settings.palette_bars.iter().any(|b| b.palette == id) || in_default_bar;
        if shown || id.is_empty() {
            return;
        }
        let dock = match self.settings.bars.dock(crate::ui::bars::Bar::Palette) {
            crate::ui::bars::Dock::Floating => crate::ui::bars::Dock::Bottom,
            d => d,
        };
        let k = self.settings.palette_bars.len() as f32;
        self.settings
            .palette_bars
            .push(crate::settings::PaletteBarPrefs {
                palette: id.to_string(),
                dock,
                pos: [320.0 + 24.0 * k, 420.0 - 24.0 * k],
                swatch_size: self.settings.palette.swatch_size,
                ..Default::default()
            });
        self.rebuild_palette();
    }

    /// Whether palette `i` shows in a bar: in a palette bar of its own,
    /// or in the default bar while that bar is open (#4827: the default
    /// bar closed, its palette was still ticked in Window > Color
    /// Palettes and could not be opened as a bar).
    pub fn palette_on_screen(&self, i: usize) -> bool {
        match self.visible_palettes.iter().position(|k| *k == i) {
            Some(0) => self.settings.palette.show_palette,
            Some(_) => true,
            None => false,
        }
    }

    /// The palette with `id`, its index in [`Self::palettes`]; a palette
    /// file not open yet is opened (on the desktop) and joins the list.
    pub fn find_palette(&mut self, id: &str) -> Option<usize> {
        if id.is_empty() {
            return None;
        }
        if let Some(i) = self
            .palettes
            .iter()
            .position(|p| crate::settings::palette_id(p) == id)
        {
            return Some(i);
        }
        let path = std::path::Path::new(id);
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        if crate::files::WEB || !crate::palette::PALETTE_EXTENSIONS.contains(&ext.as_str()) {
            return None;
        }
        match crate::palette::load_palette(path) {
            Ok(p) => {
                self.palettes.push(p);
                Some(self.palettes.len() - 1)
            }
            Err(e) => {
                log::warn!("palette bar: {id}: {e}");
                None
            }
        }
    }

    /// The default palette bar shows the palette the preferences name
    /// (the default palette when it is gone), and each palette bar its
    /// palette (#1164), keeping how far it was scrolled. A bar whose
    /// palette cannot be found any more closes, and a palette shown
    /// twice keeps its first bar; [`Self::visible_palettes`] follows.
    pub fn rebuild_palette(&mut self) {
        let main_id = self.settings.main_palette.clone();
        let default = self
            .palettes
            .iter()
            .position(|p| p.key == "palette.default_cmyk")
            .unwrap_or(0);
        let main = self.find_palette(&main_id).unwrap_or(default);
        if main == default {
            self.settings.main_palette.clear();
        }
        if self.visible_palettes.first() != Some(&main) {
            self.palette_scroll = 0;
        }
        self.visible_palettes = vec![main];
        if let Some(p) = self.palettes.get(main) {
            self.palette = p.colors.clone();
            self.palette_rgb = crate::ui::palette::as_rgb(&self.palette);
        }
        let old = std::mem::take(&mut self.extra_palettes);
        let bars = std::mem::take(&mut self.settings.palette_bars);
        let mut kept = Vec::with_capacity(bars.len());
        let mut rows = Vec::with_capacity(bars.len());
        for mut bar in bars {
            bar.sanitize();
            let document = bar.palette == crate::settings::DOCUMENT_PALETTE;
            let index = if document {
                if rows
                    .iter()
                    .any(|r: &crate::ui::palette::ExtraRow| r.document)
                {
                    continue;
                }
                usize::MAX
            } else {
                match self.find_palette(&bar.palette) {
                    Some(i) if !self.visible_palettes.contains(&i) => i,
                    Some(_) => continue,
                    None => {
                        log::warn!("palette bar: no palette {}", bar.palette);
                        continue;
                    }
                }
            };
            let scroll = old
                .iter()
                .find(|r| r.index == index && r.document == document)
                .map_or(0, |r| r.scroll);
            let colors = self
                .palettes
                .get(index)
                .map(|p| p.colors.clone())
                .unwrap_or_default();
            if !document {
                self.visible_palettes.push(index);
            }
            rows.push(crate::ui::palette::ExtraRow {
                index,
                document,
                rgb: crate::ui::palette::as_rgb(&colors),
                colors,
                scroll,
            });
            kept.push(bar);
        }
        self.settings.palette_bars = kept;
        self.extra_palettes = rows;
    }

    /// The name palette `i` shows with: the one the user gave it, else its
    /// own.
    pub fn palette_name(&self, i: usize) -> String {
        let Some(p) = self.palettes.get(i) else {
            return String::new();
        };
        self.settings
            .palette_names
            .get(&crate::settings::palette_id(p))
            .filter(|n| !n.trim().is_empty())
            .cloned()
            .unwrap_or_else(|| p.display_name())
    }

    /// The document palette's name, as the user gave it or its own.
    pub fn document_palette_name(&self) -> String {
        self.settings
            .palette_names
            .get(crate::settings::DOCUMENT_PALETTE)
            .filter(|n| !n.trim().is_empty())
            .cloned()
            .unwrap_or_else(|| tr("palette.show_document"))
    }

    /// Give the palette `id` the name `name`; an empty name, or its own,
    /// takes the user's name away (Reset Name). A palette of the user's
    /// kept in a file whose format holds a name (`.gpl`, `.tdpal`,
    /// `.json`) gets it in the file too, unless locked; built-in palettes
    /// and their files never change.
    pub fn rename_palette(&mut self, id: &str, name: &str) {
        let name = name.trim();
        let i = self
            .palettes
            .iter()
            .position(|p| crate::settings::palette_id(p) == id);
        let own = match i {
            Some(i) => self.palettes[i].display_name(),
            None => tr("palette.show_document"),
        };
        if name.is_empty() || name == own {
            self.settings.palette_names.remove(id);
        } else {
            self.settings
                .palette_names
                .insert(id.to_string(), name.chars().take(120).collect());
        }
        let Some(i) = i else {
            return;
        };
        let p = &self.palettes[i];
        let in_file = p.path.as_ref().filter(|path| {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(str::to_ascii_lowercase)
                .unwrap_or_default();
            matches!(ext.as_str(), "gpl" | "tdpal" | "json")
        });
        if let (false, false, Some(path), false) = (
            p.builtin,
            self.palette_locked(i),
            in_file.cloned(),
            name.is_empty(),
        ) {
            self.palettes[i].name = name.to_string();
            if let Err(e) = crate::palette::save_palette(&self.palettes[i], &path) {
                log::warn!("could not keep the name in {}: {e}", path.display());
            }
        }
    }

    /// A copy of palette `i` as a palette of the user's (no file), named
    /// after it, at the end of the list.
    pub fn duplicate_palette(&mut self, i: usize) -> Option<usize> {
        let p = self.palettes.get(i)?;
        let base = trf("palette.copy_name", &[("name", &self.palette_name(i))]);
        let mut name = base.clone();
        let mut n = 2;
        while self
            .palettes
            .iter()
            .any(|q| q.name == name && q.key.is_empty())
        {
            name = format!("{base} {n}");
            n += 1;
        }
        let copy = crate::palette::Palette {
            name,
            key: "",
            colors: p.colors.clone(),
            builtin: false,
            path: None,
        };
        self.palettes.push(copy);
        Some(self.palettes.len() - 1)
    }

    /// Move palette `from` to `to` in the list (the Palette Manager's
    /// order, Window > Color Palettes too); the bars keep their palettes.
    pub fn move_palette_in_list(&mut self, from: usize, to: usize) {
        let n = self.palettes.len();
        if from >= n || to >= n || from == to {
            return;
        }
        let p = self.palettes.remove(from);
        self.palettes.insert(to, p);
        let moved = |k: usize| {
            if k == from {
                to
            } else if from < to && k > from && k <= to {
                k - 1
            } else if to < from && k >= to && k < from {
                k + 1
            } else {
                k
            }
        };
        for k in &mut self.locked_palettes {
            *k = moved(*k);
        }
        if let Some(main) = self.visible_palettes.first().copied() {
            // The default bar keeps its palette wherever it went.
            if let Some(p) = self.palettes.get(moved(main)) {
                let id = crate::settings::palette_id(p);
                let is_default = p.key == "palette.default_cmyk";
                self.settings.main_palette = if is_default { String::new() } else { id };
            }
        }
        self.visible_palettes.clear();
        self.rebuild_palette();
    }

    /// Clear: the document palette holds no colour (one undo step).
    pub fn clear_document_palette(&mut self) {
        if self.has_document() && !self.doc().palette.is_empty() {
            self.run(Command::SetDocumentPalette { colors: Vec::new() });
            self.doc_palette_current = None;
        }
    }

    /// Take palette `i` of the user's out of the list (its file stays,
    /// except the copy Import Palette Library kept):
    /// its bar closes; the default bar shows the default palette if it
    /// showed this one. Built-in palettes stay.
    pub fn delete_palette(&mut self, i: usize) {
        let Some(p) = self.palettes.get(i) else {
            return;
        };
        if p.builtin {
            return;
        }
        // A palette of the palette folder leaves it too, or it would
        // come back at the next start.
        if let (Some(path), Some(dir)) = (&p.path, crate::palette::library_dir()) {
            if path.parent() == Some(dir.as_path()) {
                let _ = std::fs::remove_file(path);
            }
        }
        let id = crate::settings::palette_id(p);
        self.settings.palette_bars.retain(|b| b.palette != id);
        if self.settings.main_palette == id {
            self.settings.main_palette.clear();
        }
        self.settings.palette_names.remove(&id);
        self.palettes.remove(i);
        self.locked_palettes.retain(|k| *k != i);
        for k in &mut self.locked_palettes {
            if *k > i {
                *k -= 1;
            }
        }
        // The indices after it moved: the bars find their palettes again.
        self.visible_palettes.clear();
        self.rebuild_palette();
    }

    pub fn open_palette_file(&mut self) {
        crate::files::Dialog::new()
            .add_filter(
                crate::palette::filter_label(
                    &tr("file.palettes"),
                    crate::palette::PALETTE_EXTENSIONS,
                ),
                crate::palette::PALETTE_EXTENSIONS,
            )
            .pick_file(self, |app, path| {
                match crate::palette::load_palette(&path) {
                    Ok(p) => app.add_palette(p),
                    Err(e) => app.status = format!("{}: {e}", path.display()),
                }
            });
    }

    /// Import Palette Library: palette files the user has (colour books,
    /// swatch files, palettes from other programs) picked several at once
    /// and kept in TraceDraw's own palette folder, so they stay in the
    /// Palette Manager from then on, wherever the files came from. No
    /// bar opens for them.
    pub fn import_palette_library(&mut self) {
        crate::files::Dialog::new()
            .add_filter(
                crate::palette::filter_label(
                    &tr("file.palettes"),
                    crate::palette::PALETTE_EXTENSIONS,
                ),
                crate::palette::PALETTE_EXTENSIONS,
            )
            .pick_files(self, |app, paths| {
                app.import_palette_files(&paths);
            });
    }

    /// Copy each of `paths` that reads as a palette into the palette
    /// folder and list it (a palette of the same file name is replaced);
    /// the status bar says how many came in, and which could not be read.
    /// Returns how many came in.
    pub fn import_palette_files(&mut self, paths: &[std::path::PathBuf]) -> usize {
        match crate::palette::library_dir() {
            Some(dir) => self.import_palette_files_to(&dir, paths),
            None => 0,
        }
    }

    /// [`Self::import_palette_files`] with the palette folder `dir`.
    pub fn import_palette_files_to(
        &mut self,
        dir: &std::path::Path,
        paths: &[std::path::PathBuf],
    ) -> usize {
        let mut added = 0;
        let mut failed = Vec::new();
        for path in paths {
            let name = path.file_name().map(std::ffi::OsStr::to_os_string);
            let read = crate::palette::load_palette(path)
                .ok()
                .filter(|p| !p.colors.is_empty());
            let (Some(name), Some(_)) = (name, read) else {
                failed.push(path.display().to_string());
                continue;
            };
            let dest = dir.join(name);
            let copied = std::fs::create_dir_all(dir).is_ok()
                && (path == &dest || std::fs::copy(path, &dest).is_ok());
            match crate::palette::load_palette(&dest) {
                Ok(p) if copied => {
                    match self.palettes.iter().position(|q| q.path.as_ref() == Some(&dest)) {
                        Some(i) if !self.palette_locked(i) => self.palettes[i] = p,
                        Some(_) => {}
                        None => self.palettes.push(p),
                    }
                    added += 1;
                }
                _ => failed.push(path.display().to_string()),
            }
        }
        self.status = if failed.is_empty() {
            trf("palette.library_imported", &[("n", &added.to_string())])
        } else {
            trf(
                "palette.library_import_failed",
                &[("n", &added.to_string()), ("files", &failed.join(", "))],
            )
        };
        self.rebuild_palette();
        added
    }

    /// The palettes kept in the palette folder, back in the list at
    /// start (those not in it yet), in file-name order.
    pub fn restore_library_palettes(&mut self) {
        if let Some(dir) = crate::palette::library_dir() {
            self.restore_library_palettes_from(&dir);
        }
    }

    /// [`Self::restore_library_palettes`] from the palette folder `dir`.
    pub fn restore_library_palettes_from(&mut self, dir: &std::path::Path) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut paths: Vec<std::path::PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| {
                        crate::palette::PALETTE_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str())
                    })
            })
            .collect();
        paths.sort();
        for path in paths {
            if self.palettes.iter().any(|p| p.path.as_ref() == Some(&path)) {
                continue;
            }
            match crate::palette::load_palette(&path) {
                Ok(p) => self.palettes.push(p),
                Err(e) => log::warn!("palette library: {}: {e}", path.display()),
            }
        }
    }

    /// A palette opened from a file: it joins the list and gets a strip
    /// of its own next to the default palette, which stays where it is.
    /// The same file opened again takes the place of the copy already
    /// open (its colours read anew) rather than adding a second one. The
    /// opened palette went first, so the default palette moved to a
    /// strip of its own and two palettes seemed to come at once (#1343).
    pub fn add_palette(&mut self, p: crate::palette::Palette) {
        let open = p.path.as_ref().and_then(|path| {
            self.palettes
                .iter()
                .position(|q| q.path.as_ref() == Some(path))
        });
        let i = match open {
            Some(i) => {
                // A locked palette keeps its colours.
                if !self.palette_locked(i) {
                    self.palettes[i] = p;
                }
                i
            }
            None => {
                self.palettes.push(p);
                self.palettes.len() - 1
            }
        };
        if !self.visible_palettes.contains(&i) {
            if let Some(p) = self.palettes.get(i) {
                let id = crate::settings::palette_id(p);
                self.open_palette_bar(&id);
            }
        }
        self.rebuild_palette();
    }

    /// The name New Palette suggests: "Palette 1", "Palette 2"... the
    /// first no palette has yet.
    pub fn next_palette_name(&self) -> String {
        let taken = |name: &str| {
            (0..self.palettes.len()).any(|i| {
                self.palettes
                    .get(i)
                    .is_some_and(|p| crate::settings::palette_id(p) == name)
                    || self.palette_name(i) == name
            })
        };
        (1..)
            .map(|n| trf("palette.new_default", &[("n", &n.to_string())]))
            .find(|name| !taken(name))
            .unwrap_or_default()
    }

    /// New Palette: an empty palette of the user's named `name` (made
    /// unique), under My Palettes, shown at once in a bar of its own
    /// docked at the bottom (under the bars there). Its index.
    pub fn new_palette(&mut self, name: &str) -> Option<usize> {
        let base = name.trim();
        let base = if base.is_empty() {
            self.next_palette_name()
        } else {
            base.to_string()
        };
        let taken = |app: &Self, n: &str| {
            app.palettes
                .iter()
                .any(|p| crate::settings::palette_id(p) == n)
                || n == crate::settings::DOCUMENT_PALETTE
        };
        let mut name = base.clone();
        let mut k = 2;
        while taken(self, &name) {
            name = format!("{base} {k}");
            k += 1;
        }
        self.palettes.push(crate::palette::Palette {
            name: name.clone(),
            key: "",
            colors: Vec::new(),
            builtin: false,
            path: None,
        });
        let i = self.palettes.len() - 1;
        self.open_palette_bar(&name);
        if let Some(b) = self
            .settings
            .palette_bars
            .iter_mut()
            .find(|b| b.palette == name)
        {
            b.dock = crate::ui::bars::Dock::Bottom;
        }
        self.store_user_palettes();
        self.palette_manager.selected = crate::ui::palette_manager::Selected::Palette(i);
        Some(i)
    }

    /// Palette `i` takes colours dropped on it or added from the
    /// selection: one of the user's, not locked.
    pub fn palette_takes_colors(&self, i: usize) -> bool {
        self.palettes.get(i).is_some_and(|p| !p.builtin) && !self.palette_locked(i)
    }

    /// Add `colors` to the user's palette `i` (those it has not got yet),
    /// its bar shows them at once. Says whether any was added.
    pub fn add_colors_to_palette(&mut self, i: usize, colors: &[Color]) -> bool {
        if !self.palette_takes_colors(i) {
            return false;
        }
        let named: Vec<(String, Color)> = colors
            .iter()
            .map(|c| (crate::ui::palette::name_of(self, *c), *c))
            .collect();
        let Some(p) = self.palettes.get_mut(i) else {
            return false;
        };
        let mut added = false;
        for (name, c) in named {
            if !p.colors.iter().any(|(_, x)| *x == c) {
                p.colors.push((name, c));
                added = true;
            }
        }
        if added {
            if let Some(path) = p.path.clone() {
                if let Err(e) = crate::palette::save_palette(p, &path) {
                    log::warn!("palette {}: {e}", path.display());
                }
            }
            self.store_user_palettes();
            self.rebuild_palette();
        }
        added
    }

    /// The fill and outline colours of the selection join the user's
    /// palette `i`.
    pub fn add_selection_colors_to_palette(&mut self, i: usize) -> bool {
        if !self.has_document() {
            return false;
        }
        let mut colors = Vec::new();
        Self::colors_of(&self.selected_shapes(), &mut colors);
        self.add_colors_to_palette(i, &colors)
    }

    /// Every colour of the selected objects (fills, outlines, gradient
    /// stops, at any depth inside groups) changed to the nearest colour
    /// of palette `i`, one undo step (#3534): a design moved from one
    /// palette to another. The registration colour stays. False when
    /// nothing changed.
    pub fn fit_selection_to_palette(&mut self, i: usize) -> bool {
        if !self.has_document() || self.selection.is_empty() {
            return false;
        }
        let Some(targets) = self.palettes.get(i).map(|p| {
            p.colors
                .iter()
                .map(|(_, c)| *c)
                .filter(|c| *c != Color::Registration)
                .collect::<Vec<_>>()
        }) else {
            return false;
        };
        if targets.is_empty() {
            return false;
        }
        let nearest = |c: Color| -> Color {
            targets
                .iter()
                .copied()
                .min_by(|a, b| c.delta_e(*a).total_cmp(&c.delta_e(*b)))
                .unwrap_or(c)
        };
        let used = std::cell::RefCell::new(Vec::<Color>::new());
        for s in self.selected_shapes() {
            let mut s = s.clone();
            tracedraw_core::color_convert::map_shape_colors(&mut s, &|c| {
                let mut u = used.borrow_mut();
                if !u.contains(&c) {
                    u.push(c);
                }
                c
            });
        }
        let pairs: Vec<(Color, Color)> = used
            .into_inner()
            .into_iter()
            .filter(|c| *c != Color::Registration)
            .map(|c| (c, nearest(c)))
            .filter(|(a, b)| a != b)
            .collect();
        if pairs.is_empty() {
            self.status = tr("palette.fit_selection_none");
            return false;
        }
        let shapes = self.selection.clone();
        if let Err(e) = self.engine.run_batch(
            "Fit Colors to Palette",
            &[Command::ReplaceColors {
                pairs: pairs.clone(),
                shapes,
                parts: Default::default(),
            }],
        ) {
            self.status = e.to_string();
            return false;
        }
        self.status = trf("palette.fit_selection_done", &[("n", &pairs.len().to_string())]);
        true
    }

    /// Keep the palettes made in TraceDraw (no file behind them) in the
    /// preferences.
    pub fn store_user_palettes(&mut self) {
        self.settings.user_palettes = self
            .palettes
            .iter()
            .filter(|p| !p.builtin && p.key.is_empty() && p.path.is_none())
            .map(|p| crate::settings::UserPalette {
                name: p.name.clone(),
                colors: p.colors.clone(),
            })
            .collect();
    }

    /// The palettes made in TraceDraw, from the preferences, back in the
    /// list (those not in it yet).
    pub fn restore_user_palettes(&mut self) {
        let stored = self.settings.user_palettes.clone();
        for u in stored {
            if u.name.is_empty()
                || self
                    .palettes
                    .iter()
                    .any(|p| crate::settings::palette_id(p) == u.name)
            {
                continue;
            }
            self.palettes.push(crate::palette::Palette {
                name: u.name,
                key: "",
                colors: u.colors,
                builtin: false,
                path: None,
            });
        }
    }

    /// Palette `i` is locked: the Palette Editor shows it without changing
    /// it.
    pub fn palette_locked(&self, i: usize) -> bool {
        self.locked_palettes.contains(&i)
    }

    /// The Palette Manager's padlock: lock palette `i` or unlock it.
    pub fn toggle_palette_lock(&mut self, i: usize) {
        if let Some(pos) = self.locked_palettes.iter().position(|k| *k == i) {
            self.locked_palettes.remove(pos);
        } else if i < self.palettes.len() {
            self.locked_palettes.push(i);
        }
    }

    /// Every colour of `shapes` (fills, outlines, groups and clip frames
    /// inside), each once, after those already in `out`.
    pub(crate) fn colors_of(shapes: &[Shape], out: &mut Vec<Color>) {
        for s in shapes {
            Self::fill_colors(&s.fill, out);
            if let Some(st) = &s.stroke {
                if !out.contains(&st.color) {
                    out.push(st.color);
                }
                if let Some(f) = &st.fill {
                    Self::fill_colors(f, out);
                }
            }
            match &s.kind {
                ShapeKind::Group { children } => Self::colors_of(children, out),
                ShapeKind::ClipFrame { frame, contents } => {
                    Self::colors_of(std::slice::from_ref(frame), out);
                    Self::colors_of(contents, out);
                }
                _ => {}
            }
        }
    }

    /// The colours of one fill, each once: every stop of a gradient, both
    /// colours of a two-colour pattern or a texture, every node of a mesh;
    /// only the first one came along, so a gradient's colours never reached
    /// the document palette (#2698).
    fn fill_colors(fill: &Fill, out: &mut Vec<Color>) {
        use tracedraw_core::style::Pattern;
        fn add(out: &mut Vec<Color>, c: Color) {
            if !out.contains(&c) {
                out.push(c);
            }
        }
        match fill {
            Fill::Fountain(f) => f.stops.iter().for_each(|s| add(out, s.color)),
            Fill::Pattern(Pattern::TwoColor { front, back, .. }) => {
                add(out, *front);
                add(out, *back);
            }
            Fill::Pattern(Pattern::Vector { shapes, .. }) => Self::colors_of(shapes, out),
            Fill::Texture(t) => {
                add(out, t.color_a);
                add(out, t.color_b);
            }
            Fill::Mesh(m) => m.nodes.iter().for_each(|n| add(out, n.color)),
            Fill::Procedural(p) => {
                add(out, p.foreground);
                if let Some(b) = p.background {
                    add(out, b);
                }
            }
            other => {
                if let Some(c) = other.preview_color() {
                    add(out, c);
                }
            }
        }
    }

    pub fn palette_from_document(&mut self) {
        let mut colors = Vec::new();
        let all: Vec<Shape> = self
            .doc()
            .all_layers()
            .flat_map(|l| l.shapes.iter().cloned())
            .collect();
        Self::colors_of(&all, &mut colors);
        self.run(Command::SetDocumentPalette { colors });
    }

    /// Add from document: every colour used in the drawing joins the
    /// document palette (the colours already there stay first).
    pub fn add_document_colors_to_palette(&mut self) {
        let mut colors = self.doc().palette.clone();
        let all: Vec<Shape> = self
            .doc()
            .all_layers()
            .flat_map(|l| l.shapes.iter().cloned())
            .collect();
        let before = colors.len();
        Self::colors_of(&all, &mut colors);
        if colors.len() != before {
            self.run(Command::SetDocumentPalette { colors });
        }
    }

    /// Reset palette: the document palette keeps only the colours the
    /// drawing still uses.
    pub fn reset_document_palette(&mut self) {
        let mut used = Vec::new();
        let all: Vec<Shape> = self
            .doc()
            .all_layers()
            .flat_map(|l| l.shapes.iter().cloned())
            .collect();
        Self::colors_of(&all, &mut used);
        let colors: Vec<Color> = self
            .doc()
            .palette
            .iter()
            .copied()
            .filter(|c| used.contains(c))
            .collect();
        if colors != self.doc().palette {
            self.run(Command::SetDocumentPalette { colors });
            self.doc_palette_current = None;
        }
    }

    /// Ctrl+click on a palette colour: a tenth of it goes into the uniform
    /// fill of each selected object, or into the chosen mesh nodes.
    pub fn mix_into_fill(&mut self, c: Color) {
        // With the Mesh Fill, Shape or Interactive Fill tool and mesh
        // nodes chosen, the colour mixes into those nodes, as a plain
        // click colours them (#2616).
        if matches!(
            self.tool,
            crate::tools::Tool::MeshFill
                | crate::tools::Tool::Shape
                | crate::tools::Tool::InteractiveFill
        ) && self.mix_into_mesh_nodes(c)
        {
            return;
        }
        // With Interactive Fill and a fountain node picked, the colour
        // mixes into that node, as a plain click colours it (#3747: it
        // did nothing).
        if self.tool == crate::tools::Tool::InteractiveFill {
            if let Some((f, i)) = self.selected_fill_node() {
                if let Some(old) = f.stops.get(i).map(|s| s.color) {
                    self.set_fountain_node(
                        i,
                        Some(crate::ui::palette::mix(old, c, 0.1)),
                        None,
                        None,
                        false,
                    );
                }
                return;
            }
        }
        let cmds: Vec<Command> = self
            .selected_shapes()
            .iter()
            .filter_map(|s| match s.fill {
                Fill::Solid(old) => Some(Command::SetFill {
                    shapes: vec![s.id],
                    fill: Fill::Solid(crate::ui::palette::mix(old, c, 0.1)),
                }),
                _ => None,
            })
            .collect();
        if cmds.is_empty() {
            return;
        }
        if let Err(e) = self.engine.run_batch("Fill", &cmds) {
            self.status = e.to_string();
        }
    }

    /// Ctrl+right click on a palette colour: a tenth of `c` mixes into
    /// the outline colour of each selected object that has an outline,
    /// as Ctrl+click mixes into the fill (#2132). Each object keeps its
    /// width, dash and the rest.
    pub fn mix_into_outline(&mut self, c: Color) {
        let cmds: Vec<Command> = self
            .selected_shapes()
            .iter()
            .filter_map(|s| {
                let old = s.stroke.as_ref()?;
                Some(Command::PatchStroke {
                    shapes: vec![s.id],
                    stroke: tracedraw_core::Stroke {
                        color: crate::ui::palette::mix(old.color, c, 0.1),
                        ..tracedraw_core::Stroke::default()
                    },
                    fields: vec![tracedraw_core::patch::StrokeField::Paint],
                })
            })
            .collect();
        if cmds.is_empty() {
            return;
        }
        if let Err(e) = self.engine.run_batch("Outline Color", &cmds) {
            self.status = e.to_string();
        }
    }

    /// The colours that best stand for the selected picture: at most
    /// `n`, chosen by the median cut the paletted conversion uses
    /// ([`crate::bitmap_modes::build_palette`]), ordered dark to light.
    /// None without a picture selected or when it cannot be read.
    pub fn selected_bitmap_colors(&self, n: u32) -> Option<Vec<Color>> {
        Some(picture_colors_from_sample(
            &self.selected_bitmap_sample()?,
            n,
        ))
    }

    /// The pixels of the selected picture its colours are chosen from
    /// ([`crate::bitmap_modes::palette_sample`]): read once, they give
    /// the colours for any count ([`picture_colors_from_sample`]). None
    /// without a picture selected or when it cannot be read.
    pub fn selected_bitmap_sample(&self) -> Option<Vec<[u8; 3]>> {
        let id = self.selected_bitmap()?;
        let ShapeKind::Bitmap { png, .. } = &self.doc().find_shape(id)?.kind else {
            return None;
        };
        let img = crate::bitmap_fx::decode(png)?;
        Some(crate::bitmap_modes::palette_sample(&img))
    }

    /// Add Colors from Bitmap (#1840): up to `n` colours of the selected
    /// picture join the user's palette `palette`, or the document palette
    /// when None (one undo step there), after the colours it has. Says
    /// whether any was added.
    pub fn add_bitmap_colors_to_palette(&mut self, palette: Option<usize>, n: u32) -> bool {
        let Some(found) = self.selected_bitmap_colors(n) else {
            return false;
        };
        match palette {
            Some(i) => self.add_colors_to_palette(i, &found),
            None => self.add_colors_to_document_palette(&found),
        }
    }

    /// `found` joins the document palette after the colours it has
    /// (those it has not got yet), one undo step. Says whether any was
    /// added.
    pub fn add_colors_to_document_palette(&mut self, found: &[Color]) -> bool {
        if !self.has_document() {
            return false;
        }
        let mut colors = self.doc().palette.clone();
        let before = colors.len();
        for c in found {
            if !colors.contains(c) {
                colors.push(*c);
            }
        }
        if colors.len() == before {
            return false;
        }
        self.run(Command::SetDocumentPalette { colors });
        true
    }

    pub fn palette_from_selection(&mut self) {
        let mut colors = self.doc().palette.clone();
        Self::colors_of(&self.selected_shapes(), &mut colors);
        self.run(Command::SetDocumentPalette { colors });
    }

    // ----- step and repeat ---------------------------------------------------------------

    /// The Repeat Copies values belong to the objects they were set
    /// The values typed in the Repeat Copies docker stay as typed, for
    /// this selection, the copies an Apply makes and any object picked
    /// next, until they are changed again (#1198; until 0.27.0 they went
    /// back to the defaults at every change of the selection, so a
    /// distance typed came back as 6.35 mm after each Apply or click,
    /// #1032).
    pub fn step_and_repeat_apply(&mut self) {
        if self.step_repeat.fill {
            self.fill_page_apply();
            return;
        }
        let shapes = self.selected_shapes();
        if shapes.is_empty() {
            return;
        }
        let Some(step) = self.step_and_repeat_step() else {
            return;
        };
        let offsets = self.step_repeat.offsets(step);
        let Some(layer) = self.active_layer() else {
            return;
        };
        let mut cmds = Vec::new();
        let mut new_sel = Vec::new();
        for d in offsets {
            // Each copy and every object inside it (a group's or a
            // PowerClip's) take new ids, as Duplicate gives them: the
            // objects inside kept their originals' ids, so a drawing had
            // two objects of each id (#3066).
            let mut round = Vec::new();
            for s in &shapes {
                let id = self.engine.new_shape_id();
                let mut c = crate::app::reid_pub(s.clone(), id, &mut self.engine);
                c.transform_by(Affine::translate(d));
                new_sel.push(c.id);
                round.push(c);
            }
            crate::textflow::relink_copies(&shapes, &mut round);
            cmds.extend(
                round
                    .into_iter()
                    .map(|shape| Command::AddShape { layer, shape }),
            );
        }
        if let Err(e) = self.engine.run_batch("Step and Repeat", &cmds) {
            self.status = e.to_string();
        }
        self.selection = new_sel;
    }
}

/// The CMYK inks of `tmp`'s page as [`render_alone_png`] draws it at
/// `dpi` (`w` x `h` pixels): each process plate drawn as the coverage of
/// its ink, so a colour given in CMYK keeps its values, as one grey PNG
/// of the cyan, magenta, yellow and black planes one under the other
/// (255 full ink, [`tracedraw_core::picture_inks::PictureInks`]), the
/// coverage of the edges in them as on white paper.
fn ink_planes(
    tmp: &tracedraw_core::Document,
    dpi: f64,
    anti_alias: bool,
    w: u32,
    h: u32,
) -> Option<image::GrayImage> {
    let page = tmp.pages.first()?;
    let mut planes = image::GrayImage::new(w, h.checked_mul(4)?);
    for k in 0..4u32 {
        let mut doc = tmp.clone();
        *doc.pages.first_mut()? =
            crate::export::plate_page(page, crate::export::Plate::Process(k as usize));
        let (png, pw, ph) = render_alone_png(&doc, dpi, false, anti_alias)?;
        if (pw, ph) != (w, h) {
            return None;
        }
        let img = crate::bitmap_fx::decode(&png)?;
        for (x, y, p) in img.enumerate_pixels() {
            planes.put_pixel(x, y + k * h, image::Luma([255 - p[0]]));
        }
    }
    Some(planes)
}

/// The most pixels Convert to Bitmap makes: a larger picture takes a
/// lower resolution. A CMYK one is worked out from four more renders, one
/// per ink, and takes fewer; a large sign at the resolution asked for ran
/// out of memory and closed the program (#4308).
const CONVERT_MAX_PIXELS: f64 = 120_000_000.0;
const CONVERT_MAX_PIXELS_CMYK: f64 = 40_000_000.0;

/// The resolution Convert to Bitmap renders `area` (mm) at for `dpi`
/// asked in `mode`: `dpi`, or lower when the picture would pass the
/// pixels the mode allows ([`CONVERT_MAX_PIXELS`]).
fn convert_dpi(area: Rect, dpi: f64, mode: crate::bitmap_modes::ConvertMode) -> f64 {
    let budget = if mode == crate::bitmap_modes::ConvertMode::Cmyk {
        CONVERT_MAX_PIXELS_CMYK
    } else {
        CONVERT_MAX_PIXELS
    };
    let px = |mm: f64, d: f64| (mm * d / 25.4).ceil().max(1.0);
    let pixels = px(area.width(), dpi) * px(area.height(), dpi);
    if !pixels.is_finite() || pixels <= budget {
        return dpi;
    }
    // A little under, so the rounding up of each side stays in.
    let mut d = dpi * (budget / pixels).sqrt() * 0.999;
    while d > 1e-3 && px(area.width(), d) * px(area.height(), d) > budget {
        d *= 0.99;
    }
    d
}

/// Most different inks a CMYK bitmap's pixels are worked out from one by
/// one; past it the pixels go through the profiles and back as a whole.
const CMYK_PIXEL_INKS: usize = 1 << 16;

/// The pixels and the ink planes (PNGs) of a CMYK bitmap rendered as
/// `img`, with `planes` from [`ink_planes`]: the inks of each pixel taken
/// to its full opacity (the planes hold them as on white paper, an edge
/// pixel half covered at half its ink), and the pixel the colour of its
/// inks, so a CMYK colour shows as it does as a vector. A picture with
/// more different inks than [`CMYK_PIXEL_INKS`] shows its pixels through
/// the profiles and back (`bitmap_fx::through_cmyk`).
fn cmyk_picture(
    img: &image::RgbaImage,
    mut planes: image::GrayImage,
) -> Option<(Vec<u8>, Vec<u8>)> {
    let (w, h) = img.dimensions();
    if planes.dimensions() != (w, h.checked_mul(4)?) {
        return None;
    }
    let mut colors: std::collections::HashMap<[u8; 4], [u8; 3]> = std::collections::HashMap::new();
    let mut out = img.clone();
    let mut many = false;
    for y in 0..h {
        for x in 0..w {
            let a = u32::from(img.get_pixel(x, y)[3]);
            let mut ink = [0u8; 4];
            for (k, v) in ink.iter_mut().enumerate() {
                let at = (x, y + k as u32 * h);
                let on_paper = u32::from(planes.get_pixel(at.0, at.1)[0]);
                *v = if a == 0 {
                    0
                } else {
                    ((on_paper * 255 + a / 2) / a).min(255) as u8
                };
                planes.put_pixel(at.0, at.1, image::Luma([*v]));
            }
            if many || a == 0 {
                continue;
            }
            let rgb = match colors.get(&ink) {
                Some(c) => *c,
                None if colors.len() >= CMYK_PIXEL_INKS => {
                    many = true;
                    continue;
                }
                None => {
                    let f = |v: u8| f32::from(v) / 255.0;
                    let c = Color::Cmyk {
                        c: f(ink[0]),
                        m: f(ink[1]),
                        y: f(ink[2]),
                        k: f(ink[3]),
                    }
                    .to_rgb8();
                    colors.insert(ink, c);
                    c
                }
            };
            let p = out.get_pixel_mut(x, y);
            p[0] = rgb[0];
            p[1] = rgb[1];
            p[2] = rgb[2];
        }
    }
    if many {
        out = crate::bitmap_fx::through_cmyk(img);
    }
    let png = crate::bitmap_fx::encode(&out)?;
    let mut buf = std::io::Cursor::new(Vec::new());
    planes.write_to(&mut buf, image::ImageFormat::Png).ok()?;
    Some((png, buf.into_inner()))
}

/// The first page of `tmp` ([`App::selection_alone`]) drawn into a PNG
/// at `dpi`: its bytes and pixel size.
pub fn render_alone_png(
    tmp: &tracedraw_core::Document,
    dpi: f64,
    transparent: bool,
    anti_alias: bool,
) -> Option<(Vec<u8>, u32, u32)> {
    let page = tmp.pages.first()?;
    let size = page.size;
    let (w, h, view) =
        tracedraw_render::ViewTransform::whole_page(size.width, size.height, dpi / 25.4);
    let mut pm = tracedraw_render::render_page(
        tmp,
        page.id,
        &tracedraw_render::RenderOptions {
            width: w,
            height: h,
            view,
            preview: None,
            wireframe: false,
            anti_alias,
            draft: false,
            focus: None,
            ..tracedraw_render::RenderOptions::default()
        },
    )?;
    if !transparent {
        let mut white = tiny_skia_white(w, h);
        white.draw_pixmap(
            0,
            0,
            pm.as_ref(),
            &Default::default(),
            tiny_skia::Transform::identity(),
            None,
        );
        pm = white;
    }
    let png = pm.encode_png().ok()?;
    Some((png, w, h))
}

fn tiny_skia_white(w: u32, h: u32) -> tiny_skia::Pixmap {
    let mut pm = tiny_skia::Pixmap::new(w.max(1), h.max(1))
        .unwrap_or_else(|| tiny_skia::Pixmap::new(1, 1).expect("1x1 pixmap"));
    pm.fill(tiny_skia::Color::WHITE);
    pm
}

/// Where text fitted to `path` (its local space) is placed: on a closed
/// path centred on the start (the highest point), on an open one with the
/// text's own alignment from the start. Returns the alignment and offset.
pub fn placement_on(
    path: &BezPath,
    closed: bool,
    align: tracedraw_core::TextAlign,
) -> (tracedraw_core::TextAlign, f64) {
    if !closed {
        return (align, 0.0);
    }
    let total = tracedraw_core::TextOnPath {
        path: path.clone(),
        offset: 0.0,
        distance: 0.0,
        mirror: false,
        ..Default::default()
    }
    .baseline()
    .length();
    // Centred text starts (total - width) / 2 along; half the length more
    // brings its middle round to the start.
    (tracedraw_core::TextAlign::Center, total / 2.0)
}

/// [`apply_case_runs`] for one text.
#[cfg(test)]
fn apply_case(text: &str, mode: CaseMode) -> String {
    apply_case_runs(&[text], mode).pop().unwrap_or_default()
}

/// Change Case on characters `from..to` of a text's spans, each span
/// keeping its look; a sentence or a word goes on from one span into
/// the next (#3270, #3762).
pub fn change_case_in_range(
    spans: &mut [tracedraw_core::TextSpan],
    from: usize,
    to: usize,
    mode: CaseMode,
) {
    // The part of each span inside the range, as byte ranges.
    let mut parts = Vec::new();
    let mut at = 0usize;
    for (i, s) in spans.iter().enumerate() {
        let n = s.text.chars().count();
        let (a, b) = (from.max(at), to.min(at + n));
        if a < b {
            let byte = |c: usize| {
                s.text
                    .char_indices()
                    .nth(c - at)
                    .map(|(k, _)| k)
                    .unwrap_or(s.text.len())
            };
            parts.push((i, byte(a), byte(b)));
        }
        at += n;
    }
    let runs: Vec<&str> = parts
        .iter()
        .map(|&(i, a, b)| spans[i].text.get(a..b).unwrap_or(""))
        .collect();
    let changed = apply_case_runs(&runs, mode);
    for (&(i, a, b), new) in parts.iter().zip(changed).rev() {
        if let Some(s) = spans.get_mut(i) {
            s.text.replace_range(a..b, &new);
        }
    }
}

/// [`apply_case`] for the runs of one text, each in its own look, as one
/// text: a sentence or a word goes on from one run into the next. Each run
/// was changed as a text of its own, so a bold word in the middle of a
/// sentence took a capital in Sentence case ("The big Dog runs."), and in
/// Title Case a word in two looks took a capital in the middle. A word
/// starts after any white space (a line break or a tab too, not only a
/// space).
pub fn apply_case_runs(runs: &[&str], mode: CaseMode) -> Vec<String> {
    // Sentence: the next letter starts a sentence. Title: the next
    // character starts a word.
    let mut start = true;
    runs.iter()
        .map(|text| match mode {
            CaseMode::Lower => text.to_lowercase(),
            CaseMode::Upper => text.to_uppercase(),
            CaseMode::Toggle => text
                .chars()
                .map(|c| {
                    if c.is_uppercase() {
                        c.to_lowercase().collect::<String>()
                    } else {
                        c.to_uppercase().collect::<String>()
                    }
                })
                .collect(),
            CaseMode::Title => {
                let mut out = String::new();
                for c in text.chars() {
                    if c.is_whitespace() {
                        out.push(c);
                        start = true;
                    } else if start {
                        out.extend(c.to_uppercase());
                        start = false;
                    } else {
                        out.extend(c.to_lowercase());
                    }
                }
                out
            }
            CaseMode::Sentence => {
                let mut out = String::new();
                for c in text.chars() {
                    if start && c.is_alphabetic() {
                        out.extend(c.to_uppercase());
                        start = false;
                    } else {
                        out.extend(c.to_lowercase());
                    }
                    if matches!(c, '.' | '!' | '?' | '\n') {
                        start = true;
                    }
                }
                out
            }
        })
        .collect()
}

impl App {
    /// Clear Blend: the selection's blends go (both objects stay).
    pub fn clear_blend(&mut self) {
        self.change_blends("Clear Blend", |_| None);
    }

    /// Blend the two selected objects: the first becomes the start with a
    /// live Blend effect, the second stays an object of its own, the
    /// blend's end (see `blend_link`). Three or more objects blend one
    /// into the next in the order they were picked, a chain of blends in
    /// one undo step, each with the same settings (#4389).
    pub fn blend_selection(
        &mut self,
        steps: u32,
        accel_objects: f64,
        accel_colors: f64,
        rotation: f64,
    ) {
        let shapes = self.selected_shapes();
        if shapes.len() < 2 {
            return;
        }
        let mut cmds = Vec::new();
        for pair in shapes.windows(2) {
            let start = &pair[0];
            let Some(end) = self.doc().shape_on_page(pair[1].id) else {
                return;
            };
            let mut effects = start.effects.clone();
            effects.retain(|e| !matches!(e, Effect::Blend { .. }));
            // The steps lie between the two objects in the stacking order.
            let mut options = self.blend_options;
            options.steps_below = self.stacked_below(end.id, start.id);
            effects.push(Effect::Blend {
                end: Box::new(crate::blend_link::end_copy(&end)),
                steps,
                accel_objects,
                accel_colors,
                rotation,
                path: None,
                rotate_on_path: false,
                end_id: Some(end.id),
                options,
            });
            cmds.push(Command::SetEffects {
                shape: start.id,
                effects,
            });
        }
        if let Err(e) = self.engine.run_batch("Blend", &cmds) {
            self.status = e.to_string();
        }
        self.selection = vec![shapes[0].id];
    }

    /// Attach a path to the blend of the selected object (click on a curve).
    /// The start and end objects go onto the path, one at each end (a
    /// chain of blends shares it out), so the blend lies on its new route
    /// at once; and when the objects and the curve all lie on a layer,
    /// they are grouped, so the blend and its path move as one and the
    /// group is what stays selected (#5039). One undo step.
    pub fn set_blend_path(&mut self, curve: ShapeId) {
        let Some(path_shape) = self.doc().shape_on_page(curve) else {
            return;
        };
        let page_path = path_shape.page_path();
        // The blends of the selection, also one picked by its end object
        // or by its group; a new path starts from its two ends again
        // (#2946). A chain (one blend's end the next one's start) goes
        // along the path in its order.
        let mut blends: Vec<(ShapeId, Option<ShapeId>)> = self
            .selected_blends()
            .into_iter()
            .filter(|(id, _)| *id != curve)
            .map(|(id, e)| match e {
                Effect::Blend { end_id, .. } => (id, end_id),
                _ => (id, None),
            })
            .collect();
        if blends.is_empty() {
            return;
        }
        if let Some(first) = blends
            .iter()
            .position(|(s, _)| !blends.iter().any(|(_, e)| *e == Some(*s)))
        {
            let mut ordered = vec![blends.remove(first)];
            while let Some(i) = blends
                .iter()
                .position(|(s, _)| ordered.last().and_then(|(_, e)| *e) == Some(*s))
            {
                ordered.push(blends.remove(i));
            }
            ordered.append(&mut blends);
            blends = ordered;
        }
        let n = blends.len();
        let mut cmds = Vec::new();
        let mut placed: Vec<ShapeId> = Vec::new();
        for (k, (id, end_id)) in blends.iter().enumerate() {
            let Some(s) = self.doc().find_shape(*id).cloned() else {
                continue;
            };
            // The path lives where the object's effects do: in the space
            // of the group holding it, the page for an object on a layer.
            let parent = self
                .doc()
                .parent_transform(*id)
                .unwrap_or(Affine::IDENTITY);
            let det = parent.determinant();
            let path = if det.is_finite() && det.abs() > 1e-12 {
                parent.inverse() * page_path.clone()
            } else {
                page_path.clone()
            };
            let range = [k as f64 / n as f64, (k + 1) as f64 / n as f64];
            let mut effects = s.effects.clone();
            for e in effects.iter_mut() {
                if let Effect::Blend {
                    path: p, options, ..
                } = e
                {
                    *p = Some(path.clone());
                    options.path_range = (n > 1).then_some(range);
                }
            }
            cmds.push(Command::SetEffects {
                shape: *id,
                effects,
            });
            // Each object's centre onto the path, once (a chain's middle
            // objects are the end of one blend and the start of the next).
            for (obj, share) in [(Some(*id), range[0]), (*end_id, range[1])] {
                let Some(obj) = obj.filter(|o| !placed.contains(o)) else {
                    continue;
                };
                placed.push(obj);
                let Some(on_page) = self.doc().shape_on_page(obj) else {
                    continue;
                };
                let Some((at, _)) = tracedraw_core::live::point_along(&page_path, share) else {
                    continue;
                };
                let d = at - on_page.bounds().center();
                if d.hypot() > 1e-6 && d.hypot().is_finite() {
                    cmds.push(Command::TransformShapes {
                        shapes: vec![obj],
                        transform: Affine::translate(d),
                    });
                }
            }
        }
        // The blend and its path as one group, when all of it lies on one
        // layer (objects inside groups or frames stay where they are).
        let mut members: Vec<ShapeId> = placed.clone();
        members.push(curve);
        let layer_of = |id: ShapeId| self.doc().shape(id).ok().map(|(l, _)| l.id);
        let one_layer = members
            .iter()
            .map(|id| layer_of(*id))
            .collect::<Option<Vec<_>>>()
            .is_some_and(|ls| ls.windows(2).all(|w| w[0] == w[1]));
        let group = one_layer && n == 1 && placed.len() == 2 && !placed.contains(&curve);
        if group {
            cmds.push(Command::Group { shapes: members });
        }
        if let Err(e) = self.engine.run_batch("Blend Path", &cmds) {
            self.status = e.to_string();
            return;
        }
        self.refresh_blends();
        if group {
            if let Some(g) = blends
                .first()
                .and_then(|(id, _)| self.doc().ancestors(*id).first().copied())
            {
                self.selection = vec![g];
            }
        }
    }

    pub fn create_symbol_from_selection(&mut self) {
        let shapes = self.selected_shapes();
        if shapes.is_empty() {
            return;
        }
        let Some(layer) = self.active_layer() else {
            return;
        };
        // One symbol per selection: group the shapes when there are several.
        let b = self.selection_bounds().unwrap_or_default();
        let mut def = if shapes.len() == 1 {
            shapes[0].clone()
        } else {
            let mut g = Shape::new(
                ShapeId(0),
                ShapeKind::Group {
                    children: shapes.clone(),
                },
            );
            g.fill = Fill::None;
            g
        };
        // Symbol definition is placed at the origin.
        def.transform_by(Affine::translate((-b.x0, -b.y0)));
        def.id = ShapeId(0);
        let index = self.doc().symbols.len();
        let name = format!("Symbol {}", index + 1);
        let id = self.engine.new_shape_id();
        let mut inst = Shape::new(id, ShapeKind::SymbolInstance { index });
        inst.transform = Affine::translate((b.x0, b.y0));
        inst.fill = Fill::None;
        inst.stroke = None;
        let ids: Vec<ShapeId> = shapes.iter().map(|s| s.id).collect();
        let cmds = vec![
            Command::AddSymbol {
                symbol: tracedraw_core::Symbol { name, shape: def },
            },
            Command::DeleteShapes { shapes: ids },
            Command::AddShape { layer, shape: inst },
        ];
        if let Err(e) = self.engine.run_batch("New Symbol", &cmds) {
            self.status = e.to_string();
        }
        self.selection = vec![id];
    }

    /// Symbols docker > By similarity: every group copying the selected
    /// group, at any depth of layers, groups and clip frames, becomes an
    /// instance of one symbol where the group stood; the group's labels
    /// stay text beside the instance (#2343). One undo step.
    pub fn symbolize_similar(&mut self) {
        let shapes = self.selected_shapes();
        // The sample: a selected group, else a selected instance's
        // definition, else the selected non-text objects themselves.
        let graphics: Vec<Shape> = if let Some(g) = shapes
            .iter()
            .find(|s| matches!(s.kind, ShapeKind::Group { .. }))
        {
            tracedraw_core::symbols::split_group(g)
                .map(|(gr, _)| gr.into_iter().cloned().collect())
                .unwrap_or_default()
        } else if let Some(index) = shapes.iter().find_map(|s| match s.kind {
            ShapeKind::SymbolInstance { index } => Some(index),
            _ => None,
        }) {
            self.doc()
                .symbols
                .get(index)
                .map(|sym| {
                    tracedraw_core::symbols::definition_objects(&sym.shape)
                        .into_iter()
                        .cloned()
                        .collect()
                })
                .unwrap_or_default()
        } else {
            shapes
                .iter()
                .filter(|s| !matches!(s.kind, ShapeKind::Text { .. }))
                .cloned()
                .collect()
        };
        if graphics.is_empty() {
            self.status = crate::i18n::tr("status.symbolize_needs_group");
            self.symbolize_report = Some(crate::i18n::tr("status.symbolize_needs_group"));
            return;
        }
        let refs: Vec<&Shape> = graphics.iter().collect();
        let plan = match tracedraw_core::symbols::plan_graphics(self.doc(), &refs, None) {
            Ok(p) => p,
            Err(e) => {
                self.status = e;
                return;
            }
        };
        if plan.matches.is_empty() {
            self.status = crate::i18n::tr("status.symbolize_none");
            self.symbolize_report = Some(crate::i18n::tr("status.symbolize_none"));
            return;
        }
        let cmds = tracedraw_core::symbols::commands(&plan, || self.engine.new_shape_id());
        if let Err(e) = self.engine.run_batch("Symbolize Similar", &cmds) {
            self.status = e.to_string();
            return;
        }
        self.symbolize_report = Some(crate::i18n::trf(
            "status.symbolized",
            &[
                ("n", &plan.matches.len().to_string()),
                ("name", &plan.name),
            ],
        ));
        self.selection.clear();
    }

    /// New Symbol from a menu or panel: the symbol is made, then a small
    /// window asks for its name, the number it got chosen to type over
    /// (#4643).
    pub fn create_symbol_and_name(&mut self) {
        let before = self.doc().symbols.len();
        self.create_symbol_from_selection();
        let symbols = &self.doc().symbols;
        if symbols.len() > before {
            let index = symbols.len() - 1;
            let name = symbols[index].name.clone();
            self.dialog = crate::ui::dialogs::Dialog::NameSymbol { index, name };
        }
    }

    /// Symbols docker: rename symbol `index` (double-click its name).
    pub fn rename_symbol(&mut self, index: usize, name: String) {
        let name = name.trim().to_string();
        if name.is_empty() {
            return;
        }
        self.run(Command::SetSymbolName { index, name });
    }

    /// Symbols docker > Replace: merge symbol `from` into `to`; every
    /// instance follows and the source definition goes. One undo step.
    pub fn merge_symbols(&mut self, from: usize, to: usize) {
        if self.clip_frame_edit.is_some() {
            self.status = crate::i18n::tr("status.symbol_merge_finish_edit");
            return;
        }
        let (Some(a), Some(b)) = (
            self.doc().symbols.get(from).map(|s| s.name.clone()),
            self.doc().symbols.get(to).map(|s| s.name.clone()),
        ) else {
            return;
        };
        let n = crate::ui::dockers2::symbol_uses(self.doc(), from);
        self.run(Command::MergeSymbols { from, to });
        self.symbolize_report = Some(crate::i18n::trf(
            "status.symbol_merged",
            &[("n", &n.to_string()), ("from", &a), ("to", &b)],
        ));
    }

    pub fn insert_symbol_instance(&mut self, index: usize) {
        let Some(layer) = self.active_layer() else {
            return;
        };
        let c = self.page_rect().center();
        let dc = self
            .doc()
            .symbols
            .get(index)
            .map(|s| s.shape.visual_bounds_with(&self.doc().symbols).center())
            .filter(|p| p.x.is_finite() && p.y.is_finite())
            .unwrap_or(Point::ZERO);
        let id = self.engine.new_shape_id();
        let mut inst = Shape::new(id, ShapeKind::SymbolInstance { index });
        inst.transform = Affine::translate(c - dc);
        inst.fill = Fill::None;
        inst.stroke = None;
        self.run(Command::AddShape { layer, shape: inst });
        self.selection = vec![id];
    }

    /// Symbols docker > Revert to objects: replace selected instances by
    /// copies of their definition.
    pub fn revert_symbol_instances(&mut self) {
        let symbols = self.doc().symbols.clone();
        let mut cmds = Vec::new();
        let mut new_sel = Vec::new();
        for s in self.selected_shapes() {
            if let ShapeKind::SymbolInstance { index } = s.kind {
                let Some(def) = symbols.get(index) else {
                    continue;
                };
                let Ok((layer, _)) = self.doc().shape(s.id) else {
                    continue;
                };
                let layer = layer.id;
                // New ids for the objects inside a group definition
                // too: each instance reverted brought the same ones (#3066).
                let id = self.engine.new_shape_id();
                let mut copy = crate::app::reid_pub(def.shape.clone(), id, &mut self.engine);
                copy.absorb(s.transform);
                new_sel.push(copy.id);
                cmds.push(Command::DeleteShapes { shapes: vec![s.id] });
                cmds.push(Command::AddShape { layer, shape: copy });
            }
        }
        if !cmds.is_empty() {
            let _ = self.engine.run_batch("Revert Symbol", &cmds);
            self.selection = new_sel;
        }
    }

    /// The symbol whose objects are being edited (Edit Symbol), when the
    /// edit going on is one.
    pub fn symbol_edit_index(&self) -> Option<usize> {
        if let Some(se) = &self.symbol_edit {
            return (se.index < self.doc().symbols.len()).then_some(se.index);
        }
        let (frame, _) = self.clip_frame_edit.as_ref()?;
        match self.doc().find_shape(*frame)?.kind {
            ShapeKind::SymbolInstance { index } => Some(index),
            _ => None,
        }
    }

    /// Where the origin of the symbol being edited sits on the clean
    /// sheet, so the canvas can mark it lightly.
    pub fn symbol_edit_origin(&self) -> Option<Point> {
        self.symbol_edit
            .as_ref()
            .filter(|se| !se.in_place)
            .map(|se| se.placement * Point::ZERO)
    }

    /// A symbol is edited where its instance stands, the drawing shown
    /// around it (#5088).
    pub fn symbol_edit_in_place(&self) -> bool {
        self.symbol_edit_index().is_some()
            && self.symbol_edit.as_ref().is_some_and(|se| se.in_place)
    }

    /// A symbol is edited on its clean sheet, the rest of the drawing
    /// hidden.
    pub fn symbol_clean_sheet(&self) -> bool {
        self.symbol_edit_index().is_some() && !self.symbol_edit_in_place()
    }

    /// The objects of the symbol edited in place as they stand now, in
    /// the symbol's own space: what its instances show while it is
    /// edited (#5088).
    pub fn symbol_live_definition(&self) -> Option<Shape> {
        let se = self.symbol_edit.as_ref().filter(|se| se.in_place)?;
        let inst = se.instance?;
        let t = self.doc().shape_on_page(inst)?.transform;
        if !invertible(t) {
            return None;
        }
        let mut parts: Vec<Shape> = self
            .clip_edit_contents()
            .iter()
            .filter_map(|id| self.doc().find_shape(*id).cloned())
            .collect();
        if parts.is_empty() {
            return None;
        }
        let mut def = if parts.len() == 1 {
            parts.remove(0)
        } else {
            let mut g = Shape::new(ShapeId(0), ShapeKind::Group { children: parts });
            g.fill = Fill::None;
            g
        };
        def.transform_by(t.inverse());
        def.id = ShapeId(0);
        Some(def)
    }

    /// The drawing as the canvas shows it while a symbol is edited in
    /// place: every other instance with the symbol's objects as they
    /// stand, the instance being edited left out (its objects show in
    /// its place). Made once a change (#5088).
    pub fn symbol_in_place_doc(&self) -> Option<std::rc::Rc<tracedraw_core::Document>> {
        if !self.symbol_edit_in_place() {
            return None;
        }
        let rev = self.engine.revision();
        if let Some((r, doc)) = self.symbol_live_doc.borrow().as_ref() {
            if *r == rev {
                return Some(doc.clone());
            }
        }
        let se = self.symbol_edit.as_ref()?;
        let def = self.symbol_live_definition()?;
        let mut doc = self.doc().clone();
        doc.symbols.get_mut(se.index)?.shape = def;
        if let Some(inst) = se.instance.and_then(|id| doc.find_shape_mut(id)) {
            inst.visible = false;
        }
        let doc = std::rc::Rc::new(doc);
        *self.symbol_live_doc.borrow_mut() = Some((rev, doc.clone()));
        Some(doc)
    }

    fn fit_symbol_edit_view(&mut self) {
        if self.canvas_rect.min.x.is_finite()
            && self.canvas_rect.min.y.is_finite()
            && self.canvas_rect.width() > 1.0
            && self.canvas_rect.height() > 1.0
        {
            if let Some(b) = self.selection_bounds() {
                let pad_x = (b.width() * 0.25).max(2.0);
                let pad_y = (b.height() * 0.25).max(2.0);
                self.view.fit(b.inflate(pad_x, pad_y), self.canvas_rect);
            }
        }
    }

    fn restore_symbol_edit_view(&mut self, se: &SymbolEdit) {
        // Edited in place, the view never left the drawing (#5088).
        if !se.in_place {
            self.view.zoom = se.return_zoom;
            self.view.origin = se.return_origin;
        }
        let sel: Vec<ShapeId> = match se.instance {
            Some(id) if self.doc().find_shape(id).is_some() => vec![id],
            _ => se
                .return_selection
                .iter()
                .copied()
                .filter(|id| self.doc().find_shape(*id).is_some())
                .collect(),
        };
        self.select(sel);
    }

    /// The one symbol instance selected, for Edit Symbol.
    pub fn selected_symbol_instance(&self) -> Option<ShapeId> {
        match self.selected_shapes().as_slice() {
            [s] if matches!(s.kind, ShapeKind::SymbolInstance { .. }) => Some(s.id),
            _ => None,
        }
    }

    /// Edit Symbol from the Symbols docker: open symbol `index`'s
    /// definition upright at 1:1 on a clean sheet without placing a new
    /// instance on the page. Finish writes the edited objects back into
    /// the definition so every instance follows; Cancel discards them.
    pub fn edit_symbol(&mut self, index: usize) {
        if self.clip_frame_edit.is_some() {
            return;
        }
        self.finish_text();
        let Some(def) = self.doc().symbols.get(index).map(|s| s.shape.clone()) else {
            return;
        };
        let layer = self.active_layer().or_else(|| {
            self.doc()
                .page(self.page)
                .ok()
                .and_then(|p| p.layers.iter().rev().find(|l| !l.locked).map(|l| l.id))
        });
        let Some(layer) = layer else {
            return;
        };
        let dc = def.visual_bounds_with(&self.doc().symbols).center();
        let c = self.page_rect().center();
        let shift = if dc.x.is_finite() && dc.y.is_finite() {
            c - dc
        } else {
            tracedraw_core::geometry::Vec2::ZERO
        };
        let placement = Affine::translate(shift);
        let outside: std::collections::HashSet<ShapeId> = self
            .page_layers()
            .iter()
            .flat_map(|l| &l.shapes)
            .map(|s| s.id)
            .collect();
        let return_zoom = self.view.zoom;
        let return_origin = self.view.origin;
        let return_selection = self.selection.clone();
        let engine = &mut self.engine;
        let mut copy = def.with_fresh_ids(&mut || engine.new_shape_id());
        copy.transform_by(placement);
        let first = copy.id;
        let before = self.engine.last_step_id();
        if let Err(e) = self
            .engine
            .run_batch("Edit Symbol", &[Command::AddShape { layer, shape: copy }])
        {
            self.status = e.to_string();
            return;
        }
        let se = SymbolEdit {
            index,
            instance: None,
            placement,
            return_zoom,
            return_origin,
            return_selection,
            in_place: false,
        };
        self.mark_symbol_edit_step(before, ShapeId(0), &outside, true, se.clone());
        self.clip_frame_edit = Some((ShapeId(0), outside));
        self.symbol_edit = Some(se);
        self.select(vec![first]);
        self.fit_symbol_edit_view();
        self.status = tr("status.editing_symbol");
    }

    /// Edit Symbol (#1980): the objects of the symbol shown by `instance`
    /// open on a clean sheet where the instance places them, while the
    /// rest of the drawing is hidden. Finish (the bar, the menu, Esc with
    /// nothing selected, a Ctrl+click off them) makes them the symbol's
    /// objects again, so every instance shows the change.
    pub fn edit_symbol_instance(&mut self, instance: ShapeId) {
        if self.clip_frame_edit.is_some() {
            return;
        }
        self.finish_text();
        let doc = self.doc();
        let Some(inst) = doc.shape_on_page(instance) else {
            return;
        };
        let ShapeKind::SymbolInstance { index } = inst.kind else {
            return;
        };
        let Some(def) = doc.symbols.get(index).map(|s| s.shape.clone()) else {
            return;
        };
        let top = doc.top_level_of(instance).unwrap_or(instance);
        let Ok((layer, _)) = doc.shape(top) else {
            return;
        };
        let layer = layer.id;
        // An instance squeezed flat cannot give its objects back through
        // its matrix: edit the definition upright instead.
        if !invertible(inst.transform) {
            self.edit_symbol(index);
            return;
        }
        let placement = inst.transform;
        let return_zoom = self.view.zoom;
        let return_origin = self.view.origin;
        let outside: std::collections::HashSet<ShapeId> = self
            .page_layers()
            .iter()
            .flat_map(|l| &l.shapes)
            .map(|s| s.id)
            .filter(|id| *id != instance)
            .collect();
        let engine = &mut self.engine;
        let mut copy = def.with_fresh_ids(&mut || engine.new_shape_id());
        copy.transform_by(placement);
        let first = copy.id;
        let before = self.engine.last_step_id();
        if let Err(e) = self
            .engine
            .run_batch("Edit Symbol", &[Command::AddShape { layer, shape: copy }])
        {
            self.status = e.to_string();
            return;
        }
        let in_place = self.settings.symbols_in_place;
        let se = SymbolEdit {
            index,
            instance: Some(instance),
            placement,
            return_zoom,
            return_origin,
            return_selection: vec![instance],
            in_place,
        };
        self.mark_symbol_edit_step(before, instance, &outside, true, se.clone());
        self.clip_frame_edit = Some((instance, outside));
        self.symbol_edit = Some(se);
        self.select(vec![first]);
        // In place the view stays where it is (#5088).
        if !in_place {
            self.fit_symbol_edit_view();
        }
        self.status = tr("status.editing_symbol");
    }

    /// The end of Edit Symbol: `contents` (page objects, in their order)
    /// become the objects of symbol `se.index`, placed back by the
    /// inverse of the edit placement, and leave the page; one undo step.
    /// A symbol left with no objects keeps the ones it had. Contents that
    /// hold an instance of the symbol itself keep the edit going, with
    /// a message.
    fn finish_symbol_edit(
        &mut self,
        frame: ShapeId,
        se: SymbolEdit,
        contents: Vec<ShapeId>,
        outside: std::collections::HashSet<ShapeId>,
    ) {
        let t = match se.instance {
            Some(inst) => match self.doc().shape_on_page(inst).map(|s| s.transform) {
                Some(t) => t,
                None => {
                    self.restore_symbol_edit_view(&se);
                    self.status = String::new();
                    return;
                }
            },
            None => se.placement,
        };
        let mut parts: Vec<Shape> = contents
            .iter()
            .filter_map(|id| self.doc().find_shape(*id).cloned())
            .collect();
        if parts.is_empty() || !invertible(t) || se.index >= self.doc().symbols.len() {
            self.restore_symbol_edit_view(&se);
            self.status = String::new();
            return;
        }
        let mut def = if parts.len() == 1 {
            parts.remove(0)
        } else {
            let mut g = Shape::new(ShapeId(0), ShapeKind::Group { children: parts });
            g.fill = Fill::None;
            g
        };
        def.transform_by(t.inverse());
        def.id = ShapeId(0);
        let cmds = [
            Command::SetSymbolShape {
                index: se.index,
                shape: def,
            },
            Command::DeleteShapes { shapes: contents },
        ];
        let before = self.engine.last_step_id();
        if let Err(e) = self.engine.run_batch("Finish Editing Symbol", &cmds) {
            self.status = match e {
                tracedraw_core::Error::SymbolCycle(_) => tr("status.symbol_holds_itself"),
                e => e.to_string(),
            };
            // Still editing: the objects are all there to be put right.
            self.clip_frame_edit = Some((frame, outside));
            self.symbol_edit = Some(se);
            return;
        }
        self.mark_symbol_edit_step(before, frame, &outside, false, se.clone());
        self.restore_symbol_edit_view(&se);
        self.status = String::new();
    }
}

impl App {
    /// Cancel beside Finish (#3437): the objects put on the clean sheet
    /// to edit the symbol go away and the symbol keeps the objects it
    /// had; one undo step, after which undo goes back into the edit.
    pub fn cancel_symbol_edit(&mut self) {
        if self.symbol_edit_index().is_none() {
            return;
        }
        let contents = self.clip_edit_contents();
        let Some((frame, outside)) = self.clip_frame_edit.take() else {
            return;
        };
        let se = self.symbol_edit.take().unwrap_or(SymbolEdit {
            index: 0,
            instance: (frame != ShapeId(0)).then_some(frame),
            placement: Affine::IDENTITY,
            return_zoom: self.view.zoom,
            return_origin: self.view.origin,
            return_selection: if frame != ShapeId(0) {
                vec![frame]
            } else {
                Vec::new()
            },
            in_place: false,
        });
        let before = self.engine.last_step_id();
        if !contents.is_empty() {
            if let Err(e) = self.engine.run_batch(
                "Cancel Editing Symbol",
                &[Command::DeleteShapes { shapes: contents }],
            ) {
                self.status = e.to_string();
                self.clip_frame_edit = Some((frame, outside));
                self.symbol_edit = Some(se);
                return;
            }
        }
        self.mark_symbol_edit_step(before, frame, &outside, false, se.clone());
        self.restore_symbol_edit_view(&se);
        self.status = String::new();
    }

    /// The Symbols docker's Duplicate (#3437): a new symbol drawing the
    /// same objects as symbol `index` (copies of them, with ids of their
    /// own), named after it, with no instance placed; one undo step.
    pub fn duplicate_symbol(&mut self, index: usize) {
        let Some(sym) = self.doc().symbols.get(index).cloned() else {
            return;
        };
        let engine = &mut self.engine;
        let mut shape = sym.shape.with_fresh_ids(&mut || engine.new_shape_id());
        shape.id = ShapeId(0);
        let name = trf("docker.symbol_copy_name", &[("name", &sym.name)]);
        let _ = self.engine.run_with_label(
            &Command::AddSymbol {
                symbol: tracedraw_core::Symbol { name, shape },
            },
            "Duplicate Symbol",
        );
    }
}

/// Whether `t` can be undone (an instance scaled to nothing cannot).
fn invertible(t: Affine) -> bool {
    let d = t.determinant();
    d.is_finite() && d.abs() > 1e-12
}

impl App {
    /// Whether text set in `family` draws with an installed or carried
    /// font of that family. A face named with its weight ("Titillium Web
    /// SemiBold") is drawn by its family's face of that weight, so it is
    /// not missing when the family is there (#892).
    pub fn font_installed(&self, family: &str) -> bool {
        self.font_families.iter().any(|g| g == family)
            || tracedraw_text::split_weight(family)
                .is_some_and(|(base, _)| self.font_families.iter().any(|g| g == base))
    }

    /// Fonts used by the document (in groups, tables and symbols too) that
    /// are neither installed nor carried by a drawing (Font Manager,
    /// missing-font substitution notice).
    pub fn check_missing_fonts(&mut self) {
        // Fonts still being installed are not missing: the check runs
        // again once they are in (`poll_font_installs`).
        if !self.font_installs.is_empty() {
            self.missing_fonts.clear();
            return;
        }
        let missing: Vec<String> = self
            .doc()
            .font_families_used()
            .into_iter()
            .filter(|f| !self.font_installed(f))
            .collect();
        if !missing.is_empty() {
            self.status = trf("status.missing_fonts", &[("f", &with_stand_ins(&missing))]);
        }
        self.missing_fonts = missing;
    }
}

/// Missing families with the installed font that draws their text, for
/// messages: "Arial (Liberation Sans), Futura (DejaVu Sans)".
pub(crate) fn with_stand_ins(missing: &[String]) -> String {
    missing
        .iter()
        .map(|f| match tracedraw_text::fonts().substitute(f) {
            Some(s) if s != *f => format!("{f} ({s})"),
            _ => f.clone(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Past this many objects (copies included) the Fit Objects to Path
/// preview shows each object as its box.
pub const FIT_PREVIEW_OUTLINES: usize = 200;

/// What the Fit Objects to Path preview was worked out for.
#[derive(Debug, Clone, PartialEq)]
pub struct FitPreviewKey {
    settings: FitPathSettings,
    revision: u64,
    drawing: Option<u64>,
    selection: Vec<ShapeId>,
}

pub use crate::fit_path::{
    FitAlign, FitCopies, FitMeasure, FitOrder, FitPathSettings, FitPlace, FitReference,
    FitRotation, FitSpacing, FitSpin,
};

/// The command that gives bitmap `s` the pixels `png` (same size), its
/// place and live effects kept. `None` for another kind of object.
fn bitmap_with_png(s: &Shape, png: Vec<u8>) -> Option<Command> {
    let ShapeKind::Bitmap {
        rect,
        width_px,
        height_px,
        fx,
        ..
    } = &s.kind
    else {
        return None;
    };
    Some(Command::SetShapeKind {
        shape: s.id,
        kind: ShapeKind::Bitmap {
            rect: *rect,
            width_px: *width_px,
            height_px: *height_px,
            png: png.into(),
            fx: fx.clone(),
        },
    })
}

/// The area the outlines of `s` (placed on the page by `parent`) cover,
/// as the renderer draws them: out to their reach from the path (half
/// the width, all of it outside or inside, the widest node of a
/// variable width, scaled with the object when they scale with it),
/// their mitred corners and their arrowheads; those of a group's objects
/// and of a clip frame's frame too. `None` without an outline (#2369).
fn outline_area(s: &Shape, parent: Affine) -> Option<Rect> {
    if !s.visible {
        return None;
    }
    let to_page = parent * s.transform;
    match &s.kind {
        ShapeKind::Group { children } => children
            .iter()
            .filter_map(|c| outline_area(c, to_page))
            .reduce(|a, b| a.union(b)),
        ShapeKind::ClipFrame { frame, .. } => outline_area(frame, to_page),
        _ => {
            let st = s.stroke.as_ref()?;
            let reach = crate::interaction::outline_reach(s, to_page);
            let mut placed = s.clone();
            placed.transform = to_page;
            let path = placed.page_path();
            let finite = |r: &Rect| {
                r.x0.is_finite() && r.y0.is_finite() && r.x1.is_finite() && r.y1.is_finite()
            };
            let mut area = placed.bounds().inflate(reach, reach);
            if reach > 0.0 {
                // The same reach on both sides of the path, with the
                // outline's joins: a mitred corner reaches further.
                let mut band = st.clone();
                band.width = 2.0 * reach;
                band.widths.clear();
                band.dash.clear();
                band.position = tracedraw_core::OutlinePosition::Center;
                let b = tracedraw_core::shaping::stroke_area(&path, &band).bounding_box();
                if finite(&b) && b.area() > 0.0 {
                    area = area.union(b);
                }
            }
            for head in tracedraw_core::style::arrowhead_paths(&path, st) {
                let b = head.bounding_box();
                if finite(&b) {
                    area = area.union(b);
                }
            }
            finite(&area).then_some(area)
        }
    }
}

/// How far past its visual bounds `s` or an object in it draws, mm: its
/// widest outer shadow (offset and feathering), glow or Gaussian blur.
fn effects_reach(s: &Shape) -> f64 {
    use tracedraw_core::live::Effect;
    let own = s
        .effects
        .iter()
        .map(|e| match e {
            Effect::OuterShadow { offset, blur, .. } => blur.abs() + offset.hypot(),
            Effect::Glow { blur, .. } => blur.abs(),
            // Drawn with three box passes of the radius each: it fades
            // out three radii past the edge (#4979).
            Effect::GaussianBlur { radius, pins } => {
                3.0 * tracedraw_core::live::blur_reach(*radius, pins)
            }
            // Whole dots reach half a cell past the edge.
            Effect::Halftone { size, .. } => size.abs(),
            _ => 0.0,
        })
        .filter(|r| r.is_finite())
        .fold(0.0f64, f64::max);
    let inner = match &s.kind {
        ShapeKind::Group { children } => children.iter().map(effects_reach).fold(0.0, f64::max),
        _ => 0.0,
    };
    own.max(inner)
}

/// The area the pictures of the bitmap effects on `s` (inside `parent`)
/// and on the objects in it cover, in page space: a Gaussian Blur from
/// Bitmap Effects spreads its picture past the object, and Convert to
/// Bitmap cut it at the object's box (#6103). `None` when nothing in it
/// is drawn as such a picture.
fn picture_reach(s: &Shape, parent: Affine) -> Option<Rect> {
    if !s.visible {
        return None;
    }
    let to_page = parent * s.transform;
    let own = s.picture().map(|mut p| {
        p.transform = to_page;
        p.bounds()
    });
    let own = own.filter(|r| r.x0.is_finite() && r.y0.is_finite() && r.x1.is_finite() && r.y1.is_finite());
    let inner = match &s.kind {
        ShapeKind::Group { children } => children
            .iter()
            .filter_map(|c| picture_reach(c, to_page))
            .reduce(|a, b| a.union(b)),
        ShapeKind::ClipFrame { frame, .. } => picture_reach(frame, to_page),
        _ => None,
    };
    match (own, inner) {
        (Some(a), Some(b)) => Some(a.union(b)),
        (a, b) => a.or(b),
    }
}

/// The area the drop shadows of `s` (inside `parent`) and of the objects
/// in it cover, in page space: the shadow's box grown by its feathering.
/// `None` when nothing in it casts a shadow.
fn shadow_reach(s: &Shape, parent: Affine) -> Option<Rect> {
    if !s.visible {
        return None;
    }
    let to_page = parent * s.transform;
    let own = s.shadow.filter(|sh| sh.opacity > 0.0).and_then(|sh| {
        let mut placed = s.clone();
        placed.transform = to_page;
        let r = sh.bounds(placed.bounds());
        (r.x0.is_finite() && r.y0.is_finite() && r.x1.is_finite() && r.y1.is_finite()).then_some(r)
    });
    let inner = match &s.kind {
        ShapeKind::Group { children } => children
            .iter()
            .filter_map(|c| shadow_reach(c, to_page))
            .reduce(|a, b| a.union(b)),
        ShapeKind::ClipFrame { frame, .. } => shadow_reach(frame, to_page),
        _ => None,
    };
    match (own, inner) {
        (Some(a), Some(b)) => Some(a.union(b)),
        (a, b) => a.or(b),
    }
}

/// The object data key holding the scale an object reads 100% at
/// (#2761): its transform's horizontal and vertical scale factors when
/// the property bar's 100% button was pressed, as "sx sy".
pub const SCALE_BASE_KEY: &str = "scale.base";

/// How far an object's transformation stretches it each way, as factors
/// (1 = the size it was drawn at); None when degenerate.
fn transform_scale(s: &tracedraw_core::document::Shape) -> Option<(f64, f64)> {
    let [a, b, c, d, _, _] = s.transform.as_coeffs();
    let (sx, sy) = (a.hypot(b), c.hypot(d));
    (sx.is_finite() && sy.is_finite() && sx > 1e-8 && sy > 1e-8).then_some((sx, sy))
}

/// The scale an object was made 100% at (#2761), from its data.
fn scale_base(s: &tracedraw_core::document::Shape) -> Option<(f64, f64)> {
    let (_, v) = s.data.iter().find(|(k, _)| k == SCALE_BASE_KEY)?;
    let mut it = v.split_whitespace().map(|n| n.parse::<f64>().ok());
    let (bx, by) = (it.next()??, it.next()??);
    (bx.is_finite() && by.is_finite() && bx > 1e-8 && by > 1e-8).then_some((bx, by))
}

/// A group made by Merge Shapes: a group whose live Grow Outline merges
/// its objects into one outline.
pub fn is_merge_group(s: &Shape) -> bool {
    matches!(s.kind, ShapeKind::Group { .. })
        && s.effects
            .iter()
            .any(|e| matches!(e, Effect::OffsetPath { merge: true, .. }))
}

/// The curves of one traced bitmap (`w` x `h` pixels shown in `rect`) as
/// shapes for the group placed over it: closed curves filled, open ones
/// stroked `stroke_px` wide, in groups by colour when the settings ask.
/// Trace Bitmap and the macros' `Bitmap.Trace` (#4537) both use it.
pub(crate) fn traced_shapes(
    settings: &crate::trace::Settings,
    traced: Vec<crate::trace::Traced>,
    w: u32,
    h: u32,
    rect: Rect,
    stroke_px: f64,
    new_id: &mut dyn FnMut() -> ShapeId,
) -> Vec<Shape> {
    let mut children = Vec::new();
    for t in traced {
        let sid = new_id();
        let path = crate::trace::to_rect(&t.path, w, h, rect);
        let path_box = tracedraw_core::geometry::Shape::bounding_box(&path);
        let mut s = Shape::new(
            sid,
            ShapeKind::Path {
                path,
                closed: t.closed,
            },
        );
        if t.closed {
            s.fill = match t.blend {
                Some(blend) => crate::trace::blend_fill(&blend, &path_box, w, h, rect),
                None => Fill::Solid(t.color),
            };
            s.stroke = None;
        } else {
            s.fill = Fill::None;
            let mm = stroke_px * rect.width() / w.max(1) as f64;
            // Round ends and corners, as the preview draws the lines.
            let mut line = tracedraw_core::Stroke::new(t.color, mm.max(0.1));
            line.cap = tracedraw_core::style::LineCap::Round;
            line.join = tracedraw_core::style::LineJoin::Round;
            s.stroke = Some(line);
        }
        children.push(s);
    }
    // Group by color: the curves of each colour in a group of their
    // own, in the order the colours stack. A colour whose curves lie
    // between other colours' gets a group for each run of them, so
    // nothing moves over or under another curve and the result looks
    // as the preview showed it. With Merge adjacent every colour is one
    // curve already: the box is greyed in the dialog and no groups are
    // made.
    if settings.group_by_color && !settings.merge_adjacent {
        let mut by_color: Vec<(Color, Vec<Shape>)> = Vec::new();
        for s in children.drain(..) {
            let c = match (&s.fill, &s.stroke) {
                (Fill::Solid(c), _) => *c,
                (_, Some(st)) => st.color,
                _ => Color::BLACK,
            };
            match by_color.last_mut().filter(|(k, _)| *k == c) {
                Some((_, v)) => v.push(s),
                None => by_color.push((c, vec![s])),
            }
        }
        for (_, shapes) in by_color {
            let gid = new_id();
            children.push(Shape::new(gid, ShapeKind::Group { children: shapes }));
        }
    }
    children
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::Tool;

    /// #3622, #3621: uniform transparency on and off, and the document
    /// palette's eyedropper, run as menu commands (so a shortcut can run
    /// them), each one undo step.
    #[test]
    fn transparency_and_palette_sampling_run_as_commands() {
        let ctx = crate::theme::ui_context();
        // A command run inside a frame, as a shortcut runs it.
        let run = |app: &mut App, key: &str| {
            let mut ran = false;
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                ran = crate::ui::menus::run_command(app, ui.ctx(), key);
            });
            out.textures_delta.clear();
            ran
        };
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: kurbo::Rect::new(0.0, 0.0, 10.0, 10.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.select(vec![id]);
        let opacity = |app: &App| app.doc().find_shape(id).map(|s| s.opacity);
        assert!(run(&mut app, "menu.object.transparency_apply"));
        assert_eq!(opacity(&app), Some(0.5), "50% at first");
        assert!(run(&mut app, "menu.object.transparency_remove"));
        assert_eq!(opacity(&app), Some(1.0));
        app.undo();
        assert_eq!(opacity(&app), Some(0.5));
        // The amount last used in the docker.
        app.transparency_default.amount = 30.0;
        app.apply_uniform_transparency();
        assert!((opacity(&app).unwrap() - 0.7).abs() < 1e-9);
        // The palette's eyedropper starts and stops as its button does.
        assert!(!app.pending_palette_sample);
        assert!(run(&mut app, "menu.window.palette_sample"));
        assert!(app.pending_palette_sample);
        run(&mut app, "menu.window.palette_sample");
        assert!(!app.pending_palette_sample);
    }

    /// Object > Flatten Transparency: a see-through blue square over a
    /// red one becomes an opaque purple bitmap in its place; the red one
    /// stays; one undo step.
    #[test]
    fn flatten_transparency_bakes_what_lies_beneath() {
        let mut app = App::headless();
        let square = |app: &mut App, c: tracedraw_core::Color| {
            let id = app
                .new_shape(ShapeKind::Rect {
                    rect: kurbo::Rect::new(0.0, 0.0, 10.0, 10.0),
                    radius: 0.0,
                    corners: None,
                })
                .expect("rect");
            app.run(Command::SetFill {
                shapes: vec![id],
                fill: Fill::Solid(c),
            });
            app.run(Command::SetStroke {
                shapes: vec![id],
                stroke: None,
            });
            id
        };
        let red = square(&mut app, tracedraw_core::Color::rgb8(255, 0, 0));
        let blue = square(&mut app, tracedraw_core::Color::rgb8(0, 0, 255));
        app.select(vec![blue]);
        app.transparency_default.amount = 50.0;
        app.apply_uniform_transparency();
        app.flatten_transparency();
        let [bid] = app.selection[..] else {
            panic!("{:?}", app.selection);
        };
        let b = app.doc().find_shape(bid).expect("bitmap").clone();
        assert!(app.doc().find_shape(blue).is_none());
        assert!(app.doc().find_shape(red).is_some());
        assert_eq!(b.opacity, 1.0);
        let ShapeKind::Bitmap { png, .. } = &b.kind else {
            panic!("{:?}", b.kind);
        };
        let img = crate::bitmap_fx::decode(png).expect("png");
        let (w, h) = img.dimensions();
        let c = img.get_pixel(w / 2, h / 2).0;
        assert!(
            c[0] > 100 && c[0] < 160 && c[1] < 20 && c[2] > 100 && c[2] < 160,
            "{c:?}"
        );
        assert_eq!(c[3], 255);
        app.undo();
        assert!(app.doc().find_shape(blue).is_some());
    }

    /// #3543: the text property bar's vertical alignment sets it in the
    /// frame of every selected paragraph text in one undo step; artistic
    /// text has none to show.
    #[test]
    fn the_text_bar_sets_the_vertical_alignment_of_paragraph_text() {
        use tracedraw_core::VerticalAlign;
        let mut app = App::headless();
        let text = |app: &mut App, frame: Option<tracedraw_core::Size>| {
            app.new_shape(ShapeKind::Text {
                spans: vec![tracedraw_core::TextSpan::new("lorem ipsum", "DejaVu Sans", 10.0)],
                origin: kurbo::Point::new(20.0, 150.0),
                frame,
                align: tracedraw_core::TextAlign::Left,
                para: Default::default(),
                on_path: None,
            })
            .expect("text")
        };
        let artistic = text(&mut app, None);
        app.select(vec![artistic]);
        assert_eq!(app.frame_text_vertical_align(), None);
        let a = text(&mut app, Some(tracedraw_core::Size::new(100.0, 60.0)));
        let b = text(&mut app, Some(tracedraw_core::Size::new(80.0, 40.0)));
        app.select(vec![artistic, a, b]);
        assert_eq!(app.frame_text_vertical_align(), Some(VerticalAlign::Top));
        let steps = app.engine.history_labels().0.len();
        app.set_frame_text_vertical_align(VerticalAlign::Bottom);
        assert_eq!(app.engine.history_labels().0.len(), steps + 1);
        let valign = |app: &App, id| match &app.doc().find_shape(id).expect("text").kind {
            ShapeKind::Text { para, .. } => para.vertical_align,
            _ => unreachable!(),
        };
        assert_eq!((valign(&app, a), valign(&app, b)), (VerticalAlign::Bottom, VerticalAlign::Bottom));
        assert_eq!(app.frame_text_vertical_align(), Some(VerticalAlign::Bottom));
        app.undo();
        assert_eq!(valign(&app, a), VerticalAlign::Top);
    }

    /// A palette bar changes the selected objects' colours to its nearest
    /// ones, inside groups too, one undo step; other objects keep theirs
    /// (#3534).
    #[test]
    fn the_selection_moves_to_the_nearest_colours_of_a_palette() {
        let mut app = App::headless();
        let rect = |app: &mut App, x: f64| {
            app.new_shape(ShapeKind::Rect {
                rect: kurbo::Rect::new(x, 0.0, x + 10.0, 10.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect")
        };
        let a = rect(&mut app, 0.0);
        let b = rect(&mut app, 20.0);
        let c = rect(&mut app, 40.0);
        app.select(vec![a]);
        app.apply_fill(Fill::Solid(Color::rgb8(250, 10, 10)));
        app.select(vec![b]);
        app.apply_fill(Fill::Solid(Color::rgb8(10, 10, 240)));
        app.select(vec![c]);
        app.apply_fill(Fill::Solid(Color::rgb8(250, 10, 10)));
        app.select(vec![a, b]);
        app.group_selection();
        let red = Color::rgb8(255, 0, 0);
        let blue = Color::rgb8(0, 0, 255);
        app.palettes.push(crate::palette::Palette {
            name: "Two".into(),
            key: "",
            colors: vec![("Red".into(), red), ("Blue".into(), blue)],
            builtin: false,
            path: None,
        });
        let i = app.palettes.len() - 1;
        let steps = app.engine.history_labels().0.len();
        assert!(app.fit_selection_to_palette(i));
        assert_eq!(app.engine.history_labels().0.len(), steps + 1);
        let fill = |app: &App, id| app.doc().find_shape(id).expect("shape").fill.clone();
        assert_eq!(fill(&app, a), Fill::Solid(red));
        assert_eq!(fill(&app, b), Fill::Solid(blue));
        assert_eq!(fill(&app, c), Fill::Solid(Color::rgb8(250, 10, 10)));
        // Already in the palette: nothing to change.
        assert!(!app.fit_selection_to_palette(i));
        app.undo();
        assert_eq!(fill(&app, a), Fill::Solid(Color::rgb8(250, 10, 10)));
    }

    fn symbol_of(app: &mut App, rect: kurbo::Rect) -> ShapeId {
        let a = app
            .new_shape(ShapeKind::Rect {
                rect,
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.select(vec![a]);
        app.create_symbol_from_selection();
        app.selection[0]
    }

    fn instance_index(app: &App, id: ShapeId) -> usize {
        match app.doc().find_shape(id).expect("instance").kind {
            ShapeKind::SymbolInstance { index } => index,
            ref k => panic!("{k:?}"),
        }
    }

    /// #2693: the property bar's scale fields show how far one object is
    /// stretched from the size it was drawn at, through further scaling
    /// and a turn; several objects show 100%. They stayed at 100%.
    #[test]
    fn the_scale_fields_show_how_far_an_object_is_scaled() {
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: kurbo::Rect::new(10.0, 10.0, 60.0, 40.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.select(vec![id]);
        assert_eq!(app.scale_shown(), (100.0, 100.0));
        app.transform_selection(Affine::scale_non_uniform(3.0, 2.0));
        let near =
            |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6;
        assert!(
            near(app.scale_shown(), (300.0, 200.0)),
            "{:?}",
            app.scale_shown()
        );
        // Typing 150% where 300% shows halves the width.
        let (now, _) = app.scale_shown();
        app.transform_selection(Affine::scale_non_uniform(150.0 / now, 1.0));
        assert!(
            near(app.scale_shown(), (150.0, 200.0)),
            "{:?}",
            app.scale_shown()
        );
        app.transform_selection(Affine::rotate(0.5));
        assert!(near(app.scale_shown(), (150.0, 200.0)), "a turn keeps it");
        let other = app
            .new_shape(ShapeKind::Rect {
                rect: kurbo::Rect::new(100.0, 10.0, 120.0, 40.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.select(vec![id, other]);
        assert_eq!(app.scale_shown(), (100.0, 100.0));
    }

    /// Adding the selection's colours to the document palette takes every
    /// stop of a gradient, not only the first one, each colour once
    /// (#2698).
    #[test]
    fn a_gradients_stops_all_go_into_the_document_palette() {
        use tracedraw_core::style::Stop;
        let mut app = App::headless();
        let (red, green, blue) = (
            Color::rgb8(200, 10, 10),
            Color::rgb8(10, 200, 10),
            Color::rgb8(10, 10, 200),
        );
        let mut grad = Fill::linear(red, blue, 0.0);
        if let Fill::Fountain(f) = &mut grad {
            f.stops.insert(1, Stop::new(0.5, green));
        }
        let rect = |app: &mut App, x: f64| {
            app.new_shape(ShapeKind::Rect {
                rect: kurbo::Rect::new(x, 0.0, x + 10.0, 10.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect")
        };
        let g = rect(&mut app, 0.0);
        let u = rect(&mut app, 20.0);
        app.run(Command::SetFill {
            shapes: vec![g],
            fill: grad,
        });
        app.run(Command::SetFill {
            shapes: vec![u],
            fill: Fill::Solid(green),
        });
        app.run(Command::SetStroke {
            shapes: vec![g, u],
            stroke: None,
        });
        app.run(Command::SetDocumentPalette { colors: Vec::new() });
        app.select(vec![g, u]);
        app.palette_from_selection();
        assert_eq!(app.doc().palette, vec![red, green, blue]);
    }

    /// Extract Contents keeps the frame a clip frame, empty, in one undo
    /// step: it gave back the plain object, so the frame took no more
    /// drops (#2703).
    #[test]
    fn extracting_the_contents_leaves_an_empty_clip_frame() {
        let mut app = App::headless();
        let rect = |app: &mut App, x: f64| {
            app.new_shape(ShapeKind::Rect {
                rect: kurbo::Rect::new(x, 0.0, x + 30.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect")
        };
        let frame = rect(&mut app, 0.0);
        let inner = rect(&mut app, 5.0);
        app.place_inside(vec![inner], frame);
        let clip = app.doc().top_level_of(inner).expect("clip");
        assert!(!app.clip_frame_is_empty(clip));
        let steps = app.engine.history_labels().0.len();
        app.select(vec![clip]);
        app.extract_clip_contents();
        assert!(app.clip_frame_is_empty(clip), "still a clip frame, empty");
        assert_eq!(app.doc().top_level_of(inner), Some(inner), "out");
        assert_eq!(app.engine.history_labels().0.len(), steps + 1);
        // #6564: with the option on, the frame goes back to the plain
        // shape it was, in one step.
        app.settings.extract_frees_frame = true;
        let inner2 = rect(&mut app, 50.0);
        app.place_inside(vec![inner2], clip);
        let steps = app.engine.history_labels().0.len();
        app.select(vec![clip]);
        app.extract_clip_contents();
        let plain = app.doc().find_shape(clip).expect("the frame's shape");
        assert!(matches!(plain.kind, ShapeKind::Rect { .. }), "{:?}", plain.kind);
        assert_eq!(app.doc().top_level_of(inner2), Some(inner2), "out");
        assert_eq!(app.engine.history_labels().0.len(), steps + 1);
    }

    /// Turning a PowerClip whose contents are not locked to it is one
    /// Undo: the contents put back where they were joined the turn as a
    /// step of their own, so one Undo left the frame turned and the
    /// contents turned with it.
    #[test]
    fn transforming_an_unlocked_clip_frame_is_one_undo() {
        let mut app = App::headless();
        let rect = |app: &mut App, x: f64| {
            app.new_shape(ShapeKind::Rect {
                rect: kurbo::Rect::new(x, 0.0, x + 30.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect")
        };
        let frame = rect(&mut app, 0.0);
        let inner = rect(&mut app, 5.0);
        app.place_inside(vec![inner], frame);
        let clip = app.doc().top_level_of(inner).expect("clip");
        app.select(vec![clip]);
        app.toggle_clip_frame_lock();
        assert!(!app.clip_frame_locked(clip));
        let inner_at = |app: &App| {
            let p = app.doc().shape_on_page(inner).expect("inner").page_path();
            p.elements()
                .iter()
                .map(|e| format!("{e:.6?}"))
                .collect::<Vec<_>>()
        };
        let before = app.doc().to_json().unwrap();
        let still = inner_at(&app);
        let steps = app.engine.history_labels().0.len();
        app.transform_selection(Affine::rotate(0.5));
        assert_eq!(app.engine.history_labels().0.len(), steps + 1);
        assert_eq!(inner_at(&app), still, "the contents stay where they are");
        app.undo();
        assert_eq!(app.doc().to_json().unwrap(), before, "one Undo: as before");
        app.redo();
        assert_eq!(inner_at(&app), still);
        assert_ne!(app.doc().to_json().unwrap(), before);
    }

    /// #2761: the 100% button makes the size an object has now read
    /// 100% in the scale fields; later scaling reads from it, one Undo
    /// brings the old reading back, and an object at its drawn size
    /// keeps no base.
    #[test]
    fn the_current_size_can_be_made_100_percent() {
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: kurbo::Rect::new(10.0, 10.0, 60.0, 40.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.select(vec![id]);
        let near =
            |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6;
        app.transform_selection(Affine::scale_non_uniform(2.5, 0.5));
        assert!(near(app.scale_shown(), (250.0, 50.0)));
        app.set_scale_as_100();
        assert!(
            near(app.scale_shown(), (100.0, 100.0)),
            "{:?}",
            app.scale_shown()
        );
        app.transform_selection(Affine::scale_non_uniform(2.0, 3.0));
        assert!(
            near(app.scale_shown(), (200.0, 300.0)),
            "{:?}",
            app.scale_shown()
        );
        app.transform_selection(Affine::rotate(0.7));
        assert!(near(app.scale_shown(), (200.0, 300.0)), "a turn keeps it");
        app.undo();
        app.undo();
        app.undo();
        assert!(
            near(app.scale_shown(), (250.0, 50.0)),
            "{:?}",
            app.scale_shown()
        );
        // Back at the drawn size, 100% leaves no base behind.
        app.transform_selection(Affine::scale_non_uniform(1.0 / 2.5, 2.0));
        app.set_scale_as_100();
        let shape = app.selected_shapes()[0].clone();
        assert!(shape.data.iter().all(|(k, _)| k != SCALE_BASE_KEY));
        assert!(near(app.scale_shown(), (100.0, 100.0)));
    }

    /// A page is resized about its centre: an object in the middle of
    /// the page stays in the middle, on every page resized, and one undo
    /// brings back both the size and the place (#2356).
    #[test]
    fn a_page_is_resized_about_its_centre() {
        use tracedraw_core::geometry::Size;
        let mut app = App::headless();
        let first = app.page;
        let old = app.page_size();
        let (cx, cy) = (old.width / 2.0, old.height / 2.0);
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: kurbo::Rect::new(cx - 10.0, cy - 5.0, cx + 10.0, cy + 5.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.insert_page(true);
        let second = app.page;
        let size = Size::new(old.width + 100.0, old.height - 40.0);
        app.fit_pending = false;
        app.resize_pages_about_centre(&[first, second], size, "Page Size");
        // The page in use is fitted to the window again (#4896).
        assert!(app.fit_pending);
        assert_eq!(app.doc().page(first).expect("page").size, size);
        assert_eq!(app.doc().page(second).expect("page").size, size);
        app.select(vec![id]);
        let c = app.selection_bounds().expect("bounds").center();
        assert!((c.x - size.width / 2.0).abs() < 1e-6, "{c:?}");
        assert!((c.y - size.height / 2.0).abs() < 1e-6, "{c:?}");
        // One step back: the size and the object as they were.
        app.undo();
        assert_eq!(app.doc().page(first).expect("page").size, old);
        app.select(vec![id]);
        let c = app.selection_bounds().expect("bounds").center();
        assert!((c.x - cx).abs() < 1e-6 && (c.y - cy).abs() < 1e-6, "{c:?}");
        // The same size again changes nothing and makes no undo step.
        assert!(app.resize_page_cmds(first, old).is_empty());
    }

    /// The Repeat Copies values stay as typed: after an Apply (its copies
    /// are selected) and for another object picked next, the same count
    /// and distances are used until changed (#1198).
    #[test]
    fn step_and_repeat_values_stay_as_typed() {
        let mut app = App::headless();
        let rect = |x: f64| ShapeKind::Rect {
            rect: kurbo::Rect::new(x, 0.0, x + 10.0, 10.0),
            radius: 0.0,
            corners: None,
        };
        let a = app.new_shape(rect(0.0)).expect("a");
        let b = app.new_shape(rect(100.0)).expect("b");
        let count = |app: &App| {
            app.doc()
                .all_layers()
                .map(|l| l.shapes.len())
                .sum::<usize>()
        };
        let before = count(&app);
        app.select(vec![a]);
        app.step_repeat.copies = 3;
        app.step_repeat.dx = 0.0;
        app.step_repeat.dy = 20.0;
        app.step_and_repeat_apply();
        assert_eq!(count(&app), before + 3);
        assert_eq!(app.selection.len(), 3);
        // The copies are selected: the values are still the typed ones.
        assert_eq!(
            app.step_repeat,
            StepRepeat {
                copies: 3,
                dx: 0.0,
                dy: 20.0,
                ..StepRepeat::default()
            }
        );
        // Another object picked: the same values again.
        app.select(vec![b]);
        app.step_and_repeat_apply();
        assert_eq!(count(&app), before + 6);
        let copy = app
            .doc()
            .find_shape(app.selection[0])
            .expect("copy")
            .bounds();
        let orig = app.doc().find_shape(b).expect("b").bounds();
        assert!((copy.x0 - orig.x0).abs() < 1e-9);
        // Down by 20: lower on the page, whose y runs up (#4230).
        assert!((copy.y0 - orig.y0 + 20.0).abs() < 1e-9);
    }

    /// #6916: a clip frame among a symbol's objects is edited inside the
    /// symbol's editing (Edit Contents did nothing there); finishing it
    /// goes back to the symbol, whose Finish then keeps the change. Undo
    /// and redo cross the two levels the same way.
    #[test]
    fn a_clip_frame_in_a_symbol_is_edited_inside_the_symbol() {
        let mut app = App::headless();
        let rect = |r: kurbo::Rect| ShapeKind::Rect {
            rect: r,
            radius: 0.0,
            corners: None,
        };
        let frame = app
            .new_shape(rect(kurbo::Rect::new(0.0, 0.0, 40.0, 40.0)))
            .expect("frame");
        let inner = app
            .new_shape(rect(kurbo::Rect::new(10.0, 10.0, 60.0, 30.0)))
            .expect("inner");
        app.place_inside(vec![inner], frame);
        app.select(vec![frame]);
        app.create_symbol_from_selection();
        let instance = app.selection[0];
        let content_width = |app: &App| {
            let s = app.doc().find_shape(instance).expect("instance");
            let mut w = 0.0;
            for part in s.expand(&app.doc().symbols) {
                if let ShapeKind::ClipFrame { contents, .. } = &part.kind {
                    w += contents.iter().map(|c| c.bounds().width()).sum::<f64>();
                }
            }
            w
        };
        assert!((content_width(&app) - 50.0).abs() < 1e-9);
        app.edit_symbol_instance(instance);
        assert_eq!(app.symbol_edit_index(), Some(0));
        let clip = app.selection[0];
        assert!(matches!(
            app.doc().find_shape(clip).map(|s| &s.kind),
            Some(ShapeKind::ClipFrame { .. })
        ));
        app.toggle_clip_frame_edit();
        assert!(app.editing_clip_contents(), "into the clip frame");
        assert_eq!(app.clip_edit_outer.len(), 1, "the symbol waits");
        assert_eq!(app.selection.len(), 1);
        let content = app.selection[0];
        assert_ne!(content, clip);
        app.run(Command::TransformShapes {
            shapes: vec![content],
            transform: Affine::scale_non_uniform(0.5, 1.0),
        });
        // Undo the change and the entering, then redo both: still inside.
        app.undo();
        app.undo();
        assert_eq!(app.symbol_edit_index(), Some(0), "back in the symbol");
        assert!(app.clip_edit_outer.is_empty());
        app.redo();
        assert!(app.editing_clip_contents());
        assert_eq!(app.clip_edit_outer.len(), 1);
        app.redo();
        app.finish_clip_frame_edit();
        assert_eq!(app.symbol_edit_index(), Some(0), "the symbol again");
        assert!(app.clip_edit_outer.is_empty());
        assert!(app.symbol_edit_outer.is_none());
        app.finish_clip_frame_edit();
        assert!(app.clip_frame_edit.is_none());
        assert!(app.symbol_edit.is_none());
        assert!(
            (content_width(&app) - 25.0).abs() < 1e-6,
            "{}",
            content_width(&app)
        );
    }

    /// Edit Symbol (#1980): the symbol's objects come onto the page where
    /// the instance shows them; changed and finished, every instance
    /// shows the change. Undo goes back into the edit, then out of it
    /// with the symbol as it was.
    #[test]
    fn editing_a_symbol_changes_every_instance() {
        let mut app = App::headless();
        let a = symbol_of(&mut app, kurbo::Rect::new(20.0, 30.0, 30.0, 40.0));
        app.insert_symbol_instance(0);
        let b = app.selection[0];
        let width = |app: &App, id: ShapeId| {
            let s = app.doc().find_shape(id).expect("instance");
            let parts = s.expand(&app.doc().symbols);
            parts.iter().map(|p| p.bounds().width()).sum::<f64>()
        };
        assert!((width(&app, b) - 10.0).abs() < 1e-9);
        app.edit_symbol_instance(a);
        assert_eq!(app.symbol_edit_index(), Some(0));
        let copy = app.selection[0];
        assert_ne!(copy, a);
        // The objects lie where instance `a` draws them.
        let on_page = app.doc().shape_on_page(copy).expect("copy").bounds();
        assert!((on_page.x0 - 20.0).abs() < 1e-9 && (on_page.y0 - 30.0).abs() < 1e-9);
        // Twice as wide, about their left side.
        app.run(Command::TransformShapes {
            shapes: vec![copy],
            transform: Affine::translate((20.0, 0.0))
                * Affine::scale_non_uniform(2.0, 1.0)
                * Affine::translate((-20.0, 0.0)),
        });
        app.finish_clip_frame_edit();
        assert!(app.clip_frame_edit.is_none());
        assert!(
            app.doc().find_shape(copy).is_none(),
            "the objects left the page"
        );
        assert!((width(&app, a) - 20.0).abs() < 1e-9);
        assert!((width(&app, b) - 20.0).abs() < 1e-9);
        // Undo: back in the edit; again: the scaling undone, still in it;
        // again: out of it, the symbol as it was.
        app.undo();
        assert_eq!(app.symbol_edit_index(), Some(0));
        assert!((width(&app, b) - 10.0).abs() < 1e-9);
        app.undo();
        app.undo();
        assert!(app.clip_frame_edit.is_none());
        assert!(app.doc().find_shape(copy).is_none());
        assert!((width(&app, b) - 10.0).abs() < 1e-9);

        // A copy of the symbol among its own objects: the edit goes on.
        app.edit_symbol_instance(a);
        app.select(vec![b]);
        app.duplicate();
        app.finish_clip_frame_edit();
        assert_eq!(app.symbol_edit_index(), Some(0));
        assert_eq!(app.status, tr("status.symbol_holds_itself"));
    }

    /// #5088: with Edit in place on, an instance's objects are edited
    /// where it stands: the view stays, the drawing around shows whole,
    /// and the other instances show each change before Finish.
    #[test]
    fn a_symbol_edited_in_place_shows_each_change_on_its_other_instances() {
        let mut app = App::headless();
        app.settings.symbols_in_place = true;
        let a = symbol_of(&mut app, kurbo::Rect::new(20.0, 30.0, 30.0, 40.0));
        app.insert_symbol_instance(0);
        let b = app.selection[0];
        let view = (app.view.zoom, app.view.origin);
        app.edit_symbol_instance(a);
        assert!(app.symbol_edit_in_place());
        assert!(!app.symbol_clean_sheet());
        assert_eq!((app.view.zoom, app.view.origin), view, "the view stays");
        assert!(app.render_focus().is_none(), "the drawing around shows");
        let copy = app.selection[0];
        app.run(Command::TransformShapes {
            shapes: vec![copy],
            transform: Affine::translate((20.0, 0.0))
                * Affine::scale_non_uniform(2.0, 1.0)
                * Affine::translate((-20.0, 0.0)),
        });
        let live = app.symbol_in_place_doc().expect("live drawing");
        let width = |doc: &tracedraw_core::Document, id: ShapeId| {
            let s = doc.find_shape(id).expect("instance");
            s.expand(&doc.symbols)
                .iter()
                .map(|p| p.bounds().width())
                .sum::<f64>()
        };
        assert!((width(&live, b) - 20.0).abs() < 1e-9, "the other instance follows");
        assert!(!live.find_shape(a).expect("a").visible, "the edited one is left out");
        assert!((width(app.doc(), b) - 10.0).abs() < 1e-9, "the drawing itself waits");
        // Made once a change.
        assert!(std::rc::Rc::ptr_eq(&live, &app.symbol_in_place_doc().expect("again")));
        app.finish_clip_frame_edit();
        assert!(app.symbol_in_place_doc().is_none());
        assert!((width(app.doc(), b) - 20.0).abs() < 1e-9);
        assert_eq!((app.view.zoom, app.view.origin), view);
        // Off: the clean sheet as before.
        app.settings.symbols_in_place = false;
        app.edit_symbol_instance(a);
        assert!(app.symbol_clean_sheet());
        app.cancel_symbol_edit();
    }

    /// #3437: a selected instance is outlined by its symbol's objects,
    /// not a 10 x 10 placeholder, and a group holding one is picked over
    /// them; Cancel beside Finish leaves the symbol as it was; Duplicate
    /// adds a copy of the symbol, named after it, with no instance.
    #[test]
    fn symbol_instances_outline_their_objects_cancel_and_duplicate() {
        let mut app = App::headless();
        app.settings.treat_all_filled = true;
        let a = symbol_of(&mut app, kurbo::Rect::new(40.0, 50.0, 100.0, 80.0));
        app.select(vec![a]);
        let lines = app.selected_outlines();
        let xs: Vec<f64> = lines.iter().flatten().map(|p| p.x).collect();
        let ys: Vec<f64> = lines.iter().flatten().map(|p| p.y).collect();
        let lo = |v: &[f64]| v.iter().copied().fold(f64::INFINITY, f64::min);
        let hi = |v: &[f64]| v.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        assert!(
            (lo(&xs) - 40.0).abs() < 1e-6 && (hi(&xs) - 100.0).abs() < 1e-6,
            "{xs:?}"
        );
        assert!(
            (lo(&ys) - 50.0).abs() < 1e-6 && (hi(&ys) - 80.0).abs() < 1e-6,
            "{ys:?}"
        );
        // Grouped with a small square far from it: the group's box takes
        // in the symbol's objects, and a click on them picks the group.
        let other = app
            .new_shape(ShapeKind::Rect {
                rect: kurbo::Rect::new(150.0, 150.0, 155.0, 155.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.select(vec![a, other]);
        app.group_selection();
        let g = app.selection[0];
        let s = app.doc().find_shape(g).cloned().expect("group");
        let b = app.visual_bounds(&s);
        assert!(
            (b.x0 - 40.0).abs() < 1e-6 && (b.y0 - 50.0).abs() < 1e-6,
            "{b:?}"
        );
        assert_eq!(app.hit_test(Point::new(98.0, 78.0)), Some(g));
        app.undo();
        // Cancel: the objects put on the page go, the symbol is as it was.
        let before = app.doc().symbols[0].clone();
        app.edit_symbol_instance(a);
        let copy = app.selection[0];
        app.run(Command::TransformShapes {
            shapes: vec![copy],
            transform: Affine::scale(2.0),
        });
        app.cancel_symbol_edit();
        assert!(app.clip_frame_edit.is_none());
        assert!(app.doc().find_shape(copy).is_none());
        assert_eq!(app.doc().symbols[0], before);
        assert_eq!(app.selection, vec![a]);
        // Undo goes back into the edit, the objects as they were left.
        app.undo();
        assert_eq!(app.symbol_edit_index(), Some(0));
        assert!(app.doc().find_shape(copy).is_some());
        app.cancel_symbol_edit();
        // Duplicate: a second symbol drawing the same, no instance placed.
        let count = |app: &App| {
            app.doc()
                .all_layers()
                .map(|l| l.shapes.len())
                .sum::<usize>()
        };
        let shapes = count(&app);
        app.duplicate_symbol(0);
        assert_eq!(app.doc().symbols.len(), 2);
        assert_eq!(
            app.doc().symbols[1].name,
            trf("docker.symbol_copy_name", &[("name", &before.name)])
        );
        assert_eq!(
            app.doc().symbols[1].shape.page_path(),
            app.doc().symbols[0].shape.page_path()
        );
        assert_eq!(count(&app), shapes);
        // #3249: the Symbols docker draws a picture of each symbol, once.
        let ctx = egui::Context::default();
        for _ in 0..2 {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                crate::ui::dockers2::show(&mut app, ui, crate::app::DockerTab::Symbols);
            });
            out.textures_delta.clear();
        }
        assert_eq!(app.symbol_thumbs.renders, 2);
        app.undo();
        assert_eq!(app.doc().symbols.len(), 1);
    }

    /// Editing a symbol from the Symbols panel opens it upright on a
    /// clean sheet (focus visibility 0) without adding a permanent
    /// instance to a page that has none, restores the view and selection
    /// on Finish and Cancel, and centres inserted off-origin (.cdr)
    /// definitions on the page.
    #[test]
    fn editing_a_symbol_from_the_panel_uses_a_clean_sheet_without_adding_an_instance() {
        let mut app = App::headless();
        app.canvas_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        // A symbol whose definition sits away from the origin, as .cdr
        // definitions do, with no instance on the page.
        let mut def = Shape::new(
            ShapeId(0),
            ShapeKind::Rect {
                rect: kurbo::Rect::new(105.0, 148.5, 135.0, 168.5),
                radius: 0.0,
                corners: None,
            },
        );
        def.fill = Fill::Solid(Color::rgb8(200, 30, 30));
        def.stroke = None;
        app.run(Command::AddSymbol {
            symbol: tracedraw_core::Symbol {
                name: "Badge".into(),
                shape: def,
            },
        });
        let bystander = app
            .new_shape(ShapeKind::Rect {
                rect: kurbo::Rect::new(10.0, 10.0, 20.0, 20.0),
                radius: 0.0,
                corners: None,
            })
            .expect("bystander");
        app.select(vec![bystander]);
        let start_zoom = app.view.zoom;
        let start_origin = app.view.origin;
        let count_shapes =
            |app: &App| -> usize { app.doc().all_layers().map(|l| l.shapes.len()).sum() };
        assert_eq!(count_shapes(&app), 1);

        app.edit_symbol(0);
        assert_eq!(app.symbol_edit_index(), Some(0));
        // Visibility 0 hides the bystander and the page background.
        let (focused, vis) = app.render_focus().expect("clean sheet focus");
        assert_eq!(vis, 0.0);
        assert_eq!(focused.len(), 1);
        assert!(app.outside_clip_edit(bystander));
        let edited = focused[0];
        // Widened from 30 mm to 60 mm on the clean sheet.
        let eb = app.doc().find_shape(edited).expect("edited").bounds();
        app.run(Command::TransformShapes {
            shapes: vec![edited],
            transform: Affine::translate((eb.x0, 0.0))
                * Affine::scale_non_uniform(2.0, 1.0)
                * Affine::translate((-eb.x0, 0.0)),
        });
        app.finish_clip_frame_edit();
        assert!(app.clip_frame_edit.is_none());
        assert_eq!(app.symbol_edit_index(), None);
        // No stray symbol instance was added to the page.
        assert_eq!(count_shapes(&app), 1);
        assert_eq!(app.selection, vec![bystander]);
        assert!((app.view.zoom - start_zoom).abs() < 1e-5);
        assert!((app.view.origin - start_origin).length() < 1e-4);
        assert!((app.doc().symbols[0].shape.bounds().width() - 60.0).abs() < 1e-6);

        // Undo steps back into the clean-sheet edit, then out to the
        // untouched symbol.
        app.undo();
        assert_eq!(app.symbol_edit_index(), Some(0));
        app.undo();
        app.undo();
        assert_eq!(app.symbol_edit_index(), None);
        assert_eq!(count_shapes(&app), 1);
        assert!((app.doc().symbols[0].shape.bounds().width() - 30.0).abs() < 1e-6);

        // Insert places the off-origin symbol at the page centre.
        app.insert_symbol_instance(0);
        let placed = app.selection[0];
        let inst_shape = app.doc().find_shape(placed).cloned().expect("placed");
        let ib = app.visual_bounds(&inst_shape);
        let pc = app.page_rect().center();
        assert!(
            (ib.center().x - pc.x).abs() < 1e-6 && (ib.center().y - pc.y).abs() < 1e-6,
            "{ib:?} vs {pc:?}"
        );
    }

    /// New Symbol is one step to undo: the symbol goes with its instance.
    #[test]
    fn undoing_new_symbol_removes_the_symbol() {
        let mut app = App::headless();
        symbol_of(&mut app, kurbo::Rect::new(0.0, 0.0, 10.0, 10.0));
        assert_eq!(app.doc().symbols.len(), 1);
        app.undo();
        assert!(app.doc().symbols.is_empty());
        app.redo();
        assert_eq!(app.doc().symbols.len(), 1);
    }

    /// An instance copied in one drawing and pasted in another brings its
    /// symbol along, and shows the same objects there.
    #[test]
    fn an_instance_pasted_in_another_drawing_brings_its_symbol() {
        let mut app = App::headless();
        let inst = symbol_of(&mut app, kurbo::Rect::new(0.0, 0.0, 10.0, 10.0));
        app.select(vec![inst]);
        app.copy();
        let expected = app.doc().symbols[0].shape.clone();
        // The other drawing has a symbol of its own first.
        app.open_document(
            tracedraw_core::Document::new("Second", tracedraw_core::Size::new(100.0, 50.0)),
            None,
        );
        symbol_of(&mut app, kurbo::Rect::new(0.0, 0.0, 30.0, 5.0));
        app.paste();
        let pasted = app.selection[0];
        let index = instance_index(&app, pasted);
        let sym = app.doc().symbols.get(index).expect("the symbol is there");
        assert_eq!(sym.shape.bounds(), expected.bounds());
        assert_eq!(app.doc().symbols.len(), 2);
        // Pasted again: the same symbol, not another copy of it.
        app.paste();
        assert_eq!(instance_index(&app, app.selection[0]), index);
        assert_eq!(app.doc().symbols.len(), 2);
        // In the drawing it came from, it stays an instance of its symbol.
        app.switch_document(0);
        app.paste();
        assert_eq!(instance_index(&app, app.selection[0]), 0);
        assert_eq!(app.doc().symbols.len(), 1);
    }

    /// Insert Page Number with a master layer active puts one field on
    /// that layer, which shows each page's own number where pages are
    /// drawn (screen, print, export) and stays a field when saved (#807);
    /// the pages get nothing of their own.
    #[test]
    fn a_page_number_on_the_master_layer_numbers_every_page() {
        let mut app = crate::ui::objects_docker::tests::without_desktop();
        app.add_page();
        app.add_page();
        crate::ui::objects_docker::new_master_layer(&mut app, tracedraw_core::MasterScope::All);
        app.page_numbers.prefix = "p. ".into();
        app.insert_page_number(PageNumberWhere::Active);
        let doc = app.doc().clone();
        assert_eq!(doc.master[0].shapes.len(), 1);
        assert!(doc
            .pages
            .iter()
            .all(|p| p.layers.iter().all(|l| l.shapes.is_empty())));
        let shown: Vec<String> = doc
            .pages
            .iter()
            .map(|p| {
                let layers = doc.layers_drawn_for_page(p.id).expect("layers");
                match &layers[0].shapes[0].kind {
                    ShapeKind::Text { spans, .. } => tracedraw_core::document::spans_text(spans),
                    k => panic!("{k:?}"),
                }
            })
            .collect();
        assert_eq!(shown, ["p. 1", "p. 2", "p. 3"]);
        // Saved and opened again, it is still a field.
        let json = doc.to_json().expect("save");
        let back = tracedraw_core::Document::from_json(&json).expect("open");
        assert_eq!(
            back.master[0].shapes[0].page_number,
            Some(app.page_numbers.field())
        );
    }

    #[test]
    fn a_page_number_on_a_range_layer_uses_only_its_page_positions() {
        let mut app = crate::ui::objects_docker::tests::without_desktop();
        for _ in 0..3 {
            app.add_page();
        }
        app.goto_page(1);
        app.run(Command::AddRangeLayer {
            name: "Chapter footer".into(),
            page_range: tracedraw_core::PageRanges::parse("2-3").expect("range"),
        });
        let layer = app.doc().master.last().expect("range layer").id;
        app.picked_layer = Some(layer);
        app.insert_page_number(PageNumberWhere::Active);
        assert_eq!(app.doc().layer(layer).expect("layer").shapes.len(), 1);
        let shown: Vec<Option<String>> = app
            .doc()
            .pages
            .iter()
            .map(|page| {
                app.doc()
                    .layers_drawn_for_page(page.id)
                    .expect("drawn layers")
                    .iter()
                    .flat_map(|layer| &layer.shapes)
                    .find_map(|shape| match &shape.kind {
                        ShapeKind::Text { spans, .. } => {
                            Some(tracedraw_core::document::spans_text(spans))
                        }
                        _ => None,
                    })
            })
            .collect();
        assert_eq!(shown, [None, Some("2".into()), Some("3".into()), None]);
    }

    fn app_with_first_page_range() -> (App, tracedraw_core::LayerId) {
        let mut app = crate::ui::objects_docker::tests::without_desktop();
        app.add_page();
        app.goto_page(0);
        app.run(Command::AddRangeLayer {
            name: "Chapter header".into(),
            page_range: tracedraw_core::PageRanges::parse("1").expect("range"),
        });
        let layer = app.doc().master.last().expect("range layer").id;
        app.picked_layer = Some(layer);
        (app, layer)
    }

    #[test]
    fn changing_a_range_command_clears_editing_state_on_an_excluded_page() {
        let (mut app, layer) = app_with_first_page_range();
        let shape = app
            .new_shape(ShapeKind::Rect {
                rect: kurbo::Rect::new(5.0, 5.0, 20.0, 10.0),
                radius: 0.0,
                corners: None,
            })
            .expect("range object");
        app.select(vec![shape]);
        app.run(Command::SetLayerPageRange {
            layer,
            page_range: tracedraw_core::PageRanges::parse("2"),
        });
        assert!(app.selection.is_empty());
        assert_ne!(app.picked_layer, Some(layer));
        assert!(app.doc().find_shape(shape).is_some());
        assert!(!app.doc().layer(layer).expect("layer").applies_to(0));
        app.undo();
        assert!(app
            .doc()
            .layer(layer)
            .expect("restored layer")
            .applies_to(0));
        app.picked_layer = Some(layer);
        app.focus_on(shape);
        app.select(vec![shape]);
        app.redo();
        assert!(app.selection.is_empty());
        assert!(app.focus.is_empty());
        assert_ne!(app.picked_layer, Some(layer));
        app.undo();
        app.picked_layer = Some(layer);
        app.select(vec![shape]);
        app.run(Command::InsertPage {
            at: 0,
            name: None,
            size: app.page_size(),
            layer: None,
            shapes: Vec::new(),
        });
        assert_eq!(app.page_index(), 1);
        assert!(app.selection.is_empty());
        assert_ne!(app.picked_layer, Some(layer));
        assert!(app.doc().find_shape(shape).is_some());
    }

    #[test]
    fn a_hidden_range_header_finishes_text_editing_and_composition() {
        let (mut app, layer) = app_with_first_page_range();
        let shape = app.page_number_text(0, app.page_size());
        let text = shape.id;
        app.run(Command::AddShape { layer, shape });
        app.begin_text_edit(text);
        assert!(app.text_edit.is_some());
        app.ime_preedit = "pending composition".into();
        app.run(Command::SetLayerPageRange {
            layer,
            page_range: tracedraw_core::PageRanges::parse("2"),
        });
        assert!(app.text_edit.is_none());
        assert!(app.ime_preedit.is_empty());
        assert!(app.doc().find_shape(text).is_some());
    }

    #[test]
    fn range_page_navigation_finishes_hidden_text_editing() {
        for multipage in [false, true] {
            let (mut app, layer) = app_with_first_page_range();
            app.start_text(Point::new(20.0, 20.0), None);
            app.insert_text("Header");
            let text = app.text_edit.as_ref().expect("header editor").shape;
            app.ime_preedit = "pending composition".into();
            if multipage {
                app.multipage = true;
                app.multipage_activate(app.doc().pages[1].id);
            } else {
                app.goto_page(1);
            }
            assert_eq!(app.page_index(), 1);
            assert!(app.text_edit.is_none(), "hidden header editor, {multipage}");
            assert!(app.ime_preedit.is_empty());
            assert_ne!(app.picked_layer, Some(layer));
            let header = app.doc().find_shape(text).expect("saved header").clone();
            app.insert_text("Hidden edit");
            assert_eq!(app.doc().find_shape(text), Some(&header));
            app.start_text(Point::new(30.0, 30.0), None);
            app.insert_text("Body");
            let body = app.text_edit.as_ref().expect("body editor").shape;
            assert_eq!(
                app.doc().locate(body).expect("body layer").0,
                app.doc().pages[1].layers[0].id
            );
        }
    }

    #[test]
    fn range_page_navigation_finishes_curves_and_cancels_crops() {
        for multipage in [false, true] {
            let (mut app, layer) = app_with_first_page_range();
            app.tool = Tool::Bezier;
            app.curve = Some(crate::app::CurveInProgress {
                nodes: vec![
                    (Point::new(5.0, 10.0), None),
                    (Point::new(30.0, 10.0), None),
                ],
                smooth: true,
                ..Default::default()
            });
            app.multipage = multipage;
            app.goto_page(1);
            assert!(app.curve.is_none(), "hidden curve, {multipage}");
            assert_eq!(app.doc().layer(layer).expect("range").shapes.len(), 1);
            assert!(app
                .doc()
                .pages
                .iter()
                .all(|page| { page.layers.iter().all(|layer| layer.shapes.is_empty()) }));
            app.goto_page(0);
            app.picked_layer = Some(layer);
            let shape = app.doc().layer(layer).expect("range").shapes[0].clone();
            app.select(vec![shape.id]);
            app.crop_area = Some(Rect::new(0.0, 0.0, 10.0, 10.0));
            app.goto_page(1);
            assert!(app.crop_area.is_none(), "hidden crop, {multipage}");
            assert!(app.crop_drag.is_none());
            assert_eq!(app.doc().find_shape(shape.id), Some(&shape));
        }
    }

    #[test]
    fn range_page_navigation_keeps_editing_on_an_applicable_page() {
        let (mut app, layer) = app_with_first_page_range();
        app.run(Command::SetLayerPageRange {
            layer,
            page_range: tracedraw_core::PageRanges::parse("1-2"),
        });
        app.start_text(Point::new(20.0, 20.0), None);
        app.insert_text("Shared header");
        let text = app.text_edit.as_ref().expect("shared editor").shape;
        app.goto_page(usize::MAX);
        assert_eq!(app.page_index(), 0);
        assert_eq!(app.text_edit.as_ref().expect("editor").shape, text);
        app.goto_page(1);
        assert_eq!(app.text_edit.as_ref().expect("editor").shape, text);
    }

    #[test]
    fn a_range_change_finishes_a_pending_curve_on_its_original_layer() {
        let (mut app, layer) = app_with_first_page_range();
        app.tool = Tool::Bezier;
        app.curve = Some(crate::app::CurveInProgress {
            nodes: vec![
                (Point::new(5.0, 10.0), None),
                (Point::new(30.0, 10.0), None),
            ],
            smooth: true,
            ..Default::default()
        });
        app.run(Command::SetLayerPageRange {
            layer,
            page_range: tracedraw_core::PageRanges::parse("2"),
        });
        assert!(app.curve.is_none());
        assert_eq!(app.doc().layer(layer).expect("range layer").shapes.len(), 1);
        assert!(app
            .doc()
            .pages
            .iter()
            .all(|page| page.layers.iter().all(|l| l.shapes.is_empty())));
        app.undo();
        assert!(app
            .doc()
            .layer(layer)
            .expect("restored range")
            .applies_to(0));
        assert_eq!(app.doc().layer(layer).expect("saved curve").shapes.len(), 1);
    }

    #[test]
    fn a_hidden_range_table_stops_receiving_cell_input() {
        let (mut app, layer) = app_with_first_page_range();
        let table = tracedraw_core::Table::new(Rect::new(10.0, 10.0, 100.0, 40.0), 2, 2, None);
        let id = app
            .new_shape(ShapeKind::Table(table))
            .expect("header table");
        app.select(vec![id]);
        app.table_edit = Some(crate::table::TableEdit::new(id, vec![(0, 0)], 0));
        app.tool = Tool::Table;
        app.cell_insert("Kept");
        let before = app.doc().find_shape(id).expect("table").kind.clone();
        app.run(Command::SetLayerPageRange {
            layer,
            page_range: tracedraw_core::PageRanges::parse("2"),
        });
        assert!(app.table_edit.is_none());
        app.cell_insert("Leak");
        assert_eq!(app.doc().find_shape(id).expect("kept table").kind, before);
    }

    #[test]
    fn a_range_curve_history_stays_out_of_edit_mode_on_excluded_pages() {
        let (mut app, layer) = app_with_first_page_range();
        app.tool = Tool::Bezier;
        app.curve = Some(crate::app::CurveInProgress {
            smooth: true,
            ..Default::default()
        });
        // Record the anchor steps the tool would record while drawing.
        // Three undos should traverse the curve, not remove the test page.
        for point in [
            Point::new(5.0, 10.0),
            Point::new(20.0, 10.0),
            Point::new(30.0, 20.0),
            Point::new(40.0, 15.0),
        ] {
            app.curve_step();
            app.curve.as_mut().expect("curve").nodes.push((point, None));
        }
        let before = app.engine.history_labels().0.len();
        app.finish_curve();
        assert_eq!(app.engine.history_labels().0.len(), before + 3);
        assert_eq!(app.doc().layer(layer).expect("curve layer").shapes.len(), 1);
        app.goto_page(1);
        let excluded_page = app.page;
        for _ in 0..3 {
            app.undo();
            assert_eq!(app.page, excluded_page);
            assert!(app.curve.is_none());
            assert!(app.selection.is_empty());
        }
        while app.engine.redo_label().is_some() {
            app.redo();
            assert_eq!(app.page, excluded_page);
            assert!(app.curve.is_none());
            assert!(app.selection.is_empty());
        }
        assert_eq!(
            app.doc().layer(layer).expect("restored curve").shapes.len(),
            1
        );
        assert!(app
            .doc()
            .pages
            .iter()
            .all(|page| page.layers.iter().all(|l| l.shapes.is_empty())));
    }

    #[test]
    fn hiding_a_range_cancels_a_crop_instead_of_cropping_the_page() {
        let (mut app, layer) = app_with_first_page_range();
        let kind = ShapeKind::Rect {
            rect: Rect::new(5.0, 5.0, 25.0, 20.0),
            radius: 0.0,
            corners: None,
        };
        let shared = app.new_shape(kind.clone()).expect("range object");
        let own_layer = app.doc().pages[0].layers[0].id;
        app.picked_layer = Some(own_layer);
        let ordinary = app.new_shape(kind).expect("ordinary object");
        let before = app
            .doc()
            .find_shape(ordinary)
            .expect("ordinary object")
            .clone();
        app.picked_layer = Some(layer);
        app.select(vec![shared]);
        app.tool = Tool::Crop;
        app.crop_area = Some(Rect::new(10.0, 10.0, 20.0, 20.0));
        app.run(Command::SetLayerPageRange {
            layer,
            page_range: tracedraw_core::PageRanges::parse("2"),
        });
        assert!(app.crop_area.is_none());
        app.apply_crop();
        assert_eq!(app.doc().find_shape(ordinary), Some(&before));
    }

    #[test]
    fn hiding_a_range_finishes_symmetry_editing_before_new_objects() {
        let (mut app, layer) = app_with_first_page_range();
        let kind = ShapeKind::Rect {
            rect: Rect::new(5.0, 5.0, 25.0, 20.0),
            radius: 0.0,
            corners: None,
        };
        let shape = app.new_shape(kind.clone()).expect("range object");
        app.select(vec![shape]);
        app.create_symmetry();
        assert!(app.symmetry_edit.is_some());
        app.run(Command::SetLayerPageRange {
            layer,
            page_range: tracedraw_core::PageRanges::parse("2"),
        });
        assert!(app.symmetry_edit.is_none());
        assert!(app.selection.is_empty());
        let ordinary = app.new_shape(kind).expect("ordinary object");
        assert_eq!(
            app.doc().locate(ordinary).expect("page layer").0,
            app.doc().pages[0].layers[0].id
        );
    }

    /// Numbering that begins on page 3 leaves the two covers without a
    /// number and shows 1 on page 3, both for a field on a master layer
    /// and for numbers put on each page; the setting is saved with the
    /// field (#2127).
    #[test]
    fn page_numbering_can_begin_after_the_covers() {
        let mut app = crate::ui::objects_docker::tests::without_desktop();
        for _ in 0..3 {
            app.add_page();
        }
        app.page_numbers.first_page = 3;
        app.insert_page_number(PageNumberWhere::All);
        let doc = app.doc().clone();
        let shown: Vec<Option<String>> = doc
            .pages
            .iter()
            .map(|p| {
                let layers = doc.layers_drawn_for_page(p.id).expect("layers");
                layers
                    .iter()
                    .flat_map(|l| l.shapes.iter())
                    .find_map(|s| match &s.kind {
                        ShapeKind::Text { spans, .. } => {
                            Some(tracedraw_core::document::spans_text(spans))
                        }
                        _ => None,
                    })
            })
            .collect();
        assert_eq!(shown, [None, None, Some("1".into()), Some("2".into())]);
        let json = doc.to_json().expect("save");
        let back = tracedraw_core::Document::from_json(&json).expect("open");
        assert_eq!(
            back.master[0].shapes[0]
                .page_number
                .as_ref()
                .map(|f| f.first_page),
            Some(3)
        );

        // On each page of its own: none on the covers.
        let mut app = crate::ui::objects_docker::tests::without_desktop();
        for _ in 0..3 {
            app.add_page();
        }
        app.page_numbers.first_page = 3;
        app.page_numbers.start_at = 5;
        app.page = app.doc().pages[0].id;
        app.insert_page_number(PageNumberWhere::Active);
        assert!(app.doc().pages[0]
            .layers
            .iter()
            .all(|l| l.shapes.is_empty()));
        let page = app.doc().pages.len() - 1;
        app.page = app.doc().pages[page].id;
        app.insert_page_number(PageNumberWhere::Active);
        let texts: Vec<String> = app.doc().pages[page]
            .layers
            .iter()
            .flat_map(|l| l.shapes.iter())
            .filter_map(|s| match &s.kind {
                ShapeKind::Text { spans, .. } => Some(tracedraw_core::document::spans_text(spans)),
                _ => None,
            })
            .collect();
        assert_eq!(texts, ["6"]);
    }

    /// A field saved before the first page could be chosen numbers from
    /// page 1.
    #[test]
    fn an_older_page_number_field_numbers_from_page_one() {
        let f: tracedraw_core::document::PageNumberField =
            serde_json::from_str(r#"{"start_at":1,"style":0}"#).expect("field");
        assert_eq!(f.first_page, 1);
        assert_eq!(f.label(0), "1");
    }

    /// Insert Page Number on odd pages with no master layer active makes
    /// a master layer showing on the odd pages, in front, holding one
    /// field; one undo takes both away (#1709).
    #[test]
    fn page_numbers_for_odd_pages_go_on_a_master_layer_of_their_own() {
        let mut app = crate::ui::objects_docker::tests::without_desktop();
        app.add_page();
        app.add_page();
        assert!(app.doc().master.is_empty());
        app.insert_page_number(PageNumberWhere::Odd);
        let doc = app.doc().clone();
        assert_eq!(doc.master.len(), 1);
        let layer = &doc.master[0];
        assert_eq!(layer.scope, tracedraw_core::MasterScope::Odd);
        assert!(layer.in_front);
        assert_eq!(layer.shapes.len(), 1);
        assert!(layer.shapes[0].page_number.is_some());
        assert!(doc
            .pages
            .iter()
            .all(|p| p.layers.iter().all(|l| l.shapes.is_empty())));
        app.undo();
        assert!(app.doc().master.is_empty());
    }

    /// While Autofit Page's popup is open the page it would make is the
    /// drawing's bounds and the margin; a value left from frames before
    /// shows nothing (#594).
    /// Lines of artistic text (as a PDF brings them, one object a line)
    /// join into one paragraph text: in reading order, joined by spaces
    /// and a wide gap by a new paragraph, the first baseline where it
    /// was, the lines' spacing kept, every line fitting the frame; text
    /// typed into it flows on to more lines (#599).
    #[test]
    fn lines_of_text_join_into_a_paragraph_that_flows() {
        let mut app = App::headless();
        let mut ids = Vec::new();
        // Made out of order: the joined text reads top to bottom.
        for (text, y) in [
            ("third line", 190.0),
            ("first line here", 200.0),
            ("second line", 195.0),
            ("new paragraph", 180.0),
        ] {
            let id = app
                .new_shape(ShapeKind::Text {
                    spans: vec![TextSpan::new(text, "DejaVu Sans", 10.0)],
                    origin: Point::new(20.0, y),
                    frame: None,
                    align: tracedraw_core::TextAlign::Left,
                    para: tracedraw_core::ParagraphStyle::default(),
                    on_path: None,
                })
                .expect("text");
            ids.push(id);
        }
        app.select(ids.clone());
        app.join_text_lines();
        assert_eq!(app.selection.len(), 1);
        let id = app.selection[0];
        let left = ids
            .iter()
            .filter(|i| app.doc().find_shape(**i).is_some())
            .count();
        assert_eq!(left, 1, "the other lines are gone");
        let s = app.doc().find_shape(id).expect("paragraph").clone();
        let ShapeKind::Text {
            spans, frame, para, ..
        } = &s.kind
        else {
            panic!("{:?}", s.kind);
        };
        assert!(frame.is_some(), "paragraph text");
        assert_eq!(
            tracedraw_core::document::spans_text(spans),
            "first line here second line third line\nnew paragraph"
        );
        assert_eq!(para.leading_unit, tracedraw_core::LeadingUnit::Points);
        assert!((para.leading_pct - 5.0 / tracedraw_text::PT_MM).abs() < 1e-6);
        let (layout, to_page) =
            crate::text_editing::layout_of_text_shape(&s, Affine::IDENTITY).expect("layout");
        assert!(!layout.overflow);
        assert_eq!(
            layout.lines.len(),
            4,
            "each line fits: {:?}",
            layout.baselines
        );
        let (bx, by) = layout.baselines[0];
        let first = to_page * Point::new(bx, by);
        assert!(
            (first.x - 20.0).abs() < 1e-6 && (first.y - 200.0).abs() < 1e-6,
            "{first:?}"
        );
        let second = to_page * Point::new(layout.baselines[1].0, layout.baselines[1].1);
        assert!((first.y - second.y - 5.0).abs() < 1e-6, "{second:?}");
        // More words in the first line push the rest down a line.
        let mut kind = s.kind.clone();
        if let ShapeKind::Text { spans, .. } = &mut kind {
            spans[0]
                .text
                .insert_str(0, "a few more words at the start of ");
        }
        app.run(Command::SetShapeKind { shape: id, kind });
        let s = app.doc().find_shape(id).expect("paragraph").clone();
        let (layout, _) =
            crate::text_editing::layout_of_text_shape(&s, Affine::IDENTITY).expect("layout");
        assert!(layout.lines.len() > 4, "{:?}", layout.baselines);
        // A line on its own does not join.
        app.select(vec![id]);
        assert!(app.joinable_text_lines().is_empty());
    }

    #[test]
    fn the_autofit_preview_is_the_drawing_and_its_margin() {
        let mut app = App::headless();
        app.new_shape(ShapeKind::Rect {
            rect: tracedraw_core::geometry::Rect::new(10.0, 20.0, 60.0, 50.0),
            radius: 0.0,
            corners: None,
        })
        .expect("rect");
        assert!(app.autofit_preview_rect(5).is_none());
        app.autofit_preview = Some((5.0, 5));
        let r = app.autofit_preview_rect(6).expect("page");
        assert!(
            (r.width() - 60.0).abs() < 1e-6 && (r.height() - 40.0).abs() < 1e-6,
            "{r:?}"
        );
        assert!(app.autofit_preview_rect(8).is_none(), "stale");
    }

    /// Repeat Last Trace and Open Last Trace Settings follow the last
    /// trace, whichever way it was made (#452).
    #[test]
    fn the_last_trace_can_be_repeated_and_reopened() {
        let mut app = App::headless();
        let img = image::RgbaImage::from_fn(60, 60, |x, y| {
            let d = ((x as f32 - 30.0).powi(2) + (y as f32 - 30.0).powi(2)).sqrt();
            if d < 18.0 {
                image::Rgba([0, 0, 0, 255])
            } else {
                image::Rgba([255, 255, 255, 255])
            }
        });
        let bmp = app.place_image(img, Some("Disc".into())).expect("bitmap");
        assert!(app.last_trace.is_none());
        app.select(vec![bmp]);
        app.quick_trace();
        app.wait_for_trace();
        let (preset, settings) = app.last_trace.clone().expect("remembered");
        assert_eq!(preset, app.settings.tracing.quick_preset);
        let count = |app: &App| {
            app.doc().pages[0]
                .layers
                .iter()
                .map(|l| l.shapes.len())
                .sum::<usize>()
        };
        let after_first = count(&app);
        app.select(vec![bmp]);
        app.repeat_last_trace();
        app.wait_for_trace();
        assert!(count(&app) > after_first, "traced again");
        app.open_last_trace_settings();
        match &app.dialog {
            crate::ui::dialogs::Dialog::Trace(st) => {
                assert_eq!(st.preset, preset);
                assert_eq!(st.settings, settings);
            }
            _ => panic!("the Trace dialog"),
        }
    }

    /// A trace lies exactly over its bitmap, wherever the bitmap is on
    /// the page (#2926): the group covers the bitmap's rectangle, and a
    /// square of the picture is traced where the picture shows it, to a
    /// fiftieth of a pixel.
    #[test]
    fn a_trace_lies_exactly_over_its_bitmap() {
        use tracedraw_core::geometry::Shape as _;
        let mut app = App::headless();
        let img = image::RgbaImage::from_fn(300, 300, |x, y| {
            if (200..260).contains(&x) && (40..100).contains(&y) {
                image::Rgba([0, 0, 0, 255])
            } else {
                image::Rgba([255, 255, 255, 255])
            }
        });
        let bmp = app.place_image(img, Some("Square".into())).expect("bitmap");
        app.select(vec![bmp]);
        app.nudge(tracedraw_core::geometry::Vec2::new(13.7, -4.2));
        let rect = app.doc().shape(bmp).expect("the bitmap").1.bounds();
        let mut settings = crate::trace::Preset::Logo.settings();
        settings.remove = crate::trace::Remove::None;
        app.select(vec![bmp]);
        app.trace_bitmaps(&settings);
        let group = app.selection[0];
        assert_ne!(group, bmp);
        let (_, traced) = app.doc().shape(group).expect("the trace");
        let px = rect.width() / 300.0;
        let near = |a: f64, b: f64| (a - b).abs() < 0.02 * px;
        let all = traced.bounds();
        assert!(
            near(all.x0, rect.x0)
                && near(all.y0, rect.y0)
                && near(all.x1, rect.x1)
                && near(all.y1, rect.y1),
            "{all:?} over {rect:?}"
        );
        let ShapeKind::Group { children } = &traced.kind else {
            panic!("a group");
        };
        let square = children
            .iter()
            .find(|c| matches!(&c.fill, Fill::Solid(k) if k.to_rgb8() == [0, 0, 0]))
            .expect("the black square");
        let ShapeKind::Path { path, .. } = &square.kind else {
            panic!("a curve");
        };
        let b = (traced.transform * path.clone()).bounding_box();
        assert!(
            near(b.x0, rect.x0 + 200.0 * px)
                && near(b.x1, rect.x0 + 260.0 * px)
                && near(b.y1, rect.y1 - 40.0 * px)
                && near(b.y0, rect.y1 - 100.0 * px),
            "{b:?} in {rect:?}"
        );
    }

    #[test]
    fn fit_text_to_path_groups_text_and_path_when_asked() {
        let make = |group: bool| {
            let mut app = App::headless();
            app.settings.group_text_on_path = group;
            let mut line = tracedraw_core::geometry::BezPath::new();
            line.move_to((10.0, 50.0));
            line.line_to((90.0, 50.0));
            let path = app
                .new_shape(ShapeKind::Path {
                    path: line,
                    closed: false,
                })
                .expect("path");
            app.selection.clear();
            app.begin_fit_text_to_path();
            app.fit_text_to_picked_path(path, None);
            let text = app.selection[0];
            app.insert_text("abc");
            app.finish_text();
            app.straighten_text();
            app.selection = vec![text, path];
            app.pending_text_path = false;
            app.begin_fit_text_to_path();
            (app, text, path)
        };
        // Off (the default): two objects, the text selected.
        let (app, text, path) = make(false);
        assert!(app.doc().shape(text).is_ok() && app.doc().shape(path).is_ok());
        assert_eq!(app.selection, vec![text]);
        // On: one group holds both, and it is selected.
        let (mut app, text, path) = make(true);
        assert!(app.doc().shape(text).is_err(), "the text is in a group");
        let group = app.doc().top_level_of(text).expect("group");
        assert_eq!(app.doc().top_level_of(path), Some(group));
        assert_eq!(app.selection, vec![group]);
        // The text reached inside the group keeps its path bar (#4826).
        app.selection = vec![text];
        let ft = app.fitted_text().expect("fitted text in the group");
        app.edit_fitted_text(|t, _| t.offset = ft.on_path.offset + 5.0);
        let ft2 = app.fitted_text().expect("fitted text in the group");
        assert!((ft2.on_path.offset - ft.on_path.offset - 5.0).abs() < 1e-9);
        // One undo takes the whole fit back, group and all.
        app.selection.clear();
        let _ = app.engine.undo();
        let _ = app.engine.undo();
        assert!(app.doc().shape(path).is_ok());
    }

    #[test]
    fn fit_text_to_path_waits_for_a_path_and_starts_text_on_it() {
        let mut app = App::headless();
        let mut line = tracedraw_core::geometry::BezPath::new();
        line.move_to((10.0, 50.0));
        line.line_to((90.0, 50.0));
        let path = app
            .new_shape(ShapeKind::Path {
                path: line,
                closed: false,
            })
            .expect("path");
        app.selection.clear();
        app.begin_fit_text_to_path();
        assert!(app.pending_text_path);
        app.fit_text_to_picked_path(path, None);
        let id = app.selection[0];
        let on_path = app
            .doc()
            .shape(id)
            .ok()
            .and_then(|(_, s)| match &s.kind {
                ShapeKind::Text { on_path, .. } => on_path.clone(),
                _ => None,
            })
            .expect("text on the path");
        assert_eq!(on_path.path.elements().len(), 2);
        assert!(app.text_edit.is_some());
        // A selected text and path go together at once.
        app.insert_text("abc");
        app.finish_text();
        let text = id;
        app.straighten_text();
        app.selection = vec![text, path];
        app.pending_text_path = false;
        app.begin_fit_text_to_path();
        assert!(!app.pending_text_path);
        let fitted = app.doc().shape(text).ok().is_some_and(|(_, s)| {
            matches!(
                &s.kind,
                ShapeKind::Text {
                    on_path: Some(_),
                    ..
                }
            )
        });
        assert!(fitted);
        // Fitted again to the same path, just as it is: no step that
        // undoes nothing.
        let steps = app.engine.history_labels().0.len();
        app.selection = vec![text, path];
        app.fit_text_to_path();
        assert_eq!(app.engine.history_labels().0.len(), steps);
        assert_eq!(app.selection, vec![text]);
    }

    use kurbo::ParamCurve as _;

    /// The path a fitted text follows, in page space.
    fn fitted_on_page(app: &App, id: ShapeId) -> tracedraw_core::geometry::BezPath {
        let (_, s) = app.doc().shape(id).expect("text");
        let ShapeKind::Text { origin, .. } = &s.kind else {
            panic!("a text");
        };
        s.transform * Affine::translate(origin.to_vec2()) * fitted(app, id).path
    }

    fn fitted(app: &App, id: ShapeId) -> tracedraw_core::TextOnPath {
        app.doc()
            .shape(id)
            .ok()
            .and_then(|(_, s)| match &s.kind {
                ShapeKind::Text { on_path, .. } => on_path.clone(),
                _ => None,
            })
            .expect("text on a path")
    }

    #[test]
    fn closed_paths_turn_clockwise_and_start_at_the_top() {
        // A kurbo ellipse runs anticlockwise from its right end.
        let e =
            tracedraw_core::geometry::Ellipse::new((90.0, 130.0), (50.0, 30.0), 0.0).to_path(0.01);
        let (path, closed) = path_for_text_at(&e, None);
        assert!(closed);
        let seg = path.segments().next().expect("a segment");
        let start = seg.start();
        assert!(
            (start.x - 90.0).abs() < 0.05 && (start.y - 160.0).abs() < 0.05,
            "{start:?}"
        );
        // Clockwise (y up): it heads right from the top.
        assert!(seg.eval(0.01).x > start.x, "{:?}", seg.eval(0.01));
        // An open path is kept as it runs.
        let mut line = BezPath::new();
        line.move_to((0.0, 0.0));
        line.line_to((50.0, 0.0));
        let (open, closed) = path_for_text_at(&line, None);
        assert!(!closed);
        assert_eq!(open, line);
    }

    #[test]
    fn text_fitted_to_an_ellipse_sits_centred_on_its_top_outside() {
        tracedraw_text::install();
        let mut app = App::headless();
        let e = app
            .new_shape(ShapeKind::Ellipse {
                rect: tracedraw_core::geometry::Rect::new(40.0, 100.0, 140.0, 160.0),
                arc: None,
            })
            .expect("ellipse");
        app.start_text(Point::new(60.0, 200.0), None);
        app.text_insert("sasadsa");
        app.finish_text();
        let t = app.selection[0];
        app.selection = vec![t, e];
        app.begin_fit_text_to_path();
        assert_eq!(app.selection, vec![t]);
        // Still one text and the ellipse: the text itself went on the path.
        let count: usize = app.doc().pages[0]
            .layers
            .iter()
            .map(|l| l.shapes.len())
            .sum();
        assert_eq!(count, 2);
        let tp = fitted(&app, t);
        assert!(tp.baseline().is_closed());
        if tracedraw_text::fonts().families().is_empty() {
            return;
        }
        let s = app.doc().shape(t).expect("text").1.clone();
        let b = app.visual_bounds(&s);
        // Centred over the top of the ellipse, on its outside, upright.
        assert!((b.center().x - 90.0).abs() < 1.0, "{b:?}");
        assert!(b.y0 > 155.0 && b.y0 < 161.0, "{b:?}");
        assert!(b.height() < 10.0, "{b:?}");
    }

    /// #6580: with Options > Edit "Mirror buttons flip at the object
    /// origin" on, Mirror Horizontally flips across the origin chosen on
    /// the property bar (the left edge here), so the copy lands beside the
    /// original; off, across the centre as before.
    #[test]
    fn mirror_flips_at_the_object_origin_when_asked() {
        let mut app = App::headless();
        let r = app
            .new_shape(ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(100.0, 100.0, 140.0, 120.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rectangle");
        app.selection = vec![r];
        let bounds = |app: &App| app.selection_bounds().expect("bounds");
        app.object_origin = (0, 1);
        app.mirror(true);
        let b = bounds(&app);
        assert!((b.x0 - 100.0).abs() < 1e-6 && (b.x1 - 140.0).abs() < 1e-6, "{b:?}");
        app.undo();
        app.settings.mirror_from_origin = true;
        app.mirror(true);
        let b = bounds(&app);
        assert!((b.x0 - 60.0).abs() < 1e-6 && (b.x1 - 100.0).abs() < 1e-6, "{b:?}");
        app.object_origin = (1, 0);
        app.mirror(false);
        let b = bounds(&app);
        assert!((b.y0 - 120.0).abs() < 1e-6 && (b.y1 - 140.0).abs() < 1e-6, "{b:?}");
    }

    /// #3255: the Pick tool's mirrors on a circle and the text fitted to
    /// it mirror the text's path, not its letters: top to bottom the text
    /// on the top's outside comes to the bottom's inside, reading left to
    /// right as Bottom centre puts it, in one undo step.
    #[test]
    fn mirroring_a_fitted_text_with_its_circle_keeps_it_readable() {
        tracedraw_text::install();
        let mut app = App::headless();
        let e = app
            .new_shape(ShapeKind::Ellipse {
                rect: tracedraw_core::geometry::Rect::new(40.0, 100.0, 140.0, 200.0),
                arc: None,
            })
            .expect("circle");
        app.start_text(Point::new(60.0, 260.0), None);
        app.text_insert("Abdullah");
        app.finish_text();
        let t = app.selection[0];
        app.selection = vec![t, e];
        app.begin_fit_text_to_path();
        let before = fitted(&app, t);
        app.selection = vec![e, t];
        app.mirror(false);
        assert_eq!(app.engine.undo_label(), Some("Mirror"));
        assert_eq!(app.selection, vec![e, t]);
        let after = fitted(&app, t);
        assert_ne!(after.path, before.path);
        assert_eq!(after.mirrors(), before.mirrors());
        let bounds = |app: &App| {
            let s = app.doc().shape(t).expect("text").1.clone();
            app.visual_bounds(&s)
        };
        let fonts = !tracedraw_text::fonts().families().is_empty();
        if fonts {
            // Inside the bottom, centred.
            let b = bounds(&app);
            assert!((b.center().x - 90.0).abs() < 1.0, "{b:?}");
            assert!(b.y0 > 99.0 && b.y1 < 125.0, "{b:?}");
            // Bottom centre puts it just so: it reads left to right.
            app.selection = vec![t];
            app.place_fitted_text_round(true);
            let c = bounds(&app);
            assert!(
                (c.x0 - b.x0).abs() < 1.0 && (c.y0 - b.y0).abs() < 1.0 && (c.x1 - b.x1).abs() < 1.0,
                "{b:?} {c:?}"
            );
            app.undo();
            app.selection = vec![e, t];
        }
        // Left to right it stays inside the bottom, centred.
        app.mirror(true);
        if fonts {
            let b = bounds(&app);
            assert!((b.center().x - 90.0).abs() < 1.0, "{b:?}");
            assert!(b.y0 > 99.0 && b.y1 < 125.0, "{b:?}");
        }
        // Two undos give the text back as it was fitted.
        app.undo();
        app.undo();
        assert_eq!(fitted(&app, t).path, before.path);
    }

    /// A handle dragged across to mirror (Ctrl, or Ctrl+Shift about the
    /// middle) flips the letters of a text fitted to a path, which stays on
    /// its path, and mirrored back it is where it was (#4588: it moved its
    /// own copy of the path away from the circle, its letters unflipped,
    /// and mirrored back it no longer sat as before).
    #[test]
    fn mirroring_by_a_handle_drag_flips_a_fitted_text_on_its_path() {
        tracedraw_text::install();
        let setup = || {
            let mut app = App::headless();
            let e = app
                .new_shape(ShapeKind::Ellipse {
                    rect: tracedraw_core::geometry::Rect::new(40.0, 100.0, 140.0, 200.0),
                    arc: None,
                })
                .expect("circle");
            app.start_text(Point::new(60.0, 260.0), None);
            app.text_insert("Abdullah");
            app.finish_text();
            let t = app.selection[0];
            app.selection = vec![t, e];
            app.begin_fit_text_to_path();
            (app, t, e)
        };
        let drag = |app: &mut App, horizontal: bool| {
            let c = app.selection_bounds().expect("bounds").center();
            let (sx, sy) = if horizontal { (-1.0, 1.0) } else { (1.0, -1.0) };
            let m = Affine::translate(c.to_vec2())
                * Affine::scale_non_uniform(sx, sy)
                * Affine::translate(-c.to_vec2());
            app.finish_transform(m);
            assert_eq!(app.engine.undo_label(), Some("Mirror"));
        };
        for horizontal in [false, true] {
            // The text alone: the circle stays, the text mirrors along it.
            let (mut app, t, e) = setup();
            let circle = app.doc().shape(e).expect("circle").1.clone();
            app.selection = vec![t];
            let before = fitted(&app, t);
            let on_page = fitted_on_page(&app, t);
            let box_before = app.doc().shape(t).expect("text").1.bounds();
            drag(&mut app, horizontal);
            let after = fitted(&app, t);
            let (h, v) = before.mirrors();
            let want = if horizontal { (!h, v) } else { (h, !v) };
            assert_eq!(after.mirrors(), want, "letters flipped");
            let now = fitted_on_page(&app, t).bounding_box();
            let was = on_page.bounding_box();
            assert!(
                (now.x0 - was.x0).abs() < 1e-6
                    && (now.y0 - was.y0).abs() < 1e-6
                    && (now.x1 - was.x1).abs() < 1e-6
                    && (now.y1 - was.y1).abs() < 1e-6,
                "still on the circle: {now:?} {was:?}"
            );
            assert_eq!(app.doc().shape(e).expect("circle").1, &circle);
            drag(&mut app, horizontal);
            assert_eq!(fitted(&app, t).mirrors(), before.mirrors());
            assert!((fitted(&app, t).offset - before.offset).abs() < 1e-9);
            let back = app.doc().shape(t).expect("text").1.bounds();
            for (a, b) in [
                (back.x0, box_before.x0),
                (back.y0, box_before.y0),
                (back.x1, box_before.x1),
                (back.y1, box_before.y1),
            ] {
                assert!((a - b).abs() < 0.05, "back where it was: {back:?} {box_before:?}");
            }

            // The text with its circle: both mirror, the letters flipped
            // to the circle's other side.
            let (mut app, t, e) = setup();
            app.selection = vec![e, t];
            let before = fitted(&app, t);
            let box_before = app.doc().shape(t).expect("text").1.bounds();
            drag(&mut app, horizontal);
            let (h, v) = before.mirrors();
            assert_eq!(fitted(&app, t).mirrors(), (h, !v), "letters flipped");
            let text = app.doc().shape(t).expect("text").1.clone();
            assert!(text.transform.determinant() > 0.0, "{:?}", text.transform);
            drag(&mut app, horizontal);
            let back = app.doc().shape(t).expect("text").1.bounds();
            assert_eq!(fitted(&app, t).mirrors(), before.mirrors());
            for (a, b) in [
                (back.x0, box_before.x0),
                (back.y0, box_before.y0),
                (back.x1, box_before.x1),
                (back.y1, box_before.y1),
            ] {
                assert!((a - b).abs() < 0.05, "{back:?} {box_before:?}");
            }
        }
    }

    #[test]
    fn text_on_a_straight_line_stands_on_it_from_the_start() {
        tracedraw_text::install();
        let mut app = App::headless();
        let mut line = BezPath::new();
        line.move_to((10.0, 50.0));
        line.line_to((90.0, 50.0));
        let l = app
            .new_shape(ShapeKind::Path {
                path: line,
                closed: false,
            })
            .expect("line");
        app.start_text(Point::new(10.0, 120.0), None);
        app.text_insert("Line");
        app.finish_text();
        let t = app.selection[0];
        app.selection = vec![t, l];
        app.begin_fit_text_to_path();
        let tp = fitted(&app, t);
        assert!(!tp.baseline().is_closed());
        assert_eq!(tp.offset, 0.0);
        if tracedraw_text::fonts().families().is_empty() {
            return;
        }
        let s = app.doc().shape(t).expect("text").1.clone();
        let b = app.visual_bounds(&s);
        assert!((b.x0 - 10.0).abs() < 1.5, "{b:?}");
        assert!(b.y0 > 49.0 && b.y0 < 51.0, "{b:?}");
        assert!(b.height() < 8.0 && b.width() > b.height(), "{b:?}");
    }

    /// D#3238: with the option on, a Text tool click inside a closed shape
    /// (unfilled too) starts a paragraph text inside it; a click on its
    /// outline still types along it, and with the option off the click
    /// inside starts a plain text as before.
    #[test]
    fn a_text_tool_click_inside_a_closed_shape_types_inside_it() {
        let mut app = App::headless();
        let e = app
            .new_shape(ShapeKind::Ellipse {
                rect: tracedraw_core::geometry::Rect::new(40.0, 100.0, 140.0, 160.0),
                arc: None,
            })
            .expect("ellipse");
        app.apply_fill(Fill::None);
        app.selection.clear();
        app.set_tool(crate::tools::Tool::Text);
        let inside = Point::new(90.0, 130.0);
        assert_eq!(app.text_tool_inside_at(inside), None, "off by default");
        app.settings.text_click_inside_shape = true;
        assert_eq!(app.text_tool_inside_at(inside), Some(e));
        assert_eq!(app.text_tool_inside_at(Point::new(90.0, 160.0)), None, "the outline");
        assert_eq!(app.text_tool_inside_at(Point::new(41.0, 101.0)), None, "the box's corner");
        assert!(app.start_text_inside_shape_at(inside));
        let t = app.text_edit.as_ref().map(|te| te.shape).expect("editing");
        let Some(ShapeKind::Text { frame, para, .. }) = app.doc().find_shape(t).map(|s| s.kind.clone())
        else {
            panic!("a text");
        };
        assert_eq!(para.inside, Some(e));
        let f = frame.expect("a paragraph frame");
        assert!((f.width - 100.0).abs() < 1e-6 && (f.height - 60.0).abs() < 1e-6, "{f:?}");
        // Typed into, then clicked inside again: the same text goes on.
        app.text_insert("Hello");
        app.finish_text();
        assert!(app.doc().find_shape(t).is_some(), "the typed text stays");
        // A click on its letters edits it, a click elsewhere inside the
        // shape goes into it too.
        for at in [inside, Point::new(90.0, 104.0), Point::new(90.0, 156.0)] {
            app.finish_text();
            assert!(app.begin_text_edit_at(at) || app.start_text_inside_shape_at(at), "{at:?}");
            assert_eq!(app.text_edit.as_ref().map(|te| te.shape), Some(t), "{at:?}");
        }
    }

    /// #6749: with the option on, a rectangle covering the whole page (a
    /// background) took every Text tool click on the page and forced a
    /// paragraph text the page's size; a click on it starts a plain text,
    /// and a smaller shape lying on it still takes the text inside.
    #[test]
    fn a_background_covering_the_page_takes_no_text_inside() {
        let mut app = App::headless();
        let page = app.page_rect();
        let bg = app
            .new_shape(ShapeKind::Rect {
                rect: page.inflate(5.0, 5.0),
                radius: 0.0,
                corners: None,
            })
            .expect("background");
        let e = app
            .new_shape(ShapeKind::Ellipse {
                rect: tracedraw_core::geometry::Rect::new(40.0, 100.0, 140.0, 160.0),
                arc: None,
            })
            .expect("ellipse");
        app.selection.clear();
        app.set_tool(crate::tools::Tool::Text);
        app.settings.text_click_inside_shape = true;
        let open = Point::new(page.x0 + 20.0, page.y1 - 20.0);
        assert_ne!(app.text_tool_inside_at(open), Some(bg));
        assert_eq!(app.text_tool_inside_at(open), None);
        assert!(!app.start_text_inside_shape_at(open));
        assert_eq!(app.text_tool_inside_at(Point::new(90.0, 130.0)), Some(e));
    }

    /// #3864: the Text tool over the outline of a path inside a group
    /// offered nothing; it starts a text on that path as on a loose one.
    #[test]
    fn the_text_tool_starts_text_on_a_path_inside_a_group() {
        let mut app = App::headless();
        let e = app
            .new_shape(ShapeKind::Ellipse {
                rect: tracedraw_core::geometry::Rect::new(40.0, 100.0, 140.0, 160.0),
                arc: None,
            })
            .expect("ellipse");
        let r = app
            .new_shape(ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(200.0, 100.0, 260.0, 160.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.select(vec![e, r]);
        app.group_selection();
        assert!(app.doc().shape(e).is_err(), "grouped");
        app.selection.clear();
        app.set_tool(crate::tools::Tool::Text);
        assert_eq!(app.text_tool_path_at(Point::new(90.0, 160.0)), Some(e));
        assert_eq!(app.text_tool_path_at(Point::new(90.0, 130.0)), None);
        assert!(app.start_text_on_path_at(Point::new(90.0, 160.0)));
        let t = app.selection[0];
        assert!(app.text_edit.is_some());
        let tp = fitted(&app, t);
        let start = tp.path.segments().next().expect("segment").start();
        assert!((start.y - 160.0).abs() < 0.05, "{start:?}");
    }

    #[test]
    fn the_text_tool_on_a_paths_outline_starts_text_on_it() {
        let mut app = App::headless();
        let e = app
            .new_shape(ShapeKind::Ellipse {
                rect: tracedraw_core::geometry::Rect::new(40.0, 100.0, 140.0, 160.0),
                arc: None,
            })
            .expect("ellipse");
        // Inside, far from the outline: not on the path.
        app.selection.clear();
        // Over the outline the Text tool shows the path and says a click
        // types along it (#3255); inside it does not.
        app.set_tool(crate::tools::Tool::Text);
        assert_eq!(app.text_tool_path_at(Point::new(90.0, 160.0)), Some(e));
        assert_eq!(app.text_tool_path_at(Point::new(90.0, 130.0)), None);
        app.pointer_page = Some(Point::new(90.0, 160.0));
        assert_eq!(
            crate::ui::status::tool_hint(&app),
            crate::i18n::tr("status_hint.text_on_path")
        );
        app.pointer_page = Some(Point::new(90.0, 130.0));
        assert_eq!(
            crate::ui::status::tool_hint(&app),
            crate::i18n::tr("status_hint.text")
        );
        app.pointer_page = None;
        assert!(!app.start_text_on_path_at(Point::new(90.0, 130.0)));
        // On the outline at the top.
        assert!(app.start_text_on_path_at(Point::new(90.0, 160.0)));
        let t = app.selection[0];
        assert!(app.text_edit.is_some());
        let tp = fitted(&app, t);
        let start = tp.path.segments().next().expect("segment").start();
        assert!((start.y - 160.0).abs() < 0.05, "{start:?}");
        // The text begins where the path was clicked.
        assert_eq!(tp.offset, 0.0);
        let s = app.doc().shape(t).expect("text").1.clone();
        let ShapeKind::Text { align, .. } = s.kind else {
            panic!("a text");
        };
        assert_eq!(align, tracedraw_core::TextAlign::Left);
        tracedraw_text::install();
        app.text_insert("HOME");
        app.finish_text();
        if tracedraw_text::fonts().families().is_empty() {
            return;
        }
        let s = app.doc().shape(t).expect("text").1.clone();
        let b = app.visual_bounds(&s);
        assert!((b.x0 - 90.0).abs() < 2.0 && b.x1 > 100.0, "{b:?}");
    }

    /// A click on the bottom of an ellipse puts the text there, centred
    /// on the point clicked, outside; both mirrors keep it there, inside
    /// and reading the other way; one mirror keeps it in place too.
    #[test]
    fn text_goes_where_the_path_is_clicked_and_mirrors_keep_it_there() {
        tracedraw_text::install();
        let mut app = App::headless();
        let e = app
            .new_shape(ShapeKind::Ellipse {
                rect: tracedraw_core::geometry::Rect::new(40.0, 100.0, 140.0, 160.0),
                arc: None,
            })
            .expect("ellipse");
        app.selection.clear();
        app.begin_fit_text_to_path();
        app.fit_text_to_picked_path(e, Some(Point::new(90.0, 100.0)));
        let t = app.selection[0];
        let tp = fitted(&app, t);
        let start = tp.path.segments().next().expect("segment").start();
        assert!(
            (start.y - 100.0).abs() < 0.05 && (start.x - 90.0).abs() < 0.05,
            "{start:?}"
        );
        // Clicked off the extremes: the path starts at the nearest point.
        let (path, closed) = path_for_text_at(&tp.path, Some(Point::new(150.0, 130.0)));
        assert!(closed);
        let s0 = path.segments().next().expect("segment").start();
        assert!(
            (s0.x - 140.0).abs() < 0.05 && (s0.y - 130.0).abs() < 0.05,
            "{s0:?}"
        );
        app.text_insert("HOME");
        app.finish_text();
        app.selection = vec![t];
        if tracedraw_text::fonts().families().is_empty() {
            return;
        }
        let bounds = |app: &App| {
            let s = app.doc().shape(t).expect("text").1.clone();
            app.visual_bounds(&s)
        };
        let b = bounds(&app);
        // Centred under the bottom, outside the ellipse.
        assert!((b.center().x - 90.0).abs() < 1.0, "{b:?}");
        assert!(b.y1 < 101.0 && b.y1 > 95.0, "{b:?}");
        // Both mirrors: still centred on the bottom, now inside.
        app.mirror_fitted_text(true, true);
        let both = bounds(&app);
        assert!((both.center().x - 90.0).abs() < 1.0, "{both:?}");
        assert!(both.y0 > 99.0 && both.y0 < 105.0, "{both:?}");
        assert_eq!(fitted(&app, t).mirrors(), (true, true));
        // Back, then the horizontal mirror alone: in place.
        app.mirror_fitted_text(false, false);
        let back = bounds(&app);
        assert!((back.center().x - b.center().x).abs() < 0.01, "{back:?}");
        assert!((back.y1 - b.y1).abs() < 0.01, "{back:?}");
        app.mirror_fitted_text(true, false);
        let h = bounds(&app);
        assert!((h.center().x - 90.0).abs() < 1.0, "{h:?}");
    }

    /// On an open path the horizontal mirror keeps the letters over the
    /// same stretch of the path: the start placement becomes an end one
    /// with the offset turned round.
    #[test]
    fn the_horizontal_mirror_keeps_text_on_a_line_in_place() {
        tracedraw_text::install();
        let mut app = App::headless();
        let mut line = BezPath::new();
        line.move_to((10.0, 50.0));
        line.line_to((210.0, 50.0));
        let l = app
            .new_shape(ShapeKind::Path {
                path: line,
                closed: false,
            })
            .expect("line");
        app.start_text(Point::new(10.0, 120.0), None);
        app.text_insert("Card");
        app.finish_text();
        let t = app.selection[0];
        app.selection = vec![t, l];
        app.begin_fit_text_to_path();
        app.edit_fitted_text(|tp, _| tp.offset = 30.0);
        app.mirror_fitted_text(true, false);
        let ft = app.fitted_text().expect("fitted");
        assert_eq!(ft.align, tracedraw_core::TextAlign::Right);
        assert_eq!(ft.on_path.offset, -30.0);
        app.mirror_fitted_text(false, false);
        let ft = app.fitted_text().expect("fitted");
        assert_eq!(ft.align, tracedraw_core::TextAlign::Left);
        assert_eq!(ft.on_path.offset, 30.0);
        if tracedraw_text::fonts().families().is_empty() {
            return;
        }
        let x = |app: &App| {
            let s = app.doc().shape(t).expect("text").1.clone();
            app.visual_bounds(&s)
        };
        let before = x(&app);
        assert!((before.x0 - 40.0).abs() < 3.0, "{before:?}");
        app.mirror_fitted_text(true, false);
        let after = x(&app);
        assert!(
            (after.center().x - before.center().x).abs() < 0.5,
            "{after:?}"
        );
    }

    #[test]
    fn case_modes() {
        assert_eq!(
            apply_case("hello world. bye", CaseMode::Sentence),
            "Hello world. Bye"
        );
        assert_eq!(apply_case("hello world", CaseMode::Title), "Hello World");
        assert_eq!(apply_case("aBc", CaseMode::Toggle), "AbC");
    }

    /// The runs of a text, each in its own look, change case as one text:
    /// a bold word in the middle of a sentence stays small in Sentence
    /// case, a word in two looks takes one capital in Title Case, and a
    /// word after a line break takes its capital too. Each run was a
    /// sentence of its own: "The big Dog Runs."
    #[test]
    fn the_runs_of_a_text_change_case_as_one_text() {
        let mut app = App::headless();
        let mut bold = TextSpan::new("dog", "Arial", 12.0);
        bold.bold = true;
        let id = app
            .new_shape(ShapeKind::Text {
                spans: vec![
                    TextSpan::new("the big ", "Arial", 12.0),
                    bold,
                    TextSpan::new(" ru", "Arial", 12.0),
                    TextSpan::new("ns.\nsecond line", "Arial", 12.0),
                ],
                origin: tracedraw_core::Point::new(10.0, 10.0),
                frame: None,
                align: tracedraw_core::TextAlign::Left,
                para: Default::default(),
                on_path: None,
            })
            .expect("text");
        let texts = |app: &App| match &app.doc().find_shape(id).expect("text").kind {
            ShapeKind::Text { spans, .. } => spans.iter().map(|s| s.text.clone()).collect(),
            _ => Vec::new(),
        };
        for (mode, want) in [
            (
                CaseMode::Sentence,
                ["The big ", "dog", " ru", "ns.\nSecond line"],
            ),
            (
                CaseMode::Title,
                ["The Big ", "Dog", " Ru", "ns.\nSecond Line"],
            ),
            (
                CaseMode::Upper,
                ["THE BIG ", "DOG", " RU", "NS.\nSECOND LINE"],
            ),
        ] {
            app.select(vec![id]);
            app.change_case(mode);
            assert_eq!(texts(&app), want, "{mode:?}");
            app.undo();
        }
    }

    /// #3762: with characters selected in the text being edited, Change
    /// Case changes only those; the whole text changed.
    #[test]
    fn change_case_with_a_text_selection_changes_only_the_selection() {
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Text {
                spans: vec![TextSpan::new("one two three\nfour", "Arial", 12.0)],
                origin: tracedraw_core::Point::new(10.0, 10.0),
                frame: None,
                align: tracedraw_core::TextAlign::Left,
                para: Default::default(),
                on_path: None,
            })
            .expect("text");
        let text = |app: &App| match &app.doc().find_shape(id).expect("text").kind {
            ShapeKind::Text { spans, .. } => tracedraw_core::spans_text(spans),
            _ => String::new(),
        };
        let mut te = crate::text_editing::TextEdit::at_end(id, 18);
        te.anchor = 4;
        te.caret = 7;
        app.text_edit = Some(te);
        app.change_case(CaseMode::Upper);
        assert_eq!(text(&app), "one TWO three\nfour");
        app.undo();
        assert_eq!(text(&app), "one two three\nfour");
        // Without a selection the whole text changes, as before.
        app.text_edit = Some(crate::text_editing::TextEdit::at_end(id, 18));
        app.select(vec![id]);
        app.change_case(CaseMode::Upper);
        assert_eq!(text(&app), "ONE TWO THREE\nFOUR");
    }

    /// Change Case on several texts is one undo step, and a text already
    /// in that case gives no step: each text was a step of its own, and
    /// Upper on capitals left an Undo that did nothing.
    #[test]
    fn change_case_is_one_step_and_no_step_when_nothing_changes() {
        let mut app = App::headless();
        let text = |app: &mut App, s: &str, y: f64| {
            app.new_shape(ShapeKind::Text {
                spans: vec![TextSpan::new(s, "Arial", 12.0)],
                origin: tracedraw_core::Point::new(10.0, y),
                frame: None,
                align: tracedraw_core::TextAlign::Left,
                para: Default::default(),
                on_path: None,
            })
            .expect("text")
        };
        let a = text(&mut app, "one", 10.0);
        let b = text(&mut app, "two", 30.0);
        let c = text(&mut app, "THREE", 50.0);
        let steps = |app: &App| app.engine.history_labels().0.len();
        let words = |app: &App| -> Vec<String> {
            [a, b, c]
                .iter()
                .map(|id| match &app.doc().find_shape(*id).expect("text").kind {
                    ShapeKind::Text { spans, .. } => spans[0].text.clone(),
                    _ => String::new(),
                })
                .collect()
        };
        app.select(vec![a, b, c]);
        let n = steps(&app);
        app.change_case(CaseMode::Upper);
        assert_eq!(words(&app), ["ONE", "TWO", "THREE"]);
        assert_eq!(steps(&app), n + 1, "one step for every text");
        app.change_case(CaseMode::Upper);
        assert_eq!(steps(&app), n + 1, "nothing changed, no step");
        app.undo();
        assert_eq!(words(&app), ["one", "two", "THREE"]);
        app.select(vec![c]);
        let n = steps(&app);
        app.change_case(CaseMode::Upper);
        assert_eq!(steps(&app), n);
    }

    /// #4308: a large sign converted to a CMYK bitmap at 300 dpi takes a
    /// lower resolution that stays within what the mode can make, and a
    /// small object keeps the resolution asked.
    #[test]
    fn convert_to_bitmap_keeps_a_large_picture_within_memory() {
        use crate::bitmap_modes::ConvertMode;
        let px = |r: Rect, d: f64| (r.width() * d / 25.4).ceil() * (r.height() * d / 25.4).ceil();
        let small = Rect::new(0.0, 0.0, 100.0, 100.0);
        assert_eq!(convert_dpi(small, 300.0, ConvertMode::Cmyk), 300.0);
        assert_eq!(convert_dpi(small, 300.0, ConvertMode::Rgb), 300.0);
        let sign = Rect::new(0.0, 0.0, 4000.0, 2500.0);
        let cmyk = convert_dpi(sign, 300.0, ConvertMode::Cmyk);
        assert!(cmyk < 300.0 && cmyk > 30.0, "{cmyk}");
        assert!(px(sign, cmyk) <= CONVERT_MAX_PIXELS_CMYK);
        assert!(px(sign, cmyk) > CONVERT_MAX_PIXELS_CMYK * 0.95);
        let rgb = convert_dpi(sign, 300.0, ConvertMode::Rgb);
        assert!(rgb > cmyk && px(sign, rgb) <= CONVERT_MAX_PIXELS);
    }

    /// #2220: a ring with a shadow converted to a bitmap went to the top
    /// of the layer, so its shadow covered the text that was above it.
    /// The picture takes the place of the topmost object it was made of.
    #[test]
    fn convert_to_bitmap_keeps_the_place_in_the_stack() {
        let mut app = App::headless();
        for id in app.selectable_ids() {
            app.select(vec![id]);
            app.delete_selection();
        }
        let square = |app: &mut App, x: f64| {
            app.new_shape(ShapeKind::Rect {
                rect: Rect::new(x, 0.0, x + 20.0, 20.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect")
        };
        let below = square(&mut app, 0.0);
        let ring = square(&mut app, 5.0);
        let middle = square(&mut app, 8.0);
        let above = square(&mut app, 10.0);
        app.run(Command::SetFill {
            shapes: vec![ring, middle],
            fill: Fill::Solid(Color::rgb8(0, 0, 0)),
        });
        let order = |app: &App| -> Vec<ShapeId> {
            app.page_layers()
                .iter()
                .flat_map(|l| l.shapes.iter().map(|s| s.id))
                .collect()
        };
        // One object: the picture stands where it stood.
        app.select(vec![ring]);
        app.convert_to_bitmap(72.0, true);
        let pic = app.selection[0];
        assert_eq!(order(&app), vec![below, pic, middle, above]);
        // Two objects: where the topmost of them stood, under the one
        // that was above both.
        app.select(vec![below, middle]);
        app.convert_to_bitmap(72.0, true);
        let pic2 = app.selection[0];
        assert_eq!(order(&app), vec![pic, pic2, above]);
        // One undo step gives the objects back in their places.
        app.undo();
        assert_eq!(order(&app), vec![below, pic, middle, above]);
    }

    /// Convert to Bitmap of an object with a drop shadow takes the whole
    /// shadow: the picture was cut at the object's box, so the shadow's
    /// part beyond it ended in a straight edge (#2351).
    #[test]
    fn convert_to_bitmap_keeps_the_whole_drop_shadow() {
        let mut app = App::headless();
        for id in app.selectable_ids() {
            app.select(vec![id]);
            app.delete_selection();
        }
        let circle = app
            .new_shape(ShapeKind::Ellipse {
                rect: Rect::new(0.0, 0.0, 40.0, 40.0),
                arc: None,
            })
            .expect("circle");
        app.run(Command::SetFill {
            shapes: vec![circle],
            fill: Fill::Solid(Color::rgb8(220, 0, 30)),
        });
        let shadow = tracedraw_core::Shadow {
            offset: tracedraw_core::geometry::Vec2::new(6.0, -6.0),
            opacity: 0.8,
            blur: 2.0,
            ..Default::default()
        };
        app.run(Command::SetShadow {
            shapes: vec![circle],
            shadow: Some(shadow),
        });
        let object = app.doc().find_shape(circle).expect("circle").bounds();
        let reach = shadow.bounds(object);
        // The circle's own outline reaches past its path too (#2369).
        let line = crate::interaction::outline_reach(
            app.doc().find_shape(circle).expect("circle"),
            Affine::IDENTITY,
        );
        app.select(vec![circle]);
        // The size the dialog shows is that of this area.
        let told = app.convert_to_bitmap_area().expect("area");
        app.convert_to_bitmap(150.0, true);
        let pic = app.selection[0];
        let s = app.doc().find_shape(pic).expect("picture");
        let ShapeKind::Bitmap {
            rect,
            width_px,
            height_px,
            png,
            ..
        } = &s.kind
        else {
            panic!("a bitmap");
        };
        let want = object.inflate(line, line).union(reach);
        assert_eq!(
            (
                (told.width() / 25.4 * 150.0).ceil() as u32,
                (told.height() / 25.4 * 150.0).ceil() as u32
            ),
            (*width_px, *height_px),
            "the dialog tells the size of the bitmap made"
        );
        assert!(
            (rect.x0 - want.x0).abs() < 1e-6
                && (rect.y0 - want.y0).abs() < 1e-6
                && (rect.x1 - want.x1).abs() < 1e-6
                && (rect.y1 - want.y1).abs() < 1e-6,
            "the picture covers {rect:?}, the object and its shadow {want:?}"
        );
        // The shadow shows past the object's box: below and right of it
        // (y up), half way across the shadow's offset, there is ink.
        let img = crate::bitmap_fx::decode(png).expect("png");
        assert_eq!((img.width(), img.height()), (*width_px, *height_px));
        let px = |x: f64, y: f64| {
            let u = ((x - rect.x0) / rect.width() * *width_px as f64) as u32;
            let v = ((rect.y1 - y) / rect.height() * *height_px as f64) as u32;
            img.get_pixel(u.min(width_px - 1), v.min(height_px - 1))[3]
        };
        assert!(px(41.5, 20.0) > 40, "shadow right of the box");
        assert!(px(20.0, -1.5) > 40, "shadow below the box");
        assert_eq!(
            px(rect.x0 + 0.1, rect.y1 - 0.1),
            0,
            "nothing in the far corner"
        );
    }

    #[test]
    fn convert_to_bitmap_applies_mode_dither_and_overprint() {
        use crate::bitmap_modes::{ConvertMode, ConvertOptions};
        let make = || {
            let mut app = App::headless();
            let id = app
                .new_shape(ShapeKind::Ellipse {
                    rect: Rect::new(0.0, 0.0, 30.0, 20.0),
                    arc: None,
                })
                .expect("ellipse");
            app.run(Command::SetFill {
                shapes: vec![id],
                fill: Fill::Solid(Color::rgb8(200, 120, 40)),
            });
            app.select(vec![id]);
            app
        };
        let pixels = |app: &App| -> image::RgbaImage {
            let s = app.selected_shapes().into_iter().next().expect("bitmap");
            match s.kind {
                ShapeKind::Bitmap { png, .. } => crate::bitmap_fx::decode(&png).expect("png"),
                _ => panic!("not a bitmap"),
            }
        };
        // Black and white: only black and white where it is opaque.
        let mut app = make();
        app.convert_to_bitmap_with(&ConvertOptions {
            dpi: 72.0,
            mode: ConvertMode::BlackWhite,
            transparent: false,
            ..Default::default()
        });
        let bw = pixels(&app);
        assert!(bw
            .pixels()
            .all(|p| (p[0] == 0 || p[0] == 255) && p[0] == p[1] && p[1] == p[2]));
        // Grayscale: equal channels; overprint marks the bitmap.
        let mut app = make();
        app.convert_to_bitmap_with(&ConvertOptions {
            dpi: 72.0,
            mode: ConvertMode::Grayscale,
            overprint_black: true,
            ..Default::default()
        });
        assert!(pixels(&app).pixels().all(|p| p[0] == p[1] && p[1] == p[2]));
        assert!(app.selected_shapes()[0].overprint_fill);
        // Without anti-aliasing the edge has no half-covered pixels.
        let mut app = make();
        app.convert_to_bitmap_with(&ConvertOptions {
            dpi: 150.0,
            anti_alias: false,
            ..Default::default()
        });
        assert!(pixels(&app).pixels().all(|p| p[3] == 0 || p[3] == 255));
        // The uncompressed size: 1 bit a pixel rounds up per row.
        let o = ConvertOptions {
            mode: ConvertMode::BlackWhite,
            ..Default::default()
        };
        assert_eq!(o.bytes(10, 3), 6);
        assert_eq!(ConvertOptions::default().bytes(10, 3), 90);
        assert!(!ConvertMode::Rgb.can_dither() && ConvertMode::Paletted.can_dither());
    }

    /// #1777: Grayscale gives a grayscale picture and CMYK a CMYK one whose
    /// pixels show as the inks print them; RGB stays an RGB picture.
    #[test]
    fn convert_to_bitmap_gives_the_colour_mode_asked_for() {
        use crate::bitmap_modes::{ConvertMode, ConvertOptions};
        let convert = |mode| {
            let mut app = App::headless();
            let id = app
                .new_shape(ShapeKind::Rect {
                    rect: Rect::new(0.0, 0.0, 20.0, 20.0),
                    radius: 0.0,
                    corners: None,
                })
                .expect("rectangle");
            // A green no ink mix can print, so the CMYK pixels differ.
            app.run(Command::SetFill {
                shapes: vec![id],
                fill: Fill::Solid(Color::rgb8(0, 255, 0)),
            });
            app.select(vec![id]);
            app.convert_to_bitmap_with(&ConvertOptions {
                dpi: 72.0,
                mode,
                transparent: false,
                ..Default::default()
            });
            let s = app.selected_shapes().into_iter().next().expect("bitmap");
            let ShapeKind::Bitmap { png, .. } = &s.kind else {
                panic!("not a bitmap");
            };
            let info = crate::ui::status::object_info(&app);
            (png.to_vec(), s.cmyk_bitmap, info)
        };
        let middle = |png: &[u8]| {
            let img = crate::bitmap_fx::decode(png).expect("png");
            *img.get_pixel(img.width() / 2, img.height() / 2)
        };
        let (rgb, rgb_cmyk, rgb_info) = convert(ConvertMode::Rgb);
        assert!(!rgb_cmyk && !crate::bitmap_fx::png_is_gray(&rgb));
        assert!(rgb_info.contains(&tr("convert_colors.rgb")), "{rgb_info}");
        let (gray, gray_cmyk, gray_info) = convert(ConvertMode::Grayscale);
        assert!(crate::bitmap_fx::png_is_gray(&gray), "a grayscale PNG");
        assert!(!gray_cmyk);
        assert!(
            gray_info.contains(&tr("convert_colors.gray")),
            "{gray_info}"
        );
        let g = middle(&gray);
        assert!(g[0] == g[1] && g[1] == g[2] && g[3] == 255);
        // 0.587 x 255 for the green.
        assert!((g[0] as i32 - 150).abs() <= 2, "{g:?}");
        // The exporters' decoder reads it too.
        let pm = tiny_skia::Pixmap::decode_png(&gray).expect("decodes");
        assert_eq!(
            pm.pixel(pm.width() / 2, pm.height() / 2).map(|p| p.red()),
            Some(g[0])
        );
        let (cmyk, cmyk_flag, cmyk_info) = convert(ConvertMode::Cmyk);
        assert!(cmyk_flag, "marked as a CMYK picture");
        assert!(
            cmyk_info.contains(&tr("convert_colors.cmyk")),
            "{cmyk_info}"
        );
        let (c, r) = (middle(&cmyk), middle(&rgb));
        assert_eq!(r, image::Rgba([0, 255, 0, 255]));
        assert_ne!(c, r, "the pixels go through the inks");
        // The colour the green prints as (from the inks the bitmap keeps,
        // in 8 bits each, #2381): the green through the inks and back.
        let expected = crate::bitmap_fx::through_cmyk(&image::RgbaImage::from_pixel(1, 1, r));
        let e = expected.get_pixel(0, 0);
        for i in 0..4 {
            assert!(
                (i32::from(c[i]) - i32::from(e[i])).abs() <= 3,
                "{c:?} {e:?}"
            );
        }
    }

    #[test]
    fn black_and_white_with_a_transparent_background_stays_one_bit() {
        // #3204: Black and White with Transparent background ticked gave a
        // grey PNG with alpha, which other programs open as grayscale.
        use crate::bitmap_modes::{ConvertMode, ConvertOptions};
        let o = ConvertOptions {
            dpi: 72.0,
            mode: ConvertMode::BlackWhite,
            transparent: true,
            ..Default::default()
        };
        assert!(!o.keeps_transparency());
        assert!(ConvertOptions {
            mode: ConvertMode::Grayscale,
            ..o
        }
        .keeps_transparency());
        let mut app = App::headless();
        // An ellipse leaves its box's corners empty.
        let id = app
            .new_shape(ShapeKind::Ellipse {
                rect: Rect::new(0.0, 0.0, 20.0, 20.0),
                arc: None,
            })
            .expect("ellipse");
        app.run(Command::SetFill {
            shapes: vec![id],
            fill: Fill::Solid(Color::rgb8(0, 0, 0)),
        });
        app.select(vec![id]);
        app.convert_to_bitmap_with(&o);
        let s = app.selected_shapes().into_iter().next().expect("bitmap");
        let ShapeKind::Bitmap { png, .. } = &s.kind else {
            panic!("not a bitmap");
        };
        // IHDR: bit depth 1, colour type 0 (grey, no alpha).
        assert_eq!((png[24], png[25]), (1, 0));
        let img = crate::bitmap_fx::decode(png).expect("png");
        assert_eq!(*img.get_pixel(0, 0), image::Rgba([255, 255, 255, 255]));
        let mid = img.get_pixel(img.width() / 2, img.height() / 2);
        assert_eq!(*mid, image::Rgba([0, 0, 0, 255]));
    }

    #[test]
    fn image_mode_grayscale_converts_the_bitmap() {
        // #2330: Image > Mode > Grayscale (8-bit) only turned the pixels
        // grey; the bitmap stayed RGB in the status bar and the Mode menu.
        use crate::bitmap_fx::ColorMode;
        let mut app = App::headless();
        let img =
            image::RgbaImage::from_fn(8, 4, |x, _| image::Rgba([(x * 30) as u8, 200, 40, 255]));
        let png = crate::bitmap_fx::encode(&img).expect("png");
        let id = app
            .new_shape(ShapeKind::Bitmap {
                rect: Rect::new(0.0, 0.0, 8.0, 4.0),
                width_px: 8,
                height_px: 4,
                png: png.into(),
                fx: None,
            })
            .expect("bitmap");
        app.select(vec![id]);
        let mode = |app: &App| {
            let s = app.doc().find_shape(id).expect("bitmap");
            let ShapeKind::Bitmap { png, .. } = &s.kind else {
                panic!("a bitmap");
            };
            crate::bitmap_fx::mode_of(s.cmyk_bitmap, png)
        };
        assert_eq!(mode(&app), ColorMode::Rgb);
        app.set_bitmap_mode(ColorMode::Grayscale);
        assert_eq!(mode(&app), ColorMode::Grayscale);
        let info = crate::ui::status::object_info(&app);
        assert!(info.contains(&tr("convert_colors.gray")), "{info}");
        let s = app.doc().find_shape(id).expect("bitmap");
        let ShapeKind::Bitmap { png, .. } = &s.kind else {
            panic!("a bitmap");
        };
        let p = *crate::bitmap_fx::decode(png)
            .expect("pixels")
            .get_pixel(3, 1);
        assert!(p[0] == p[1] && p[1] == p[2], "{p:?}");
        // One undo step back to RGB.
        app.undo();
        assert_eq!(mode(&app), ColorMode::Rgb);
        // A CMYK bitmap turns grayscale too, no longer CMYK; RGB again
        // stores three channels.
        app.set_bitmap_mode(ColorMode::Cmyk);
        assert_eq!(mode(&app), ColorMode::Cmyk);
        app.set_bitmap_mode(ColorMode::Grayscale);
        assert_eq!(mode(&app), ColorMode::Grayscale);
        app.set_bitmap_mode(ColorMode::Rgb);
        assert_eq!(mode(&app), ColorMode::Rgb);
        let info = crate::ui::status::object_info(&app);
        assert!(info.contains(&tr("convert_colors.rgb")), "{info}");
    }

    #[test]
    fn image_mode_black_and_white_stores_a_one_bit_bitmap() {
        // #2922: Image > Mode > Black and White (Halftone) left an RGB
        // picture; it is a 1-bit bitmap now, named so on the status line
        // and ticked in the Mode menu, and one undo step.
        use crate::bitmap_fx::ColorMode;
        let mut app = App::headless();
        let img = image::RgbaImage::from_fn(120, 40, |x, _| {
            let v = (x * 2) as u8;
            image::Rgba([v, v, v, 255])
        });
        let png = crate::bitmap_fx::encode(&img).expect("png");
        let id = app
            .new_shape(ShapeKind::Bitmap {
                rect: Rect::new(0.0, 0.0, 120.0 * 25.4 / 300.0, 40.0 * 25.4 / 300.0),
                width_px: 120,
                height_px: 40,
                png: png.into(),
                fx: None,
            })
            .expect("bitmap");
        app.select(vec![id]);
        let png_of = |app: &App| {
            let s = app.doc().find_shape(id).expect("bitmap");
            let ShapeKind::Bitmap { png, .. } = &s.kind else {
                panic!("a bitmap");
            };
            (s.cmyk_bitmap, png.to_vec())
        };
        let (cmyk, before) = png_of(&app);
        assert_eq!(crate::bitmap_fx::mode_of(cmyk, &before), ColorMode::Rgb);
        app.black_and_white_bitmaps(&crate::bitmap_modes::BwSettings {
            lpi: 35.0,
            ..Default::default()
        });
        let (cmyk, after) = png_of(&app);
        assert_eq!(
            crate::bitmap_fx::mode_of(cmyk, &after),
            ColorMode::BlackWhite
        );
        assert!(crate::bitmap_fx::png_is_black_white(&after));
        let out = crate::bitmap_fx::decode(&after).expect("decodes");
        assert_eq!(out.dimensions(), (120, 40));
        assert!(out
            .pixels()
            .all(|p| p[0] == p[1] && p[1] == p[2] && (p[0] == 0 || p[0] == 255)));
        let info = crate::ui::status::object_info(&app);
        assert!(info.contains(&tr("dialog.convert_mode_bw")), "{info}");
        app.undo();
        assert_eq!(png_of(&app).1, before, "one undo step");
    }

    #[test]
    fn image_mode_lab_and_indexed_convert_the_bitmap() {
        // #2605: Image > Mode > Lab Color left the bitmap RGB; #2607:
        // Indexed (8-bit) gave back an RGB bitmap, not one with a palette.
        use crate::bitmap_fx::ColorMode;
        let mut app = App::headless();
        let img = image::RgbaImage::from_fn(16, 8, |x, y| {
            image::Rgba([
                (x * 15) as u8,
                (y * 30) as u8,
                90,
                if x == 0 { 0 } else { 255 },
            ])
        });
        let png = crate::bitmap_fx::encode(&img).expect("png");
        let id = app
            .new_shape(ShapeKind::Bitmap {
                rect: Rect::new(0.0, 0.0, 16.0, 8.0),
                width_px: 16,
                height_px: 8,
                png: png.into(),
                fx: None,
            })
            .expect("bitmap");
        app.select(vec![id]);
        let png_of = |app: &App| {
            let s = app.doc().find_shape(id).expect("bitmap");
            let ShapeKind::Bitmap { png, .. } = &s.kind else {
                panic!("a bitmap");
            };
            (s.cmyk_bitmap, png.to_vec())
        };
        let mode = |app: &App| {
            let (cmyk, png) = png_of(app);
            crate::bitmap_fx::mode_of(cmyk, &png)
        };
        app.set_bitmap_mode(ColorMode::Lab);
        assert_eq!(mode(&app), ColorMode::Lab);
        let info = crate::ui::status::object_info(&app);
        assert!(info.contains(&tr("convert_colors.lab")), "{info}");
        // The pixels survive the trip through Lab within rounding.
        let lab = crate::bitmap_fx::decode(&png_of(&app).1).expect("pixels");
        for (a, b) in lab.pixels().zip(img.pixels()) {
            assert_eq!(a[3], b[3]);
            for i in 0..3 {
                assert!(
                    (i32::from(a[i]) - i32::from(b[i])).abs() <= 1,
                    "{a:?} {b:?}"
                );
            }
        }
        app.undo();
        assert_eq!(mode(&app), ColorMode::Rgb);
        // A CMYK bitmap made Lab is no longer CMYK.
        app.set_bitmap_mode(ColorMode::Cmyk);
        app.set_bitmap_mode(ColorMode::Lab);
        assert_eq!(mode(&app), ColorMode::Lab, "no longer CMYK");
        app.undo();
        assert_eq!(mode(&app), ColorMode::Cmyk);
        app.undo();
        assert_eq!(mode(&app), ColorMode::Rgb);

        // Indexed: a PNG with a palette (colour type 3), see-through
        // pixels kept, every colour one of the palette's.
        let settings = crate::bitmap_modes::PalettedSettings::default();
        app.paletted_bitmaps(&settings);
        assert_eq!(mode(&app), ColorMode::Paletted);
        let (_, png) = png_of(&app);
        assert!(crate::bitmap_fx::png_is_paletted(&png));
        let info = crate::ui::status::object_info(&app);
        assert!(info.contains(&tr("dialog.convert_mode_paletted")), "{info}");
        let want = crate::bitmap_modes::paletted(&img, &settings);
        let got = crate::bitmap_fx::decode(&png).expect("pixels");
        for (g, w) in got.pixels().zip(want.pixels()) {
            if w[3] == 0 {
                assert_eq!(g[3], 0);
            } else {
                assert_eq!(g, w);
            }
        }
        // RGB again stores three channels and no palette.
        app.set_bitmap_mode(ColorMode::Rgb);
        assert_eq!(mode(&app), ColorMode::Rgb);
        assert!(!crate::bitmap_fx::png_is_paletted(&png_of(&app).1));
        app.set_bitmap_mode(ColorMode::Lab);
        app.set_bitmap_mode(ColorMode::Rgb);
        assert!(!crate::bitmap_fx::png_is_lab(&png_of(&app).1));
    }

    #[test]
    fn convert_to_bitmap_keeps_the_whole_gaussian_blur() {
        let mut app = App::headless();
        for id in app.selectable_ids() {
            app.select(vec![id]);
            app.delete_selection();
        }
        let circle = app
            .new_shape(ShapeKind::Ellipse {
                rect: Rect::new(0.0, 0.0, 40.0, 40.0),
                arc: None,
            })
            .expect("circle");
        app.run(Command::SetFill {
            shapes: vec![circle],
            fill: Fill::Solid(Color::rgb8(220, 0, 30)),
        });
        app.run(Command::SetStroke {
            shapes: vec![circle],
            stroke: None,
        });
        app.run(Command::SetEffects {
            shape: circle,
            effects: vec![tracedraw_core::live::Effect::GaussianBlur {
                radius: 2.0,
                pins: Vec::new(),
            }],
        });
        app.select(vec![circle]);
        let area = app.convert_to_bitmap_area().expect("area");
        assert!(
            area.x0 <= -6.0 && area.y0 <= -6.0 && area.x1 >= 46.0 && area.y1 >= 46.0,
            "the area {area:?} holds the blur, three radii past the circle"
        );
        app.convert_to_bitmap(150.0, true);
        let s = app.doc().find_shape(app.selection[0]).expect("picture");
        let ShapeKind::Bitmap {
            width_px,
            height_px,
            png,
            ..
        } = &s.kind
        else {
            panic!("a bitmap");
        };
        // The blur fades out inside the picture: no flat edge where the
        // picture ends (#4979).
        let img = crate::bitmap_fx::decode(png).expect("png");
        let (w, h) = (*width_px, *height_px);
        let edge = (0..w)
            .flat_map(|x| [(x, 0), (x, h - 1)])
            .chain((0..h).flat_map(|y| [(0, y), (w - 1, y)]))
            .map(|(x, y)| img.get_pixel(x, y)[3])
            .max()
            .unwrap_or(0);
        assert!(edge <= 2, "the picture's edge is clear, at most {edge}");
    }

    /// #6103: a rectangle given a Gaussian Blur from Bitmap Effects
    /// (drawn as a picture larger than the rectangle) keeps the whole of
    /// its blur when converted with a transparent background: the
    /// converted picture was the rectangle's box, the blur cut square.
    #[test]
    fn convert_to_bitmap_keeps_a_bitmap_effect_blur() {
        let mut app = App::headless();
        for id in app.selectable_ids() {
            app.select(vec![id]);
            app.delete_selection();
        }
        let r = app
            .new_shape(ShapeKind::Rect {
                rect: kurbo::Rect::new(0.0, 0.0, 40.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.run(Command::SetFill {
            shapes: vec![r],
            fill: Fill::Solid(Color::rgb8(220, 0, 30)),
        });
        app.run(Command::SetStroke {
            shapes: vec![r],
            stroke: None,
        });
        let mut blur = crate::fx::new_effect("gaussian_blur");
        blur.params.insert("radius".into(), 20.0);
        app.select(vec![r]);
        app.add_bitmap_effect(blur);
        let pic = app
            .doc()
            .find_shape(r)
            .and_then(|s| s.picture())
            .expect("the blur's picture")
            .bounds();
        assert!(pic.x0 < -0.5 && pic.x1 > 40.5, "the picture spreads: {pic:?}");
        let area = app.convert_to_bitmap_area().expect("area");
        assert!(
            area.x0 <= pic.x0 + 1e-6 && area.x1 >= pic.x1 - 1e-6
                && area.y0 <= pic.y0 + 1e-6 && area.y1 >= pic.y1 - 1e-6,
            "the area {area:?} holds the picture {pic:?}"
        );
        app.convert_to_bitmap(150.0, true);
        let s = app.doc().find_shape(app.selection[0]).expect("picture");
        let ShapeKind::Bitmap {
            width_px,
            height_px,
            png,
            ..
        } = &s.kind
        else {
            panic!("a bitmap");
        };
        let img = crate::bitmap_fx::decode(png).expect("png");
        let (w, h) = (*width_px, *height_px);
        let edge = (0..w)
            .flat_map(|x| [(x, 0), (x, h - 1)])
            .chain((0..h).flat_map(|y| [(0, y), (w - 1, y)]))
            .map(|(x, y)| img.get_pixel(x, y)[3])
            .max()
            .unwrap_or(0);
        assert!(edge <= 8, "the picture's edge is clear, at most {edge}");
    }

    #[test]
    fn convert_to_bitmap_to_indexed_keeps_the_gaussian_blur() {
        // #5036: converted to an Indexed bitmap with a see-through
        // background, a blurred rectangle came out with hard, straight
        // edges: its soft levels were cut at half.
        let mut app = App::headless();
        for id in app.selectable_ids() {
            app.select(vec![id]);
            app.delete_selection();
        }
        let r = app
            .new_shape(ShapeKind::Rect {
                rect: kurbo::Rect::new(0.0, 0.0, 40.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.run(Command::SetFill {
            shapes: vec![r],
            fill: Fill::Solid(Color::rgb8(220, 0, 30)),
        });
        app.run(Command::SetStroke {
            shapes: vec![r],
            stroke: None,
        });
        app.run(Command::SetEffects {
            shape: r,
            effects: vec![tracedraw_core::live::Effect::GaussianBlur {
                radius: 3.0,
                pins: Vec::new(),
            }],
        });
        app.select(vec![r]);
        app.convert_to_bitmap_with(&crate::bitmap_modes::ConvertOptions {
            dpi: 100.0,
            mode: crate::bitmap_modes::ConvertMode::Paletted,
            ..Default::default()
        });
        let s = app.doc().find_shape(app.selection[0]).expect("picture");
        let ShapeKind::Bitmap {
            width_px,
            height_px,
            png,
            ..
        } = &s.kind
        else {
            panic!("a bitmap");
        };
        assert!(crate::bitmap_fx::png_is_paletted(png), "indexed");
        let img = crate::bitmap_fx::decode(png).expect("png");
        let y = height_px / 2;
        let row: Vec<u8> = (0..*width_px).map(|x| img.get_pixel(x, y)[3]).collect();
        let levels: std::collections::BTreeSet<u8> = row.iter().copied().collect();
        assert!(levels.len() > 16, "the blur fades in many steps: {levels:?}");
        let step = row
            .windows(2)
            .map(|w| (i32::from(w[0]) - i32::from(w[1])).abs())
            .max()
            .unwrap_or(0);
        assert!(step <= 24, "no hard edge, the largest step {step}");
    }

    #[test]
    fn convert_to_bitmap_keeps_the_whole_thick_outline() {
        // #2369: a circle with a thick outline came out cut at the
        // circle's own box, the outer half of the outline gone.
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Ellipse {
                rect: Rect::new(10.0, 10.0, 30.0, 30.0),
                arc: None,
            })
            .expect("circle");
        let mut st = Stroke::new(Color::rgb8(0, 0, 0), 4.0);
        st.scale_with_object = false;
        app.run(Command::SetStroke {
            shapes: vec![id],
            stroke: Some(st.clone()),
        });
        app.select(vec![id]);
        app.convert_to_bitmap(72.0, true);
        let s = app.selected_shapes().into_iter().next().expect("bitmap");
        let ShapeKind::Bitmap { png, .. } = &s.kind else {
            panic!("not a bitmap");
        };
        let b = s.bounds();
        // 2 mm of outline each way past the 20 mm circle.
        assert!((b.width() - 24.0).abs() < 0.5, "{b:?}");
        assert!((b.height() - 24.0).abs() < 0.5, "{b:?}");
        assert!(
            (b.x0 - 8.0).abs() < 0.5 && (b.y0 - 8.0).abs() < 0.5,
            "{b:?}"
        );
        // The outline's outer edge is inside the picture: its edge pixels
        // in the middle of each side are ink, not cut.
        let img = crate::bitmap_fx::decode(png).expect("png");
        let (w, h) = (img.width(), img.height());
        for (x, y) in [(w / 2, 1), (w / 2, h - 2), (1, h / 2), (w - 2, h / 2)] {
            assert!(img.get_pixel(x, y)[3] > 0, "ink at ({x}, {y})");
        }
        // An outline outside the path reaches its whole width out.
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(0.0, 0.0, 20.0, 10.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rectangle");
        st.position = tracedraw_core::OutlinePosition::Outside;
        app.run(Command::SetStroke {
            shapes: vec![id],
            stroke: Some(st),
        });
        app.select(vec![id]);
        app.convert_to_bitmap(72.0, true);
        let b = app.selected_shapes()[0].bounds();
        assert!((b.width() - 28.0).abs() < 0.5, "{b:?}");
        assert!((b.height() - 18.0).abs() < 0.5, "{b:?}");
    }

    #[test]
    fn convert_to_cmyk_bitmap_keeps_the_cmyk_values() {
        // #2381: a red of C0 M100 Y100 K0 converted to a CMYK bitmap read
        // C2 M99 Y96, the inks taken back from the screen pixels.
        use crate::bitmap_modes::{ConvertMode, ConvertOptions};
        for (c, m, y, k) in [(0.0, 1.0, 1.0, 0.0), (0.2, 0.5, 0.0, 0.3)] {
            let mut app = App::headless();
            let id = app
                .new_shape(ShapeKind::Rect {
                    rect: Rect::new(0.0, 0.0, 20.0, 20.0),
                    radius: 0.0,
                    corners: None,
                })
                .expect("rectangle");
            app.run(Command::SetFill {
                shapes: vec![id],
                fill: Fill::Solid(Color::Cmyk { c, m, y, k }),
            });
            app.select(vec![id]);
            app.convert_to_bitmap_with(&ConvertOptions {
                dpi: 72.0,
                mode: ConvertMode::Cmyk,
                transparent: false,
                ..Default::default()
            });
            let s = app.selected_shapes().into_iter().next().expect("bitmap");
            assert!(s.cmyk_bitmap);
            let ShapeKind::Bitmap { png, .. } = &s.kind else {
                panic!("not a bitmap");
            };
            let inks = s.picture_inks.as_deref().expect("the inks kept");
            assert!(inks.fits(png.as_slice()));
            // It shows as the vector did: the pixels the colour of the
            // inks.
            let img = crate::bitmap_fx::decode(png).expect("pixels");
            let px = img.get_pixel(img.width() / 2, img.height() / 2);
            let want = Color::Cmyk { c, m, y, k }.to_rgb8();
            for i in 0..3 {
                assert!(
                    (i32::from(px[i]) - i32::from(want[i])).abs() <= 2,
                    "{px:?} {want:?}"
                );
            }
            let got = app.sample_color_at(Point::new(10.0, 10.0), false);
            let Some(Color::Cmyk {
                c: gc,
                m: gm,
                y: gy,
                k: gk,
            }) = got
            else {
                panic!("{got:?}");
            };
            for (a, b) in [(gc, c), (gm, m), (gy, y), (gk, k)] {
                assert!(
                    (a - b).abs() <= 1.0 / 255.0 + 1e-6,
                    "{got:?} for {c} {m} {y} {k}"
                );
            }
        }
    }

    #[test]
    fn manual_inflate_grows_by_percent_around_the_middle() {
        let mut app = App::headless();
        let img: image::RgbaImage =
            image::ImageBuffer::from_pixel(40, 20, image::Rgba([9, 9, 9, 255]));
        let png = crate::bitmap_fx::encode(&img).expect("png");
        let id = app
            .new_shape(ShapeKind::Bitmap {
                rect: Rect::new(0.0, 0.0, 40.0, 20.0),
                width_px: 40,
                height_px: 20,
                png: png.into(),
                fx: None,
            })
            .expect("bitmap");
        app.select(vec![id]);
        let mut st = crate::ui::dialogs::InflateState::for_app(&app);
        assert_eq!((st.base, st.pixels()), ((40, 20), (40, 20)));
        st.set_width(150.0);
        assert_eq!(st.pixels(), (60, 30));
        st.keep = false;
        st.set_height(200.0);
        assert_eq!(st.pixels(), (60, 40));
        st.set_width(50.0);
        assert_eq!(st.pw, 100.0);
        let depth = app.engine.history_labels().0.len();
        app.inflate_bitmaps_by(150.0, 200.0);
        assert_eq!(app.engine.history_labels().0.len(), depth + 1);
        let ShapeKind::Bitmap {
            rect,
            width_px,
            height_px,
            png,
            ..
        } = &app.doc().find_shape(id).expect("bitmap").kind
        else {
            panic!("not a bitmap");
        };
        assert_eq!((*width_px, *height_px), (60, 40));
        // The original stays in the middle, one millimetre per pixel.
        assert_eq!(
            (rect.x0, rect.y0, rect.x1, rect.y1),
            (-10.0, -10.0, 50.0, 30.0)
        );
        let out = crate::bitmap_fx::decode(png).expect("png");
        assert_eq!((out.get_pixel(0, 0)[3], out.get_pixel(30, 20)[3]), (0, 255));
        // Less than the original size does nothing.
        app.inflate_bitmaps_by(100.0, 100.0);
        assert_eq!(app.engine.history_labels().0.len(), depth + 1);
    }

    fn square_at(app: &mut App, x: f64, y: f64) -> ShapeId {
        app.new_shape(ShapeKind::Rect {
            rect: Rect::new(x, y, x + 4.0, y + 2.0),
            radius: 0.0,
            corners: None,
        })
        .expect("square")
    }

    fn line_path(app: &mut App, pts: &[(f64, f64)], closed: bool) -> ShapeId {
        let mut path = BezPath::new();
        path.move_to(pts[0]);
        for p in &pts[1..] {
            path.line_to(*p);
        }
        if closed {
            path.close_path();
        }
        app.new_shape(ShapeKind::Path { path, closed })
            .expect("path")
    }

    fn centre(app: &App, id: ShapeId) -> Point {
        app.doc().find_shape(id).expect("shape").bounds().center()
    }

    /// Object > Fit Objects to Path opens its panel instead of moving the
    /// objects at once, and the panel's settings decide the placing (#1027).
    #[test]
    fn fit_objects_to_path_opens_its_panel_and_uses_its_settings() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        let a = square_at(&mut app, 50.0, 50.0);
        let b = square_at(&mut app, 60.0, 60.0);
        let c = square_at(&mut app, 70.0, 70.0);
        let line = line_path(&mut app, &[(0.0, 0.0), (100.0, 0.0)], false);
        app.select(vec![a, b, c, line]);
        app.open_docker(crate::app::DockerTab::FitToPath);
        assert!(app.open_dockers.contains(&crate::app::DockerTab::FitToPath));
        assert_eq!(app.docker_tab, crate::app::DockerTab::FitToPath);
        // The panel draws; it previews the three outlines once a value is
        // entered for these objects (#1136).
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            crate::ui::dockers2::show(&mut app, ui, crate::app::DockerTab::FitToPath);
        });
        out.textures_delta.clear();
        assert!(app.docker_preview.is_empty());
        app.fit_path_edited = true;
        assert_eq!(app.fit_objects_to_path_preview().len(), 3);
        assert!(
            (centre(&app, a) - Point::new(52.0, 51.0)).hypot() < 1e-9,
            "nothing moved yet"
        );

        // Evenly: both ends and the middle.
        app.fit_objects_to_path();
        for (id, x) in [(a, 0.0), (b, 50.0), (c, 100.0)] {
            assert!(
                (centre(&app, id) - Point::new(x, 0.0)).hypot() < 1e-6,
                "{x}"
            );
        }
        // A fixed distance after an offset, from the other end.
        app.fit_path = FitPathSettings {
            spacing: FitSpacing::Distance,
            distance: 20.0,
            offset: 10.0,
            reverse: true,
            ..FitPathSettings::default()
        };
        app.fit_objects_to_path();
        for (id, x) in [(a, 90.0), (b, 70.0), (c, 50.0)] {
            assert!(
                (centre(&app, id) - Point::new(x, 0.0)).hypot() < 1e-6,
                "{x}"
            );
        }
        assert_eq!(app.engine.undo_label(), Some("Fit Objects to Path"));
    }

    /// The panel starts from the defaults, with no preview, for objects it
    /// was not used on: values entered for other objects or in another
    /// drawing are not carried over; for the same objects they stay, and
    /// the preview shows once a value is entered (#1136).
    #[test]
    fn fit_objects_to_path_starts_from_the_defaults_for_other_objects() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        let show = |app: &mut App| {
            app.docker_preview.clear();
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                crate::ui::dockers2::show(app, ui, crate::app::DockerTab::FitToPath);
            });
            out.textures_delta.clear();
        };
        let a = square_at(&mut app, 50.0, 50.0);
        let line = line_path(&mut app, &[(0.0, 0.0), (100.0, 0.0)], false);
        app.select(vec![a, line]);
        app.open_docker(crate::app::DockerTab::FitToPath);
        show(&mut app);
        assert!(app.docker_preview.is_empty(), "no preview before a value");
        // Values entered for these objects (as the panel's fields do).
        let entered = FitPathSettings {
            spacing: FitSpacing::Distance,
            distance: 20.0,
            offset: 30.0,
            rotation: FitRotation::Follow,
            reverse: true,
            ..FitPathSettings::default()
        };
        app.fit_path = entered;
        app.fit_path_edited = true;
        show(&mut app);
        assert_eq!(app.fit_path, entered);
        assert_eq!(app.docker_preview.len(), 1);
        app.fit_objects_to_path();
        // Another object on the path: the defaults, no preview.
        let b = square_at(&mut app, 80.0, 80.0);
        app.select(vec![b, line]);
        show(&mut app);
        assert_eq!(app.fit_path, FitPathSettings::default());
        assert!(app.docker_preview.is_empty());
        // Back to the first objects: the defaults too (the panel follows
        // the objects selected, it does not remember every selection).
        app.select(vec![a, line]);
        show(&mut app);
        assert_eq!(app.fit_path, FitPathSettings::default());
        // Another drawing with objects of the same ids.
        app.fit_path = entered;
        app.fit_path_edited = true;
        show(&mut app);
        assert_eq!(app.fit_path, entered);
        app.new_document();
        let a2 = square_at(&mut app, 50.0, 50.0);
        let line2 = line_path(&mut app, &[(0.0, 0.0), (100.0, 0.0)], false);
        app.select(vec![a2, line2]);
        show(&mut app);
        assert_eq!(app.fit_path, FitPathSettings::default());
        assert!(app.docker_preview.is_empty());
    }

    /// With Rotate the objects turn with the path; on a closed path they go
    /// all the way round, the closing side included, without the first and
    /// last meeting (#1027).
    #[test]
    fn fit_objects_to_path_turns_and_goes_round_closed_paths() {
        let mut app = App::headless();
        let ids: Vec<ShapeId> = (0..4)
            .map(|i| square_at(&mut app, 200.0 + i as f64, 0.0))
            .collect();
        // A 40 x 40 square, so the objects land on its four corners.
        let sq = line_path(
            &mut app,
            &[(0.0, 0.0), (40.0, 0.0), (40.0, 40.0), (0.0, 40.0)],
            true,
        );
        let mut sel = ids.clone();
        sel.push(sq);
        app.select(sel);
        app.fit_objects_to_path();
        for (id, p) in ids
            .iter()
            .zip([(0.0, 0.0), (40.0, 0.0), (40.0, 40.0), (0.0, 40.0)])
        {
            assert!((centre(&app, *id) - Point::from(p)).hypot() < 1e-6, "{p:?}");
        }
        // Turned: on the right side (going down) the 4 x 2 object stands up.
        app.fit_path.rotation = FitRotation::Follow;
        app.fit_path.offset = 50.0;
        app.fit_objects_to_path();
        let s = app.doc().find_shape(ids[0]).expect("shape").clone();
        let r = s.bounds();
        assert!(
            (r.center() - Point::new(40.0, 10.0)).hypot() < 1e-6,
            "{r:?}"
        );
        assert!(
            (r.width() - 2.0).abs() < 1e-6 && (r.height() - 4.0).abs() < 1e-6,
            "{r:?}"
        );
    }

    /// Keep originals leaves the objects where they were and places
    /// copies; Group all objects puts what was placed in one group, which
    /// is selected; one undo takes it all back (#1091).
    #[test]
    fn fit_objects_to_path_keeps_originals_and_groups() {
        let mut app = App::headless();
        let a = square_at(&mut app, 200.0, 0.0);
        let b = square_at(&mut app, 210.0, 0.0);
        let line = line_path(&mut app, &[(0.0, 0.0), (100.0, 0.0)], false);
        let count = |app: &App| {
            app.doc()
                .all_layers()
                .map(|l| l.shapes.len())
                .sum::<usize>()
        };
        let before = count(&app);
        app.select(vec![a, b, line]);
        app.fit_path_follow_selection();
        app.fit_path = FitPathSettings {
            keep_originals: true,
            group: true,
            copies: FitCopies::Count,
            count: 4,
            ..FitPathSettings::default()
        };
        app.fit_objects_to_path();
        // The originals stay; four copies in one group.
        assert!((centre(&app, a) - Point::new(202.0, 1.0)).hypot() < 1e-9);
        assert!((centre(&app, b) - Point::new(212.0, 1.0)).hypot() < 1e-9);
        assert_eq!(count(&app), before + 1);
        assert_eq!(app.selection.len(), 1);
        let g = app
            .doc()
            .find_shape(app.selection[0])
            .expect("group")
            .clone();
        match &g.kind {
            ShapeKind::Group { children } => {
                assert_eq!(children.len(), 4);
                let xs: Vec<f64> = children.iter().map(|c| c.bounds().center().x).collect();
                for (x, w) in xs.iter().zip([0.0, 100.0 / 3.0, 200.0 / 3.0, 100.0]) {
                    assert!((x - w).abs() < 1e-6, "{xs:?}");
                }
            }
            k => panic!("{k:?}"),
        }
        assert_eq!(app.engine.undo_label(), Some("Fit Objects to Path"));
        app.undo();
        assert_eq!(count(&app), before);
        // Grouping the objects themselves.
        app.select(vec![a, b, line]);
        app.fit_path = FitPathSettings {
            group: true,
            ..FitPathSettings::default()
        };
        app.fit_objects_to_path();
        assert_eq!(count(&app), before - 1);
        let g = app.selection[0];
        assert!(app.doc().ancestors(a).contains(&g));
    }

    /// Copies along the path: a count makes the missing objects as
    /// copies in the original's layer, below the path's selection; the
    /// objects placed become the selection and one undo takes it all
    /// back. The preview is worked out once while nothing changes, and
    /// a long run previews as boxes (#1091, #1196).
    #[test]
    fn fit_objects_to_path_makes_copies_in_one_step() {
        let mut app = App::headless();
        let a = square_at(&mut app, 200.0, 0.0);
        let line = line_path(&mut app, &[(0.0, 0.0), (100.0, 0.0)], false);
        let before = app
            .doc()
            .all_layers()
            .map(|l| l.shapes.len())
            .sum::<usize>();
        app.select(vec![a, line]);
        app.fit_path_follow_selection();
        app.fit_path = FitPathSettings {
            copies: FitCopies::Count,
            count: 5,
            place: FitPlace::Above,
            side: 1.0,
            ..FitPathSettings::default()
        };
        app.fit_path_edited = true;
        assert_eq!(app.fit_objects_to_path_preview().len(), 5);
        let first = app.fit_objects_to_path_preview().as_ptr();
        assert_eq!(app.fit_objects_to_path_preview().as_ptr(), first, "kept");
        app.fit_objects_to_path();
        let after = app
            .doc()
            .all_layers()
            .map(|l| l.shapes.len())
            .sum::<usize>();
        assert_eq!(after, before + 4);
        assert_eq!(app.selection.len(), 5);
        assert_eq!(app.selection[0], a);
        for (id, x) in app
            .selection
            .clone()
            .iter()
            .zip([0.0, 25.0, 50.0, 75.0, 100.0])
        {
            // 2 mm high, 1 mm above the line.
            assert!(
                (centre(&app, *id) - Point::new(x, 2.0)).hypot() < 1e-6,
                "{x}"
            );
        }
        assert_eq!(app.engine.undo_label(), Some("Fit Objects to Path"));
        app.undo();
        let undone = app
            .doc()
            .all_layers()
            .map(|l| l.shapes.len())
            .sum::<usize>();
        assert_eq!(undone, before);
        assert!((centre(&app, a) - Point::new(202.0, 1.0)).hypot() < 1e-6);
        // Filling a long path: boxes instead of outlines in the preview.
        app.select(vec![a, line]);
        app.fit_path_follow_selection();
        app.fit_path = FitPathSettings {
            spacing: FitSpacing::Distance,
            distance: 0.25,
            copies: FitCopies::Fill,
            ..FitPathSettings::default()
        };
        app.fit_path_edited = true;
        let n = app.fit_objects_to_path_preview().len();
        assert_eq!(n, 401);
        assert!(app
            .fit_objects_to_path_preview()
            .iter()
            .all(|p| p.elements().len() <= 6));
    }
}

/// The page transform that takes `contents` (its box) to `frame` as the
/// Fit Contents `mode` says: centred without scaling, scaled alike to fit
/// inside or to cover, or stretched to the box. The identity for an
/// empty box.
pub fn fit_contents_transform(
    contents: Rect,
    frame: Rect,
    mode: crate::ui::clip_bar::FitContents,
) -> Affine {
    use crate::ui::clip_bar::FitContents;
    if contents.width() < 1e-9 || contents.height() < 1e-9 {
        return Affine::IDENTITY;
    }
    let (sx, sy) = match mode {
        FitContents::Center => (1.0, 1.0),
        FitContents::FitProportionally => {
            let s = (frame.width() / contents.width()).min(frame.height() / contents.height());
            (s, s)
        }
        FitContents::FillProportionally => {
            let s = (frame.width() / contents.width()).max(frame.height() / contents.height());
            (s, s)
        }
        FitContents::Stretch => (
            frame.width() / contents.width(),
            frame.height() / contents.height(),
        ),
    };
    let c = contents.center();
    let f = frame.center();
    Affine::translate(f.to_vec2())
        * Affine::scale_non_uniform(sx, sy)
        * Affine::translate(-c.to_vec2())
}

#[cfg(test)]
mod clip_frame_tests {
    use super::fit_contents_transform;
    use crate::app::App;
    use crate::ui::clip_bar::FitContents;
    use tracedraw_core::geometry::{Rect, Shape as _};
    use tracedraw_core::{ShapeId, ShapeKind};

    fn rect(app: &mut App, r: Rect) -> ShapeId {
        app.new_shape(ShapeKind::Rect {
            rect: r,
            radius: 0.0,
            corners: None,
        })
        .expect("a layer")
    }

    /// #4792: a clip frame inside a group (a template) is edited like
    /// one on the layer: its contents come out where they show, free to
    /// move, and Finish puts them back into it, the group whole.
    #[test]
    fn a_clip_frame_inside_a_group_is_edited_in_place() {
        use tracedraw_core::geometry::{Affine, Vec2};
        let mut app = App::headless();
        let frame = rect(&mut app, Rect::new(0.0, 0.0, 50.0, 50.0));
        let art = rect(&mut app, Rect::new(10.0, 10.0, 80.0, 30.0));
        let other = rect(&mut app, Rect::new(100.0, 0.0, 120.0, 20.0));
        app.place_inside(vec![art], frame);
        let clip = app.doc().top_level_of(art).expect("clip frame");
        app.select(vec![clip, other]);
        app.group_selection();
        let group = app.selection[0];
        // The group moved and scaled: its members carry that.
        app.engine
            .run(&tracedraw_core::Command::TransformShapes {
                shapes: vec![group],
                transform: Affine::translate(Vec2::new(5.0, 7.0)) * Affine::scale(2.0),
            })
            .expect("transform");
        let on_page = |app: &App, id| app.doc().shape_on_page(id).map(|s| s.bounds());
        let before = on_page(&app, art).expect("art");
        app.select(vec![clip]);
        app.edit_clip_frame();
        assert_eq!(app.clip_frame_edit.as_ref().map(|e| e.0), Some(clip));
        assert_eq!(app.doc().top_level_of(art), Some(art), "out, on the layer");
        assert_eq!(app.selection, vec![art]);
        let out = on_page(&app, art).expect("art");
        assert!((out.x0 - before.x0).abs() < 1e-9 && (out.y1 - before.y1).abs() < 1e-9);
        assert_eq!(app.doc().top_level_of(clip), Some(group), "the frame stays");
        app.nudge(Vec2::new(4.0, 0.0));
        app.finish_clip_frame_edit();
        assert!(app.clip_frame_edit.is_none());
        assert_eq!(app.doc().top_level_of(art), Some(group), "back in the frame");
        let back = on_page(&app, art).expect("art");
        assert!((back.x0 - (before.x0 + 4.0)).abs() < 1e-9, "{back:?} {before:?}");
        assert!((back.y0 - before.y0).abs() < 1e-9);
        assert_eq!(app.doc().pages[0].layers[0].shapes.len(), 1, "only the group");
        // Undo goes back into the edit, then takes the move back, then
        // leaves the edit.
        app.undo();
        assert_eq!(app.clip_frame_edit.as_ref().map(|e| e.0), Some(clip));
        app.undo();
        app.undo();
        assert!(app.clip_frame_edit.is_none());
        assert_eq!(app.doc().top_level_of(art), Some(group));
    }

    /// Ungroup takes a clip frame whose frame is a group apart into clip
    /// frames of the group's objects, Break Apart one whose frame is a
    /// combined curve into clip frames of its parts; the pieces come out
    /// selected, one undo step each (#1605, #1607).
    #[test]
    fn clip_frames_ungroup_and_break_apart_through_their_frame() {
        let mut app = App::headless();
        let a = rect(&mut app, Rect::new(0.0, 0.0, 10.0, 10.0));
        let b = rect(&mut app, Rect::new(20.0, 0.0, 30.0, 10.0));
        let inner = rect(&mut app, Rect::new(2.0, 2.0, 28.0, 8.0));
        app.select(vec![a, b]);
        app.group_selection();
        let group = app.selection[0];
        app.engine
            .run(&tracedraw_core::Command::PlaceInside {
                contents: vec![inner],
                frame: group,
            })
            .expect("place inside");
        app.select(vec![group]);
        let count = |app: &App| app.doc().pages[0].layers[0].shapes.len();
        assert_eq!(count(&app), 1);
        app.ungroup_selection();
        assert_eq!(count(&app), 2);
        assert_eq!(app.selection.len(), 2, "the pieces are selected");
        for id in app.selection.clone() {
            let s = app.doc().find_shape(id).expect("piece");
            assert!(
                matches!(s.kind, ShapeKind::ClipFrame { .. }),
                "{:?}",
                s.kind
            );
            assert!(!s.is_clip_frame_of_group());
        }
        app.undo();
        assert_eq!(count(&app), 1);
        assert!(app
            .doc()
            .find_shape(group)
            .is_some_and(|s| s.is_clip_frame_of_group()));
        // Combined: the frame is one curve of two parts.
        let mut app = App::headless();
        let a = rect(&mut app, Rect::new(0.0, 0.0, 10.0, 10.0));
        let b = rect(&mut app, Rect::new(20.0, 0.0, 30.0, 10.0));
        let inner = rect(&mut app, Rect::new(2.0, 2.0, 28.0, 8.0));
        app.select(vec![a, b]);
        app.combine();
        let combined = app.selection[0];
        app.engine
            .run(&tracedraw_core::Command::PlaceInside {
                contents: vec![inner],
                frame: combined,
            })
            .expect("place inside");
        app.select(vec![combined]);
        assert!(app.selected_shapes().iter().any(App::breaks_apart));
        app.break_apart();
        assert_eq!(count(&app), 2);
        assert_eq!(app.selection.len(), 2);
        for id in app.selection.clone() {
            let s = app.doc().find_shape(id).expect("piece");
            assert!(
                matches!(s.kind, ShapeKind::ClipFrame { .. }),
                "{:?}",
                s.kind
            );
            assert!(!s.breaks_into_parts());
        }
        app.undo();
        assert_eq!(count(&app), 1);
    }

    /// None of the commands that take a clip frame apart (Ungroup,
    /// Ungroup All, Break Apart, the Knife) leaves two objects of one id
    /// in the drawing or an id twice in the selection, with contents that
    /// hold a group (each copy's objects get ids of their own); Ungroup on
    /// a plain group selects each object once (#1605, #1606, #1607).
    #[test]
    fn taking_a_clip_frame_apart_repeats_no_id() {
        use std::collections::HashSet;
        use tracedraw_core::geometry::Point;
        use tracedraw_core::{Command, Shape};

        fn ids_in(shapes: &[Shape], out: &mut Vec<ShapeId>) {
            for s in shapes {
                out.push(s.id);
                match &s.kind {
                    ShapeKind::Group { children } => ids_in(children, out),
                    ShapeKind::ClipFrame { frame, contents } => {
                        ids_in(std::slice::from_ref(frame), out);
                        ids_in(contents, out);
                    }
                    _ => {}
                }
            }
        }
        fn twice(ids: &[ShapeId]) -> Vec<ShapeId> {
            let mut seen = HashSet::new();
            ids.iter().copied().filter(|id| !seen.insert(*id)).collect()
        }
        fn check(app: &App, step: &str) {
            let mut ids = Vec::new();
            for layer in &app.doc().pages[0].layers {
                ids_in(&layer.shapes, &mut ids);
            }
            let doubled = twice(&ids);
            assert!(
                doubled.is_empty(),
                "{step}: ids twice in the drawing: {doubled:?}"
            );
            let doubled = twice(&app.selection);
            assert!(
                doubled.is_empty(),
                "{step}: ids twice in the selection: {doubled:?}"
            );
            for id in &app.selection {
                assert!(
                    app.doc().find_shape(*id).is_some(),
                    "{step}: {id:?} is selected but not in the drawing"
                );
            }
        }
        // The contents: a group of two objects and an object beside it.
        fn contents(app: &mut App) -> Vec<ShapeId> {
            let c1 = rect(app, Rect::new(2.0, 2.0, 6.0, 8.0));
            let c2 = rect(app, Rect::new(22.0, 2.0, 28.0, 8.0));
            app.select(vec![c1, c2]);
            app.group_selection();
            let group = app.selection[0];
            let c3 = rect(app, Rect::new(10.0, 3.0, 20.0, 7.0));
            vec![group, c3]
        }
        fn place(app: &mut App, frame: ShapeId) {
            let contents = contents(app);
            app.engine
                .run(&Command::PlaceInside { contents, frame })
                .expect("place inside");
            app.select(vec![frame]);
        }
        let count = |app: &App| app.doc().pages[0].layers[0].shapes.len();

        // Ungroup and Ungroup All: the frame a group.
        let mut app = App::headless();
        let a = rect(&mut app, Rect::new(0.0, 0.0, 10.0, 10.0));
        let b = rect(&mut app, Rect::new(20.0, 0.0, 30.0, 10.0));
        app.select(vec![a, b]);
        app.group_selection();
        let frame = app.selection[0];
        place(&mut app, frame);
        check(&app, "placed");
        app.ungroup_selection();
        assert_eq!(count(&app), 2);
        assert_eq!(app.selection.len(), 2, "{:?}", app.selection);
        check(&app, "ungroup");
        app.undo();
        app.select(vec![frame]);
        app.ungroup_all();
        assert_eq!(count(&app), 2);
        assert_eq!(app.selection.len(), 2, "{:?}", app.selection);
        check(&app, "ungroup all");

        // Break Apart: the frame a curve of two parts.
        let mut app = App::headless();
        let a = rect(&mut app, Rect::new(0.0, 0.0, 10.0, 10.0));
        let b = rect(&mut app, Rect::new(20.0, 0.0, 30.0, 10.0));
        app.select(vec![a, b]);
        app.combine();
        let frame = app.selection[0];
        place(&mut app, frame);
        app.break_apart();
        assert_eq!(count(&app), 2);
        assert_eq!(app.selection.len(), 2, "{:?}", app.selection);
        check(&app, "break apart");

        // The Knife: a cut through the frame.
        let mut app = App::headless();
        let frame = rect(&mut app, Rect::new(0.0, 0.0, 40.0, 40.0));
        place(&mut app, frame);
        app.select(Vec::new());
        app.knife(Point::new(15.0, -5.0), Point::new(15.0, 45.0));
        assert_eq!(count(&app), 2);
        assert_eq!(app.selection.len(), 2, "{:?}", app.selection);
        check(&app, "knife");

        // A plain group: each object selected once, in the drawing's order.
        let mut app = App::headless();
        let a = rect(&mut app, Rect::new(0.0, 0.0, 10.0, 10.0));
        let b = rect(&mut app, Rect::new(20.0, 0.0, 30.0, 10.0));
        app.select(vec![a, b]);
        app.group_selection();
        app.ungroup_selection();
        assert_eq!(app.selection, vec![a, b]);
        check(&app, "ungroup a group");
        app.undo();
        app.ungroup_all();
        assert_eq!(app.selection, vec![a, b]);
        check(&app, "ungroup all on a group");
    }

    /// The four ways of fitting contents to a frame, and the bar's
    /// commands on a clip frame: the contents picked, fitted as one undo
    /// step.
    #[test]
    fn contents_fit_the_frame_four_ways() {
        let frame = Rect::new(0.0, 0.0, 100.0, 50.0);
        let contents = Rect::new(200.0, 200.0, 240.0, 220.0);
        let moved = |m: FitContents| -> Rect {
            (fit_contents_transform(contents, frame, m) * contents.to_path(0.01)).bounding_box()
        };
        let near = |a: Rect, b: Rect| {
            (a.x0 - b.x0).abs() < 1e-9
                && (a.y0 - b.y0).abs() < 1e-9
                && (a.x1 - b.x1).abs() < 1e-9
                && (a.y1 - b.y1).abs() < 1e-9
        };
        assert!(near(
            moved(FitContents::Center),
            Rect::new(30.0, 15.0, 70.0, 35.0)
        ));
        // Fit: 40 x 20 scaled by 2.5 (the height's limit) to 100 x 50.
        assert!(near(moved(FitContents::FitProportionally), frame));
        // A taller box: fit by the height, fill by the width.
        let tall = Rect::new(0.0, 0.0, 10.0, 20.0);
        let fit = (fit_contents_transform(tall, frame, FitContents::FitProportionally)
            * tall.to_path(0.01))
        .bounding_box();
        assert!(near(fit, Rect::new(37.5, 0.0, 62.5, 50.0)), "{fit:?}");
        let fill = (fit_contents_transform(tall, frame, FitContents::FillProportionally)
            * tall.to_path(0.01))
        .bounding_box();
        assert!(near(fill, Rect::new(0.0, -75.0, 100.0, 125.0)), "{fill:?}");
        assert!(near(moved(FitContents::Stretch), frame));
        assert_eq!(
            fit_contents_transform(Rect::ZERO, frame, FitContents::Stretch),
            tracedraw_core::geometry::Affine::IDENTITY
        );

        let mut app = App::headless();
        let f = rect(&mut app, Rect::new(10.0, 10.0, 110.0, 60.0));
        let a = rect(&mut app, Rect::new(200.0, 200.0, 220.0, 210.0));
        let b = rect(&mut app, Rect::new(220.0, 200.0, 240.0, 220.0));
        app.settings.clip_frame.auto_center = crate::settings::AutoCenter::Never;
        app.place_inside(vec![a, b], f);
        let clip = app.doc().top_level_of(a).expect("clip");
        app.select_clip_contents(clip);
        assert_eq!(app.selection, vec![a, b]);
        assert!(app.selection_nested());
        let depth = app.engine.history_labels().0.len();
        app.fit_clip_contents(clip, FitContents::Stretch);
        assert_eq!(app.engine.history_labels().0.len(), depth + 1);
        let bounds = [a, b]
            .iter()
            .map(|id| app.doc().shape_on_page(*id).expect("inside").bounds())
            .reduce(|x, y| x.union(y))
            .expect("bounds");
        assert!(
            near(bounds, Rect::new(10.0, 10.0, 110.0, 60.0)),
            "{bounds:?}"
        );
        // Object > Clip to Frame fits every selected frame in one undo
        // step; an object that is no frame is left alone (#1299).
        let g = rect(&mut app, Rect::new(200.0, 10.0, 220.0, 30.0));
        let c = rect(&mut app, Rect::new(300.0, 300.0, 310.0, 305.0));
        app.place_inside(vec![c], g);
        let clip2 = app.doc().top_level_of(c).expect("clip");
        let plain = rect(&mut app, Rect::new(400.0, 400.0, 410.0, 410.0));
        let depth = app.engine.history_labels().0.len();
        app.fit_clips_contents(&[clip, clip2, plain], FitContents::Center);
        assert_eq!(app.engine.history_labels().0.len(), depth + 1);
        let centre = |id| {
            app.doc()
                .shape_on_page(id)
                .expect("on page")
                .bounds()
                .center()
        };
        assert!((centre(c) - centre(clip2)).hypot() < 1e-6);
        assert_eq!(
            app.doc().shape_on_page(plain).expect("plain").bounds(),
            Rect::new(400.0, 400.0, 410.0, 410.0)
        );
    }
}

#[cfg(test)]
mod symmetry_tests {
    use crate::app::App;
    use tracedraw_core::geometry::{Rect, Shape as _};
    use tracedraw_core::live::Effect;
    use tracedraw_core::{ShapeId, ShapeKind};

    fn rect(app: &mut App, r: Rect) -> ShapeId {
        app.new_shape(ShapeKind::Rect {
            rect: r,
            radius: 0.0,
            corners: None,
        })
        .expect("a layer")
    }

    fn has_symmetry(app: &App, id: ShapeId) -> bool {
        app.doc().find_shape(id).is_some_and(|s| {
            s.effects
                .iter()
                .any(|e| matches!(e, Effect::Symmetry { .. }))
        })
    }

    fn members(app: &App, g: ShapeId) -> Vec<ShapeId> {
        match app.doc().find_shape(g).map(|s| &s.kind) {
            Some(ShapeKind::Group { children }) => children.iter().map(|c| c.id).collect(),
            _ => Vec::new(),
        }
    }

    /// Area Fill in a copy of a symmetry fills the same area on the
    /// original, inside the symmetry, so every copy shows it filled, in
    /// one undo step; in editing or not (#2998: only the area clicked was
    /// filled).
    #[test]
    fn area_fill_in_a_symmetry_fills_every_copy() {
        for editing in [true, false] {
            let mut app = App::headless();
            let a = rect(&mut app, Rect::new(10.0, 10.0, 30.0, 30.0));
            app.run(tracedraw_core::Command::SetFill {
                shapes: vec![a],
                fill: tracedraw_core::Fill::None,
            });
            app.run(tracedraw_core::Command::SetStroke {
                shapes: vec![a],
                stroke: Some(tracedraw_core::Stroke::new(tracedraw_core::Color::BLACK, 0.2)),
            });
            app.select(vec![a]);
            // The line at x = 30: the copy spans 30..50.
            app.create_symmetry();
            if !editing {
                app.finish_symmetry_edit();
            }
            app.area_fill_mode = 1;
            let depth = app.engine.history_labels().0.len();
            app.area_fill_at(tracedraw_core::geometry::Point::new(40.0, 20.0));
            assert_eq!(app.engine.history_labels().0.len(), depth + 1, "one step");
            let sym = app
                .doc()
                .all_layers()
                .flat_map(|l| &l.shapes)
                .find(|s| s.effects.iter().any(|e| matches!(e, Effect::Symmetry { .. })))
                .cloned()
                .expect("the symmetry");
            let ShapeKind::Group { children } = &sym.kind else {
                panic!("a group: {:?}", sym.kind);
            };
            assert_eq!(children.len(), 2, "editing {editing}");
            let filled = &children[1];
            let b = filled.bounds();
            assert!(
                (b.x0 - 10.0).abs() < 0.5 && (b.x1 - 30.0).abs() < 0.5,
                "on the original: {b:?}"
            );
            assert!(matches!(filled.fill, tracedraw_core::Fill::Solid(_)));
            // Its mirror fills the copy clicked.
            let ev = tracedraw_core::live::evaluate(&sym);
            let copy = ev.above.iter().any(|m| {
                let ShapeKind::Group { children } = &m.kind else {
                    return false;
                };
                children.iter().any(|c| {
                    let mb = (m.transform * c.transform * c.local_path()).bounding_box();
                    matches!(c.fill, tracedraw_core::Fill::Solid(_))
                        && (mb.x0 - 30.0).abs() < 0.5
                        && (mb.x1 - 50.0).abs() < 0.5
                })
            });
            assert!(copy, "editing {editing}");
            let none_there = app
                .doc()
                .all_layers()
                .flat_map(|l| &l.shapes)
                .all(|s| s.bounds().x0 < 29.0);
            assert!(none_there, "no area left on the copy");
        }
    }

    /// Create New Symmetry with nothing selected: an empty symmetry about
    /// the page's middle, in editing; what is drawn joins it and is
    /// mirrored; finished empty it goes (#2995: an object had to be
    /// selected first).
    #[test]
    fn a_new_symmetry_starts_empty_with_nothing_selected() {
        let mut app = App::headless();
        app.select(Vec::new());
        let depth = app.engine.history_labels().0.len();
        app.create_symmetry();
        assert_eq!(app.engine.history_labels().0.len(), depth + 1, "one step");
        let g = app.symmetry_edit.expect("editing the new symmetry");
        assert!(has_symmetry(&app, g));
        assert!(members(&app, g).is_empty());
        let page = app.page_rect();
        let (_, centre, angle, _) = app.edited_symmetry().expect("symmetry");
        assert!((centre - page.center()).hypot() < 1e-9, "{centre:?}");
        assert!((angle - 90.0).abs() < 1e-9);
        // Drawn now: it joins the symmetry and its mirror is drawn.
        let a = rect(&mut app, Rect::new(10.0, 10.0, 30.0, 30.0));
        let g = app.symmetry_edit.expect("still editing");
        assert_eq!(members(&app, g), vec![a]);
        let sym = app.doc().find_shape(g).cloned().expect("group");
        let ev = tracedraw_core::live::evaluate(&sym);
        let mirrored = ev.above.iter().chain(ev.below.iter()).any(|m| {
            let b = m.bounds();
            (b.x1 - (2.0 * page.center().x - 10.0)).abs() < 0.01
        });
        assert!(mirrored, "{:?}", ev.above);
        app.finish_symmetry_edit();
        assert!(app.doc().find_shape(g).is_some());
        // Started and finished with nothing drawn: nothing stays.
        let groups = |app: &App| {
            app.doc()
                .all_layers()
                .flat_map(|l| &l.shapes)
                .filter(|s| matches!(s.kind, ShapeKind::Group { .. }))
                .count()
        };
        let before = groups(&app);
        app.select(Vec::new());
        app.create_symmetry();
        assert_eq!(groups(&app), before + 1);
        app.finish_symmetry_edit();
        assert_eq!(groups(&app), before);
        assert!(app.selection.is_empty());
    }

    /// Several objects become one symmetry group in one step, each still
    /// to be picked inside it; an object drawn, pasted or duplicated
    /// while the symmetry is edited joins the group, folded into the step
    /// that made it; a lone object with a symmetry becomes a group when
    /// another joins it.
    #[test]
    fn a_symmetry_takes_several_objects_and_those_made_while_editing() {
        let mut app = App::headless();
        let a = rect(&mut app, Rect::new(10.0, 10.0, 30.0, 30.0));
        let b = rect(&mut app, Rect::new(40.0, 10.0, 60.0, 30.0));
        app.select(vec![a, b]);
        let depth = app.engine.history_labels().0.len();
        app.create_symmetry();
        assert_eq!(app.engine.history_labels().0.len(), depth + 1, "one step");
        let g = app.symmetry_edit.expect("editing the symmetry");
        assert!(has_symmetry(&app, g));
        assert_eq!(members(&app, g), vec![a, b]);
        assert!(!has_symmetry(&app, a) && !has_symmetry(&app, b));
        // Picked inside: nested, so the handles are round.
        app.select(vec![a]);
        assert!(app.selection_nested());
        // Drawn while editing: in the group, one step with the drawing.
        let depth = app.engine.history_labels().0.len();
        let c = rect(&mut app, Rect::new(10.0, 40.0, 30.0, 60.0));
        assert_eq!(app.engine.history_labels().0.len(), depth + 1);
        let g2 = app.symmetry_edit.expect("still editing");
        assert_eq!(members(&app, g2), vec![a, b, c]);
        assert!(has_symmetry(&app, g2));
        assert_eq!(app.selection, vec![c]);
        assert_eq!(
            app.doc()
                .all_layers()
                .flat_map(|l| &l.shapes)
                .filter(|s| matches!(s.kind, ShapeKind::Group { .. }))
                .count(),
            1,
            "one group on the page"
        );
        // Undo takes the drawing and its joining back together; the mode
        // stays on the group as remade.
        app.undo();
        let g = app.symmetry_editing().expect("editing the symmetry");
        assert_eq!(members(&app, g), vec![a, b]);
        assert!(app.doc().find_shape(c).is_none());
        // Duplicated while editing: the copy joins too.
        app.select(vec![a]);
        app.duplicate();
        let g3 = app.symmetry_edit.expect("still editing");
        assert_eq!(members(&app, g3).len(), 3);
        app.finish_symmetry_edit();

        // A lone object with a symmetry: another drawn while editing it
        // makes the two a group holding the symmetry.
        let mut app = App::headless();
        let a = rect(&mut app, Rect::new(10.0, 10.0, 30.0, 30.0));
        app.select(vec![a]);
        app.create_symmetry();
        assert_eq!(app.symmetry_edit, Some(a));
        let b = rect(&mut app, Rect::new(10.0, 40.0, 30.0, 60.0));
        let g = app.symmetry_edit.expect("editing");
        assert_ne!(g, a);
        assert_eq!(members(&app, g), vec![a, b]);
        assert!(has_symmetry(&app, g) && !has_symmetry(&app, a));
        // Not editing: a new object stays on its own.
        app.finish_symmetry_edit();
        let c = rect(&mut app, Rect::new(70.0, 10.0, 80.0, 20.0));
        assert_eq!(members(&app, g), vec![a, b]);
        assert!(app.doc().top_level_of(c) == Some(c));
    }

    /// #5250: Break Symmetry Link gives every copy's members ids of
    /// their own. They kept the original's id, so all but one could not be
    /// picked and vanished when the view moved; a drawing saved so gets
    /// new ids for the repeats when it opens.
    #[test]
    fn breaking_a_symmetry_gives_every_copy_its_own_ids() {
        fn ids_of(s: &tracedraw_core::Shape, out: &mut Vec<ShapeId>) {
            out.push(s.id);
            if let ShapeKind::Group { children } = &s.kind {
                for c in children {
                    ids_of(c, out);
                }
            }
        }
        let all_ids = |doc: &tracedraw_core::Document| {
            let mut ids = Vec::new();
            for l in doc.all_layers() {
                for s in &l.shapes {
                    ids_of(s, &mut ids);
                }
            }
            ids
        };
        let mut app = App::headless();
        app.select(Vec::new());
        app.create_symmetry();
        let g = app.symmetry_edit.expect("editing");
        let (_, c, a, _) = app.edited_symmetry().expect("symmetry");
        app.set_symmetry_of(g, c, a, 11);
        app.new_shape(ShapeKind::Ellipse {
            rect: Rect::new(c.x - 10.0, 10.0, c.x + 10.0, 30.0),
            arc: None,
        })
        .expect("ellipse");
        app.finish_symmetry_edit();
        app.break_symmetry_link();
        let mut ids = all_ids(app.doc());
        assert!(ids.len() > 22, "{ids:?}");
        let n = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), n, "an id repeated");
        // A drawing with a repeated id, as such a break saved it.
        let mut doc = app.doc().clone();
        let first = doc.pages[0].layers.iter().flat_map(|l| &l.shapes).next().unwrap().id;
        let l = doc.pages[0].layers.iter_mut().find(|l| l.shapes.len() > 1).unwrap();
        l.shapes[1].id = first;
        let e = tracedraw_core::Engine::new(doc);
        let mut ids = all_ids(e.document());
        let n = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), n, "repeats given new ids on opening");
    }
}

#[cfg(test)]
mod fit_page_tests {
    use crate::app::App;
    use tracedraw_core::geometry::Rect;
    use tracedraw_core::ShapeKind;

    fn rect(app: &mut App, r: Rect) -> tracedraw_core::ShapeId {
        app.new_shape(ShapeKind::Rect {
            rect: r,
            radius: 0.0,
            corners: None,
        })
        .expect("rect")
    }

    /// #6852: Fit Page to Drawing moves the guidelines with the drawing,
    /// so a guideline placed on an object's edge is still on it after,
    /// also with the drawing past the page's left and bottom edges; the
    /// page's own and those every page shows; one undo step.
    #[test]
    fn fit_page_to_drawing_keeps_the_guidelines_on_the_drawing() {
        use tracedraw_core::document::{Guide, GuideLine};
        let mut app = App::headless();
        let a = rect(&mut app, Rect::new(-30.0, -20.0, 40.0, 50.0));
        let page = app.page;
        let own = vec![Guide::vertical(-30.0), Guide::horizontal(50.0)];
        app.run(tracedraw_core::Command::SetGuides { page, guides: own });
        app.run(tracedraw_core::Command::SetMasterGuides {
            guides: vec![Guide::angled(40.0, -20.0, 45.0)],
        });
        app.select(Vec::new());
        app.fit_page_to_drawing();
        let b = app.doc().shape_on_page(a).expect("shape").bounds();
        assert!(b.x0.abs() < 1e-9 && b.y0.abs() < 1e-9, "{b:?}");
        let p = app.doc().page(page).expect("page").clone();
        assert_eq!(p.guides[0].line, GuideLine::Vertical { x: 0.0 });
        assert_eq!(p.guides[1].line, GuideLine::Horizontal { y: 70.0 });
        assert_eq!(
            app.doc().master_guides[0].line,
            GuideLine::Angled { x: 70.0, y: 0.0, angle: 45.0 }
        );
        app.undo();
        let p = app.doc().page(page).expect("page").clone();
        assert_eq!(p.guides[0].line, GuideLine::Vertical { x: -30.0 });
    }

    /// Fit Page to Selection sizes the page to the selection and moves
    /// the page's objects so the selection sits on it from the corner;
    /// Fit Page to Drawing does the same for everything on the page. One
    /// undo step each.
    #[test]
    fn the_page_fits_the_selection_or_the_drawing() {
        let mut app = App::headless();
        let a = rect(&mut app, Rect::new(30.0, 40.0, 80.0, 90.0));
        let b = rect(&mut app, Rect::new(100.0, 100.0, 120.0, 110.0));
        let bounds = |app: &App, id| app.doc().shape_on_page(id).expect("shape").bounds();
        app.select(vec![a]);
        let depth = app.engine.history_labels().0.len();
        app.fit_page_to_selection();
        let size = app.page_size();
        assert!((size.width - 50.0).abs() < 1e-9 && (size.height - 50.0).abs() < 1e-9);
        let ba = bounds(&app, a);
        assert!(ba.x0.abs() < 1e-9 && ba.y0.abs() < 1e-9, "{ba:?}");
        let bb = bounds(&app, b);
        assert!(
            (bb.x0 - 70.0).abs() < 1e-9 && (bb.y0 - 60.0).abs() < 1e-9,
            "{bb:?}"
        );
        assert_eq!(app.engine.history_labels().0.len(), depth + 1);
        app.undo();
        assert!((bounds(&app, a).x0 - 30.0).abs() < 1e-9);
        assert!((app.page_size().width - 210.0).abs() < 1e-6);
        // The whole drawing: 30..120 by 40..110.
        app.select(Vec::new());
        app.fit_page_to_drawing();
        let size = app.page_size();
        assert!((size.width - 90.0).abs() < 1e-9 && (size.height - 70.0).abs() < 1e-9);
        assert!(bounds(&app, a).x0.abs() < 1e-9 && bounds(&app, a).y0.abs() < 1e-9);
        let bb = bounds(&app, b);
        assert!(
            (bb.x1 - 90.0).abs() < 1e-9 && (bb.y1 - 70.0).abs() < 1e-9,
            "{bb:?}"
        );
        // Autofit Page with a margin: the page is larger by the margin on
        // every side and the drawing sits that far in; a margin that is
        // not a number counts as none.
        app.undo();
        app.select(Vec::new());
        app.fit_page_to_drawing_with_margin(5.0);
        let size = app.page_size();
        assert!(
            (size.width - 100.0).abs() < 1e-9 && (size.height - 80.0).abs() < 1e-9,
            "{size:?}"
        );
        let ba = bounds(&app, a);
        assert!(
            (ba.x0 - 5.0).abs() < 1e-9 && (ba.y0 - 5.0).abs() < 1e-9,
            "{ba:?}"
        );
        app.undo();
        app.select(Vec::new());
        app.fit_page_to_drawing_with_margin(f64::NAN);
        assert!((app.page_size().width - 90.0).abs() < 1e-9);
        // Nothing selected: Fit Page to Selection does nothing.
        let before = app.engine.history_labels().0.len();
        app.fit_page_to_selection();
        assert_eq!(app.engine.history_labels().0.len(), before);
    }

    /// Autofit Page with All Pages on fits every page to its own drawing,
    /// not only the current one, in one undo step; a page with nothing on
    /// it keeps its size. With Current Page on only the current page
    /// changes (#1393).
    #[test]
    fn autofit_with_all_pages_fits_every_page() {
        let mut app = App::headless();
        let first = app.page;
        let a = rect(&mut app, Rect::new(30.0, 40.0, 80.0, 90.0));
        app.add_page();
        let second = app.page;
        let b = rect(&mut app, Rect::new(10.0, 20.0, 110.0, 50.0));
        app.add_page();
        let empty = app.page;
        app.goto_page(1);
        assert_eq!(app.page, second);
        let size = |app: &App, p| app.doc().page(p).expect("page").size;
        let bounds = |app: &App, id| app.doc().shape_on_page(id).expect("shape").bounds();
        let empty_size = size(&app, empty);
        let close = |s: tracedraw_core::geometry::Size, w: f64, h: f64| {
            (s.width - w).abs() < 1e-9 && (s.height - h).abs() < 1e-9
        };

        // Current page only: the first page keeps its A4 size.
        let depth = app.engine.history_labels().0.len();
        app.autofit_pages(2.0, false);
        assert!(
            close(size(&app, second), 104.0, 34.0),
            "{:?}",
            size(&app, second)
        );
        assert!(close(
            size(&app, first),
            empty_size.width,
            empty_size.height
        ));
        assert_eq!(app.engine.history_labels().0.len(), depth + 1);
        app.undo();

        // All pages: each page takes its own drawing's size plus the
        // margin and its objects move in by the margin.
        app.autofit_pages(2.0, true);
        assert!(
            close(size(&app, first), 54.0, 54.0),
            "{:?}",
            size(&app, first)
        );
        assert!(
            close(size(&app, second), 104.0, 34.0),
            "{:?}",
            size(&app, second)
        );
        assert!(close(
            size(&app, empty),
            empty_size.width,
            empty_size.height
        ));
        for id in [a, b] {
            let r = bounds(&app, id);
            assert!(
                (r.x0 - 2.0).abs() < 1e-9 && (r.y0 - 2.0).abs() < 1e-9,
                "{r:?}"
            );
        }
        assert_eq!(app.engine.history_labels().0.len(), depth + 1, "one step");
        app.undo();
        assert!(close(
            size(&app, first),
            empty_size.width,
            empty_size.height
        ));
        assert!((bounds(&app, a).x0 - 30.0).abs() < 1e-9);
        assert!((bounds(&app, b).x0 - 10.0).abs() < 1e-9);

        // Nothing drawn on any page: no step, and the status says so.
        let mut app = App::headless();
        app.add_page();
        let depth = app.engine.history_labels().0.len();
        app.autofit_pages(0.0, true);
        assert_eq!(app.engine.history_labels().0.len(), depth);
        assert_eq!(app.status, crate::i18n::tr("status.fit_page_nothing"));
    }
}

/// `spans` take the characters `text`: each run of characters removed or
/// added is changed in place, so what stays keeps its formatting and an
/// addition takes the formatting of the character before it.
pub(crate) fn retext_keeping_styles(spans: &mut Vec<TextSpan>, text: &str) {
    let old: Vec<char> = tracedraw_core::spans_text(spans).chars().collect();
    let new: Vec<char> = text.chars().collect();
    if old == new {
        return;
    }
    let mut pos = 0;
    for op in char_edits(&old, &new) {
        match op {
            CharEdit::Keep(n) => pos += n,
            CharEdit::Remove(n) => tracedraw_core::spans_delete(spans, pos, pos + n),
            CharEdit::Add(s) => {
                tracedraw_core::spans_insert(spans, pos, &s);
                pos += s.chars().count();
            }
        }
    }
}

/// One step of turning one text into another (see [`char_edits`]).
#[derive(Debug, Clone, PartialEq)]
enum CharEdit {
    Keep(usize),
    Remove(usize),
    Add(String),
}

/// The steps that turn `old` into `new`, keeping the longest common
/// subsequence of characters (beyond 4 million comparisons, only the
/// common start and end are kept).
fn char_edits(old: &[char], new: &[char]) -> Vec<CharEdit> {
    let head = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let tail = old[head..]
        .iter()
        .rev()
        .zip(new[head..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let (a, b) = (&old[head..old.len() - tail], &new[head..new.len() - tail]);
    let mut out = Vec::new();
    let mut push = |e: CharEdit| match (out.last_mut(), e) {
        (Some(CharEdit::Keep(n)), CharEdit::Keep(m)) => *n += m,
        (Some(CharEdit::Remove(n)), CharEdit::Remove(m)) => *n += m,
        (Some(CharEdit::Add(s)), CharEdit::Add(t)) => s.push_str(&t),
        (_, e) => out.push(e),
    };
    if head > 0 {
        push(CharEdit::Keep(head));
    }
    if a.len().saturating_mul(b.len()) > 4_000_000 {
        if !a.is_empty() {
            push(CharEdit::Remove(a.len()));
        }
        if !b.is_empty() {
            push(CharEdit::Add(b.iter().collect()));
        }
    } else {
        // lcs[i][j]: the longest common subsequence of a[i..] and b[j..].
        let w = b.len() + 1;
        let mut lcs = vec![0u32; (a.len() + 1) * w];
        for i in (0..a.len()).rev() {
            for j in (0..b.len()).rev() {
                lcs[i * w + j] = if a[i] == b[j] {
                    lcs[(i + 1) * w + j + 1] + 1
                } else {
                    lcs[(i + 1) * w + j].max(lcs[i * w + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < a.len() || j < b.len() {
            if i < a.len() && j < b.len() && a[i] == b[j] {
                push(CharEdit::Keep(1));
                i += 1;
                j += 1;
            } else if j < b.len() && (i == a.len() || lcs[i * w + j + 1] >= lcs[(i + 1) * w + j]) {
                push(CharEdit::Add(b[j].to_string()));
                j += 1;
            } else {
                push(CharEdit::Remove(1));
                i += 1;
            }
        }
    }
    if tail > 0 {
        push(CharEdit::Keep(tail));
    }
    out
}

/// The colours that best stand for a picture whose pixels
/// [`crate::bitmap_modes::palette_sample`] read: at most `n` (2 to 256),
/// chosen by the median cut the paletted conversion uses, ordered dark
/// to light. Add Colors from Bitmap and a picture dropped on a palette
/// (#2137) both take them from here, so both give the same colours.
pub fn picture_colors_from_sample(sample: &[[u8; 3]], n: u32) -> Vec<Color> {
    let mut rgb = crate::bitmap_modes::palette_from_sample(sample, n, true);
    rgb.sort_by_key(|c| 299 * u32::from(c[0]) + 587 * u32::from(c[1]) + 114 * u32::from(c[2]));
    rgb.dedup();
    rgb.into_iter()
        .map(|c| Color::rgb8(c[0], c[1], c[2]))
        .collect()
}

#[cfg(test)]
mod text_dialog_tests {
    use crate::app::App;
    use crate::ui::dialogs::Dialog;
    use tracedraw_core::{document::ShapeKind, geometry::Point, TextSpan};

    #[test]
    fn char_edits_keep_what_both_texts_share() {
        use super::{char_edits, CharEdit};
        let c = |s: &str| s.chars().collect::<Vec<_>>();
        assert_eq!(
            char_edits(&c("Hello world"), &c("Hello big world!")),
            vec![
                CharEdit::Keep(6),
                CharEdit::Add("big ".into()),
                CharEdit::Keep(5),
                CharEdit::Add("!".into())
            ]
        );
        assert_eq!(
            char_edits(&c("abc"), &c("ac")),
            vec![CharEdit::Keep(1), CharEdit::Remove(1), CharEdit::Keep(1)]
        );
        assert_eq!(char_edits(&c(""), &c("x")), vec![CharEdit::Add("x".into())]);
        assert_eq!(char_edits(&c("x"), &c("")), vec![CharEdit::Remove(1)]);
    }

    /// Text > Edit Text opens the dialog with the text; OK keeps the
    /// formatting of the characters that did not change (#355).
    #[test]
    fn the_edit_text_dialog_keeps_the_formatting_of_what_did_not_change() {
        let mut app = App::headless();
        let mut bold = TextSpan::new("Hello ", "Sans", 20.0);
        bold.bold = true;
        let plain = TextSpan::new("world", "Sans", 12.0);
        let id = app
            .new_shape(ShapeKind::Text {
                spans: vec![bold, plain],
                origin: Point::new(10.0, 10.0),
                frame: None,
                align: tracedraw_core::document::TextAlign::Left,
                para: Default::default(),
                on_path: None,
            })
            .expect("text");
        app.select(vec![id]);
        app.open_edit_text_dialog();
        assert!(app.show_dockers, "the properties docker is shown");
        assert_eq!(
            app.docker_tab,
            crate::app::DockerTab::Properties,
            "the docker follows the text being edited"
        );
        assert!(
            !app.settings
                .properties_closed
                .iter()
                .any(|s| s == "character"),
            "the character section is open"
        );
        let Dialog::EditText { shape, text, .. } = &app.dialog else {
            panic!("no dialog: {:?}", std::mem::discriminant(&app.dialog));
        };
        assert_eq!((*shape, text.as_str()), (id, "Hello world"));
        let depth = app.engine.history_labels().0.len();
        app.set_text_content(id, "Hello big world!");
        assert_eq!(app.engine.history_labels().0.len(), depth + 1);
        assert_eq!(app.engine.undo_label(), Some("Edit Text"));
        let ShapeKind::Text { spans, .. } = app.doc().find_shape(id).expect("text").kind.clone()
        else {
            panic!("text");
        };
        // "Hello " stays bold at 20 pt; "big " (typed after the bold
        // space) takes its style; "world" stays plain, "!" follows it.
        let styled: Vec<(String, bool, f64)> = spans
            .iter()
            .map(|s| (s.text.clone(), s.bold, s.size_pt))
            .collect();
        assert_eq!(
            styled,
            vec![
                ("Hello big ".to_string(), true, 20.0),
                ("world!".to_string(), false, 12.0)
            ]
        );
        // The same text: nothing to do.
        app.set_text_content(id, "Hello big world!");
        assert_eq!(app.engine.history_labels().0.len(), depth + 1);
        // The dialog draws.
        let ctx = crate::theme::ui_context();
        app.open_edit_text_dialog();
        app.show_welcome = false;
        for _ in 0..2 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1400.0, 900.0),
                )),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| crate::ui::root(&mut app, ui));
            out.textures_delta.clear();
        }
        assert!(matches!(app.dialog, Dialog::EditText { .. }));
        // The box keeps each character's formatting and sets new
        // formatting on a part (#2366): "world!" made italic and 30 pt.
        let Dialog::EditText { spans, .. } = &app.dialog else {
            panic!("no dialog");
        };
        assert_eq!(spans.len(), 2);
        assert!(spans[0].bold && !spans[1].bold);
        let mut spans = spans.clone();
        tracedraw_core::spans_apply(&mut spans, 10, 16, |s| {
            s.italic = true;
            s.size_pt = 30.0;
        });
        crate::ops2::retext_keeping_styles(&mut spans, "Hello big world!?");
        app.set_text_spans(id, spans);
        let ShapeKind::Text { spans, .. } = app.doc().find_shape(id).expect("text").kind.clone()
        else {
            panic!("text");
        };
        let styled: Vec<(String, bool, bool, f64)> = spans
            .iter()
            .map(|s| (s.text.clone(), s.bold, s.italic, s.size_pt))
            .collect();
        assert_eq!(
            styled,
            vec![
                ("Hello big ".to_string(), true, false, 20.0),
                ("world!?".to_string(), false, true, 30.0)
            ]
        );
        assert_eq!(app.engine.undo_label(), Some("Edit Text"));

        // The character formatting controls of Edit Text applied to a span.
        let mut spans = spans.clone();
        tracedraw_core::spans_apply(&mut spans, 0, 5, |s| {
            s.outline = Some(tracedraw_core::Stroke::new(
                tracedraw_core::Color::rgb8(0, 0, 255),
                0.4,
            ));
            s.tracking_pct = 10.0;
            s.width_pct = 110.0;
            s.position = tracedraw_core::TextPosition::Superscript;
            s.all_caps = true;
            s.background = Some(tracedraw_core::Fill::Solid(tracedraw_core::Color::rgb8(
                255, 255, 0,
            )));
        });
        app.set_text_spans(id, spans);
        let ShapeKind::Text { spans, .. } = app.doc().find_shape(id).expect("text").kind.clone()
        else {
            panic!("text");
        };
        assert_eq!(spans[0].outline.as_ref().map(|o| o.width), Some(0.4));
        assert_eq!(spans[0].tracking_pct, 10.0);
        assert_eq!(spans[0].width_pct, 110.0);
        assert_eq!(spans[0].position, tracedraw_core::TextPosition::Superscript);
        assert!(spans[0].all_caps);
        assert!(spans[0].background.is_some());
    }
}

/// The outline of what the picture `png` (placed in `rect`, local space,
/// y up) shows, traced as Line Art traces a black shape on white: smooth
/// curves with few nodes (#4911). `None` when it cannot be read or the
/// trace gives nothing.
fn smooth_silhouette(png: &[u8], rect: tracedraw_core::geometry::Rect) -> Option<BezPath> {
    let img = crate::bitmap_fx::decode(png)?;
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return None;
    }
    // The coverage, at most 1600 pixels a side (the trace runs while the
    // window waits), smoothed when made smaller and cut at half, a
    // pixel's margin all round so a shape touching the edge is closed.
    const MOST: u32 = 1600;
    let k = (f64::from(w.max(h)) / f64::from(MOST)).max(1.0);
    let (tw, th) = (
        ((f64::from(w) / k).round() as u32).max(1),
        ((f64::from(h) / k).round() as u32).max(1),
    );
    let alpha = image::GrayImage::from_fn(w, h, |x, y| image::Luma([img.get_pixel(x, y)[3]]));
    let alpha = if (tw, th) == (w, h) {
        alpha
    } else {
        image::imageops::resize(&alpha, tw, th, image::imageops::FilterType::Triangle)
    };
    let mut mask = image::RgbaImage::from_pixel(tw + 2, th + 2, image::Rgba([255, 255, 255, 255]));
    for (x, y, a) in alpha.enumerate_pixels() {
        if a[0] >= 128 {
            mask.put_pixel(x + 1, y + 1, image::Rgba([0, 0, 0, 255]));
        }
    }
    let mut settings = crate::trace::Preset::LineArt.settings();
    settings.detail = 75.0;
    settings.background = Some([255, 255, 255]);
    let traced = crate::trace::trace(&mask, &settings);
    let (sx, sy) = (rect.width() / f64::from(tw), rect.height() / f64::from(th));
    let to_rect = Affine::new([sx, 0.0, 0.0, -sy, rect.x0 - sx, rect.y1 + sy]);
    let mut path = BezPath::new();
    for t in traced {
        let [r, g, b] = t.color.to_rgb8();
        if u32::from(r) + u32::from(g) + u32::from(b) < 3 * 128 {
            path.extend(to_rect * t.path);
        }
    }
    (!path.elements().is_empty()).then_some(path)
}

/// The steps of a rectangle's or ellipse's contour, broken apart, made
/// rectangles and ellipses again (#6331): each step that is a path gets
/// the object's own kind, as large as the step's box, a rectangle's
/// corners rounded by the step's distance where the contour's corners
/// are round. Only for an object whose one effect is a contour; a
/// bevelled contour, a rectangle with corners of its own and an arc keep
/// their paths. `parts` are what Break Apart gives, the object among
/// them.
pub(crate) fn keep_contour_shapes(object: &Shape, parts: &mut [Shape]) {
    use tracedraw_core::live::Effect;
    let [Effect::Contour { corners, .. }] = object.effects.as_slice() else {
        return;
    };
    let round = !matches!(corners, Some(tracedraw_core::shaping::Join::Miter)
        | Some(tracedraw_core::shaping::Join::Bevel));
    let bevel = matches!(corners, Some(tracedraw_core::shaping::Join::Bevel));
    for p in parts.iter_mut().filter(|p| p.id != object.id) {
        let ShapeKind::Path { path, .. } = &p.kind else {
            continue;
        };
        let b = path.bounding_box();
        if !(b.width() > 1e-9 && b.height() > 1e-9) {
            continue;
        }
        p.kind = match &object.kind {
            ShapeKind::Ellipse { rect, arc: None } if rect.width() > 1e-9 => {
                ShapeKind::Ellipse { rect: b, arc: None }
            }
            ShapeKind::Rect {
                rect,
                radius,
                corners: None,
            } if !bevel => {
                // The step's distance from the rectangle, + outside.
                let d = (b.width() - rect.width()) / 2.0;
                // A rounded corner moves out or in by the distance
                // whatever the joins; a sharp one is rounded only by
                // round joins going outward.
                let r = if *radius > 0.0 {
                    (radius + d).max(0.0)
                } else if round && d > 0.0 {
                    d
                } else {
                    0.0
                };
                ShapeKind::Rect {
                    rect: b,
                    radius: r.min(b.width().min(b.height()) / 2.0),
                    corners: None,
                }
            }
            _ => continue,
        };
    }
}

/// Guideline `line` moved by `d`.
fn shifted_guide(
    line: tracedraw_core::document::GuideLine,
    d: tracedraw_core::geometry::Vec2,
) -> tracedraw_core::document::GuideLine {
    use tracedraw_core::document::GuideLine;
    match line {
        GuideLine::Horizontal { y } => GuideLine::Horizontal { y: y + d.y },
        GuideLine::Vertical { x } => GuideLine::Vertical { x: x + d.x },
        GuideLine::Angled { x, y, angle } => GuideLine::Angled {
            x: x + d.x,
            y: y + d.y,
            angle,
        },
    }
}
