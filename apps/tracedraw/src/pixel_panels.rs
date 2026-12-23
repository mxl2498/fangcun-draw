//! The image editing mode's History, Navigator, Channels, Color and Info
//! panels, the paint and second colours under the toolbox, the rulers,
//! the guides and the grids over the picture (Bitmaps > Edit Inside).
//! See docs/behavior/edit-inside-picture.md.

use crate::i18n::tr;
use crate::pixel_edit::{Dirty, PixelImage};
use crate::pixel_edit_app::PixelEdit;
use crate::theme::Tokens;
use crate::ui::btn_icons::IconUi;
use egui::{Color32, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use image::RgbaImage;
use std::rc::Rc;

/// The rulers, grids, guides and colours as the image editing mode was
/// left, kept in the preferences.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ViewPrefs {
    pub rulers: bool,
    pub grid: bool,
    /// The grid's spacing, picture pixels.
    pub grid_step: u32,
    /// Lines between the pixels once they are 8 screen points or more.
    pub pixel_grid: bool,
    pub guides: bool,
    /// The tools' points cling to the guides near them.
    pub snap_guides: bool,
    /// The colours picked last, newest first.
    pub recent: Vec<[u8; 4]>,
    pub color2: [u8; 4],
}

impl Default for ViewPrefs {
    fn default() -> Self {
        ViewPrefs {
            rulers: false,
            grid: false,
            grid_step: 50,
            pixel_grid: true,
            guides: true,
            snap_guides: true,
            recent: Vec::new(),
            color2: [255, 255, 255, 255],
        }
    }
}

/// A guide: a line across the picture at `at` picture pixels from its
/// left (upright) or top.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Guide {
    pub upright: bool,
    pub at: f32,
}

/// The picture kept under a name to go back to, or to paint back with
/// the Restore brush.
#[derive(Debug, Clone)]
pub struct Snapshot {
    pub name: String,
    pub pi: PixelImage,
}

/// A small picture of the picture, for the Navigator, and what it was
/// made from.
struct Thumb {
    tex: egui::TextureHandle,
    rev: u64,
}

#[derive(Default)]
pub struct PanelState {
    /// The name of the change about to be made (a command's), for the
    /// History panel; the tool's name when none.
    pub next_label: Option<String>,
    pub snapshots: Vec<Snapshot>,
    snapshot_count: usize,
    /// The snapshot the Restore brush paints back (else the picture as
    /// opened).
    pub brush_source: Option<usize>,
    /// The channel shown alone, in grey (0 red to 3 alpha).
    pub view_channel: Option<usize>,
    /// The channels no tool or effect changes.
    pub protect: [bool; 4],
    pub prefs: ViewPrefs,
    pub guides: Vec<Guide>,
    /// The guide being dragged (from a ruler or moved).
    drag_guide: Option<usize>,
    /// The Color panel changes the second colour.
    pub edit_second: bool,
    nav: Option<Thumb>,
    chan: Option<(Thumb, usize)>,
    /// The paint colour last seen, to keep the recent colours.
    last_color: Option<[u8; 4]>,
}

impl PanelState {
    pub fn protects(&self) -> bool {
        self.protect.iter().any(|p| *p)
    }

    /// The picture and its origin the Restore brush paints back, when a
    /// snapshot is chosen for it: the snapshot's layer in the same place
    /// as the layer in use, else all its layers together.
    pub fn brush_image(&self, now: &PixelImage) -> Option<(Rc<RgbaImage>, (i64, i64))> {
        let s = self.snapshots.get(self.brush_source?)?;
        let img = if s.pi.layers.len() == now.layers.len() {
            if s.pi.active == now.active {
                s.pi.img.clone()
            } else {
                s.pi.layers.get(now.active)?.img.clone()
            }
        } else {
            s.pi.composite()
        };
        Some((Rc::new(img), s.pi.origin))
    }
}

/// The protected channels of `pi`'s layer in use put back as they were
/// in `before` (inside `b`, else everywhere).
pub fn keep_channels(protect: [bool; 4], before: &PixelImage, pi: &mut PixelImage, b: Option<Dirty>) {
    if before.active != pi.active || before.img.dimensions() != pi.img.dimensions() {
        return;
    }
    let (w, h) = pi.img.dimensions();
    let b = b.unwrap_or([0, 0, w, h]);
    for y in b[1]..b[3].min(h) {
        for x in b[0]..b[2].min(w) {
            let was = before.img.get_pixel(x, y).0;
            let p = pi.img.get_pixel_mut(x, y);
            for c in 0..4 {
                if protect[c] {
                    p.0[c] = was[c];
                }
            }
        }
    }
}

impl PixelEdit {
    /// The name of the change about to be remembered.
    pub(crate) fn step_label(&mut self) -> String {
        self.panels
            .next_label
            .clone()
            .unwrap_or_else(|| tr(self.tool.key()))
    }

    /// Keep the picture as it is now as a snapshot.
    pub fn take_snapshot(&mut self) {
        self.panels.snapshot_count += 1;
        let name = tr("pixel.history.snapshot_name").replace("{n}", &self.panels.snapshot_count.to_string());
        self.panels.snapshots.push(Snapshot {
            name,
            pi: self.pi.clone(),
        });
    }

