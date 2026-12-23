//! While a contour, a drop shadow or a block shadow is dragged, the page's
//! picture is drawn again on its own thread and can take a while with a
//! soft shadow or many contour steps: until it comes, the object is drawn
//! alone at a low resolution over the page, with its effect as it stands,
//! so the effect follows the pointer at once (D#4226). The picture is of
//! the page as it is now in all the part the drag has passed over, on the
//! paper's colour, so it covers the object and its effect where the
//! page's picture still has them: a semi-transparent shadow drawn over
//! its old self looked darker, and an old one stayed beside it (#4829).

use crate::app::{App, Drag};
use egui::{Color32, Painter, Pos2, Rect as ERect, TextureHandle};
use tracedraw_core::document::{Document, Shape};
use tracedraw_core::geometry::Rect;
use tracedraw_core::{PageId, ShapeId};

/// The most pixels the picture may have. It is drawn at the screen's
/// own resolution within that: the longest side was held to 480 pixels
/// for the whole part the drag had passed over, so the object and its
/// text came out blurred and wobbly while the drag went on, sharper
/// again only when the page's picture came (#5350).
const PREVIEW_MAX_PIXELS: f64 = 1_200_000.0;

/// The low-resolution picture last drawn: for which drawing, object and
/// pixel size, and the part of the page (mm) it covers.
pub struct EffectPreview {
    key: (u64, ShapeId, u64),
    texture: TextureHandle,
    area: Rect,
    /// The part of the page the object and its effect covered since the
    /// drag began, the old places included.
    covered: Rect,
}

impl App {
    /// The object whose contour or shadow a drag is changing.
    pub fn effect_drag_shape(&self) -> Option<ShapeId> {
        match &self.drag {
            Drag::ContourDrag { .. } => self.contour_drag.map(|d| d.id),
            Drag::Shadow { shape, .. } => Some(*shape),
            Drag::ShadowHandle { .. } | Drag::ShadowLine { .. } | Drag::OffsetShadow { .. } => {
                self.selection.first().copied()
            }
            _ => None,
        }
    }
}

/// What `shape` draws on the page: itself, its live effects and its
/// drop shadow with the shadow's feathered edge.
pub fn drawn_area(doc: &Document, shape: &Shape) -> Rect {
    let b = shape.visual_bounds_with(&doc.symbols);
    match shape.shadow.filter(|sh| sh.opacity > 0.0) {
        Some(sh) => b.union(sh.bounds(shape.shadow_box())),
        None => b,
    }
}

/// Page `page` of `doc`, all its objects, drawn over `area` at `zoom`
/// pixels per mm: premultiplied RGBA and its size (clear where nothing
/// is drawn).
pub fn render_area(doc: &Document, page: PageId, area: Rect, zoom: f64) -> Option<(Vec<u8>, u32, u32)> {
    let w = (area.width() * zoom).ceil().clamp(1.0, 4096.0) as u32;
    let h = (area.height() * zoom).ceil().clamp(1.0, 4096.0) as u32;
    let pm = tracedraw_render::render_page(
        doc,
        page,
        &tracedraw_render::RenderOptions {
            width: w,
            height: h,
            view: tracedraw_render::ViewTransform {
                zoom,
                origin_x: -area.x0 * zoom,
                origin_y: area.y1 * zoom,
                stretch_y: 1.0,
            },
            draft: true,
            ..tracedraw_render::RenderOptions::default()
        },
    )?;
    Some((pm.data().to_vec(), w, h))
}

/// The part of `area` (page mm) the drag picture draws, the part of it
/// in the window (`seen`), and its pixels per mm: the screen's
/// (`screen_zoom`), or fewer when that would pass
/// [`PREVIEW_MAX_PIXELS`]. `None` when none of it is in the window.
pub fn preview_area(area: Rect, seen: Rect, screen_zoom: f64) -> Option<(Rect, f64)> {
    let area = area.intersect(seen);
    if !(area.width() > 0.0 && area.height() > 0.0) {
        return None;
    }
    let zoom = screen_zoom
        .min((PREVIEW_MAX_PIXELS / (area.width() * area.height())).sqrt())
        .max(1e-3);
    Some((area, zoom))
}

