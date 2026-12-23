//! Objects dragged from one drawing's window into another's (discussion
//! #5215), for working with two monitors: a move with the Pick tool let
//! go over another drawing, in a window of its own (#2904) or tiled in
//! the main window (Window > Tile), puts copies of the selection there,
//! under the pointer, and makes that drawing the active one with the
//! copies selected. The objects dragged stay where they were in their own
//! drawing.
//!
//! Each frame the windows that show a drawing other than the active one
//! say where it lies on the desktop and how its view maps it
//! ([`note_parked`]), and the active window says where the pointer and
//! its own canvas are ([`note_active`]). A release outside the active
//! canvas, over one of those drawings, is such a drop. Two drawings in
//! the same place (windows over each other) are told apart by the order
//! they were drawn in: the one drawn last is taken.

use crate::app::{App, Drag};
use crate::view::View;
use tracedraw_core::geometry::{Affine, Point, Vec2};
use tracedraw_core::Command;

/// A drawing shown in a window other than the active one's.
#[derive(Debug, Clone, Copy)]
pub struct ParkedSpot {
    /// The window's drawing and its number (`DocSlot::drawing`, `window`).
    pub key: (u64, u32),
    /// Where its drawing shows on the desktop.
    pub rect: egui::Rect,
    /// Its window's top left corner on the desktop.
    pub origin: egui::Vec2,
    /// Its view, in its window's own points.
    pub view: View,
}

/// The top left corner of the window `ctx` draws, on the desktop; none
/// where the system does not say (tests, the browser).
fn window_origin(ctx: &egui::Context) -> egui::Vec2 {
    ctx.input(|i| i.viewport().inner_rect)
        .map(|r| r.min.to_vec2())
        .unwrap_or(egui::Vec2::ZERO)
}

/// The window of drawing slot `i`, whose page is shown in `rect` (that
/// window's points) with the view `App::peek` put in place.
pub fn note_parked(app: &mut App, ctx: &egui::Context, i: usize, rect: egui::Rect) {
    let Some(slot) = app.docs.get(i) else {
        return;
    };
    let origin = window_origin(ctx);
    app.parked_spots.push(ParkedSpot {
        key: (slot.drawing, slot.window),
        rect: rect.translate(origin),
        origin,
        view: app.view,
    });
}

/// The active window: where the pointer and the canvas are on the
/// desktop.
pub fn note_active(app: &mut App, ctx: &egui::Context) {
    let origin = window_origin(ctx);
    app.canvas_desktop = Some(app.canvas_rect.translate(origin));
    if let Some(p) = ctx.input(|i| i.pointer.latest_pos()) {
        app.pointer_desktop = Some(p + origin);
    }
}

impl App {
    /// The drawing (its slot) and the point on its page a move let go
    /// now would copy the selection to; none over the active canvas or
    /// away from any other drawing.
    pub fn window_drop_target(&self) -> Option<(usize, Point)> {
        if !matches!(self.drag, Drag::Move { .. }) && !matches!(self.drag, Drag::None) {
            return None;
        }
        let p = self.pointer_desktop?;
        if self.canvas_desktop.is_some_and(|c| c.contains(p)) {
            return None;
        }
        let here = self.docs.get(self.active_doc).map(|d| d.drawing);
        let spot = self
            .parked_spots
            .iter()
            .chain(self.parked_spots_prev.iter())
            .rev()
            .find(|s| s.rect.contains(p) && Some(s.key.0) != here)?;
        let i = self
            .docs
            .iter()
            .position(|d| (d.drawing, d.window) == spot.key)?;
        let at = spot.view.to_page(p - spot.origin);
        (at.x.is_finite() && at.y.is_finite()).then_some((i, at))
    }