    /// Go back to snapshot `i` (one undo step).
    pub fn restore_snapshot(&mut self, i: usize) {
        let Some(s) = self.panels.snapshots.get(i) else {
            return;
        };
        let pi = s.pi.clone();
        self.panels.next_label = Some(s.name.clone());
        self.remember();
        self.panels.next_label = None;
        self.set_picture(pi);
    }

    pub fn delete_snapshot(&mut self, i: usize) {
        if i < self.panels.snapshots.len() {
            self.panels.snapshots.remove(i);
            self.panels.brush_source = match self.panels.brush_source {
                Some(j) if j == i => None,
                Some(j) if j > i => Some(j - 1),
                other => other,
            };
        }
    }

    /// Go back or forward to history row `row` (0 the oldest state kept).
    pub fn go_to_step(&mut self, row: usize) {
        let now = self.history.labels().0.len();
        if row < now {
            for _ in row..now {
                self.undo();
            }
        } else {
            for _ in now..row {
                self.redo();
            }
        }
    }
}

// ---------------------------------------------------------------------
// The panels
// ---------------------------------------------------------------------

fn dim(s: impl Into<String>) -> egui::RichText {
    egui::RichText::new(s.into()).color(Tokens::text_dim())
}

/// The History panel: the changes made, the one the picture is at, and
/// the snapshots.
pub fn history_panel(ui: &mut Ui, pe: &mut PixelEdit) {
    let mut go = None;
    {
        let (done, undone) = pe.history.labels();
        let first = if pe.history.dropped() {
            "\u{2026}".to_string()
        } else {
            tr("pixel.history.opened")
        };
        let now = done.len();
        egui::ScrollArea::vertical()
            .id_salt("pixel_history_rows")
            .max_height((ui.available_height() - 120.0).max(80.0))
            .stick_to_bottom(true)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                let rows = std::iter::once(first.as_str())
                    .chain(done.iter().copied())
                    .chain(undone.iter().copied());
                for (k, label) in rows.enumerate() {
                    let label = if label.is_empty() { tr("pixel.history.change") } else { label.to_string() };
                    let text = if k > now { dim(label) } else { egui::RichText::new(label) };
                    if ui.selectable_label(k == now, text).clicked() && k != now {
                        go = Some(k);
                    }
                }
            });
    }
    if let Some(k) = go {
        pe.go_to_step(k);
    }
    ui.label(dim(tr("pixel.history.memory").replace(
        "{mb}",
        &format!("{:.0}", pe.history.bytes() as f64 / (1024.0 * 1024.0)),
    )));
    ui.separator();
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(tr("pixel.history.snapshots")).strong());
        if ui
            .ibutton("pixel.history.snapshot_new")
            .on_hover_text(tr("pixel.history.snapshot_new_tip"))
            .clicked()
        {
            pe.take_snapshot();
        }
    });
    let mut restore = None;
    let mut delete = None;
    let opened = pe.panels.brush_source.is_none();
    if ui
        .radio(opened, tr("pixel.history.original"))
        .on_hover_text(tr("pixel.history.brush_source_tip"))
        .clicked()
    {
        pe.panels.brush_source = None;
    }
    for (i, s) in pe.panels.snapshots.iter().enumerate() {
        ui.horizontal(|ui| {
            if ui
                .radio(pe.panels.brush_source == Some(i), "")
                .on_hover_text(tr("pixel.history.brush_source_tip"))
                .clicked()
            {
                pe.panels.brush_source = Some(i);
            }
            if ui
                .selectable_label(false, &s.name)
                .on_hover_text(tr("pixel.history.restore_tip"))
                .clicked()
            {
                restore = Some(i);
            }
            if ui.ibutton("pixel.history.snapshot_delete").clicked() {
                delete = Some(i);
            }
        });
    }
    if let Some(i) = restore {
        pe.restore_snapshot(i);
    }
    if let Some(i) = delete {
        pe.delete_snapshot(i);
    }
}

/// A small picture of the whole picture, made again once a change is
/// over.
fn thumb(ui: &Ui, pe: &mut PixelEdit, most: u32) -> Option<egui::TextureHandle> {
    let rev = pe.rev.get();
    let busy = pe.stroke.is_some() || pe.liquify.is_some() || pe.spray.is_some();
    let stale = pe.panels.nav.as_ref().is_none_or(|t| t.rev != rev);
    if stale && !busy {
        let img = pe.preview.clone().unwrap_or_else(|| pe.pi.composite());
        let (w, h) = img.dimensions();
        let k = (most as f32 / w.max(h).max(1) as f32).min(1.0);
        let (tw, th) = (((w as f32 * k).round() as u32).max(1), ((h as f32 * k).round() as u32).max(1));
        let small = image::imageops::thumbnail(&img, tw, th);
        let c = egui::ColorImage::from_rgba_unmultiplied([tw as usize, th as usize], small.as_raw());
        match pe.panels.nav.as_mut() {
            Some(t) => {
                t.tex.set(c, egui::TextureOptions::LINEAR);
                t.rev = rev;
            }
            None => {
                let tex = ui.ctx().load_texture("pixel_navigator", c, egui::TextureOptions::LINEAR);
                pe.panels.nav = Some(Thumb { tex, rev });
            }
        }
    }
    pe.panels.nav.as_ref().map(|t| t.tex.clone())
}

