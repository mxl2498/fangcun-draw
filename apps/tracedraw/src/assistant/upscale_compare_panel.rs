//! Offline inspector. Keep one panel per immutable pair, not per selection.

use super::{Bitmap, Compare, Detail};
use crate::app::App;
use crate::assistant::guard::layer_holding;
use crate::assistant::protected_regions::{checked_replacement, Blocked};
use crate::assistant::snapshot::SelectionSnapshot;
use crate::assistant::upscale_replace::{PendingReplacement, ReplaceError};
use crate::i18n::tr;
use egui::{pos2, vec2, Color32, ColorImage, Context, Pos2, Rect, TextureHandle, Ui};
use sha2::{Digest, Sha256};
use std::sync::Arc;

/// Capture with the input snapshot and retain with its output. This identifies
/// decoded pixels, not a file hash or the currently selected document object.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct SourceId([u8; 32]);

impl SourceId {
    pub fn capture(input: &Bitmap) -> Self {
        Self(
            Sha256::new()
                .chain_update(input.width().to_le_bytes())
                .chain_update(input.height().to_le_bytes())
                .chain_update(input.pixels())
                .finalize()
                .into(),
        )
    }
}

/// One result for both the inspector and the pending replacement. Capture
/// the snapshot and source before dispatch, then check the result only once.
pub struct ProtectedReview {
    snapshot: SelectionSnapshot,
    original: Bitmap,
    checked: Bitmap,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewError {
    Stale,
    InvalidSelection,
    Protection(Blocked),
}

impl ProtectedReview {
    pub fn new(
        app: &App,
        snapshot: SelectionSnapshot,
        source: SourceId,
        original: Bitmap,
        candidate: Bitmap,
        mask: Option<&[bool]>,
    ) -> Result<Self, ReviewError> {
        if !snapshot.still_holds(app) || app.engine.in_preview() {
            return Err(ReviewError::Stale);
        }
        let [target] = snapshot.objects.as_slice() else {
            return Err(ReviewError::InvalidSelection);
        };
        let layers = app
            .doc()
            .layers_for_page(app.page)
            .map_err(|_| ReviewError::Stale)?;
        let layer = layer_holding(&layers, target.id).ok_or(ReviewError::Stale)?;
        if !layer.visible || layer.locked {
            return Err(ReviewError::Protection(Blocked::Protected));
        }
        if source != SourceId::capture(&original) {
            return Err(ReviewError::Protection(Blocked::SourceMismatch));
        }
        let checked = checked_replacement(&layer.shapes, target.id, &original, candidate, mask)
            .map_err(ReviewError::Protection)?;
        Ok(Self {
            snapshot,
            original,
            checked,
        })
    }

    /// Create once per review. Sliders and pans reuse the same checked pixels.
    pub fn panel(&self) -> Option<Panel<'_>> {
        Some(Panel::from_compare(Compare::new(
            &self.original,
            &self.checked,
            [1, 1],
        )?))
    }

    /// Transfer the exact preview to R08. Only a separate confirmation edits the document.
    pub fn prepare(self, app: &App) -> Result<PendingReplacement, ReplaceError> {
        PendingReplacement::prepare_from(app, self.snapshot, &self.checked)
    }
}

/// A local demonstration with no job, network callback, or apply action.
/// Only a deliberate Preview click decodes or resamples the selected bitmap.
pub(crate) fn section(app: &App, ui: &mut Ui) {
    use crate::ui::btn_icons::Ib;
    let id = ui.make_persistent_id("local_upscale_pair");
    let mut state = ui
        .data_mut(|d| d.remove_temp::<Option<LocalPreview>>(id))
        .flatten();
    let response =
        egui::CollapsingHeader::new(format!("{} · 2×", tr("dialog.trace_view_before_after")))
            .id_salt("local_upscale_compare")
            .show(ui, |ui| {
                ui.add(egui::Label::new(tr("assistant.compare_local")).wrap());
                if state.as_ref().is_some_and(|s| !s.current(app)) {
                    state = None;
                    ui.label(tr("assistant.stale_changed"));
                }
                if let Some(active) = state.as_mut() {
                    if ui.add(Ib::new("dialog.cancel")).clicked() {
                        state = None;
                    } else {
                        active.show(ui);
                    }
                } else {
                    let enabled = local_image(app).is_some();
                    if !enabled {
                        ui.label(tr("sprayer.preview_unavailable"));
                    }
                    let target = (
                        app.engine.instance(),
                        app.engine.revision(),
                        app.page,
                        app.selection.first().copied(),
                    );
                    if ui
                        .push_id(target, |ui| {
                            ui.add_enabled(enabled, Ib::new("assistant.preview_btn"))
                                .clicked()
                        })
                        .inner
                    {
                        state = Some(LocalPreview::start(app));
                        ui.ctx().request_repaint();
                    }
                }
            });
    if !response.fully_closed() && state.is_some() {
        ui.data_mut(|d| d.insert_temp(id, state));
    }
}

