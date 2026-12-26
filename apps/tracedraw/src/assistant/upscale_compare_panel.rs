//! Offline inspector. Keep one panel per immutable pair, not per selection.

use super::{Bitmap, Compare, Detail};
use crate::i18n::tr;
use egui::{pos2, vec2, Color32, ColorImage, Context, Pos2, Rect, TextureHandle, Ui};
use sha2::{Digest, Sha256};

/// Capture with the input snapshot and retain with its output. This identifies
/// decoded pixels, not a file hash or the currently selected document object.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct SourceId([u8; 32]);

impl SourceId {
    pub fn capture(input: &Bitmap) -> Self {
        Self(Sha256::new()
            .chain_update(input.width().to_le_bytes())
            .chain_update(input.height().to_le_bytes())
            .chain_update(input.pixels())
            .finalize()
            .into())
    }
}

pub struct Panel<'a> {
    compare: Compare<'a>,
    text: Pane,
    edge: Pane,
}

#[derive(Default)]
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
        Some(Self { compare, text: Pane::default(), edge: Pane::default() })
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
            self.text.show(ui, &mut self.compare, Detail::Text, tr("assistant.compare_text"));
            self.edge.show(ui, &mut self.compare, Detail::Edge, tr("assistant.compare_edge"));
        });
    }
}

fn snapped(min: Pos2, [w, h]: [u32; 2], ppp: f32) -> Rect {
    let x = (min.x * ppp).ceil();
    let y = (min.y * ppp).ceil();
    Rect::from_min_max(pos2(x / ppp, y / ppp), pos2((x + w as f32) / ppp, (y + h as f32) / ppp))
}

fn slider(ui: &mut Ui, split: &mut u32, width: u32) -> egui::Response {
    ui.scope(|ui| {
        ui.spacing_mut().slider_width = ui.available_width().min(360.0);
        ui.add(egui::Slider::new(split, 0..=width).show_value(false).step_by(1.0))
    }).inner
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
                if near(p) { Drag::Split } else { Drag::Pan(p, compare.position(detail).0) }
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
        if !self.tile.as_ref().is_some_and(|t| t.covers(ctx, origin, compare.size)) {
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
                compare.move_to(detail, [x.saturating_add_signed(delta.x.round() as i32),
                                         y.saturating_add_signed(delta.y.round() as i32)]);
            }
        }
    }
}

fn texture_limit(ctx: &Context) -> u32 {
    ctx.input(|i| i.max_texture_side.min(1024) as u32)
}

// Two disjoint clips, never an overlay: transparent output must not reveal
// the original. A guard band lets short pans reuse both uploads as well.
struct Tile {
    ctx: Context,
    origin: [u32; 2],
    size: [u32; 2],
    before: TextureHandle,
    after: TextureHandle,
}

impl Tile {
    fn covers(&self, ctx: &Context, [x, y]: [u32; 2], [w, h]: [u32; 2]) -> bool {
        let [left, top] = self.origin;
        let [width, height] = self.size;
        &self.ctx == ctx && x >= left && y >= top && x + w <= left + width && y + h <= top + height
    }

    fn load(ctx: &Context, view: &Compare<'_>, detail: Detail) -> Option<Self> {
        let limit = texture_limit(ctx);
        let axis = |start: u32, visible: u32, total: u32| {
            let span = (visible + 128).min(total).min(limit);
            (start.saturating_sub((span - visible) / 2).min(total - span), span)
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
            ctx: ctx.clone(),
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
        let seam = rect.left() + split as f32 / ppp;
        let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, ui.visuals().extreme_bg_color);
        for (texture, a, b) in [(&self.before, rect.left(), seam), (&self.after, seam, rect.right())] {
            if a < b {
                let clip = Rect::from_min_max(pos2(a, rect.top()), pos2(b, rect.bottom()));
                painter.with_clip_rect(clip).image(texture.id(), full, uv, Color32::WHITE);
            }
        }
        painter.vline(seam, rect.y_range(), (1.0 / ppp, ui.visuals().text_color()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Detail::{Edge, Text};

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
}
