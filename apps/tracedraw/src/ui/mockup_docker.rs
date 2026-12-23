//! The Mockup docker (Effects > Mockup): where the background comes from
//! (a ready product photo, an object of the drawing, a picture file or a
//! saved template), a live picture of the mockup with the print areas on
//! it whose corners drag, the print areas' list and their shape (wrap,
//! arc, bulge), how the design lies on the active one (fit, size, place,
//! turn) and how it looks (merge mode, opacity, light, shading, folds,
//! grain, clip), a full-width Apply, saving the setup as a template, and
//! the approval picture's format, size, caption and Export.

use crate::app::App;
use crate::i18n::tr;
use crate::mockup::{
    self, saved, AreaShape, Blend, Clip, Fit, Format, Light, MockupSettings, Source, FILE_PHOTO, OWN_PHOTO, SAVED,
    TEMPLATES,
};
use crate::theme::Tokens;
use crate::ui::btn_icons::{Ib, IconUi};
use crate::ui::docker_form::{row, section};
use crate::ui::tips::RichTip;
use egui::{Color32, Sense, Stroke, TextureHandle, Ui, Vec2};
use std::collections::HashMap;
use std::sync::Arc;

/// Pictures made once, by a key naming what they show.
type Textures = Arc<HashMap<String, TextureHandle>>;

fn cached(ui: &Ui, key: &str, make: impl FnOnce() -> Option<image::RgbaImage>) -> Option<TextureHandle> {
    let id = egui::Id::new("mockup_textures");
    let have: Option<Textures> = ui.ctx().data(|d| d.get_temp(id));
    if let Some(t) = have.as_ref().and_then(|m| m.get(key)) {
        return Some(t.clone());
    }
    let img = make()?;
    let tex = texture(ui, key, &img);
    let mut map = have.map(|m| (*m).clone()).unwrap_or_default();
    if map.len() > 96 {
        map.clear();
    }
    map.insert(key.to_string(), tex.clone());
    ui.ctx().data_mut(|d| d.insert_temp(id, Arc::new(map)));
    Some(tex)
}

fn texture(ui: &Ui, name: &str, img: &image::RgbaImage) -> TextureHandle {
    let color = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
    ui.ctx()
        .load_texture(format!("mockup_{name}"), color, egui::TextureOptions::LINEAR)
}

/// A ready product's photo `w` pixels wide.
fn thumb(ui: &Ui, id: &str, w: u32) -> Option<TextureHandle> {
    let t = mockup::template(id)?;
    cached(ui, &format!("{id}@{w}"), || Some(mockup::photo(t, w)))
}

/// A saved template's picture, small.
fn saved_thumb(ui: &Ui, t: &saved::SavedTemplate) -> Option<TextureHandle> {
    cached(ui, &format!("saved:{}:{}", t.name, t.png.len()), || {
        let img = image::load_from_memory(&t.png).ok()?;
        Some(img.thumbnail(200, 150).to_rgba8())
    })
}

const FULL_UV: egui::Rect = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));

/// One background to pick: its picture, framed when chosen.
fn tile(ui: &mut Ui, chosen: bool, tex: Option<TextureHandle>, name: &str, size: Vec2) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    let painter = ui.painter_at(r);
    painter.rect_filled(r, 2.0, Tokens::field());
    if let Some(tex) = tex {
        // Kept in proportion inside the tile.
        let [w, h] = tex.size_vec2().into();
        let k = (r.width() / w).min(r.height() / h);
        let shown = egui::Rect::from_center_size(r.center(), Vec2::new(w * k, h * k));
        painter.image(tex.id(), shown, FULL_UV, Color32::WHITE);
    }
    painter.rect_stroke(
        r,
        2.0,
        if chosen {
            Stroke::new(2.0, Tokens::selected_row_line())
        } else {
            Stroke::new(1.0, Tokens::border())
        },
        egui::StrokeKind::Inside,
    );
    resp.rich_tip(name)
}

/// The background's own picture for the preview, made again when what
/// it shows changes.
fn background_texture(app: &App, ui: &Ui, width: u32) -> Option<(TextureHandle, f32)> {
    let s = &app.mockup;
    if let Some(t) = mockup::template(&s.template) {
        let tex = thumb(ui, t.id, width)?;
        return Some((tex, crate::mockup_photos::REF_W / crate::mockup_photos::REF_H));
    }
    let key = format!(
        "bg:{}:{}:{:?}:{:?}:{:?}:{}",
        width,
        s.template,
        s.background,
        s.file.as_ref().map(|f| (f.name.clone(), f.png.len())),
        app.selection,
        app.engine.revision()
    );
    let mut aspect = 1.0;
    let tex = cached(ui, &key, || {
        let (img, rect) = app.mockup_background_preview(s, width)?;
        aspect = (rect.width() / rect.height()) as f32;
        Some(img)
    })?;
    let [w, h] = tex.size_vec2().into();
    if aspect == 1.0 && h > 0.0 {
        aspect = w / h;
    }
    Some((tex, aspect))
}