    /// Copies of the selected objects go into the drawing of slot `i`,
    /// centred on `at` on its page, on its active layer, as one undo step
    /// of that drawing, which becomes the active one with them selected.
    /// False when nothing was copied.
    pub fn copy_selection_to_drawing(&mut self, i: usize, at: Point) -> bool {
        if i == self.active_doc || i >= self.docs.len() {
            return false;
        }
        let shapes = self.selected_shapes();
        let Some(bounds) = self.selection_bounds() else {
            return false;
        };
        if shapes.is_empty() {
            return false;
        }
        let styles = self.doc().object_styles.clone();
        self.switch_document(i);
        let Some(layer) = self.active_layer() else {
            return false;
        };
        let c = bounds.center();
        let d = Vec2::new(at.x - c.x, at.y - c.y);
        let d = if d.x.is_finite() && d.y.is_finite() {
            d
        } else {
            Vec2::ZERO
        };
        let here = self.doc().object_styles.clone();
        let mut ids = Vec::new();
        let mut cmds = Vec::new();
        for s in shapes {
            let id = self.engine.new_shape_id();
            let mut shape = crate::app::reid_pub(s, id, &mut self.engine);
            crate::styles::keep_links_to(&mut shape, &styles, &here);
            shape.transform_by(Affine::translate(d));
            ids.push(id);
            cmds.push(Command::AddShape { layer, shape });
        }
        if let Err(e) = self.engine.run_batch("Copy from Another Drawing", &cmds) {
            self.status = e.to_string();
            return false;
        }
        self.select(ids);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::geometry::Rect;
    use tracedraw_core::ShapeKind;

    fn count(app: &App) -> usize {
        app.doc().pages.iter().flat_map(|p| p.layers.iter()).map(|l| l.shapes.len()).sum()
    }

    /// Discussion #5215: a move let go over another drawing's window
    /// copies the selection there, under the pointer; over the active
    /// canvas it is an ordinary move.
    #[test]
    fn objects_let_go_over_another_drawing_are_copied_there() {
        let mut app = App::headless();
        let a = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 30.0, 20.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.select(vec![a]);
        let first = app.active_doc;
        app.new_document();
        let second = app.active_doc;
        assert_ne!(first, second);
        let empty = count(&app);
        app.switch_document(first);
        app.select(vec![a]);
        // The active canvas at the left of the desktop, the second
        // drawing's window at its right, its view at 1 point a mm.
        app.canvas_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        app.canvas_desktop = Some(app.canvas_rect);
        let mut view = app.view;
        view.zoom = 1.0;
        view.origin = egui::pos2(0.0, 600.0);
        let slot = &app.docs[second];
        app.parked_spots.push(ParkedSpot {
            key: (slot.drawing, slot.window),
            rect: egui::Rect::from_min_size(egui::pos2(1000.0, 0.0), egui::vec2(600.0, 600.0)),
            origin: egui::vec2(1000.0, 0.0),
            view,
        });
        // Over the active canvas: nothing to copy to.
        app.pointer_desktop = Some(egui::pos2(400.0, 300.0));
        assert!(app.window_drop_target().is_none());
        // Over the other window.
        app.pointer_desktop = Some(egui::pos2(1100.0, 300.0));
        let (i, at) = app.window_drop_target().expect("target");
        assert_eq!(i, second);
        let expect = view.to_page(egui::pos2(100.0, 300.0));
        assert!((at.x - expect.x).abs() < 1e-6 && (at.y - expect.y).abs() < 1e-6);
        assert!(app.copy_selection_to_drawing(i, at));
        assert_eq!(app.active_doc, second);
        assert_eq!(count(&app), empty + 1);
        let b = app.selection_bounds().expect("copied");
        assert!((b.center().x - at.x).abs() < 1e-6);
        assert!((b.width() - 20.0).abs() < 1e-6);
        // The first drawing still has its rectangle where it was.
        app.switch_document(first);
        let r = app.doc().find_shape(a).map(|s| s.bounds()).expect("kept");
        assert!((r.center().x - 20.0).abs() < 1e-6);
    }
}