/// The Navigator panel: the whole picture small, the part in the window
/// framed; a click or drag there moves the view, the slider zooms.
pub fn navigator_panel(ui: &mut Ui, pe: &mut PixelEdit) {
    let (w, h) = pe.pi.img.dimensions();
    if w == 0 || h == 0 {
        return;
    }
    let Some(tex) = thumb(ui, pe, 320) else {
        return;
    };
    let room = ui.available_width().max(60.0);
    let k = (room / w as f32).min(220.0 / h as f32);
    let size = Vec2::new(w as f32 * k, h as f32 * k);
    let (outer, resp) = ui.allocate_exact_size(Vec2::new(room, size.y), Sense::click_and_drag());
    let r = Rect::from_center_size(outer.center(), size);
    let p = ui.painter_at(outer);
    p.rect_filled(r, 0.0, Color32::from_gray(0x78));
    p.image(tex.id(), r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
    // The part of the picture in the window.
    let area = pe.ws_area;
    if area.is_positive() {
        let a = pe.ws.to_px(area, area.min);
        let b = pe.ws.to_px(area, area.max);
        let at = |x: f32, y: f32| Pos2::new(r.left() + x * k, r.top() + y * k);
        let frame = Rect::from_two_pos(at(a.0, a.1), at(b.0, b.1)).intersect(r.expand(1.0));
        p.rect_stroke(frame, 0.0, Stroke::new(2.0, Color32::from_rgb(0xE0, 0x20, 0x20)), egui::StrokeKind::Middle);
    }
    if let Some(q) = resp.interact_pointer_pos() {
        if resp.dragged() || resp.clicked() {
            let x = ((q.x - r.left()) / k).clamp(0.0, w as f32);
            let y = ((q.y - r.top()) / k).clamp(0.0, h as f32);
            pe.ws.center = (x, y);
            pe.ws.fitted = false;
        }
    }
    ui.horizontal(|ui| {
        let mut pct = pe.ws.zoom * 100.0;
        let min = crate::pixel_view::MIN_ZOOM * 100.0;
        let max = crate::pixel_view::MAX_ZOOM * 100.0;
        ui.label(tr("pixel.nav.zoom"));
        let s = egui::Slider::new(&mut pct, min..=max)
            .logarithmic(true)
            .suffix(" %")
            .max_decimals(0);
        if ui.add(s).changed() {
            pe.ws.zoom = (pct / 100.0).clamp(crate::pixel_view::MIN_ZOOM, crate::pixel_view::MAX_ZOOM);
            pe.ws.fitted = false;
        }
        if ui.ibutton("pixel.zoom_fit").clicked() {
            pe.ws.fit(area, w, h, false);
        }
    });
}

/// The names of the channels, red to alpha.
const CHANNELS: [&str; 4] = ["pixel.sel.red", "pixel.sel.green", "pixel.sel.blue", "pixel.sel.alpha"];

/// Channel `c` of the layer in use as a grey picture.
fn channel_gray(pi: &PixelImage, c: usize) -> image::GrayImage {
    let (w, h) = pi.img.dimensions();
    image::GrayImage::from_fn(w, h, |x, y| image::Luma([pi.img.get_pixel(x, y)[c]]))
}

/// The Channels panel: each channel of the layer in use, shown alone,
/// protected, turned into a selection or copied to a new layer.
pub fn channels_panel(ui: &mut Ui, pe: &mut PixelEdit) {
    let all = pe.panels.view_channel.is_none();
    if ui
        .selectable_label(all, tr("pixel.chan.rgb"))
        .on_hover_text(tr("pixel.chan.rgb_tip"))
        .clicked()
    {
        pe.panels.view_channel = None;
    }
    let mut to_sel = None;
    let mut to_layer = None;
    for (c, key) in CHANNELS.iter().enumerate() {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
            let col = [
                Color32::from_rgb(0xE0, 0x30, 0x30),
                Color32::from_rgb(0x30, 0xB0, 0x30),
                Color32::from_rgb(0x30, 0x60, 0xE0),
                Color32::from_gray(0x90),
            ][c];
            ui.painter().rect_filled(r.shrink(2.0), 2.0, col);
            let on = pe.panels.view_channel == Some(c);
            if ui
                .selectable_label(on, tr(key))
                .on_hover_text(tr("pixel.chan.view_tip"))
                .clicked()
            {
                pe.panels.view_channel = if on { None } else { Some(c) };
            }
            ui.checkbox(&mut pe.panels.protect[c], tr("pixel.chan.protect"))
                .on_hover_text(tr("pixel.chan.protect_tip"));
        });
        ui.horizontal(|ui| {
            ui.add_space(18.0);
            if ui.ibutton("pixel.chan.to_selection").clicked() {
                to_sel = Some(c);
            }
            if ui.ibutton("pixel.chan.copy_to_layer").clicked() {
                to_layer = Some(c);
            }
        });
    }
    if let Some(c) = to_sel {
        let g = channel_gray(&pe.pi, c);
        pe.panels.next_label = Some(tr("pixel.chan.to_selection"));
        pe.set_selection(Some(g));
        pe.panels.next_label = None;
    }
    if let Some(c) = to_layer {
        let g = channel_gray(&pe.pi, c);
        let name = tr(CHANNELS[c]);
        pe.panels.next_label = Some(tr("pixel.chan.copy_to_layer"));
        pe.apply_all(true, |pi| {
            let (w, h) = g.dimensions();
            let img = RgbaImage::from_fn(w, h, |x, y| {
                let v = g.get_pixel(x, y)[0];
                image::Rgba([v, v, v, 255])
            });
            pi.insert_layer(name, img);
            Some([0, 0, w, h])
        });
        pe.panels.next_label = None;
    }
}