/// The live picture of the mockup as it will be, made again a moment
/// after the settings, the selection or the drawing change.
#[derive(Clone, Default)]
struct Live {
    key: String,
    tex: Option<TextureHandle>,
    waiting: String,
    since: f64,
}

fn live_texture(app: &mut App, ui: &Ui, width: u32) -> Option<TextureHandle> {
    let s = app.mockup.clone();
    if !s.live || app.selection.is_empty() {
        return None;
    }
    let id = egui::Id::new("mockup_live");
    let mut live: Live = ui.ctx().data(|d| d.get_temp(id)).unwrap_or_default();
    let key = format!(
        "{:?}|{:?}|{:?}|{:?}|{}|{:?}|{}|{}",
        s.template,
        s.background,
        s.file.as_ref().map(|f| f.png.len()),
        s.areas,
        s.one_per_area,
        app.selection,
        app.engine.revision(),
        width
    );
    if live.key != key {
        let now = ui.input(|i| i.time);
        if live.waiting != key {
            live.waiting = key.clone();
            live.since = now;
        }
        let dragging = ui.ctx().dragged_id().is_some();
        if now - live.since >= 0.15 && !dragging {
            live.tex = app.mockup_preview(&s, width).map(|(img, _)| texture(ui, "live", &img));
            live.key = key;
        } else {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(160));
        }
    }
    let tex = live.tex.clone();
    ui.ctx().data_mut(|d| d.insert_temp(id, live));
    tex
}

/// How the preview is zoomed: the zoom (1 shows the whole background)
/// and the point of the background at the middle of the preview, as
/// fractions of its width and height (#5150).
#[derive(Clone, Copy, Debug, PartialEq)]
struct PreviewView {
    zoom: f32,
    center: Vec2,
}

impl Default for PreviewView {
    fn default() -> Self {
        PreviewView {
            zoom: 1.0,
            center: Vec2::splat(0.5),
        }
    }
}

/// The most the preview zooms in.
const PREVIEW_ZOOM_MAX: f32 = 16.0;

impl PreviewView {
    /// Zoomed to `zoom`, the point `at` (fractions of the background)
    /// staying where it is in the preview.
    fn zoomed_about(self, zoom: f32, at: Vec2) -> Self {
        let zoom = zoom.clamp(1.0, PREVIEW_ZOOM_MAX);
        let k = self.zoom / zoom;
        PreviewView {
            zoom,
            center: at + (self.center - at) * k,
        }
        .kept_in()
    }

    /// The middle kept where the background still fills the preview.
    fn kept_in(self) -> Self {
        let half = 0.5 / self.zoom;
        PreviewView {
            zoom: self.zoom,
            center: Vec2::new(
                self.center.x.clamp(half, 1.0 - half),
                self.center.y.clamp(half, 1.0 - half),
            ),
        }
    }

    /// Where the whole background lies for a preview over `frame`.
    fn content(self, frame: egui::Rect) -> egui::Rect {
        let size = frame.size() * self.zoom;
        egui::Rect::from_min_size(frame.center() - self.center * size, size)
    }
}

/// A picture width for a preview `px` pixels wide: a few steps, so the
/// pictures are not made again for every notch of the wheel.
fn picture_width(px: f32) -> u32 {
    match px {
        p if p <= 480.0 => 480,
        p if p <= 960.0 => 960,
        _ => 1920,
    }
}

