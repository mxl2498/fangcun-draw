//! Full-screen preview (F9) and the Page Sorter view.

use crate::ui::btn_icons::IconUi;
use crate::app::App;
use crate::i18n::tr;
use crate::theme::Tokens;
use crate::ui::tips::RichTip;
use egui::Ui;
use tracedraw_core::Command;

/// Capture the editor's center and scale before the window changes size.
/// The larger screen reveals more canvas without moving the editor's view.
pub struct PreviewSession {
    pub(crate) bounds: tracedraw_core::geometry::Rect,
    pub(crate) zoom: f64,
    was_fullscreen: bool,
    /// The page fills the screen (Options > Display > Full-screen
    /// preview, #4239) until the preview is zoomed.
    fit_page: bool,
    /// When the preview opened, to wait for the window to fill the screen.
    started: f64,
    hint_until: f64,
    texture: Option<(PreviewKey, egui::TextureHandle)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PreviewKey {
    width: u32,
    height: u32,
    pixels_per_point: u32,
    document: (u64, u64),
    page: tracedraw_core::PageId,
    font_generation: u64,
    /// The part of the page shown (its edges' bits): zooming keeps the
    /// picture's pixel size, so without it the old picture stayed while
    /// the page sheet under it grew or shrank (#4707).
    area: [u64; 4],
}

pub fn begin(app: &mut App, ctx: &egui::Context, selected_only: bool) {
    if app.preview_session.is_some() {
        return;
    }
    app.zoom_glide.stop();
    app.pan_inertia.stop();
    app.preview_selected_only = selected_only;
    app.preview_session = Some(PreviewSession {
        bounds: preview_bounds(app),
        zoom: f64::from(app.view.zoom),
        was_fullscreen: ctx.input(|i| i.viewport().fullscreen.unwrap_or(false)),
        fit_page: app.settings.preview_fit_page && !selected_only,
        started: ctx.input(|i| i.time),
        hint_until: ctx.input(|i| i.time) + 1.5,
        texture: None,
    });
    app.fullscreen_preview = true;
    ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
}

pub fn end(app: &mut App, ctx: &egui::Context) {
    if let Some(session) = app.preview_session.take() {
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(session.was_fullscreen));
    }
    app.fullscreen_preview = false;
    app.preview_selected_only = false;
}

/// The editor's visible canvas when preview starts. Distant objects do
/// not change its center or scale.
pub fn preview_bounds(app: &App) -> tracedraw_core::geometry::Rect {
    if let Some(session) = &app.preview_session {
        return session.bounds;
    }
    let page = app.page_rect();
    if app.preview_selected_only {
        return app.selection_bounds().unwrap_or(page);
    }
    let bounds = app.view.visible_page_rect(app.canvas_rect);
    if bounds.is_finite() && bounds.width() > 0.0 && bounds.height() > 0.0 {
        bounds
    } else {
        page
    }
}

/// A page's miniature as it is cached for the Pages docker and the page
/// tabs (#2932).
#[derive(Clone)]
struct PageThumb {
    /// The drawing's revision it was drawn at.
    revision: u64,
    texture: Option<egui::TextureHandle>,
    /// Its size, interface points.
    size: egui::Vec2,
}

/// The miniature of `page`, `long` points on its longer side, with its
/// size in points (#2932). It is cached by page and size and drawn again
/// once the drawing changed; at most one page is drawn in a frame, the
/// others keep their old picture (or none yet) until the next frames, so
/// a drawing of many pages neither lags nor stops while the docker or a
/// tab's tip shows them.
pub fn page_thumb(
    ui: &Ui,
    doc: &tracedraw_core::Document,
    revision: u64,
    page: tracedraw_core::PageId,
    long: f32,
) -> Option<(egui::TextureId, egui::Vec2)> {
    let ctx = ui.ctx();
    let ppp = ctx.pixels_per_point();
    let px = (long * ppp).round().clamp(8.0, 1024.0) as u32;
    let id = egui::Id::new(("page_thumb", page.raw(), px));
    let cached: Option<PageThumb> = ctx.data(|d| d.get_temp(id));
    let current = cached.as_ref().is_some_and(|c| c.revision == revision);
    if !current {
        let frame = ctx.cumulative_frame_nr();
        let turn = egui::Id::new("page_thumb_frame");
        if ctx.data(|d| d.get_temp::<u64>(turn)) == Some(frame) {
            // Another page was drawn this frame: this one comes next.
            ctx.request_repaint();
        } else {
            ctx.data_mut(|d| d.insert_temp(turn, frame));
            let drawn = doc.page(page).ok().and_then(|p| {
                let longer = p.size.width.max(p.size.height);
                if longer <= 0.0 || !longer.is_finite() {
                    return None;
                }
                let dpi = (px as f64 / longer * 25.4).max(1.0);
                tracedraw_render::render_page_image(doc, page, dpi)
            });
            let thumb = match drawn {
                Some(pm) => {
                    let image = egui::ColorImage::from_rgba_premultiplied(
                        [pm.width() as usize, pm.height() as usize],
                        pm.data(),
                    );
                    let texture = ctx.load_texture(
                        format!("page_thumb_{}_{px}", page.raw()),
                        image,
                        egui::TextureOptions::LINEAR,
                    );
                    PageThumb {
                        revision,
                        texture: Some(texture),
                        size: egui::vec2(pm.width() as f32, pm.height() as f32) / ppp,
                    }
                }
                None => PageThumb {
                    revision,
                    texture: None,
                    size: egui::Vec2::ZERO,
                },
            };
            ctx.data_mut(|d| d.insert_temp(id, thumb.clone()));
            return thumb.texture.map(|t| (t.id(), thumb.size));
        }
    }
    cached.and_then(|c| c.texture.map(|t| (t.id(), c.size)))
}