/// A colour as an egui colour.
fn c32(c: [u8; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3])
}

fn hex(c: [u8; 4]) -> String {
    format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}

fn parse_hex(s: &str) -> Option<[u8; 4]> {
    let s = s.trim().trim_start_matches('#');
    if s.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(s, 16).ok()?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8, 255])
}

/// Hue (degrees), saturation and brightness (0 to 100).
fn hsb(c: [u8; 4]) -> (f32, f32, f32) {
    let [r, g, b] = [c[0], c[1], c[2]].map(|v| v as f32 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let hue = if d <= 0.0 {
        0.0
    } else if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    let s = if max <= 0.0 { 0.0 } else { d / max };
    (hue, s * 100.0, max * 100.0)
}

/// The Color panel: the paint and second colours, a picker, the hex
/// code and the colours picked last.
pub fn color_panel(ui: &mut Ui, pe: &mut PixelEdit) {
    ui.horizontal(|ui| {
        for (second, key) in [(false, "pixel.color.primary"), (true, "pixel.color.secondary")] {
            let c = if second { pe.opts.color2 } else { pe.opts.color };
            let on = pe.panels.edit_second == second;
            let (r, resp) = ui.allocate_exact_size(Vec2::new(36.0, 24.0), Sense::click());
            ui.painter().rect_filled(r, 2.0, c32(c));
            let st = if on {
                Stroke::new(2.0, Tokens::ACCENT)
            } else {
                Stroke::new(1.0, Tokens::border())
            };
            ui.painter().rect_stroke(r, 2.0, st, egui::StrokeKind::Outside);
            if resp.on_hover_text(tr(key)).clicked() {
                pe.panels.edit_second = second;
            }
        }
        if ui.ibutton("pixel.color.swap").clicked() {
            std::mem::swap(&mut pe.opts.color, &mut pe.opts.color2);
        }
        if ui.ibutton("pixel.color.default").clicked() {
            pe.opts.color = [0, 0, 0, 255];
            pe.opts.color2 = [255, 255, 255, 255];
        }
    });
    let second = pe.panels.edit_second;
    let mut c = if second { pe.opts.color2 } else { pe.opts.color };
    let mut col = Color32::from_rgb(c[0], c[1], c[2]);
    if egui::color_picker::color_picker_color32(ui, &mut col, egui::color_picker::Alpha::Opaque) {
        c = [col.r(), col.g(), col.b(), 255];
    }
    ui.horizontal(|ui| {
        ui.label(tr("pixel.color.hex"));
        let id = ui.id().with("pixel_color_hex");
        let mut text = ui
            .ctx()
            .data(|d| d.get_temp::<(String, [u8; 4])>(id))
            .filter(|(_, was)| *was == c)
            .map(|(t, _)| t)
            .unwrap_or_else(|| hex(c));
        let r = ui.add(egui::TextEdit::singleline(&mut text).desired_width(80.0));
        if r.changed() {
            if let Some(v) = parse_hex(&text) {
                c = v;
            }
        }
        ui.ctx().data_mut(|d| d.insert_temp(id, (text, c)));
        for (k, name) in ["R", "G", "B"].iter().enumerate() {
            ui.label(*name);
            ui.add(egui::DragValue::new(&mut c[k]).range(0..=255));
        }
    });
    if second {
        pe.opts.color2 = c;
    } else {
        pe.opts.color = c;
    }
    if !pe.panels.prefs.recent.is_empty() {
        ui.label(dim(tr("pixel.color.recent")));
        let mut pick = None;
        ui.horizontal_wrapped(|ui| {
            for v in &pe.panels.prefs.recent {
                let (r, resp) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::click());
                ui.painter().rect_filled(r, 2.0, c32(*v));
                ui.painter()
                    .rect_stroke(r, 2.0, Stroke::new(1.0, Tokens::border()), egui::StrokeKind::Inside);
                if resp.on_hover_text(hex(*v)).clicked() {
                    pick = Some(*v);
                }
            }
        });
        if let Some(v) = pick {
            if pe.panels.edit_second {
                pe.opts.color2 = v;
            } else {
                pe.opts.color = v;
            }
        }
    }
}