/// The background larger with the mockup drawn on it, every print area's
/// outline, and the active one's corners to drag (the area itself drags
/// whole; a click picks another area). The wheel zooms about the pointer
/// (up to 16 times), a drag on the background (or with the right or
/// middle button anywhere) moves the zoomed view, a double-click fits it
/// again, and Shift moves a corner a fifth as far for fine placing
/// (#5150). `max` is the largest size the preview takes.
fn preview(ui: &mut Ui, app: &mut App, max: Vec2) {
    let vid = ui.id().with("mockup_view");
    let mut v: PreviewView = ui.ctx().data(|d| d.get_temp(vid)).unwrap_or_default();
    let ppp = ui.ctx().pixels_per_point();
    let want = picture_width(max.x * v.zoom * ppp);
    let Some((bg, aspect)) = background_texture(app, ui, want) else {
        let w = ui.available_width().clamp(120.0, 300.0);
        let (r, _) = ui.allocate_exact_size(Vec2::new(w, w * 0.5), Sense::hover());
        ui.painter_at(r).rect_filled(r, 2.0, Tokens::field());
        ui.painter_at(r).text(
            r.center(),
            egui::Align2::CENTER_CENTER,
            tr(match app.mockup.source() {
                Source::Object => "docker.mockup_no_object",
                _ => "docker.mockup_no_picture",
            }),
            egui::FontId::proportional(11.0),
            Tokens::text_dim(),
        );
        return;
    };
    let avail = ui.available_width().clamp(120.0, max.x);
    let mut w = avail;
    let mut h = w / aspect.max(0.05);
    if h > max.y {
        h = max.y;
        w = h * aspect;
    }
    let (frame, back) = ui.allocate_exact_size(Vec2::new(avail, h), Sense::click_and_drag());
    let frame = egui::Rect::from_center_size(frame.center(), Vec2::new(w, h));
    // The wheel (or a pinch) zooms about the pointer, keeping the point
    // under it.
    if let Some(pos) = ui.ctx().pointer_hover_pos().filter(|p| frame.contains(*p) && ui.rect_contains_pointer(frame)) {
        let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
        let f = if pinch != 1.0 {
            pinch
        } else if scroll != 0.0 {
            (scroll / 120.0).exp2()
        } else {
            1.0
        };
        if f != 1.0 {
            let r = v.content(frame);
            let at = (pos - r.min) / r.size();
            let was = v;
            v = v.zoomed_about(v.zoom * f, at);
            // The docker does not scroll under it while the wheel zooms;
            // past the whole background it scrolls as before.
            if v != was {
                ui.input_mut(|i| i.smooth_scroll_delta = Vec2::ZERO);
            }
        }
    }
    // A drag on the background (or with the right or middle button
    // anywhere on the preview) moves the zoomed view.
    let panning = ui.input(|i| i.pointer.secondary_down() || i.pointer.middle_down());
    if back.dragged() || (panning && ui.rect_contains_pointer(frame)) {
        let d = if back.dragged() {
            back.drag_delta()
        } else {
            ui.input(|i| i.pointer.delta())
        };
        if d != Vec2::ZERO && v.zoom > 1.0 {
            let size = frame.size() * v.zoom;
            v.center -= d / size;
            v = v.kept_in();
        }
    }
    if back.double_clicked() {
        v = PreviewView::default();
    }
    if v.zoom > 1.0 && back.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }
    let r = v.content(frame);
    let live = live_texture(app, ui, want);
    let painter = ui.painter_at(frame);
    painter.image(live.as_ref().unwrap_or(&bg).id(), r, FULL_UV, Color32::WHITE);
    let handles = ui.painter_at(frame.expand(6.0));
    handles.rect_stroke(frame, 0.0, Stroke::new(1.0, Tokens::border()), egui::StrokeKind::Outside);
    let to = |(x, y): (f32, f32)| {
        egui::pos2(
            r.left() + x / crate::mockup_photos::REF_W * r.width(),
            r.top() + y / crate::mockup_photos::REF_H * r.height(),
        )
    };
    // Shift held: a corner or an area moves a fifth as far as the
    // pointer, for fine placing.
    let fine = if ui.input(|i| i.modifiers.shift) { 0.2 } else { 1.0 };
    let s = app.mockup.clone();
    let areas = s.areas();
    let active = s.active.min(areas.len() - 1);
    // Every area: its outline, a click picks it, the active one drags.
    for (i, area) in areas.iter().enumerate() {
        let ring: Vec<egui::Pos2> = s.surface(area).ring(12).into_iter().map(to).collect();
        let bb = egui::Rect::from_points(&ring).intersect(frame);
        let on = i == active;
        painter.add(egui::Shape::closed_line(
            ring.clone(),
            Stroke::new(if on { 2.5 } else { 2.0 }, Color32::from_black_alpha(90)),
        ));
        painter.add(egui::Shape::closed_line(
            ring,
            Stroke::new(
                if on { 1.4 } else { 1.0 },
                if on { Tokens::selected_row_line() } else { Color32::from_white_alpha(170) },
            ),
        ));
        if bb.width() > 1.0 && bb.height() > 1.0 {
            let resp = ui
                .interact(bb, ui.id().with(("mockup_area", i)), Sense::click_and_drag())
                .rich_tip(crate::ui::tips::keyed("docker.mockup_area_drag"));
            if resp.clicked() || resp.drag_started() {
                app.mockup.active = i;
            }
            if resp.double_clicked() {
                v = PreviewView::default();
            }
            if on && resp.dragged() {
                let d = resp.drag_delta() * fine;
                let (dx, dy) = (d.x / r.width(), d.y / r.height());
                move_corners(&mut app.mockup, |_, (x, y)| (x + dx, y + dy));
            }
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Move);
            }
        }
        if areas.len() > 1 {
            let c = to(s.surface(area).at(0.5, 0.5));
            painter.text(
                c,
                egui::Align2::CENTER_CENTER,
                (i + 1).to_string(),
                egui::FontId::proportional(12.0),
                if on { Tokens::selected_row_line() } else { Color32::WHITE },
            );
        }
    }
    // The active area's corners: those inside the zoomed view.
    let area = &areas[active];
    if let AreaShape::Quad { corners, .. } = s.quad_of(area) {
        for (k, c) in corners.iter().enumerate() {
            let p = egui::pos2(r.left() + c.0 * r.width(), r.top() + c.1 * r.height());
            if !frame.expand(4.0).contains(p) {
                continue;
            }
            let hr = egui::Rect::from_center_size(p, Vec2::splat(9.0));
            let resp = ui
                .interact(hr, ui.id().with(("mockup_corner", k)), Sense::drag())
                .rich_tip(crate::ui::tips::keyed("docker.mockup_corner_drag"));
            let hot = resp.hovered() || resp.dragged();
            handles.rect_filled(hr, 1.0, if hot { Tokens::selected_row_line() } else { Color32::WHITE });
            handles.rect_stroke(hr, 1.0, Stroke::new(1.0, Color32::from_black_alpha(180)), egui::StrokeKind::Inside);
            if hot {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
            }
            if resp.dragged() {
                let d = resp.drag_delta() * fine;
                let (dx, dy) = (d.x / r.width(), d.y / r.height());
                move_corners(&mut app.mockup, |j, (x, y)| if j == k { (x + dx, y + dy) } else { (x, y) });
            }
        }
    }
    ui.ctx().data_mut(|d| d.insert_temp(vid, v));
}