/// Paint a page's miniature fitted in `rect`, on a white sheet with a thin
/// edge; the sheet alone while the picture is still to come.
pub fn paint_page_thumb(
    ui: &Ui,
    rect: egui::Rect,
    thumb: Option<(egui::TextureId, egui::Vec2)>,
    page_size: tracedraw_core::Size,
) {
    let aspect = (page_size.width / page_size.height.max(1e-6)) as f32;
    let aspect = if aspect.is_finite() && aspect > 0.0 { aspect } else { 1.0 };
    let fit = if aspect >= rect.width() / rect.height().max(1.0) {
        egui::vec2(rect.width(), rect.width() / aspect)
    } else {
        egui::vec2(rect.height() * aspect, rect.height())
    };
    let sheet = egui::Rect::from_center_size(rect.center(), fit);
    let p = ui.painter();
    p.rect_filled(sheet, 0.0, egui::Color32::WHITE);
    if let Some((tex, _)) = thumb {
        p.image(
            tex,
            sheet,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );
    }
    p.rect_stroke(
        sheet,
        0.0,
        egui::Stroke::new(1.0, Tokens::text_dim()),
        egui::StrokeKind::Outside,
    );
}

/// Expand the canvas to the available screen while keeping its center
/// and zoom. Selection preview keeps fitting its own bounds instead.
fn frame_bounds(app: &App, size: egui::Vec2) -> tracedraw_core::geometry::Rect {
    let bounds = preview_bounds(app);
    if app.preview_selected_only {
        return bounds;
    }
    let zoom = app
        .preview_session
        .as_ref()
        .map_or(f64::from(app.view.zoom), |session| session.zoom)
        .max(1e-6);
    let center = bounds.center();
    let half_width = f64::from(size.x) / (2.0 * zoom);
    let half_height = f64::from(size.y) / (2.0 * zoom);
    tracedraw_core::geometry::Rect::new(
        center.x - half_width,
        center.y - half_height,
        center.x + half_width,
        center.y + half_height,
    )
}

/// Move the full-screen preview's drawing by `delta` interface points,
/// the way the pointer moved (#6273): the drawing follows the pointer,
/// and the page stops filling the screen on its own.
pub(crate) fn pan_preview(app: &mut App, delta: egui::Vec2) {
    if delta == egui::Vec2::ZERO || !delta.x.is_finite() || !delta.y.is_finite() {
        return;
    }
    if let Some(session) = &mut app.preview_session {
        let zoom = session.zoom.max(1e-6);
        let dx = -f64::from(delta.x) / zoom;
        let dy = f64::from(delta.y) / zoom;
        let b = session.bounds;
        session.bounds =
            tracedraw_core::geometry::Rect::new(b.x0 + dx, b.y0 + dy, b.x1 + dx, b.y1 + dy);
        session.fit_page = false;
    }
}

/// How long, in seconds, the preview waits at most for the window to say
/// it fills the screen before it draws the drawing (#3830).
const FULL_SCREEN_WAIT: f64 = 0.5;

/// What a key or the wheel asks of the full-screen preview (#3930).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum PreviewInput {
    /// Zoom by this factor about the middle of the screen.
    Zoom(f64),
    /// The next page (+1) or the one before (-1), fitted to the screen.
    Page(i32),
}

/// The keys and wheel turns of this frame, in the full-screen preview:
/// the plus and minus keys (and the wheel) zoom, Page Down / Page Up and
/// the arrows go to the next or previous page (#3930).
pub(crate) fn preview_keys(i: &egui::InputState) -> Vec<PreviewInput> {
    use egui::Key;
    let mut out = Vec::new();
    if i.key_pressed(Key::Plus) || i.key_pressed(Key::Equals) {
        out.push(PreviewInput::Zoom(1.25));
    }
    if i.key_pressed(Key::Minus) {
        out.push(PreviewInput::Zoom(0.8));
    }
    let wheel = i.smooth_scroll_delta.y;
    if wheel != 0.0 {
        out.push(PreviewInput::Zoom(1.0015_f64.powf(f64::from(wheel))));
    }
    for k in [Key::PageDown, Key::ArrowRight, Key::ArrowDown] {
        if i.key_pressed(k) {
            out.push(PreviewInput::Page(1));
        }
    }
    for k in [Key::PageUp, Key::ArrowLeft, Key::ArrowUp] {
        if i.key_pressed(k) {
            out.push(PreviewInput::Page(-1));
        }
    }
    out
}

/// Do what [`preview_keys`] found: zoom the preview, or show another
/// page fitted to a screen of `size` points. Selection preview, which
/// fits the selection, only changes page.
pub(crate) fn apply_preview_keys(app: &mut App, keys: &[PreviewInput], size: egui::Vec2) {
    for k in keys {
        match *k {
            PreviewInput::Zoom(f) => {
                if let Some(session) = &mut app.preview_session {
                    session.zoom = (session.zoom * f).clamp(0.01, 500.0);
                    session.fit_page = false;
                }
            }
            PreviewInput::Page(step) => {
                let n = app.doc().pages.len();
                let at = app.page_index() as i64 + i64::from(step);
                if n < 2 || at < 0 || at >= n as i64 {
                    continue;
                }
                app.goto_page(at as usize);
                let page = app.page_rect();
                if let Some(session) = &mut app.preview_session {
                    let fit = (f64::from(size.x) / page.width().max(1e-6))
                        .min(f64::from(size.y) / page.height().max(1e-6));
                    session.bounds = page;
                    session.zoom = (fit * 0.95).max(1e-6);
                }
            }
        }
    }
}