/// The Info panel: where the pointer is and the colour under it, the
/// picture's and the selection's size.
pub fn info_panel(ui: &mut Ui, pe: &mut PixelEdit) {
    let (w, h) = pe.pi.img.dimensions();
    egui::Grid::new("pixel_info").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
        let at = pe
            .pointer_px
            .filter(|(x, y)| *x >= 0.0 && *y >= 0.0 && *x < w as f32 && *y < h as f32)
            .map(|(x, y)| (x.floor() as u32, y.floor() as u32));
        ui.label(dim(tr("pixel.info.position")));
        match at {
            Some((x, y)) => ui.label(format!("X {x}   Y {y} px")),
            None => ui.label(dim(tr("pixel.info.outside"))),
        };
        ui.end_row();
        if let Some(q) = at.and_then(|(x, y)| pe.pi.seen_at(x, y)) {
            let c = q.0;
            ui.label(dim(tr("pixel.info.color")));
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                ui.painter().rect_filled(r, 2.0, Color32::from_rgb(c[0], c[1], c[2]));
                ui.label(hex(c));
            });
            ui.end_row();
            ui.label("RGB");
            ui.label(format!("{}  {}  {}   A {}", c[0], c[1], c[2], c[3]));
            ui.end_row();
            let (hh, s, b) = hsb(c);
            ui.label("HSB");
            ui.label(format!("{hh:.0}°  {s:.0}%  {b:.0}%"));
            ui.end_row();
            let k = 1.0 - c[0].max(c[1]).max(c[2]) as f32 / 255.0;
            let cmy = |v: u8| {
                if k >= 1.0 {
                    0.0
                } else {
                    (1.0 - v as f32 / 255.0 - k) / (1.0 - k) * 100.0
                }
            };
            ui.label("CMYK");
            ui.label(format!("{:.0}  {:.0}  {:.0}  {:.0}", cmy(c[0]), cmy(c[1]), cmy(c[2]), k * 100.0));
            ui.end_row();
        }
        ui.label(dim(tr("pixel.info.size")));
        ui.label(format!("{w} × {h} px"));
        ui.end_row();
        if let Some(b) = pe.pi.sel.as_ref().and(pe.pi.sel_bounds()) {
            ui.label(dim(tr("pixel.info.selection")));
            ui.label(format!(
                "{} × {} px   ({}, {})",
                b[2].saturating_sub(b[0]),
                b[3].saturating_sub(b[1]),
                b[0],
                b[1]
            ));
            ui.end_row();
        }
    });
}

// ---------------------------------------------------------------------
// The toolbox's colours
// ---------------------------------------------------------------------

/// The paint colour over the second one at the toolbox's end; a click
/// on either opens the Color panel for it, the arrow swaps them, the
/// small pair puts back black and white.
pub fn swatches(app: &mut crate::app::App, ui: &mut Ui, side: f32) {
    let Some(pe) = app.pixel_edit.as_mut() else {
        return;
    };
    // The colours picked last.
    let c = pe.opts.color;
    if pe.panels.last_color != Some(c) {
        if pe.panels.last_color.is_some() {
            let r = &mut pe.panels.prefs.recent;
            r.retain(|v| *v != c);
            r.insert(0, c);
            r.truncate(16);
        }
        pe.panels.last_color = Some(c);
    }
    let (r, _) = ui.allocate_exact_size(Vec2::new(side, side), Sense::hover());
    let s = side * 0.5;
    let front = Rect::from_min_size(r.min + Vec2::splat(side * 0.08), Vec2::splat(s));
    let back = Rect::from_min_size(r.min + Vec2::splat(side * 0.08 + s * 0.6), Vec2::splat(s));
    let p = ui.painter();
    let edge = Stroke::new(1.0, Tokens::icon());
    p.rect_filled(back, 0.0, c32(pe.opts.color2));
    p.rect_stroke(back, 0.0, edge, egui::StrokeKind::Inside);
    p.rect_filled(front, 0.0, c32(pe.opts.color));
    p.rect_stroke(front, 0.0, edge, egui::StrokeKind::Inside);
    // The swap arrow at the top right, the black and white pair at the
    // bottom left.
    let swap = Rect::from_min_size(Pos2::new(front.right() + 1.0, r.top() + 1.0), Vec2::splat(side * 0.3));
    let a = Stroke::new(1.0, Tokens::icon());
    let (l, t, rr, b) = (swap.left() + 1.0, swap.top() + 1.0, swap.right() - 1.0, swap.bottom() - 1.0);
    p.line_segment([Pos2::new(l, t + 2.0), Pos2::new(rr - 2.0, t + 2.0)], a);
    p.line_segment([Pos2::new(rr - 2.0, t + 2.0), Pos2::new(rr - 2.0, b)], a);
    p.line_segment([Pos2::new(rr - 4.0, b - 2.0), Pos2::new(rr - 2.0, b)], a);
    p.line_segment([Pos2::new(rr, b - 2.0), Pos2::new(rr - 2.0, b)], a);
    p.line_segment([Pos2::new(l + 2.0, t), Pos2::new(l, t + 2.0)], a);
    p.line_segment([Pos2::new(l + 2.0, t + 4.0), Pos2::new(l, t + 2.0)], a);
    let pair = Rect::from_min_size(Pos2::new(r.left() + 1.0, back.bottom() - side * 0.22), Vec2::splat(side * 0.22));
    let small = pair.size() * 0.62;
    p.rect_filled(Rect::from_min_size(pair.max - small, small), 0.0, Color32::WHITE);
    p.rect_stroke(Rect::from_min_size(pair.max - small, small), 0.0, a, egui::StrokeKind::Inside);
    p.rect_filled(Rect::from_min_size(pair.min, small), 0.0, Color32::BLACK);
    let id = ui.id().with("pixel_swatches");
    let tip = tr("pixel.color.swatch_tip");
    let resp = ui.interact(r, id, Sense::click()).on_hover_text(tip);
    if resp.clicked() {
        if let Some(q) = resp.interact_pointer_pos() {
            if swap.expand(1.0).contains(q) {
                std::mem::swap(&mut pe.opts.color, &mut pe.opts.color2);
            } else if pair.expand(1.0).contains(q) {
                pe.opts.color = [0, 0, 0, 255];
                pe.opts.color2 = [255, 255, 255, 255];
            } else {
                pe.panels.edit_second = !front.contains(q) && back.contains(q);
                app.open_docker(crate::app::DockerTab::PixelColor);
            }
        }
    }
}