/// The preview's zoom buttons: zoom in, zoom out, fit, and the larger
/// preview in a window of its own (#5150).
fn preview_zoom_row(ui: &mut Ui, view_of: egui::Id, big: &mut bool) {
    ui.horizontal_wrapped(|ui| {
        let vid = view_of.with("mockup_view");
        let mut v: PreviewView = ui.ctx().data(|d| d.get_temp(vid)).unwrap_or_default();
        let before = v;
        if ui
            .add(Ib::with_text("docker.mockup_zoom_in", "").small())
            .rich_tip(crate::ui::tips::keyed("docker.mockup_zoom_in"))
            .clicked()
        {
            v = v.zoomed_about(v.zoom * 2.0, v.center);
        }
        if ui
            .add(Ib::with_text("docker.mockup_zoom_out", "").small())
            .rich_tip(crate::ui::tips::keyed("docker.mockup_zoom_out"))
            .clicked()
        {
            v = v.zoomed_about(v.zoom / 2.0, v.center);
        }
        if ui
            .add(Ib::with_text("docker.mockup_zoom_fit", "").small())
            .rich_tip(crate::ui::tips::keyed("docker.mockup_zoom_fit"))
            .clicked()
        {
            v = PreviewView::default();
        }
        ui.label(egui::RichText::new(format!("{:.0}%", v.zoom * 100.0)).small().color(Tokens::text_dim()));
        if ui
            .add(Ib::selectable(*big, "docker.mockup_enlarge"))
            .rich_tip(crate::ui::tips::keyed("docker.mockup_enlarge"))
            .clicked()
        {
            *big = !*big;
        }
        if v != before {
            ui.ctx().data_mut(|d| d.insert_temp(vid, v));
        }
    });
}

/// The preview in a window of its own, as large as the screen allows,
/// for placing corners on a small part of a product photo (#5150).
fn big_preview(ctx: &egui::Context, app: &mut App) {
    let id = egui::Id::new("mockup_big_preview");
    let mut open: bool = ctx.data(|d| d.get_temp(id)).unwrap_or(false);
    if !open {
        return;
    }
    let screen = ctx.content_rect();
    let max = Vec2::new((screen.width() - 80.0).max(320.0), (screen.height() - 160.0).max(240.0));
    egui::Window::new(tr("docker.mockup_enlarge"))
        .id(id.with("window"))
        .open(&mut open)
        .resizable(true)
        .default_size(Vec2::new(max.x.min(1000.0), max.y.min(760.0)))
        .show(ctx, |ui| {
            let mut big = true;
            preview_zoom_row(ui, ui.id(), &mut big);
            let room = ui.available_size().max(Vec2::new(320.0, 240.0));
            preview(ui, app, room);
            if !big {
                ui.ctx().data_mut(|d| d.insert_temp(id, false));
            }
        });
    let still: bool = ctx.data(|d| d.get_temp(id)).unwrap_or(false);
    ctx.data_mut(|d| d.insert_temp(id, open && still));
}

/// The active area turned into four corners, each moved by `f` (index,
/// corner), kept a little way round the background.
fn move_corners(s: &mut MockupSettings, f: impl Fn(usize, (f32, f32)) -> (f32, f32)) {
    let area = s.area_mut().clone();
    let AreaShape::Quad {
        corners,
        bulge,
        wrap,
        arc,
    } = s.quad_of(&area)
    else {
        return;
    };
    let mut n = corners;
    for (j, c) in n.iter_mut().enumerate() {
        let (x, y) = f(j, *c);
        *c = (x.clamp(-0.5, 1.5), y.clamp(-0.5, 1.5));
    }
    s.area_mut().shape = AreaShape::Quad {
        corners: n,
        bulge,
        wrap,
        arc,
    };
}