/// Draw the low-resolution picture of the object whose effect is being
/// dragged, while the page's picture (of drawing `shown`, if any) is not
/// yet of the drawing as it is now (`revision`).
pub fn paint(app: &App, painter: &Painter, revision: u64, shown: Option<u64>) {
    let Some(id) = app.effect_drag_shape() else {
        if app.effect_preview.borrow().is_some() {
            *app.effect_preview.borrow_mut() = None;
        }
        return;
    };
    if shown == Some(revision) {
        return;
    }
    let Some(shape) = app.doc().shape_on_page(id) else {
        return;
    };
    let mut area = drawn_area(app.doc(), &shape);
    let longest = area.width().max(area.height());
    if !(longest.is_finite() && longest > 0.0) {
        return;
    }
    let pad = longest * 0.02;
    area = area.inflate(pad, pad);
    let mut cached = app.effect_preview.borrow_mut();
    // Where the object was before, the page's picture may still have it.
    if let Some(c) = cached.as_ref().filter(|c| c.key.1 == id) {
        area = area.union(c.covered);
    }
    let covered = area;
    // Only the part in the window is drawn: what lies outside it is not
    // seen, and leaving it out keeps the picture at the screen's
    // resolution.
    let seen = app.view.visible_page_rect(painter.clip_rect());
    let ppp = f64::from(painter.ctx().pixels_per_point());
    let screen_zoom = f64::from(app.view.zoom) * ppp;
    let Some((area, zoom)) = preview_area(area, seen, screen_zoom) else {
        return;
    };
    let key = (revision, id, zoom.to_bits());
    if cached.as_ref().is_none_or(|c| c.key != key || c.area != area) {
        let Some((rgba, w, h)) = render_area(app.doc(), app.page, area, zoom) else {
            return;
        };
        let image = egui::ColorImage::from_rgba_premultiplied([w as usize, h as usize], &rgba);
        let texture = match cached.take() {
            Some(mut c) => {
                c.texture.set(image, egui::TextureOptions::LINEAR);
                c.texture
            }
            None => painter
                .ctx()
                .load_texture("effect_drag_preview", image, egui::TextureOptions::LINEAR),
        };
        *cached = Some(EffectPreview { key, texture, area, covered });
    }
    if let Some(c) = cached.as_mut() {
        c.covered = covered;
    }
    let Some(c) = cached.as_ref() else {
        return;
    };
    let at = app.view.rect_to_screen(c.area);
    let full = ERect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    // The paper under it, over what the page's picture has there.
    let paper = c.area.intersect(app.page_rect());
    if paper.width() > 0.0 && paper.height() > 0.0 {
        painter.rect_filled(app.view.rect_to_screen(paper), 0.0, crate::theme::Tokens::PAGE);
    }
    painter.image(c.texture.id(), at, full, Color32::WHITE);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::Tool;
    use tracedraw_core::geometry::{Point, Vec2};
    use tracedraw_core::{Color, Fill, ShapeKind};

    /// #5350: the drag picture is drawn at the screen's resolution for
    /// the part in the window, however far the drag has gone (it was
    /// held to 480 pixels across everything the drag passed over, so a
    /// text read blurred and wobbly until the page's picture came), and
    /// held to a pixel budget only for a very large part.
    #[test]
    fn the_drag_picture_is_as_sharp_as_the_screen_in_the_window() {
        // Zoomed in on a 100 mm wide window at 8 px per mm: a drag that
        // passed over 300 mm still draws only the 100 x 60 mm seen, sharp.
        let seen = Rect::new(0.0, 0.0, 100.0, 60.0);
        let passed = Rect::new(-100.0, -50.0, 200.0, 100.0);
        let (area, zoom) = preview_area(passed, seen, 8.0).expect("in the window");
        assert_eq!(area, seen);
        assert_eq!(zoom, 8.0);
        assert!(area.width() * zoom > 480.0);
        // A huge window's worth: held to the budget.
        let big = Rect::new(0.0, 0.0, 1000.0, 1000.0);
        let (_, zoom) = preview_area(big, big, 8.0).expect("in the window");
        assert!(zoom < 8.0);
        assert!(1000.0 * zoom * 1000.0 * zoom <= PREVIEW_MAX_PIXELS + 1.0);
        // Nothing in the window: nothing drawn.
        assert!(preview_area(Rect::new(200.0, 0.0, 210.0, 10.0), seen, 8.0).is_none());
    }

    /// A drop shadow dragged: the object drawn alone shows the shadow
    /// where it is now, beside the object (D#4226).
    #[test]
    fn a_dragged_shadow_shows_in_the_low_resolution_picture() {
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 30.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("a square");
        app.run(tracedraw_core::Command::SetFill {
            shapes: vec![id],
            fill: Fill::Solid(Color::rgb8(255, 0, 0)),
        });
        app.select(vec![id]);
        app.tool = Tool::DropShadow;
        let start = Point::new(20.0, 20.0);
        app.drag = Drag::Shadow { shape: id, start };
        app.drag_new_shadow(id, start, start + Vec2::new(15.0, -15.0), true);
        assert_eq!(app.effect_drag_shape(), Some(id));
        let shape = app.doc().shape_on_page(id).expect("the square");
        assert!(shape.shadow.is_some());
        let area = drawn_area(app.doc(), &shape);
        assert!(area.width() > 25.0, "the shadow widens it: {area:?}");
        let zoom = 4.0;
        let (rgba, w, h) = render_area(app.doc(), app.page, area, zoom).expect("a picture");
        let painted = rgba.chunks_exact(4).filter(|p| p[3] > 0).count();
        assert!(painted > 0, "{w}x{h}");
        let dark = rgba
            .chunks_exact(4)
            .filter(|p| p[3] > 40 && p[0] < 120 && p[1] < 120 && p[2] < 120)
            .count();
        assert!(dark > 20, "the shadow is drawn: {dark}");
        app.drag = Drag::None;
        assert_eq!(app.effect_drag_shape(), None);
    }

    /// The picture during a shadow drag is of the page as it is, every
    /// object in the part drawn: painted on the paper over the page's
    /// older picture, a 50% black shadow stays 50% (it read 75%, painted
    /// over its old self) and an object under the shadow still shows
    /// (#4829).
    #[test]
    fn the_drag_picture_holds_the_whole_page_with_the_shadow_painted_once() {
        let mut app = App::headless();
        let under = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(60.0, 0.0, 70.0, 10.0),
                radius: 0.0,
                corners: None,
            })
            .expect("a square under the shadow");
        app.run(tracedraw_core::Command::SetFill {
            shapes: vec![under],
            fill: Fill::Solid(Color::rgb8(0, 0, 255)),
        });
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 30.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("a square");
        app.run(tracedraw_core::Command::SetFill {
            shapes: vec![id],
            fill: Fill::Solid(Color::rgb8(255, 0, 0)),
        });
        app.select(vec![id]);
        app.tool = Tool::DropShadow;
        let start = Point::new(20.0, 20.0);
        app.drag = Drag::Shadow { shape: id, start };
        app.drag_new_shadow(id, start, start + Vec2::new(15.0, -15.0), true);
        let mut shape = app.doc().shape_on_page(id).expect("the square");
        let mut sh = shape.shadow.expect("a shadow");
        sh.opacity = 0.5;
        sh.blur = 0.0;
        sh.color = Color::rgb8(0, 0, 0);
        shape.shadow = Some(sh);
        app.run(tracedraw_core::Command::SetShadow { shapes: vec![id], shadow: Some(sh) });
        let area = Rect::new(0.0, -10.0, 80.0, 40.0);
        let zoom = 2.0;
        let (rgba, w, _) = render_area(app.doc(), app.page, area, zoom).expect("a picture");
        let at = |x: f64, y: f64| {
            let px = ((x - area.x0) * zoom) as usize;
            let py = ((area.y1 - y) * zoom) as usize;
            let i = (py * w as usize + px) * 4;
            [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
        };
        let blue = at(65.0, 5.0);
        assert!(blue[2] > 200 && blue[3] > 200, "the other object is in it: {blue:?}");
        // The shadow beside the square: half black once.
        let s = shape.shadow_box();
        let o = sh.bounds(s);
        let p = at(o.x1 - 2.0, o.y0 + 2.0);
        let a = i32::from(p[3]);
        assert!((a - 128).abs() < 20 && p[0] < 10, "50% black: {p:?}");
        app.drag = Drag::None;
    }
}