// ---------------------------------------------------------------------
// Rulers, guides and grids
// ---------------------------------------------------------------------

/// The rulers' thickness, screen points.
pub fn ruler_size() -> f32 {
    Tokens::RULER
}

/// A round spacing of the rulers' marks: at least `least` screen
/// points apart at `zoom`.
fn tick_step(zoom: f32, least: f32) -> f32 {
    let want = least / zoom.max(1e-4);
    let mut step = 1.0_f32;
    loop {
        for m in [1.0, 2.0, 5.0] {
            if step * m >= want {
                return step * m;
            }
        }
        step *= 10.0;
        if step > 1e7 {
            return step;
        }
    }
}

/// `p` (picture pixels) moved onto a guide within 6 screen points.
pub fn snap(pe: &PixelEdit, p: (f32, f32)) -> (f32, f32) {
    let v = &pe.panels;
    if !v.prefs.guides || !v.prefs.snap_guides || v.guides.is_empty() {
        return p;
    }
    let reach = 6.0 / pe.ws.zoom.max(1e-4);
    let mut out = p;
    let mut best = (reach, reach);
    for g in &v.guides {
        if g.upright {
            let d = (p.0 - g.at).abs();
            if d < best.0 {
                best.0 = d;
                out.0 = g.at;
            }
        } else {
            let d = (p.1 - g.at).abs();
            if d < best.1 {
                best.1 = d;
                out.1 = g.at;
            }
        }
    }
    out
}

/// The guide under the screen point `q`, within 4 points.
fn guide_at(pe: &PixelEdit, area: Rect, q: Pos2) -> Option<usize> {
    pe.panels.guides.iter().position(|g| {
        let s = pe.ws.to_screen(area, g.at, g.at);
        if g.upright {
            (q.x - s.x).abs() <= 4.0
        } else {
            (q.y - s.y).abs() <= 4.0
        }
    })
}

/// A drag of a guide on the picture: true while it takes the pointer
/// from the tools.
pub fn guide_input(pe: &mut PixelEdit, resp: &egui::Response, area: Rect) -> bool {
    if !pe.panels.prefs.guides {
        pe.panels.drag_guide = None;
        return false;
    }
    let hover = resp.hover_pos().and_then(|q| guide_at(pe, area, q));
    if let Some(i) = pe.panels.drag_guide.or(hover) {
        let upright = pe.panels.guides.get(i).is_some_and(|g| g.upright);
        resp.ctx.set_cursor_icon(if upright {
            egui::CursorIcon::ResizeHorizontal
        } else {
            egui::CursorIcon::ResizeVertical
        });
    }
    if resp.drag_started() {
        if let Some(i) = resp.interact_pointer_pos().and_then(|q| guide_at(pe, area, q)) {
            pe.panels.drag_guide = Some(i);
        }
    }
    let Some(i) = pe.panels.drag_guide else {
        return false;
    };
    if let Some(q) = resp.interact_pointer_pos() {
        let (x, y) = pe.ws.to_px(area, q);
        if let Some(g) = pe.panels.guides.get_mut(i) {
            g.at = if g.upright { x.round() } else { y.round() };
        }
        if resp.drag_stopped() {
            // Dropped off the picture's view onto a ruler: it goes.
            if !area.contains(q) {
                pe.panels.guides.remove(i);
            }
            pe.panels.drag_guide = None;
        }
    } else if !resp.dragged() {
        pe.panels.drag_guide = None;
    }
    true
}