/// A percentage field over a fraction.
fn percent(ui: &mut Ui, v: &mut f64, lo: f64, hi: f64, key: &str) -> bool {
    let mut p = *v * 100.0;
    let changed = ui
        .add(
            crate::ui::field::NumField::new(&mut p)
                .range(lo..=hi)
                .speed(1.0)
                .max_decimals(0)
                .suffix(" %"),
        )
        .rich_tip(crate::ui::tips::keyed(key))
        .changed();
    if changed {
        *v = p / 100.0;
    }
    changed
}

/// A drop-down of `items` named by `name`.
fn choice<T: Copy + PartialEq>(ui: &mut Ui, salt: &str, v: &mut T, items: &[T], name: impl Fn(T) -> String, tip: &str) {
    crate::ui::keynav::ComboBox::from_id_salt(salt)
        .selected_text(name(*v))
        .width(ui.available_width().clamp(120.0, 190.0))
        .height(320.0)
        .show_ui(ui, |ui| {
            for it in items {
                ui.selectable_value(v, *it, name(*it));
            }
        })
        .response
        .rich_tip(crate::ui::tips::keyed(tip));
}

/// The shape of the active area: wrap, arc and bulge (the product's own
/// area becomes four corners when one changes).
fn area_shape(ui: &mut Ui, s: &mut MockupSettings) {
    let area = s.area_mut().clone();
    let AreaShape::Quad {
        corners,
        mut bulge,
        mut wrap,
        mut arc,
    } = s.quad_of(&area)
    else {
        return;
    };
    let mut changed = false;
    row(ui, &tr("docker.mockup_wrap"), |ui| {
        changed |= ui
            .add(
                crate::ui::field::NumField::new(&mut wrap)
                    .range(0.0..=179.0)
                    .speed(1.0)
                    .max_decimals(0)
                    .suffix("°"),
            )
            .rich_tip(crate::ui::tips::keyed("docker.mockup_wrap"))
            .changed();
    });
    let mut a = f64::from(arc);
    row(ui, &tr("docker.mockup_arc"), |ui| {
        if percent(ui, &mut a, -50.0, 50.0, "docker.mockup_arc") {
            arc = a as f32;
            changed = true;
        }
    });
    let mut b = f64::from(bulge);
    row(ui, &tr("docker.mockup_bulge"), |ui| {
        if percent(ui, &mut b, -30.0, 30.0, "docker.mockup_bulge") {
            bulge = b as f32;
            changed = true;
        }
    });
    if changed {
        s.area_mut().shape = AreaShape::Quad {
            corners,
            bulge,
            wrap,
            arc,
        };
    }
}

