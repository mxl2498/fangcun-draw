//! White Underbase (#5584): a white ink object under the selection, for
//! printing on dark garments or film (DTF) and other dark or clear
//! materials: the outer edge of everything selected (Create Boundary),
//! filled with the spot ink "White" with no outline, pulled in by a
//! choke so the white does not peek out round the edges, and put behind
//! the lowest selected object. One undo step.

use crate::app::App;
use crate::ops::Shaping;
use tracedraw_core::{document::ShapeKind, geometry::Affine, Color, Command, Fill};

/// The spot ink's name the underbase uses.
pub const WHITE_INK: &str = "White";

/// How far inside the art's edge the menu command keeps the white, mm.
pub const CHOKE_MM: f64 = 0.3;

impl App {
    /// Make the white underbase of the selection, `choke_mm` inside its
    /// edge (0 for none). The new object is selected; false when nothing
    /// was made.
    pub fn white_underbase(&mut self, choke_mm: f64) -> bool {
        let sel = self.selection.clone();
        if sel.is_empty() || !self.has_document() {
            return false;
        }
        let lowest = *sel.iter().min_by_key(|id| self.z_key(**id)).expect("not empty");
        let mark = self.engine.begin_group();
        // The white leaves the holes of the art bare (#6811).
        self.boundary_keeps_holes = true;
        self.shaping_with(Shaping::Boundary, true, true);
        self.boundary_keeps_holes = false;
        let made: Vec<_> = self.selection.iter().copied().filter(|id| !sel.contains(id)).collect();
        if made.is_empty() {
            self.engine.end_group(mark, "White Underbase");
            self.select(sel);
            return false;
        }
        let ink = match self.doc().inks.iter().find(|i| i.name.eq_ignore_ascii_case(WHITE_INK)) {
            Some(i) => i.id,
            None => crate::ui::color_docker::add_ink(
                self,
                WHITE_INK.to_string(),
                Color::Cmyk { c: 0.0, m: 0.0, y: 0.0, k: 0.0 },
            ),
        };
        let white = Color::Spot { ink, tint: 1.0, c: 0.0, m: 0.0, y: 0.0, k: 0.0 };
        let mut replacements = Vec::new();
        for id in &made {
            let Some(s) = self.doc().find_shape(*id) else { continue };
            let mut s = s.clone();
            if choke_mm > 0.0 {
                let path = tracedraw_core::shaping::offset(&s.page_path(), -choke_mm);
                if path.elements().is_empty() {
                    continue;
                }
                s.kind = ShapeKind::Path { path, closed: true };
                s.transform = Affine::IDENTITY;
            }
            s.fill = Fill::Solid(white);
            s.stroke = None;
            s.overprint_fill = false;
            s.name = Some(WHITE_INK.to_string());
            replacements.push((*id, s));
        }
        let mut cmds = vec![Command::ReplaceShapes { replacements }];
        cmds.push(Command::PlaceBeside {
            shapes: made.clone(),
            reference: lowest,
            in_front: false,
        });
        if let Err(e) = self.engine.run_batch("White Underbase", &cmds) {
            self.status = e.to_string();
        }
        self.engine.end_group(mark, "White Underbase");
        self.select(made);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::geometry::Rect;
    use tracedraw_core::Shape;

    #[test]
    fn the_underbase_is_white_ink_behind_and_choked() {
        let mut app = App::headless();
        let id = app.engine.new_shape_id();
        let mut s = Shape::new(id, ShapeKind::Rect { rect: Rect::new(10.0, 10.0, 50.0, 40.0), radius: 0.0, corners: None });
        s.fill = Fill::Solid(Color::rgb8(200, 20, 20));
        let layer = app.active_layer().expect("a layer");
        app.run(Command::AddShape { layer, shape: s });
        app.select(vec![id]);
        let steps = app.engine.undo_len();
        assert!(app.white_underbase(1.0));
        assert_eq!(app.engine.undo_len(), steps + 1, "one undo step");
        let base = app.selection[0];
        let b = app.doc().find_shape(base).unwrap().clone();
        let Fill::Solid(Color::Spot { ink, .. }) = b.fill else { panic!("white ink fill") };
        assert_eq!(app.doc().inks.iter().find(|i| i.id == ink).unwrap().name, WHITE_INK);
        assert!(b.stroke.is_none());
        // Choked by 1 mm on every side.
        let r = tracedraw_core::geometry::Shape::bounding_box(&b.page_path());
        assert!((r.x0 - 11.0).abs() < 0.05 && (r.x1 - 49.0).abs() < 0.05, "{r:?}");
        // Behind the art.
        assert!(app.z_key(base) < app.z_key(id));
        // A second underbase uses the same ink.
        app.select(vec![id]);
        assert!(app.white_underbase(0.0));
        assert_eq!(app.doc().inks.iter().filter(|i| i.name == WHITE_INK).count(), 1);
    }
}