fn local_image(app: &App) -> Option<(&[u8], u32, u32)> {
    let [id] = app.selection.as_slice() else {
        return None;
    };
    let shape = app.doc().find_shape(*id)?;
    let tracedraw_core::ShapeKind::Bitmap {
        width_px,
        height_px,
        png,
        fx: None,
        ..
    } = &shape.kind
    else {
        return None;
    };
    if !(1..=512).contains(width_px)
        || !(1..=512).contains(height_px)
        || png.len() > 4 * 1024 * 1024
        || app.engine.in_preview()
        || shape
            .data
            .iter()
            .any(|(key, _)| key == crate::package::LINK_KEY)
        || shape.raster_fx.is_some()
        || !shape.effects.is_empty()
        || !shape.parked_effects.is_empty()
        || shape.shadow.is_some()
        || shape.cmyk_bitmap
        || shape.picture_inks.is_some()
        || shape.opacity_mask.is_some()
        || shape.bitmap_alpha_fill
    {
        return None;
    }
    Some((png.as_ref(), *width_px, *height_px))
}

fn local_review(app: &App, snapshot: SelectionSnapshot) -> Option<ProtectedReview> {
    let (png, w, h) = local_image(app)?;
    if !crate::assistant::guard::check_app(app, &Default::default()).can_apply() {
        return None;
    }
    // Check the PNG header too, before allocating the decoded image.
    let decoder = image::codecs::png::PngDecoder::new(std::io::Cursor::new(png)).ok()?;
    if image::ImageDecoder::dimensions(&decoder) != (w, h) {
        return None;
    }
    let image = image::DynamicImage::from_decoder(decoder)
        .ok()?
        .into_rgba8();
    let output = crate::bitmap_fx::resample(&image, w * 2, h * 2);
    let original = Bitmap::new(w, h, image.into_raw()).ok()?;
    let candidate = Bitmap::new(w * 2, h * 2, output.into_raw()).ok()?;
    ProtectedReview::new(
        app,
        snapshot,
        SourceId::capture(&original),
        original,
        candidate,
        None,
    )
    .ok()
}

/// The borrowed inspector is rebuilt around the same checked pixels. Pan,
/// split, drag and texture state live across frames without self references.
#[derive(Clone)]
struct LocalPreview {
    result: Result<Arc<ProtectedReview>, SelectionSnapshot>,
    views: Option<([u32; 2], super::View, super::View)>,
    text: Pane,
    edge: Pane,
}

impl LocalPreview {
    fn start(app: &App) -> Self {
        let snapshot = SelectionSnapshot::take(app);
        Self {
            result: local_review(app, snapshot.clone())
                .map(Arc::new)
                .ok_or(snapshot),
            views: None,
            text: Pane::default(),
            edge: Pane::default(),
        }
    }

    fn current(&self, app: &App) -> bool {
        let snapshot = match &self.result {
            Ok(review) => &review.snapshot,
            Err(snapshot) => snapshot,
        };
        !app.engine.in_preview() && snapshot.still_holds(app)
    }

    fn show(&mut self, ui: &mut Ui) {
        let Some(mut panel) = self.result.as_ref().ok().and_then(|r| r.panel()) else {
            ui.label(tr("sprayer.preview_unavailable"));
            return;
        };
        if let Some((size, text, edge)) = self.views {
            panel.compare.size = size;
            panel.compare.text = text;
            panel.compare.edge = edge;
        }
        panel.text = std::mem::take(&mut self.text);
        panel.edge = std::mem::take(&mut self.edge);
        panel.show(ui);
        self.views = Some((panel.compare.size, panel.compare.text, panel.compare.edge));
        self.text = panel.text;
        self.edge = panel.edge;
    }
}