pub fn mockup(app: &mut App, ui: &mut Ui) {
    ui.spacing_mut().slider_width = 110.0;
    // A mockup selected brings its own settings back.
    let last = egui::Id::new("mockup_last_selected");
    let sel = app.selected_mockup();
    if ui.ctx().data(|d| d.get_temp::<Option<tracedraw_core::ShapeId>>(last)) != Some(sel) {
        ui.ctx().data_mut(|d| d.insert_temp(last, sel));
        if let Some(id) = sel {
            if let Some(s) = app.mockup_settings_of(id, &app.mockup) {
                app.mockup = s;
            }
        }
    }
    ui.label(egui::RichText::new(tr("docker.mockup_hint")).small().color(Tokens::text_dim()));

    // The background.
    section(ui, Some(&tr("docker.mockup_background")));
    let source = app.mockup.source();
    ui.horizontal_wrapped(|ui| {
        for (src, key) in [
            (Source::Product, "docker.mockup_src_product"),
            (Source::Object, "docker.mockup_src_object"),
            (Source::File, "docker.mockup_src_file"),
        ] {
            let r = ui
                .iselectable(source == src, key)
                .rich_tip(crate::ui::tips::pair(key, &format!("{key}_desc")));
            if r.clicked() && source != src {
                let s = &mut app.mockup;
                match src {
                    Source::Product => {
                        s.template = TEMPLATES[0].id.into();
                        for a in &mut s.areas {
                            a.shape = AreaShape::Product;
                        }
                        s.areas.truncate(1);
                    }
                    Source::Object => s.template = OWN_PHOTO.into(),
                    Source::File => s.template = FILE_PHOTO.into(),
                }
                s.active = 0;
            }
        }
    });
    match source {
        Source::Product => products(ui, app),
        Source::Object => {
            let name = app
                .mockup
                .background
                .and_then(|id| app.doc().find_shape(id))
                .map(|s| s.name.clone().unwrap_or_else(|| tr("mockup.object")));
            ui.label(
                egui::RichText::new(name.unwrap_or_else(|| tr("docker.mockup_object_auto")))
                    .small()
                    .color(Tokens::text_dim()),
            );
            let tip = crate::ui::tips::pair("docker.mockup_use_selected", "docker.mockup_use_selected_desc");
            if crate::ui::docker_form::wide_button(ui, "docker.mockup_use_selected", app.selection.len() == 1, &tip) {
                app.choose_mockup_background();
            }
        }
        Source::File => {
            let name = app.mockup.file.as_ref().map(|f| f.name.clone()).filter(|n| !n.is_empty());
            if let Some(n) = name {
                ui.label(egui::RichText::new(n).small().color(Tokens::text_dim()));
            }
            let tip = crate::ui::tips::pair("docker.mockup_open_picture", "docker.mockup_open_picture_desc");
            if crate::ui::docker_form::wide_button(ui, "docker.mockup_open_picture", true, &tip) {
                app.open_mockup_picture();
            }
            saved_tiles(ui, app);
        }
    }
    ui.add_space(4.0);
    preview(ui, app, Vec2::new(320.0, 340.0));
    {
        let id = egui::Id::new("mockup_big_preview");
        let mut big: bool = ui.ctx().data(|d| d.get_temp(id)).unwrap_or(false);
        preview_zoom_row(ui, ui.id(), &mut big);
        ui.ctx().data_mut(|d| d.insert_temp(id, big));
        big_preview(ui.ctx(), app);
    }
    ui.checkbox(&mut app.mockup.live, tr("docker.mockup_live"))
        .rich_tip(crate::ui::tips::keyed("docker.mockup_live"));

    // The print areas.
    section(ui, Some(&tr("docker.mockup_areas")));
    let n = app.mockup.areas().len();
    if app.mockup.areas.is_empty() {
        app.mockup.areas.push(Default::default());
    }
    ui.horizontal_wrapped(|ui| {
        for i in 0..n {
            let label = crate::i18n::trf("docker.mockup_area_n", &[("n", &(i + 1).to_string())]);
            if ui
                .selectable_label(app.mockup.active == i, label)
                .rich_tip(crate::ui::tips::keyed("docker.mockup_areas"))
                .clicked()
            {
                app.mockup.active = i;
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        if ui
            .ibutton("docker.mockup_area_add")
            .rich_tip(crate::ui::tips::keyed("docker.mockup_area_add"))
            .clicked()
        {
            let s = &mut app.mockup;
            let mut a = s.area_mut().clone();
            // A copy beside the active one, a little lower and right.
            if let AreaShape::Quad {
                corners,
                bulge,
                wrap,
                arc,
            } = s.quad_of(&a)
            {
                a.shape = AreaShape::Quad {
                    corners: corners.map(|(x, y)| (x + 0.05, y + 0.05)),
                    bulge,
                    wrap,
                    arc,
                };
            }
            s.areas.push(a);
            s.active = s.areas.len() - 1;
        }
        if ui
            .add_enabled(n > 1, Ib::new("docker.mockup_area_remove"))
            .rich_tip(crate::ui::tips::keyed("docker.mockup_area_remove"))
            .clicked()
        {
            let s = &mut app.mockup;
            let i = s.active.min(s.areas.len() - 1);
            s.areas.remove(i);
            s.active = i.saturating_sub(1);
        }
        if ui
            .add_enabled(app.selection.len() == 1, Ib::new("docker.mockup_area_from_selection"))
            .rich_tip(crate::ui::tips::keyed("docker.mockup_area_from_selection"))
            .clicked()
        {
            app.mockup_area_from_selection();
        }
        if ui
            .ibutton("docker.mockup_area_reset")
            .rich_tip(crate::ui::tips::keyed("docker.mockup_area_reset"))
            .clicked()
        {
            let s = &mut app.mockup;
            let product = s.source() == Source::Product;
            s.area_mut().shape = if product {
                AreaShape::Product
            } else {
                mockup::default_quad()
            };
        }
    });
    area_shape(ui, &mut app.mockup);
    if n > 1 {
        ui.checkbox(&mut app.mockup.one_per_area, tr("docker.mockup_one_per_area"))
            .rich_tip(crate::ui::tips::keyed("docker.mockup_one_per_area"));
    }

    // How the design lies on the active area.
    section(ui, Some(&tr("docker.mockup_placement")));
    let a = app.mockup.area_mut();
    row(ui, &tr("docker.mockup_fit"), |ui| {
        choice(ui, "mockup_fit", &mut a.fit, &Fit::ALL, |f| tr(f.key()), "docker.mockup_fit");
    });
    row(ui, &tr("docker.mockup_size"), |ui| {
        percent(ui, &mut a.size, 5.0, 200.0, "docker.mockup_size")
    });
    row(ui, &tr("docker.mockup_across"), |ui| {
        percent(ui, &mut a.offset.0, -50.0, 50.0, "docker.mockup_across")
    });
    row(ui, &tr("docker.mockup_down"), |ui| {
        percent(ui, &mut a.offset.1, -50.0, 50.0, "docker.mockup_down")
    });
    row(ui, &tr("docker.mockup_angle"), |ui| {
        ui.add(
            crate::ui::field::NumField::new(&mut a.angle)
                .range(-180.0..=180.0)
                .speed(1.0)
                .max_decimals(1)
                .suffix("°"),
        )
        .rich_tip(crate::ui::tips::keyed("docker.mockup_angle"));
    });

    // How it looks.
    section(ui, Some(&tr("docker.mockup_look")));
    row(ui, &tr("docker.mockup_blend"), |ui| {
        choice(ui, "mockup_blend", &mut a.blend, &Blend::all(), Blend::label, "docker.mockup_blend");
    });
    row(ui, &tr("docker.mockup_opacity"), |ui| {
        percent(ui, &mut a.opacity, 0.0, 100.0, "docker.mockup_opacity")
    });
    // The design in one colour of the user's, beside the opacity (#5377).
    row(ui, &tr("docker.mockup_color"), |ui| {
        let mut on = a.color.is_some();
        if ui
            .checkbox(&mut on, "")
            .rich_tip(crate::ui::tips::keyed("docker.mockup_color"))
            .changed()
        {
            a.color = on.then_some(a.color.unwrap_or(tracedraw_core::Color::BLACK));
        }
        if let Some(c) = &mut a.color {
            crate::ui::color_picker::color_button(ui, c);
        }
    });
    row(ui, &tr("docker.mockup_light"), |ui| {
        choice(ui, "mockup_light", &mut a.light, &Light::ALL, |l| tr(l.key()), "docker.mockup_light");
    });
    row(ui, &tr("docker.mockup_shading"), |ui| {
        percent(ui, &mut a.shading, 0.0, 200.0, "docker.mockup_shading")
    });
    row(ui, &tr("docker.mockup_texture"), |ui| {
        percent(ui, &mut a.texture, 0.0, 300.0, "docker.mockup_texture")
    });
    row(ui, &tr("docker.mockup_grain"), |ui| {
        percent(ui, &mut a.grain, 0.0, 100.0, "docker.mockup_grain")
    });
    row(ui, &tr("docker.mockup_clip"), |ui| {
        choice(ui, "mockup_clip", &mut a.clip, &Clip::ALL, |c| tr(c.key()), "docker.mockup_clip");
    });
    let has = !app.selection.is_empty();
    let tip = crate::ui::tips::pair("docker.apply", "docker.mockup_apply_desc");
    if crate::ui::docker_form::wide_button(ui, "docker.apply", has, &tip) {
        let s = app.mockup.clone();
        app.apply_mockup(&s);
    }

    // Templates.
    section(ui, Some(&tr("docker.mockup_templates")));
    let name_id = egui::Id::new("mockup_template_name");
    let mut name: String = ui.ctx().data(|d| d.get_temp(name_id)).unwrap_or_default();
    row(ui, &tr("docker.mockup_template_name"), |ui| {
        ui.add(egui::TextEdit::singleline(&mut name).desired_width(ui.available_width().min(190.0)))
            .rich_tip(crate::ui::tips::keyed("docker.mockup_template_name"));
    });
    ui.ctx().data_mut(|d| d.insert_temp(name_id, name.clone()));
    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(!name.trim().is_empty(), Ib::new("docker.mockup_template_save"))
            .rich_tip(crate::ui::tips::keyed("docker.mockup_template_save"))
            .clicked()
        {
            app.save_mockup_template(&name);
        }
        if ui
            .ibutton("docker.mockup_template_import")
            .rich_tip(crate::ui::tips::keyed("docker.mockup_template_import"))
            .clicked()
        {
            app.import_mockup_template();
        }
        if ui
            .ibutton("docker.mockup_template_export")
            .rich_tip(crate::ui::tips::keyed("docker.mockup_template_export"))
            .clicked()
        {
            app.export_mockup_template();
        }
    });

    // The approval picture.
    section(ui, Some(&tr("docker.mockup_export_section")));
    let s = &mut app.mockup;
    row(ui, &tr("docker.mockup_format"), |ui| {
        choice(
            ui,
            "mockup_format",
            &mut s.format,
            &[Format::Jpg, Format::Png],
            |f| match f {
                Format::Jpg => "JPG".to_string(),
                Format::Png => "PNG".to_string(),
            },
            "docker.mockup_format",
        );
    });
    row(ui, &tr("docker.mockup_width"), |ui| {
        ui.add(
            crate::ui::field::NumField::new(&mut s.jpeg_width)
                .range(200..=6000)
                .speed(10.0)
                .suffix(" px"),
        )
        .rich_tip(crate::ui::tips::keyed("docker.mockup_width"));
    });
    if s.format == Format::Jpg {
        row(ui, &tr("docker.mockup_quality"), |ui| {
            ui.add(crate::ui::field::NumField::new(&mut s.quality).range(50..=100).speed(1.0))
                .rich_tip(crate::ui::tips::keyed("docker.mockup_quality"));
        });
    }
    row(ui, &tr("docker.mockup_caption"), |ui| {
        ui.add(egui::TextEdit::singleline(&mut s.caption).desired_width(ui.available_width().min(190.0)))
            .rich_tip(crate::ui::tips::keyed("docker.mockup_caption"));
    });
    let tip = crate::ui::tips::keyed("docker.mockup_export");
    if crate::ui::docker_form::wide_button(ui, "docker.mockup_export", has, &tip) {
        let s = app.mockup.clone();
        app.export_mockup_jpeg(&s);
    }
}