pub fn fullscreen(app: &mut App, ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    if app.preview_session.is_none() {
        begin(app, &ctx, app.preview_selected_only);
    }
    let keys = ctx.input(preview_keys);
    if !keys.is_empty() {
        let size = ctx.content_rect().size();
        apply_preview_keys(app, &keys, size);
    }
    // Options > Display > Full-screen preview: the middle button drags
    // the drawing about (#6273).
    let middle_pan = app.settings.preview_middle_pan && !app.preview_selected_only;
    if middle_pan {
        let delta = ctx.input(|i| {
            if i.pointer.middle_down() {
                i.pointer.delta()
            } else {
                egui::Vec2::ZERO
            }
        });
        pan_preview(app, delta);
    }
    // The page filling the screen, when the option asks for it: the
    // page's middle in the screen's, as large as the screen lets it.
    let screen = ctx.content_rect().size();
    let page = app.page_rect();
    if let Some(session) = app.preview_session.as_mut().filter(|s| s.fit_page) {
        let fit = (f64::from(screen.x) / page.width().max(1e-6))
            .min(f64::from(screen.y) / page.height().max(1e-6));
        if fit.is_finite() && fit > 0.0 {
            session.bounds = page;
            session.zoom = fit;
        }
    }
    let background = app.preview_background_color();
    egui::CentralPanel::default()
        .frame(
            egui::Frame::new()
                .fill(if app.preview_selected_only {
                    egui::Color32::from_gray(40)
                } else {
                    background
                })
                .inner_margin(0.0),
        )
        .show(ui, |ui| {
            let rect = ui.available_rect_before_wrap();
            let page = app.page_rect();
            let bounds = frame_bounds(app, rect.size());
            let painter = ui.painter_at(rect);
            // Only selection preview fits a crop. Ordinary preview uses
            // every screen pixel at the editor's original scale.
            let margin = if app.preview_selected_only { 20.0 } else { 0.0 };
            let sx = (rect.width() - 2.0 * margin) as f64 / bounds.width().max(1e-6);
            let sy = (rect.height() - 2.0 * margin) as f64 / bounds.height().max(1e-6);
            let zoom = sx.min(sy).max(1e-6);
            let size = egui::vec2(
                (bounds.width() * zoom) as f32,
                (bounds.height() * zoom) as f32,
            );
            let pixels_per_point = ctx.pixels_per_point() as f64;
            let pixel_zoom = zoom * pixels_per_point;
            let w = (bounds.width() * pixel_zoom).ceil().max(1.0) as u32;
            let h = (bounds.height() * pixel_zoom).ceil().max(1.0) as u32;
            let key = PreviewKey {
                width: w,
                height: h,
                pixels_per_point: ctx.pixels_per_point().to_bits(),
                document: (app.engine.instance(), app.engine.revision()),
                page: app.page,
                font_generation: app.font_generation,
                area: [bounds.x0, bounds.y0, bounds.x1, bounds.y1].map(f64::to_bits),
            };
            let view = tracedraw_render::ViewTransform {
                zoom: pixel_zoom,
                origin_x: -bounds.x0 * pixel_zoom,
                origin_y: bounds.y1 * pixel_zoom,
                stretch_y: 1.0,
            };
            let opts = tracedraw_render::RenderOptions {
                width: w.max(1),
                height: h.max(1),
                view,
                preview: None,
                wireframe: false,
                ..tracedraw_render::RenderOptions::default()
            };
            let cached = app
                .preview_session
                .as_ref()
                .is_some_and(|s| s.texture.as_ref().is_some_and(|(k, _)| *k == key));
            // The drawing waits for the window to fill the screen (#3830):
            // drawn first in the window as it was and again a moment later
            // in the whole screen, it jumped and flickered as F9 opened.
            // A system that never says the window is full screen gets the
            // drawing after a moment anyway.
            let now = ctx.input(|i| i.time);
            let waited = app
                .preview_session
                .as_ref()
                .map_or(f64::INFINITY, |s| now - s.started);
            let ready = app
                .preview_session
                .as_ref()
                .is_none_or(|s| s.was_fullscreen)
                || ctx.input(|i| i.viewport().fullscreen) == Some(true)
                || waited >= FULL_SCREEN_WAIT;
            if !ready {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(
                    (FULL_SCREEN_WAIT - waited).max(0.0),
                ));
            }
            // While a screenshot tool or another window has the focus, or
            // the window is minimised, the picture already made stays: the
            // window's size and scale change as the system takes the
            // screen, and drawing the whole page again for each change
            // hung the program (#4198). It is drawn again once the window
            // is back.
            let away = ctx.input(|i| {
                i.viewport().minimized == Some(true) || i.viewport().focused == Some(false)
            });
            let has_picture = app
                .preview_session
                .as_ref()
                .is_some_and(|s| s.texture.is_some());
            let tiny = rect.width() < 16.0 || rect.height() < 16.0;
            if !cached && ready && !tiny && !(away && has_picture) {
                if let Some(pm) = tracedraw_render::render_page(app.doc(), app.page, &opts) {
                    let image = egui::ColorImage::from_rgba_premultiplied(
                        [pm.width() as usize, pm.height() as usize],
                        pm.data(),
                    );
                    let tex =
                        ctx.load_texture("fullscreen_preview", image, egui::TextureOptions::LINEAR);
                    if let Some(session) = &mut app.preview_session {
                        session.texture = Some((key, tex));
                    }
                }
            }
            if let Some((_, tex)) = app
                .preview_session
                .as_ref()
                .filter(|_| ready)
                .and_then(|s| s.texture.as_ref())
            {
                let pos = rect.center() - size / 2.0;
                let page_rect = egui::Rect::from_min_size(pos, size);
                let painter = painter.with_clip_rect(page_rect);
                let at = |x: f64, y: f64| {
                    page_rect.min
                        + egui::vec2(
                            ((x - bounds.x0) * zoom) as f32,
                            ((bounds.y1 - y) * zoom) as f32,
                        )
                };
                let sheet = egui::Rect::from_two_pos(at(page.x0, page.y0), at(page.x1, page.y1));
                if !app.preview_selected_only {
                    // The colour chosen round the page, the page itself
                    // white as paper (#3930).
                    painter.rect_filled(page_rect, 0.0, background);
                    painter.rect_filled(sheet, 0.0, egui::Color32::WHITE);
                }
                painter.image(
                    tex.id(),
                    page_rect,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    egui::Color32::WHITE,
                );
                // Options > Display > Full-screen preview > Show page border:
                // round the page, inside what is shown.
                if !app.preview_selected_only && app.settings.preview_page_border {
                    painter.rect_stroke(
                        sheet,
                        0.0,
                        egui::Stroke::new(1.0, Tokens::page_border()),
                        egui::StrokeKind::Outside,
                    );
                }
            }
            let hint_left = app
                .preview_session
                .as_ref()
                .map_or(0.0, |session| session.hint_until - now);
            if hint_left > 0.0 {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(hint_left));
                // How to leave, and the keys that zoom and turn the pages
                // (#3930).
                let text = if app.preview_selected_only {
                    tr("preview.exit_hint")
                } else {
                    format!("{}\n{}", tr("preview.exit_hint"), tr("preview.keys_hint"))
                };
                let hint = painter.layout_no_wrap(
                    text,
                    egui::FontId::proportional(12.0),
                    egui::Color32::from_gray(200),
                );
                let hint_pos = egui::pos2(
                    rect.center().x - hint.size().x / 2.0,
                    rect.max.y - hint.size().y - 10.0,
                );
                painter.rect_filled(
                    egui::Rect::from_min_size(hint_pos, hint.size()).expand2(egui::vec2(8.0, 4.0)),
                    4.0,
                    egui::Color32::from_gray(40),
                );
                painter.galley(hint_pos, hint, egui::Color32::from_gray(200));
            }
        });
    // With the middle button moving the drawing, only the other buttons
    // close the preview.
    let exit = ctx.input(|i| {
        i.key_pressed(egui::Key::Escape)
            || i.key_pressed(egui::Key::F9)
            || if middle_pan {
                i.pointer.button_clicked(egui::PointerButton::Primary)
                    || i.pointer.button_clicked(egui::PointerButton::Secondary)
            } else {
                i.pointer.any_click()
            }
    });
    if exit {
        end(app, &ctx);
    }
}