pub struct Panel<'a> {
    compare: Compare<'a>,
    text: Pane,
    edge: Pane,
}

#[derive(Clone, Default)]
struct Pane {
    drag: Option<Drag>,
    tile: Option<Tile>,
}

#[derive(Clone, Copy)]
enum Drag {
    Split,
    Pan(Pos2, [u32; 2]),
}

impl<'a> Panel<'a> {
    pub fn new(source: SourceId, original: &'a Bitmap, output: &'a Bitmap) -> Option<Self> {
        let compare = Compare::new(original, output, [1, 1])?;
        if source != SourceId::capture(original) {
            return None;
        }
        Some(Self::from_compare(compare))
    }

    fn from_compare(compare: Compare<'a>) -> Self {
        Self {
            compare,
            text: Pane::default(),
            edge: Pane::default(),
        }
    }

    fn resize(&mut self, size: [u32; 2]) -> Option<()> {
        let old = &self.compare;
        if old.size == size {
            return Some(());
        }
        let mut next = Compare::new(old.before, old.after, size)?;
        let [width, _] = size;
        let [previous, _] = old.size;
        for detail in [Detail::Text, Detail::Edge] {
            let (origin, split) = old.position(detail);
            next.move_to(detail, origin);
            if previous > 1 {
                next.split_at(detail, (split * width + previous / 2) / previous);
            }
        }
        self.compare = next;
        self.text.drag = None;
        self.edge.drag = None;
        Some(())
    }

    pub fn show(&mut self, ui: &mut Ui) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            let ppp = ui.pixels_per_point();
            let limit = texture_limit(ui.ctx());
            let output = self.compare.after;
            // Leave room for snapping the top left corner inward.
            let width = ((ui.available_width() * ppp).floor() as u32).saturating_sub(1);
            let height = (160.0 * ppp).round() as u32;
            let size = [
                width.min(768).min(limit).min(output.width()),
                height.min(384).min(limit).min(output.height()),
            ];
            if self.resize(size).is_none() {
                return;
            }
            ui.add(egui::Label::new(tr("assistant.compare_hint")).wrap());
            self.text.show(
                ui,
                &mut self.compare,
                Detail::Text,
                tr("assistant.compare_text"),
            );
            self.edge.show(
                ui,
                &mut self.compare,
                Detail::Edge,
                tr("assistant.compare_edge"),
            );
        });
    }
}

fn snapped(min: Pos2, [w, h]: [u32; 2], ppp: f32) -> Rect {
    let x = (min.x * ppp).ceil();
    let y = (min.y * ppp).ceil();
    Rect::from_min_max(
        pos2(x / ppp, y / ppp),
        pos2((x + w as f32) / ppp, (y + h as f32) / ppp),
    )
}

fn slider(ui: &mut Ui, split: &mut u32, width: u32) -> egui::Response {
    ui.scope(|ui| {
        ui.spacing_mut().slider_width = ui.available_width().min(360.0);
        ui.add(
            egui::Slider::new(split, 0..=width)
                .show_value(false)
                .step_by(1.0),
        )
    })
    .inner
}

impl Pane {
    fn show(&mut self, ui: &mut Ui, compare: &mut Compare<'_>, detail: Detail, title: String) {
        let label = ui.strong(title);
        let [w, h] = compare.size;
        let ppp = ui.pixels_per_point();
        let mut split = compare.position(detail).1;
        slider(ui, &mut split, w).labelled_by(label.id);
        compare.split_at(detail, split);
        let size = vec2(w as f32 + 1.0, h as f32 + 1.0) / ppp;
        let (area, response) = ui.allocate_exact_size(size, egui::Sense::drag());
        let rect = snapped(area.min, compare.size, ppp);
        let divider = rect.left() + split as f32 / ppp;
        let near = |p: Pos2| (p.x - divider).abs() <= 7.0_f32.min(rect.width() * 0.22);
        if response.drag_started() {
            self.drag = ui.input(|i| i.pointer.press_origin()).map(|p| {
                if near(p) {
                    Drag::Split
                } else {
                    Drag::Pan(p, compare.position(detail).0)
                }
            });
        }
        if response.dragged() || response.drag_stopped() {
            if let (Some(drag), Some(p)) = (self.drag, response.interact_pointer_pos()) {
                drag.apply(compare, detail, rect, ppp, p);
                ui.ctx().request_repaint();
            }
        }
        if !response.dragged() {
            self.drag = None;
        }
        let cursor = if response.hover_pos().is_some_and(near) {
            egui::CursorIcon::ResizeHorizontal
        } else {
            egui::CursorIcon::Grab
        };
        response.on_hover_cursor(cursor);
        if ui.is_rect_visible(rect) {
            if let Some(tile) = self.cached(ui.ctx(), compare, detail) {
                let (origin, column) = compare.position(detail);
                tile.paint(ui, rect, origin, column, ppp);
            }
        }
    }