/// The tiles' size: as many across as fit.
fn tile_size(ui: &Ui) -> (usize, Vec2) {
    let gap = ui.spacing().item_spacing.x;
    let avail = ui.available_width();
    let across = ((avail + gap) / (64.0 + gap)).floor().clamp(2.0, 6.0) as usize;
    let tw = ((avail + gap) / across as f32 - gap).floor();
    (across, Vec2::new(tw, (tw * 0.75).round()))
}

/// The ready products and the saved templates to pick from.
fn products(ui: &mut Ui, app: &mut App) {
    let (across, size) = tile_size(ui);
    let ids: Vec<(&str, String)> = TEMPLATES.iter().map(|t| (t.id, tr(t.key))).collect();
    for chunk in ids.chunks(across) {
        ui.horizontal(|ui| {
            for (id, name) in chunk {
                let tex = thumb(ui, id, 160);
                if tile(ui, app.mockup.template == *id, tex, name, size).clicked() {
                    let s = &mut app.mockup;
                    s.template = id.to_string();
                    // The product's own print area, the looks kept.
                    let mut a = s.area_mut().clone();
                    a.shape = AreaShape::Product;
                    s.areas = vec![a];
                    s.active = 0;
                }
            }
        });
    }
    let name = mockup::template(&app.mockup.template).map_or_else(String::new, |t| tr(t.key));
    ui.label(egui::RichText::new(name).strong())
        .rich_tip(crate::ui::tips::keyed("docker.mockup_template"));
    saved_tiles(ui, app);
}