#[cfg(test)]
#[path = "preview_tests.rs"]
mod viewport_tests;

/// What happened to one page of Page Overview this frame.
#[derive(Default)]
struct ThumbOut {
    rect: Option<egui::Rect>,
    clicked: bool,
    double: bool,
    drag_started: bool,
    mv: Option<usize>,
    del: bool,
}

/// The width of a page's name and buttons under it in Page Overview.
const SORTER_LABEL_W: f32 = 130.0;

/// The pages' places in Page Overview at the last frame (for tests).
#[cfg(test)]
fn sorter_rects_id() -> egui::Id {
    egui::Id::new("page_overview_rects")
}

/// One page of Page Overview: its picture, name and buttons.
#[allow(clippy::too_many_arguments)]
fn sorter_thumb(
    ui: &mut Ui,
    doc: &tracedraw_core::Document,
    i: usize,
    n: usize,
    id: tracedraw_core::PageId,
    name: &str,
    size: tracedraw_core::Size,
    active: bool,
    picked: bool,
) -> ThumbOut {
    let mut out = ThumbOut::default();
    let thumb_h = 150.0f32;
    let thumb_w = (thumb_h as f64 * size.width / size.height.max(1e-6)) as f32;
    // Its own room, the width of the page or of its name and buttons:
    // asked for whole, so a Grid row wraps before a page that does not
    // fit (#6105: laid out as it went, every page stayed on one row).
    let row_h = ui.spacing().interact_size.y;
    let room = egui::vec2(thumb_w.max(40.0).max(SORTER_LABEL_W), thumb_h + row_h + 4.0);
    ui.allocate_ui_with_layout(room, egui::Layout::top_down(egui::Align::Min), |ui| {
        // The spacing between the pages is not the spacing of the page's
        // own name and buttons (#6106: they spread apart with it).
        ui.spacing_mut().item_spacing = ui.ctx().global_style().spacing.item_spacing;
        let (rect, resp) = ui.allocate_exact_size(
            egui::vec2(thumb_w.max(40.0), thumb_h),
            egui::Sense::click_and_drag(),
        );
        out.rect = Some(rect);
        ui.painter().rect_filled(
            rect.expand(3.0),
            3.0,
            if active {
                Tokens::tool_active()
            } else {
                Tokens::panel_dark()
            },
        );
        let dpi = thumb_h as f64 / (size.height / 25.4);
        if let Some(pm) = tracedraw_render::render_page_image(doc, id, dpi.max(4.0)) {
            let image = egui::ColorImage::from_rgba_premultiplied(
                [pm.width() as usize, pm.height() as usize],
                pm.data(),
            );
            let tex = ui.ctx().load_texture(
                format!("sorter_{}", id.raw()),
                image,
                egui::TextureOptions::LINEAR,
            );
            ui.painter().image(
                tex.id(),
                rect,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
        }
        if picked {
            // Picked with Ctrl+click to move or copy together (#5721).
            ui.painter().rect_stroke(
                rect.expand(5.0),
                3.0,
                egui::Stroke::new(2.0, Tokens::ACCENT),
                egui::StrokeKind::Outside,
            );
        }
        out.clicked = resp.clicked();
        out.double = resp.double_clicked();
        out.drag_started = resp.drag_started();
        ui.horizontal(|ui| {
            ui.label(format!("{}. {name}", i + 1));
            if i > 0 && ui.small_button("\u{25C0}").clicked() {
                out.mv = Some(i - 1);
            }
            if i + 1 < n && ui.small_button("\u{25B6}").clicked() {
                out.mv = Some(i + 1);
            }
            if n > 1 && ui.small_button("x").clicked() {
                out.del = true;
            }
        });
    });
    out
}

/// Where the page dragged in Page Overview is with the pointer `at`:
/// before the page under it (or after, past its middle).
fn sorter_slot(
    rects: &[egui::Rect],
    at: egui::Pos2,
    layout: crate::settings::PageOverviewLayout,
) -> Option<usize> {
    use crate::settings::PageOverviewLayout as L;
    let near = rects.iter().enumerate().min_by(|(_, a), (_, b)| {
        a.distance_sq_to_pos(at).total_cmp(&b.distance_sq_to_pos(at))
    })?;
    let (i, r) = near;
    let after = match layout {
        L::Vertical => at.y > r.center().y,
        _ => at.x > r.center().x,
    };
    Some(if after { i + 1 } else { i })
}

pub fn page_sorter(app: &mut App, ui: &mut Ui) {
    use crate::settings::PageOverviewLayout as L;
    ui.horizontal(|ui| {
        ui.heading(tr("menu.view.page_sorter"));
        if ui.ibutton("preview.back_to_page").clicked() {
            app.set_page_sorter(false);
        }
        if ui.ibutton("menu.layout.insert_page").clicked() {
            app.add_page();
        }
        ui.separator();
        // How the pages are laid out and how far apart (#5721).
        ui.label(tr("page_overview.layout"));
        for l in L::ALL {
            ui.selectable_value(&mut app.settings.page_overview_layout, l, tr(l.key()))
                .rich_tip(crate::ui::tips::keyed(l.key()));
        }
        ui.label(tr("page_overview.gap"));
        ui.add(
            egui::DragValue::new(&mut app.settings.page_overview_gap)
                .range(0.0..=200.0)
                .speed(1.0),
        )
        .rich_tip(crate::ui::tips::keyed("page_overview.gap"));
    });
    ui.separator();
    let pages: Vec<(tracedraw_core::PageId, String, tracedraw_core::Size)> = app
        .doc()
        .pages
        .iter()
        .map(|p| (p.id, p.name.clone(), p.size))
        .collect();
    let n = pages.len();
    app.overview_picked
        .retain(|id| pages.iter().any(|(p, _, _)| p == id));
    let doc = app.engine.document().clone();
    let layout = app.settings.page_overview_layout;
    let gap = app.settings.page_overview_gap.clamp(0.0, 200.0);
    let active = app.page;
    let picked = app.overview_picked.clone();
    let mut outs: Vec<ThumbOut> = Vec::with_capacity(n);
    let each = |ui: &mut Ui, outs: &mut Vec<ThumbOut>| {
        for (i, (id, name, size)) in pages.iter().enumerate() {
            outs.push(sorter_thumb(
                ui,
                &doc,
                i,
                n,
                *id,
                name,
                *size,
                *id == active,
                picked.contains(id),
            ));
        }
    };
    // With pages past the window (#6107): the scroll bar always shows
    // (the wheel scrolls along a row of pages already), Space and a drag
    // pan, and the current page chosen elsewhere (the Pages panel) is
    // brought into view.
    ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
    let pan_id = egui::Id::new("page_overview_pan");
    let (space, delta, primary) = ui.input(|i| {
        (
            i.key_down(egui::Key::Space),
            i.pointer.delta(),
            i.pointer.primary_down(),
        )
    });
    let pan = space && primary;
    let seen_page: Option<tracedraw_core::PageId> = ui.data(|d| d.get_temp(pan_id));
    let bring = seen_page != Some(active);
    ui.data_mut(|d| d.insert_temp(pan_id, active));
    if bring && seen_page.is_some() && !picked.contains(&active) {
        // Chosen elsewhere: the pick outline goes to it too.
        app.overview_picked = vec![active];
    }
    let mut offset: Option<egui::Vec2> = None;
    let scroll_id = egui::Id::new("page_overview_scroll");
    if let Some(state) = egui::scroll_area::State::load(ui.ctx(), ui.make_persistent_id(scroll_id)) {
        let mut o = state.offset;
        if pan {
            o -= delta;
        }
        if o != state.offset {
            offset = Some(o.max(egui::Vec2::ZERO));
        }
    }
    let mut area = match layout {
        L::Horizontal => egui::ScrollArea::horizontal(),
        _ => egui::ScrollArea::vertical(),
    }
    .id_salt(scroll_id)
    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded);
    if let Some(o) = offset {
        area = match layout {
            L::Horizontal => area.horizontal_scroll_offset(o.x),
            _ => area.vertical_scroll_offset(o.y),
        };
    }
    area.show(ui, |ui| {
        match layout {
            L::Grid => {
                ui.spacing_mut().item_spacing.x = gap;
                ui.spacing_mut().item_spacing.y = gap.max(4.0);
                ui.horizontal_wrapped(|ui| each(ui, &mut outs));
            }
            L::Vertical => {
                ui.spacing_mut().item_spacing.y = gap.max(4.0);
                ui.vertical(|ui| each(ui, &mut outs));
            }
            L::Horizontal => {
                ui.spacing_mut().item_spacing.x = gap;
                ui.horizontal(|ui| each(ui, &mut outs));
            }
        }
        if bring {
            if let Some(r) = pages
                .iter()
                .position(|(id, _, _)| *id == active)
                .and_then(|i| outs.get(i))
                .and_then(|o| o.rect)
            {
                ui.scroll_to_rect(r, None);
            }
        }
    });
    // Dragging pages to another place; Shift copies them (#5721).
    let drag_id = egui::Id::new("page_overview_drag");
    let rects: Vec<egui::Rect> = outs.iter().filter_map(|o| o.rect).collect();
    #[cfg(test)]
    ui.data_mut(|d| d.insert_temp(sorter_rects_id(), rects.clone()));
    let (pointer, down, released, shift, ctrl) = ui.input(|i| {
        (
            i.pointer.interact_pos(),
            i.pointer.primary_down(),
            i.pointer.primary_released(),
            i.modifiers.shift,
            i.modifiers.command,
        )
    });
    let mut dragging: bool = ui.data(|d| d.get_temp(drag_id)).unwrap_or(false);
    let mut goto: Option<usize> = None;
    let mut mv: Option<(tracedraw_core::PageId, usize)> = None;
    let mut del: Option<tracedraw_core::PageId> = None;
    for (i, o) in outs.iter().enumerate() {
        let id = pages[i].0;
        // Space held: the drag pans the view, not the pages.
        if o.drag_started && !space {
            if !app.overview_picked.contains(&id) {
                app.overview_picked = vec![id];
            }
            dragging = true;
        }
        if o.clicked {
            if ctrl {
                if let Some(k) = app.overview_picked.iter().position(|p| *p == id) {
                    app.overview_picked.remove(k);
                } else {
                    app.overview_picked.push(id);
                }
            } else {
                app.overview_picked = vec![id];
                goto = Some(i);
            }
        }
        if o.double {
            goto = Some(i);
            app.set_page_sorter(false);
        }
        if let Some(to) = o.mv {
            mv = Some((id, to));
        }
        if o.del {
            del = Some(id);
        }
    }
    if dragging {
        let slot = pointer.and_then(|p| sorter_slot(&rects, p, layout));
        if let (Some(s), Some(p)) = (slot, pointer) {
            // Where the pages will go.
            let r = rects.get(s).or(rects.last()).copied();
            if let Some(r) = r {
                let x = if s < rects.len() { r.left() - gap / 2.0 } else { r.right() + gap / 2.0 };
                let y = if s < rects.len() { r.top() - gap / 2.0 } else { r.bottom() + gap / 2.0 };
                let stroke = egui::Stroke::new(3.0, Tokens::ACCENT);
                let painter = ui.ctx().layer_painter(egui::LayerId::new(
                    egui::Order::Foreground,
                    drag_id,
                ));
                if layout == L::Vertical {
                    painter.line_segment([egui::pos2(r.left(), y), egui::pos2(r.right(), y)], stroke);
                } else {
                    painter.line_segment([egui::pos2(x, r.top()), egui::pos2(x, r.bottom())], stroke);
                }
                if shift {
                    painter.text(
                        p + egui::vec2(14.0, 14.0),
                        egui::Align2::LEFT_TOP,
                        "+",
                        egui::FontId::proportional(18.0),
                        Tokens::ACCENT,
                    );
                }
            }
        }
        if released || !down {
            dragging = false;
            if let Some(s) = slot {
                let moving = app.overview_picked.clone();
                app.overview_move_pages(&moving, s, shift);
            }
        }
    }
    ui.data_mut(|d| d.insert_temp(drag_id, dragging));
    if let Some(i) = goto {
        app.goto_page(i);
    }
    if let Some((id, to)) = mv {
        app.run(Command::MovePage { page: id, to });
    }
    if let Some(id) = del {
        app.run(Command::DeletePage { page: id });
        if app.page == id {
            app.page = app.doc().pages[0].id;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::geometry::Rect;

    /// Page Overview with ten pages in a window 900 px wide: Grid wraps
    /// them into rows inside the window (#6105: one row ran past its
    /// edge), and more spacing moves the pages apart but leaves each
    /// page's name and buttons together under it (#6106).
    #[test]
    fn the_overview_grid_wraps_and_spacing_moves_only_the_pages() {
        crate::i18n::set_language("en");
        let mut app = App::headless();
        app.show_welcome = false;
        for _ in 0..9 {
            app.add_page();
        }
        app.settings.page_overview_layout = crate::settings::PageOverviewLayout::Grid;
        let ctx = crate::theme::ui_context();
        let run = |app: &mut App| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0))),
                ..Default::default()
            };
            let mut shapes = Vec::new();
            let mut out = ctx.run_ui(input, |ui| page_sorter(app, ui));
            out.textures_delta.clear();
            shapes.append(&mut out.shapes);
            let rects: Vec<egui::Rect> = ctx.data(|d| d.get_temp(sorter_rects_id())).unwrap_or_default();
            (rects, shapes)
        };
        let (rects, _) = run(&mut app);
        assert_eq!(rects.len(), 10);
        assert!(rects.iter().all(|r| r.right() <= 900.0), "{rects:?}");
        let rows = {
            let mut tops: Vec<i32> = rects.iter().map(|r| r.top().round() as i32).collect();
            tops.dedup();
            tops.len()
        };
        assert!(rows >= 2, "{rows} rows: {rects:?}");
        // How far the first page's delete button is from the page's
        // left edge.
        let button_at = |shapes: &[egui::epaint::ClippedShape], r: egui::Rect| {
            shapes
                .iter()
                .filter_map(|c| match &c.shape {
                    egui::Shape::Text(t) if t.galley.job.text == "x" => Some(t.pos),
                    _ => None,
                })
                .filter(|p| p.y > r.bottom() && p.y < r.bottom() + 40.0 && p.x > r.left())
                .map(|p| p.x - r.left())
                .fold(f32::MAX, f32::min)
        };
        app.settings.page_overview_gap = 10.0;
        let (near, shapes) = run(&mut app);
        let narrow = button_at(&shapes, near[0]);
        app.settings.page_overview_gap = 120.0;
        let (far, shapes) = run(&mut app);
        let wide = button_at(&shapes, far[0]);
        assert!(far[1].left() - far[0].right() > near[1].left() - near[0].right() + 50.0);
        assert!(narrow < 200.0, "{narrow}");
        assert!((wide - narrow).abs() < 1.0, "the buttons stay together: {narrow} {wide}");
    }

    /// Page miniatures (#2932): one page drawn a frame, the next one the
    /// frame after, a drawn page kept while the drawing stays the same and
    /// drawn again once it changed.
    #[test]
    fn page_thumbs_are_drawn_one_a_frame_and_follow_changes() {
        let mut app = App::headless();
        app.show_welcome = false;
        app.add_page();
        let ctx = crate::theme::ui_context();
        let ids: Vec<_> = app.doc().pages.iter().map(|p| p.id).collect();
        let mut frame = |doc: &tracedraw_core::Document, rev: u64| {
            let mut got = Vec::new();
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                got = ids.iter().map(|id| page_thumb(ui, doc, rev, *id, 40.0)).collect();
            });
            out.textures_delta.clear();
            got
        };
        let doc = app.doc().clone();
        let rev = app.engine.revision();
        let first = frame(&doc, rev);
        let (tex0, size) = first[0].expect("the first page is drawn");
        assert!(first[1].is_none(), "the second waits for the next frame");
        let longer = size.x.max(size.y);
        assert!((longer - 40.0).abs() <= 1.5, "{size:?}");
        let second = frame(&doc, rev);
        assert_eq!(second[0].map(|t| t.0), Some(tex0), "kept, not drawn again");
        let tex1 = second[1].expect("the second page now").0;
        let third = frame(&doc, rev);
        assert_eq!(third[1].map(|t| t.0), Some(tex1));
        // The drawing changed: the first page is drawn again.
        let changed = frame(&doc, rev + 1);
        let again = changed[0].expect("drawn again").0;
        assert_ne!(again, tex0);
        assert_eq!(changed[1].map(|t| t.0), Some(tex1), "the old picture meanwhile");
    }

    /// Objects beside the page still render when the canvas shows them;
    /// Preview Selected Only keeps its selection crop (#2317).
    #[test]
    fn the_preview_shows_objects_off_the_page() {
        let mut app = App::headless();
        app.show_welcome = false;
        let page = app.page_rect();
        assert_eq!(preview_bounds(&app), page, "an empty drawing: its page");
        // A wide bar above the page, as a title drawn off the sheet.
        let bar = Rect::new(
            page.x0 - 200.0,
            page.y1 + 50.0,
            page.x1 + 200.0,
            page.y1 + 90.0,
        );
        let id = app
            .new_shape(tracedraw_core::ShapeKind::Rect {
                rect: bar,
                radius: 0.0,
                corners: None,
            })
            .expect("a rectangle");
        app.canvas_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 900.0));
        app.view.fit(page.union(bar), app.canvas_rect);
        let b = preview_bounds(&app);
        assert_eq!(b, app.view.visible_page_rect(app.canvas_rect));
        assert!(
            b.x0 <= bar.x0 + 1e-6 && b.x1 >= bar.x1 - 1e-6 && b.y1 >= bar.y1 - 1e-6,
            "{b:?} {bar:?}"
        );
        assert!(b.y0 <= page.y0 + 1e-6, "the page stays in: {b:?}");
        // Rendered as the preview renders it, the bar shows.
        let zoom = 0.5;
        let opts = tracedraw_render::RenderOptions {
            width: (b.width() * zoom).ceil() as u32,
            height: (b.height() * zoom).ceil() as u32,
            view: tracedraw_render::ViewTransform {
                zoom,
                origin_x: -b.x0 * zoom,
                origin_y: b.y1 * zoom,
                stretch_y: 1.0,
            },
            preview: None,
            wireframe: false,
            ..tracedraw_render::RenderOptions::default()
        };
        let doc = app.engine.document().clone();
        let pm = tracedraw_render::render_page(&doc, app.page, &opts).expect("render");
        // Some of the bar's outline is drawn in the strip above the page.
        let top = ((b.y1 - bar.y1) * zoom).floor() as u32;
        let bottom = ((b.y1 - bar.y0) * zoom).ceil() as u32;
        let drawn = (top..bottom.min(pm.height()))
            .flat_map(|y| (0..pm.width()).map(move |x| (x, y)))
            .filter(|(x, y)| pm.pixel(*x, *y).is_some_and(|p| p.alpha() > 0))
            .count();
        assert!(drawn > 0, "the bar is drawn");
        // Preview Selected Only: the selection's box.
        app.select(vec![id]);
        app.preview_selected_only = true;
        let sel = app.selection_bounds().expect("selected");
        assert_eq!(preview_bounds(&app), sel);
    }

    /// One frame of the whole window with `events`.
    fn window(ctx: &egui::Context, app: &mut App, events: Vec<egui::Event>) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400.0, 900.0),
            )),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| crate::ui::root(app, ui));
        out.textures_delta.clear();
    }

    fn f9() -> egui::Event {
        egui::Event::Key {
            key: egui::Key::F9,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    #[test]
    fn f9_opens_the_full_screen_preview_and_closes_it() {
        // #2195: F9 worked only from the View menu.
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.show_welcome = false;
        window(&ctx, &mut app, Vec::new());
        assert!(!app.fullscreen_preview);
        window(&ctx, &mut app, vec![f9()]);
        assert!(app.fullscreen_preview, "F9 opens the preview");
        window(&ctx, &mut app, Vec::new());
        assert!(app.fullscreen_preview, "it stays open");
        window(&ctx, &mut app, vec![f9()]);
        assert!(!app.fullscreen_preview, "F9 again closes it");
        window(&ctx, &mut app, Vec::new());
        assert!(!app.fullscreen_preview);
    }

    /// #4198: while a screenshot tool has the focus (the window losing
    /// it, its size changing as the system takes the screen), the
    /// preview keeps the picture it made instead of drawing the page again
    /// at every change, and stays open; back in focus, it draws again.
    #[test]
    fn a_screenshot_tool_taking_the_focus_keeps_the_preview_picture() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.show_welcome = false;
        let run = |app: &mut App, t: f64, size: (f32, f32), focused: bool, events| {
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(size.0, size.1),
                )),
                time: Some(t),
                events,
                ..Default::default()
            };
            input.viewports.insert(
                egui::ViewportId::ROOT,
                egui::ViewportInfo {
                    focused: Some(focused),
                    fullscreen: Some(true),
                    ..Default::default()
                },
            );
            let mut out = ctx.run_ui(input, |ui| crate::ui::root(app, ui));
            out.textures_delta.clear();
        };
        let key = |app: &App| {
            app.preview_session
                .as_ref()
                .and_then(|s| s.texture.as_ref().map(|(k, _)| k.clone()))
        };
        run(&mut app, 0.0, (1400.0, 900.0), true, Vec::new());
        run(&mut app, 0.1, (1400.0, 900.0), true, vec![f9()]);
        for k in 0..3 {
            run(&mut app, 1.0 + f64::from(k), (1400.0, 900.0), true, Vec::new());
        }
        assert!(app.fullscreen_preview);
        let made = key(&app).expect("the preview picture");
        for (k, size) in [(1200.0, 800.0), (1000.0, 700.0), (8.0, 8.0)].into_iter().enumerate() {
            run(&mut app, 5.0 + k as f64, size, false, Vec::new());
            assert_eq!(key(&app).as_ref(), Some(&made), "kept while away");
            assert!(app.fullscreen_preview, "still open");
        }
        run(&mut app, 10.0, (1200.0, 800.0), true, Vec::new());
        let again = key(&app).expect("drawn again");
        assert_ne!(again, made, "drawn again at the new size");
    }

    /// #4707: zooming the preview with the wheel draws the drawing again at
    /// the new zoom, so it stays on the page instead of keeping the old
    /// picture over a page sheet that grows or shrinks.
    #[test]
    fn zooming_the_preview_draws_the_drawing_again() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.show_welcome = false;
        let run = |app: &mut App, t: f64, events| {
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1400.0, 900.0),
                )),
                time: Some(t),
                events,
                ..Default::default()
            };
            input.viewports.insert(
                egui::ViewportId::ROOT,
                egui::ViewportInfo {
                    focused: Some(true),
                    fullscreen: Some(true),
                    ..Default::default()
                },
            );
            let mut out = ctx.run_ui(input, |ui| crate::ui::root(app, ui));
            out.textures_delta.clear();
        };
        let key = |app: &App| {
            app.preview_session
                .as_ref()
                .and_then(|s| s.texture.as_ref().map(|(k, _)| k.clone()))
        };
        run(&mut app, 0.0, Vec::new());
        run(&mut app, 0.1, vec![f9()]);
        run(&mut app, 1.0, Vec::new());
        let first = key(&app).expect("the preview picture");
        apply_preview_keys(
            &mut app,
            &[PreviewInput::Zoom(1.5)],
            egui::vec2(1400.0, 900.0),
        );
        run(&mut app, 2.0, Vec::new());
        let zoomed = key(&app).expect("the zoomed picture");
        assert_eq!((zoomed.width, zoomed.height), (first.width, first.height));
        assert_ne!(zoomed, first, "drawn again at the new zoom");
    }
}