    fn cached(&mut self, ctx: &Context, compare: &Compare<'_>, detail: Detail) -> Option<&Tile> {
        let origin = compare.position(detail).0;
        if !self
            .tile
            .as_ref()
            .is_some_and(|t| t.covers(ctx, origin, compare.size))
        {
            self.tile = Tile::load(ctx, compare, detail);
        }
        self.tile.as_ref()
    }
}

impl Drag {
    fn apply(self, compare: &mut Compare<'_>, detail: Detail, rect: Rect, ppp: f32, pos: Pos2) {
        match self {
            Self::Split => compare.split_at(detail, ((pos.x - rect.left()) * ppp).round() as u32),
            Self::Pan(start, [x, y]) => {
                // Absolute displacement preserves fractional motion across frames.
                let delta = (start - pos) * ppp;
                compare.move_to(
                    detail,
                    [
                        x.saturating_add_signed(delta.x.round() as i32),
                        y.saturating_add_signed(delta.y.round() as i32),
                    ],
                );
            }
        }
    }
}

fn texture_limit(ctx: &Context) -> u32 {
    ctx.input(|i| i.max_texture_side.min(1024) as u32)
}

// Two disjoint clips, never an overlay: transparent output must not reveal
// the original. A guard band lets short pans reuse both uploads as well.
#[derive(Clone)]
struct Tile {
    // Keeping a Context here would form a cycle through egui temporary memory.
    manager: Arc<egui::mutex::RwLock<egui::epaint::textures::TextureManager>>,
    origin: [u32; 2],
    size: [u32; 2],
    before: TextureHandle,
    after: TextureHandle,
}

impl Tile {
    fn covers(&self, ctx: &Context, [x, y]: [u32; 2], [w, h]: [u32; 2]) -> bool {
        let [left, top] = self.origin;
        let [width, height] = self.size;
        Arc::ptr_eq(&self.manager, &ctx.tex_manager())
            && x >= left
            && y >= top
            && x + w <= left + width
            && y + h <= top + height
    }

    fn load(ctx: &Context, view: &Compare<'_>, detail: Detail) -> Option<Self> {
        let limit = texture_limit(ctx);
        let axis = |start: u32, visible: u32, total: u32| {
            let span = (visible + 128).min(total).min(limit);
            (
                start.saturating_sub((span - visible) / 2).min(total - span),
                span,
            )
        };
        let ([x, y], _) = view.position(detail);
        let [w, h] = view.size;
        let (left, width) = axis(x, w, view.after.width());
        let (top, height) = axis(y, h, view.after.height());
        let origin = [left, top];
        let size = [width, height];
        let mut sample = Compare::new(view.before, view.after, size)?;
        sample.move_to(detail, origin);
        let mut upload = |column| {
            sample.split_at(detail, column);
            let mut pixels = Vec::with_capacity((width * height) as usize);
            for row in 0..height {
                for col in 0..width {
                    let [r, g, b, a] = sample.pixel(detail, [col, row])?;
                    pixels.push(Color32::from_rgba_unmultiplied(r, g, b, a));
                }
            }
            Some(ctx.load_texture(
                "upscale-compare",
                ColorImage::new([width as usize, height as usize], pixels),
                egui::TextureOptions::NEAREST,
            ))
        };
        Some(Self {
            manager: ctx.tex_manager(),
            origin,
            size,
            before: upload(width)?,
            after: upload(0)?,
        })
    }