/// The user's saved templates (right-click: delete).
fn saved_tiles(ui: &mut Ui, app: &mut App) {
    let list = saved::list();
    if list.is_empty() {
        return;
    }
    ui.label(egui::RichText::new(tr("docker.mockup_saved")).small().color(Tokens::text_dim()));
    let (across, size) = tile_size(ui);
    for chunk in list.chunks(across) {
        ui.horizontal(|ui| {
            for t in chunk {
                let chosen = app.mockup.template.strip_prefix(SAVED) == Some(t.name.as_str());
                let tex = saved_thumb(ui, t);
                let resp = tile(ui, chosen, tex, &t.name, size);
                if resp.clicked() {
                    app.use_saved_mockup(t);
                }
                resp.context_menu(|ui| {
                    if ui.ibutton("docker.mockup_template_delete").clicked() {
                        saved::delete(&t.name);
                        ui.close();
                    }
                });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The panel draws with every background source, a design selected and
    /// a mockup selected, in a narrow and a wide panel, and the live
    /// preview comes once the settings rest.
    #[test]
    fn the_panel_draws_with_every_background_and_a_live_preview() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        let a = app
            .new_shape(tracedraw_core::ShapeKind::Rect {
                rect: tracedraw_core::geometry::Rect::new(20.0, 20.0, 60.0, 60.0),
                radius: 0.0,
                corners: None,
            })
            .expect("square");
        app.select(vec![a]);
        for (template, width) in [("shirt-white", 220.0), (OWN_PHOTO, 320.0), (FILE_PHOTO, 260.0)] {
            app.mockup.template = template.into();
            for frame in 0..3 {
                let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(width, 2000.0));
                let input = egui::RawInput {
                    time: Some(f64::from(frame)),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| {
                    let mut page = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                    mockup(&mut app, &mut page);
                });
                out.textures_delta.clear();
            }
        }
        // Applied on the shirt, the mockup selected brings its settings back.
        app.mockup.template = "mug-white".into();
        let s = app.mockup.clone();
        app.apply_mockup(&s);
        assert!(app.selected_mockup().is_some(), "{}", app.status);
        app.mockup.template = "tote".into();
        let mut out = ctx.run_ui(Default::default(), |ui| mockup(&mut app, ui));
        out.textures_delta.clear();
        assert_eq!(app.mockup.template, "mug-white");
        let live: Option<Live> = ctx.data(|d| d.get_temp(egui::Id::new("mockup_live")));
        assert!(live.is_some_and(|l| l.tex.is_some()), "a live picture was drawn");
    }
}