/// The grid, the pixel grid, the guides, the channel shown alone and the
/// rulers over the picture. `full` holds the rulers and `area` the view.
pub fn overlays(app: &mut crate::app::App, ui: &mut Ui, full: Rect, area: Rect) {
    let Some(pe) = app.pixel_edit.as_mut() else {
        return;
    };
    let ws = pe.ws;
    let (w, h) = pe.pi.img.dimensions();
    let pic = Rect::from_two_pos(ws.to_screen(area, 0.0, 0.0), ws.to_screen(area, w as f32, h as f32));
    let shown = pic.intersect(area);
    let painter = ui.painter_at(area);
    // A channel alone, in grey.
    if let Some(c) = pe.panels.view_channel {
        let rev = pe.rev.get();
        let stale = pe.panels.chan.as_ref().is_none_or(|(t, cc)| t.rev != rev || *cc != c);
        if stale {
            let src = pe.preview.as_ref().unwrap_or(&pe.pi.img);
            let mut px = Vec::with_capacity(src.as_raw().len());
            for p in src.pixels() {
                let v = p[c];
                px.extend_from_slice(&[v, v, v, 255]);
            }
            let img = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &px);
            match pe.panels.chan.as_mut() {
                Some((t, cc)) if t.tex.size() == [w as usize, h as usize] => {
                    t.tex.set(img, egui::TextureOptions::NEAREST);
                    t.rev = rev;
                    *cc = c;
                }
                _ => {
                    let tex = ui.ctx().load_texture("pixel_channel", img, egui::TextureOptions::NEAREST);
                    pe.panels.chan = Some((Thumb { tex, rev }, c));
                }
            }
        }
        if let Some((t, _)) = &pe.panels.chan {
            painter.image(t.tex.id(), pic, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        }
    } else {
        pe.panels.chan = None;
    }
    let prefs = pe.panels.prefs.clone();
    // The pixel grid once the pixels are big.
    if prefs.pixel_grid && ws.zoom >= 8.0 && shown.is_positive() {
        let st = Stroke::new(1.0, Color32::from_black_alpha(40));
        let a = ws.to_px(area, shown.min);
        let b = ws.to_px(area, shown.max);
        for x in (a.0.floor().max(0.0) as u32)..=(b.0.ceil().min(w as f32) as u32) {
            let sx = ws.to_screen(area, x as f32, 0.0).x;
            painter.vline(sx, shown.y_range(), st);
        }
        for y in (a.1.floor().max(0.0) as u32)..=(b.1.ceil().min(h as f32) as u32) {
            let sy = ws.to_screen(area, 0.0, y as f32).y;
            painter.hline(shown.x_range(), sy, st);
        }
    }
    // The grid.
    if prefs.grid && shown.is_positive() {
        let mut step = prefs.grid_step.max(1) as f32;
        while step * ws.zoom < 4.0 {
            step *= 2.0;
        }
        let st = Stroke::new(1.0, Color32::from_rgba_unmultiplied(0x40, 0x80, 0xFF, 110));
        let mut x = 0.0;
        while x <= w as f32 {
            let sx = ws.to_screen(area, x, 0.0).x;
            if sx >= shown.left() - 1.0 && sx <= shown.right() + 1.0 {
                painter.vline(sx, shown.y_range(), st);
            }
            x += step;
        }
        let mut y = 0.0;
        while y <= h as f32 {
            let sy = ws.to_screen(area, 0.0, y).y;
            if sy >= shown.top() - 1.0 && sy <= shown.bottom() + 1.0 {
                painter.hline(shown.x_range(), sy, st);
            }
            y += step;
        }
    }
    // The guides.
    if prefs.guides {
        let st = Stroke::new(1.0, Color32::from_rgb(0x00, 0xB4, 0xFF));
        for g in &pe.panels.guides {
            let s = ws.to_screen(area, g.at, g.at);
            if g.upright {
                painter.vline(s.x, area.y_range(), st);
            } else {
                painter.hline(area.x_range(), s.y, st);
            }
        }
    }
    if !prefs.rulers {
        return;
    }
    // The rulers along the top and the left, marked in picture pixels;
    // a drag from one puts a guide.
    let rs = ruler_size();
    let top = Rect::from_min_max(Pos2::new(area.left(), full.top()), Pos2::new(area.right(), area.top()));
    let left = Rect::from_min_max(Pos2::new(full.left(), area.top()), Pos2::new(area.left(), area.bottom()));
    let corner = Rect::from_min_max(full.min, Pos2::new(area.left(), area.top()));
    let p = ui.painter();
    for r in [top, left, corner] {
        p.rect_filled(r, 0.0, Tokens::ruler_bg());
    }
    p.hline(top.x_range(), top.bottom() - 0.5, Stroke::new(1.0, Tokens::border()));
    p.vline(left.right() - 0.5, left.y_range(), Stroke::new(1.0, Tokens::border()));
    let step = tick_step(ws.zoom, 60.0);
    let tick = Stroke::new(1.0, Tokens::ruler_tick());
    let font = egui::FontId::proportional(9.0);
    let a = ws.to_px(area, area.min);
    let b = ws.to_px(area, area.max);
    let sub = step / 10.0;
    let marks = |from: f32, to: f32| {
        let first = (from / sub).floor() as i64;
        let last = (to / sub).ceil() as i64;
        (first..=last).map(move |k| (k, k as f32 * sub))
    };
    let tp = ui.painter_at(top);
    for (k, x) in marks(a.0, b.0) {
        let sx = ws.to_screen(area, x, 0.0).x;
        let len = if k % 10 == 0 { rs * 0.8 } else if k % 5 == 0 { rs * 0.45 } else { rs * 0.25 };
        tp.vline(sx, (top.bottom() - len)..=top.bottom(), tick);
        if k % 10 == 0 {
            tp.text(Pos2::new(sx + 2.0, top.top() + 1.0), egui::Align2::LEFT_TOP, format!("{}", x.round() as i64), font.clone(), Tokens::ruler_label());
        }
    }
    let lp = ui.painter_at(left);
    for (k, y) in marks(a.1, b.1) {
        let sy = ws.to_screen(area, 0.0, y).y;
        let len = if k % 10 == 0 { rs * 0.8 } else if k % 5 == 0 { rs * 0.45 } else { rs * 0.25 };
        lp.hline((left.right() - len)..=left.right(), sy, tick);
        if k % 10 == 0 {
            let galley = lp.layout_no_wrap(format!("{}", y.round() as i64), font.clone(), Tokens::ruler_label());
            let at = Pos2::new(left.left() + 1.0, sy + 2.0 + galley.size().x);
            lp.add(egui::epaint::TextShape::new(at, galley, Tokens::ruler_label()).with_angle(-std::f32::consts::FRAC_PI_2));
        }
    }
    // Where the pointer is, on both rulers.
    if let Some((x, y)) = pe.pointer_px {
        let s = ws.to_screen(area, x, y);
        let m = Stroke::new(1.0, Tokens::ruler_marker());
        tp.vline(s.x, top.y_range(), m);
        lp.hline(left.x_range(), s.y, m);
    }
    for (r, upright, salt) in [(top, false, "pixel_ruler_top"), (left, true, "pixel_ruler_left")] {
        let resp = ui.interact(r, ui.id().with(salt), Sense::drag());
        if resp.drag_started() {
            pe.panels.guides.push(Guide { upright, at: -1.0e6 });
            pe.panels.drag_guide = Some(pe.panels.guides.len() - 1);
        }
        if resp.dragged() {
            if let (Some(i), Some(q)) = (pe.panels.drag_guide, resp.interact_pointer_pos()) {
                let (x, y) = ws.to_px(area, q);
                if let Some(g) = pe.panels.guides.get_mut(i) {
                    g.at = if g.upright { x.round() } else { y.round() };
                }
            }
        }
        if resp.drag_stopped() {
            if let (Some(i), Some(q)) = (pe.panels.drag_guide, resp.interact_pointer_pos()) {
                if !area.contains(q) && i < pe.panels.guides.len() {
                    pe.panels.guides.remove(i);
                }
            }
            pe.panels.drag_guide = None;
            pe.panels.prefs.guides = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn app_with_picture() -> (crate::app::App, tracedraw_core::ShapeId) {
        let mut app = crate::app::App::headless();
        let img = RgbaImage::from_pixel(40, 30, Rgba([200, 60, 60, 255]));
        let png = crate::bitmap_fx::encode(&img).expect("png");
        let id = app
            .new_shape(tracedraw_core::ShapeKind::Bitmap {
                rect: tracedraw_core::geometry::Rect::new(10.0, 10.0, 50.0, 40.0),
                width_px: 40,
                height_px: 30,
                png: png.into(),
                fx: None,
            })
            .expect("a layer");
        (app, id)
    }

    #[test]
    fn protected_channels_stay_as_they_were() {
        let before = PixelImage::new(RgbaImage::from_pixel(4, 4, Rgba([10, 20, 30, 255])));
        let mut pi = before.clone();
        for p in pi.img.pixels_mut() {
            *p = Rgba([200, 200, 200, 100]);
        }
        keep_channels([true, false, false, true], &before, &mut pi, Some([0, 0, 2, 4]));
        assert_eq!(pi.img.get_pixel(0, 0).0, [10, 200, 200, 255]);
        // Outside the box nothing is put back.
        assert_eq!(pi.img.get_pixel(3, 3).0, [200, 200, 200, 100]);
    }

    #[test]
    fn the_ruler_marks_are_round_and_far_enough_apart() {
        assert_eq!(tick_step(1.0, 60.0), 100.0);
        assert_eq!(tick_step(10.0, 60.0), 10.0);
        assert_eq!(tick_step(0.1, 60.0), 1000.0);
        assert_eq!(tick_step(0.5, 60.0), 200.0);
    }

    #[test]
    fn hex_codes_read_back() {
        assert_eq!(parse_hex("#FF8000"), Some([255, 128, 0, 255]));
        assert_eq!(parse_hex("ff8000"), Some([255, 128, 0, 255]));
        assert_eq!(parse_hex("#F80"), None);
        assert_eq!(hex([255, 128, 0, 255]), "#FF8000");
        let (h, s, b) = hsb([255, 0, 0, 255]);
        assert_eq!((h.round(), s.round(), b.round()), (0.0, 100.0, 100.0));
    }

    #[test]
    fn a_point_near_a_guide_snaps_to_it() {
        let (mut app, id) = app_with_picture();
        assert!(app.edit_bitmap_inside(id));
        let pe = app.pixel_edit.as_mut().unwrap();
        pe.ws.zoom = 1.0;
        pe.panels.guides.push(Guide { upright: true, at: 10.0 });
        assert_eq!(snap(pe, (13.0, 5.0)), (10.0, 5.0));
        assert_eq!(snap(pe, (30.0, 5.0)), (30.0, 5.0));
        pe.panels.prefs.snap_guides = false;
        assert_eq!(snap(pe, (13.0, 5.0)), (13.0, 5.0));
    }

    #[test]
    fn a_snapshot_comes_back_and_the_history_jumps() {
        let (mut app, id) = app_with_picture();
        assert!(app.edit_bitmap_inside(id));
        let pe = app.pixel_edit.as_mut().unwrap();
        let first = pe.pi.img.clone();
        pe.take_snapshot();
        for k in 0..3u8 {
            pe.panels.next_label = Some(format!("paint {k}"));
            pe.apply(false, |pi| {
                pi.img.put_pixel(0, 0, Rgba([k, k, k, 255]));
                Some([0, 0, 1, 1])
            });
        }
        pe.panels.next_label = None;
        assert_eq!(pe.history.labels().0, vec!["paint 0", "paint 1", "paint 2"]);
        pe.go_to_step(1);
        assert_eq!(pe.pi.img.get_pixel(0, 0).0, [0, 0, 0, 255]);
        assert_eq!(pe.history.labels().1, vec!["paint 1", "paint 2"]);
        pe.go_to_step(3);
        assert_eq!(pe.pi.img.get_pixel(0, 0).0, [2, 2, 2, 255]);
        pe.restore_snapshot(0);
        assert_eq!(pe.pi.img, first);
        // One undo step takes the snapshot back away.
        pe.undo();
        assert_eq!(pe.pi.img.get_pixel(0, 0).0, [2, 2, 2, 255]);
        // The Restore brush can paint the snapshot back.
        pe.panels.brush_source = Some(0);
        let (img, at) = pe.panels.brush_image(&pe.pi).unwrap();
        assert_eq!(*img, first);
        assert_eq!(at, pe.pi.origin);
    }
}