    fn paint(&self, ui: &Ui, rect: Rect, [x, y]: [u32; 2], split: u32, ppp: f32) {
        let [left, top] = self.origin;
        let [w, h] = self.size;
        let min = rect.min - vec2((x - left) as f32, (y - top) as f32) / ppp;
        let full = Rect::from_min_size(min, vec2(w as f32, h as f32) / ppp);
        let width = (rect.width() * ppp).round() as u32;
        let seam = if split == width {
            rect.right()
        } else {
            rect.left() + split as f32 / ppp
        };
        let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, ui.visuals().extreme_bg_color);
        for (texture, a, b) in [
            (&self.before, rect.left(), seam),
            (&self.after, seam, rect.right()),
        ] {
            if a < b {
                let clip = Rect::from_min_max(pos2(a, rect.top()), pos2(b, rect.bottom()));
                painter
                    .with_clip_rect(clip)
                    .image(texture.id(), full, uv, Color32::WHITE);
            }
        }
        // At either endpoint the outermost pixel must remain fully visible.
        if split > 0 && split < width {
            painter.vline(seam, rect.y_range(), (1.0 / ppp, ui.visuals().text_color()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Detail::{Edge, Text};

    #[test]
    fn divider_does_not_hide_outermost_columns_at_slider_endpoints() {
        let ctx = crate::theme::ui_context();
        let original = Bitmap::solid(8, 4, [0, 0, 0, 255]).unwrap();
        let output = Bitmap::solid(16, 8, [255; 4]).unwrap();
        let view = Compare::new(&original, &output, [16, 8]).unwrap();
        for ppp in [1.0, 1.5, 2.0] {
            for (split, expected) in [(0, 0), (8, 1), (16, 0)] {
                let rect = snapped(pos2(24.0, 36.0), view.size, ppp);
                let mut input = egui::RawInput::default();
                input
                    .viewports
                    .get_mut(&input.viewport_id)
                    .unwrap()
                    .native_pixels_per_point = Some(ppp);
                let mut frame = ctx.run_ui(input, |ui| {
                    let tile = Tile::load(&ctx, &view, Edge).unwrap();
                    tile.paint(ui, rect, [0, 0], split, ppp);
                });
                frame.textures_delta.clear();
                assert_eq!(frame.pixels_per_point, ppp);
                let count = frame
                    .shapes
                    .iter()
                    .filter(|shape| {
                        shape.clip_rect == rect
                            && matches!(shape.shape, egui::Shape::LineSegment { .. })
                    })
                    .count();
                assert_eq!(count, expected, "split {split} at {ppp} px/pt");
            }
        }
    }

    #[test]
    fn rejects_another_original_even_at_the_same_size() {
        let input = Bitmap::solid(4, 3, [10; 4]).unwrap();
        let other = Bitmap::solid(4, 3, [11; 4]).unwrap();
        let output = Bitmap::solid(8, 6, [20; 4]).unwrap();
        let source = SourceId::capture(&input);
        assert!(Panel::new(source, &other, &output).is_none());
        assert!(Panel::new(source, &input, &input).is_none());
        assert!(Panel::new(source, &input, &output).is_some());
    }

    #[test]
    fn fractional_dpi_drag_is_absolute_and_keeps_the_other_view_still() {
        let input = Bitmap::solid(12, 10, [10; 4]).unwrap();
        let output = Bitmap::solid(24, 20, [20; 4]).unwrap();
        let mut view = Compare::new(&input, &output, [9, 7]).unwrap();
        let ppp = 1.5;
        let rect = snapped(pos2(3.1, 4.3), view.size, ppp);
        assert_eq!((rect.min.to_vec2() * ppp).round(), vec2(5.0, 7.0));
        assert!((rect.size() * ppp - vec2(9.0, 7.0)).length() < 0.001);
        let pan = Drag::Pan(rect.center(), [0, 0]);
        for _ in 0..2 {
            pan.apply(&mut view, Text, rect, ppp, rect.center() - vec2(2.0, 1.2));
        }
        Drag::Split.apply(&mut view, Text, rect, ppp, rect.min + vec2(4.0, 0.0));
        assert_eq!(view.position(Text), ([3, 2], 6));
        assert_eq!(view.position(Edge), ([0, 0], 4));
        pan.apply(&mut view, Edge, rect, ppp, pos2(-100.0, -100.0));
        Drag::Split.apply(&mut view, Edge, rect, ppp, Pos2::ZERO);
        assert_eq!(view.position(Edge), ([15, 13], 0));
        assert_eq!(view.position(Text), ([3, 2], 6));
    }

    #[test]
    fn focused_slider_moves_one_physical_column() {
        let ctx = crate::theme::ui_context();
        let mut split = 120;
        let mut out = ctx.run_ui(Default::default(), |ui| {
            slider(ui, &mut split, 768).request_focus();
        });
        out.textures_delta.clear();
        let mut input = egui::RawInput::default();
        input.events.push(egui::Event::Key {
            key: egui::Key::ArrowRight,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        let mut out = ctx.run_ui(input, |ui| {
            slider(ui, &mut split, 768);
        });
        out.textures_delta.clear();
        assert_eq!(split, 121);
    }

    #[test]
    fn narrow_panel_reuses_uploads_for_split_and_short_pan_only() {
        let ctx = crate::theme::ui_context();
        let input = Bitmap::solid(300, 32, [10; 4]).unwrap();
        let output = Bitmap::solid(600, 64, [20; 4]).unwrap();
        let mut panel = Panel::new(SourceId::capture(&input), &input, &output).unwrap();
        let frame = |panel: &mut Panel<'_>| {
            let mut out = ctx.run_ui(Default::default(), |ui| {
                ui.set_width(120.0);
                panel.show(ui);
            });
            out.textures_delta.clear();
            let text = panel.text.tile.as_ref().unwrap();
            let edge = panel.edge.tile.as_ref().unwrap();
            (text.before.id(), text.after.id(), edge.before.id())
        };
        let ids = frame(&mut panel);
        let [w, h] = panel.compare.size;
        assert!((1..=120).contains(&w));
        assert_eq!(h, 64);
        assert_ne!(ids.0, ids.1);
        panel.compare.split_at(Text, 1);
        panel.compare.move_to(Text, [3, 0]);
        assert_eq!(frame(&mut panel), ids);
        panel.compare.move_to(Text, [500, 0]);
        let changed = frame(&mut panel);
        assert_ne!(changed.0, ids.0);
        assert_ne!(changed.1, ids.1);
        assert_eq!(changed.2, ids.2);
    }

    fn review_fixture() -> (App, Bitmap, Bitmap) {
        let mut app = App::headless();
        let image = image::RgbaImage::from_pixel(64, 64, image::Rgba([255; 4]));
        let id = app
            .new_shape(tracedraw_core::ShapeKind::Bitmap {
                rect: tracedraw_core::geometry::Rect::new(10., 20., 50., 70.),
                width_px: 64,
                height_px: 64,
                png: crate::bitmap_fx::encode(&image).unwrap().into(),
                fx: None,
            })
            .unwrap();
        app.select(vec![id]);
        let original = Bitmap::new(64, 64, image.into_raw()).unwrap();
        let candidate = Bitmap::solid(128, 128, [100, 128, 180, 255]).unwrap();
        (app, original, candidate)
    }

    #[test]
    fn both_panes_and_confirm_use_the_same_protected_pixels() {
        let (mut app, original, candidate) = review_fixture();
        let before = app.doc().clone();
        let snapshot = SelectionSnapshot::take(&app);
        let target = snapshot.objects[0].id;
        let mut mask = vec![false; 64 * 64];
        mask[65] = true;
        let review = ProtectedReview::new(
            &app,
            snapshot,
            SourceId::capture(&original),
            original,
            candidate,
            Some(&mask),
        )
        .unwrap();
        let mut panel = review.panel().unwrap();
        panel.resize([128, 128]).unwrap();
        for detail in [Text, Edge] {
            panel.compare.split_at(detail, 0);
            assert_eq!(panel.compare.pixel(detail, [2, 2]), Some([255; 4]));
            assert_eq!(panel.compare.pixel(detail, [3, 3]), Some([255; 4]));
            assert_eq!(
                panel.compare.pixel(detail, [4, 3]),
                Some([100, 128, 180, 255])
            );
        }
        let shown = panel.compare.after.pixels().to_vec();
        let pending = review.prepare(&app).unwrap();
        assert_eq!(app.doc(), &before);
        pending.confirm(&mut app).unwrap();
        let tracedraw_core::ShapeKind::Bitmap { png, .. } =
            &app.doc().find_shape(target).unwrap().kind
        else {
            panic!("expected bitmap");
        };
        assert_eq!(crate::bitmap_fx::decode(png).unwrap().into_raw(), shown);
        app.undo();
        assert_eq!(app.doc(), &before);
    }

    #[test]
    fn rejects_a_stale_review_even_when_a_second_drawing_has_identical_pixels() {
        let (app, original, candidate) = review_fixture();
        let (other, _, _) = review_fixture();
        let snapshot = SelectionSnapshot::take(&app);
        let source = SourceId::capture(&original);
        assert!(matches!(
            ProtectedReview::new(
                &other,
                snapshot.clone(),
                source,
                original.clone(),
                candidate.clone(),
                None
            ),
            Err(ReviewError::Stale)
        ));
        let review =
            ProtectedReview::new(&app, snapshot, source, original, candidate, None).unwrap();
        assert!(matches!(review.prepare(&other), Err(ReplaceError::Stale)));
    }

    #[test]
    fn invalid_protection_or_wrong_source_cannot_open_a_review() {
        let (app, original, candidate) = review_fixture();
        let snapshot = SelectionSnapshot::take(&app);
        let source = SourceId::capture(&original);
        let wrong = SourceId::capture(&Bitmap::solid(64, 64, [0; 4]).unwrap());
        assert!(matches!(
            ProtectedReview::new(
                &app,
                snapshot.clone(),
                wrong,
                original.clone(),
                candidate.clone(),
                None
            ),
            Err(ReviewError::Protection(Blocked::SourceMismatch))
        ));
        assert!(matches!(
            ProtectedReview::new(&app, snapshot, source, original, candidate, Some(&[false])),
            Err(ReviewError::Protection(Blocked::InvalidMask))
        ));
    }
    #[test]
    fn local_preview_preserves_both_views_without_editing_the_document() {
        let (mut app, _, _) = review_fixture();
        let before = app.doc().clone();
        let revision = app.engine.revision();
        let mut local = LocalPreview::start(&app);
        assert!(local.current(&app));
        let ctx = crate::theme::ui_context();
        let draw = |preview: &mut LocalPreview| {
            let mut out = ctx.run_ui(Default::default(), |ui| {
                ui.set_width(96.0);
                preview.show(ui);
            });
            out.textures_delta.clear();
            (
                preview.text.tile.as_ref().unwrap().before.id(),
                preview.edge.tile.as_ref().unwrap().after.id(),
            )
        };
        let ids = draw(&mut local);
        let (_, text, edge) = local.views.as_mut().unwrap();
        assert!(text.max_origin[0] >= 3);
        text.origin = [3, 0];
        text.split = 11;
        edge.split = 7;
        assert_eq!(ids, draw(&mut local));
        let (_, text, edge) = local.views.unwrap();
        assert_eq!((text.origin, text.split), ([3, 0], 11));
        assert_eq!((edge.origin, edge.split), ([0, 0], 7));
        assert_eq!(app.doc(), &before);
        assert_eq!(app.engine.revision(), revision);
        app.select(vec![]);
        assert!(!local.current(&app));
        assert!(local_image(&app).is_none());
        let (other, _, _) = review_fixture();
        assert!(!local.current(&other));
    }

    #[test]
    fn local_preview_rejects_large_or_mislabeled_png_before_resampling() {
        let (mut app, _, _) = review_fixture();
        let image = image::RgbaImage::new(513, 8);
        let png = crate::bitmap_fx::encode(&image).unwrap();
        for width_px in [513, 512] {
            let id = app
                .new_shape(tracedraw_core::ShapeKind::Bitmap {
                    rect: tracedraw_core::geometry::Rect::new(0., 0., 10., 10.),
                    width_px,
                    height_px: 8,
                    png: png.clone().into(),
                    fx: None,
                })
                .unwrap();
            app.select(vec![id]);
            assert_eq!(local_image(&app).is_some(), width_px == 512);
            let revision = app.engine.revision();
            assert!(LocalPreview::start(&app).result.is_err());
            assert_eq!(app.engine.revision(), revision);
        }
    }
}
