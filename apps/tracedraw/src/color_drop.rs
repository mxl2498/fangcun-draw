//! Dragging a colour from a palette: dropped inside an object it becomes
//! the object's fill, dropped on the object's outline the outline's
//! colour, dropped on the document palette it joins it. The object need
//! not be selected and the selection stays as it was. No Color takes the
//! fill or the outline away. See docs/behavior/color-palettes.md.

use crate::app::App;
use egui::Pos2;
use tracedraw_core::{Color, Fill, ShapeId};

/// How near an object's outline a drop counts as on it, screen points.
const OUTLINE_PX: f64 = 4.0;

/// What a colour dropped at a point goes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorTarget {
    Fill(ShapeId),
    Outline(ShapeId),
    /// The end handle of a drop shadow (Drop Shadow tool): its colour.
    Shadow(ShapeId),
    DocumentPalette,
    /// The default palette's bar, at this place in its colours: it joins
    /// it there, a built-in palette becoming a copy of the user's first
    /// (discussion #5217).
    MainPalette(usize),
    /// The bar of the user's palette (by its index): it joins it.
    Palette(usize),
    Nothing,
}

impl App {
    /// The user's palette whose bar lies at `at` (screen), shown now and
    /// taking colours.
    pub fn palette_bar_at(&self, at: Pos2) -> Option<usize> {
        self.palette_drop_rects
            .iter()
            .rev()
            .find(|(_, r)| r.contains(at))
            .map(|(i, _)| *i)
            .filter(|i| {
                self.palette_takes_colors(*i)
                    && self.visible_palettes.iter().skip(1).any(|k| k == i)
            })
    }

    /// What a colour dropped at `at` (screen) would change.
    pub fn color_target(&self, at: Pos2) -> ColorTarget {
        if self.doc_palette_rect.is_some_and(|r| r.contains(at)) && self.has_document() {
            return ColorTarget::DocumentPalette;
        }
        if let Some(i) = self.palette_bar_at(at) {
            return ColorTarget::Palette(i);
        }
        if let Some(k) = self
            .main_palette_strip
            .and_then(|g| g.insert_index(at))
            .filter(|_| !self.visible_palettes.is_empty() && self.has_document())
        {
            return ColorTarget::MainPalette(k);
        }
        if !self.canvas_rect.contains(at) || !self.has_document() || self.show_welcome {
            return ColorTarget::Nothing;
        }
        let p = self.view.to_page(at);
        if self.shadow_handle_at(p) == Some(crate::shadow_tool::ShadowHandle::End) {
            if let Some((id, ..)) = self.selected_shadow() {
                return ColorTarget::Shadow(id);
            }
        }
        // A square at an end of the blend in hand (Blend tool): the fill
        // of that end's object, wherever the square lies on it, as the
        // middle of a letter may be outside its outline (#965).
        if let Some(id) = self.blend_end_object_at(p) {
            return ColorTarget::Fill(id);
        }
        // Inside a closed object counts even when it has no fill yet.
        let Some(id) = self.hit_test_inside(p) else {
            return ColorTarget::Nothing;
        };
        let Some(shape) = self.doc().find_shape(id) else {
            return ColorTarget::Nothing;
        };
        // Anywhere on a thick outline as it shows, too (#1935).
        let tol = OUTLINE_PX / f64::from(self.view.zoom.max(1e-6))
            + crate::interaction::outline_reach(shape, shape.transform);
        if crate::canvas::path_within(&shape.page_path(), p, tol) {
            ColorTarget::Outline(id)
        } else {
            ColorTarget::Fill(id)
        }
    }

    /// The object a fill dragged from the status bar would go to at `at`
    /// (screen): the one under the pointer, inside or on its outline.
    pub fn fill_target(&self, at: Pos2) -> Option<ShapeId> {
        match self.color_target(at) {
            ColorTarget::Fill(id) | ColorTarget::Outline(id) => Some(id),
            _ => None,
        }
    }

    /// Drop a whole `fill` (colour, fountain, pattern, none) on the object
    /// at `at`; the selection stays as it was. False when nothing took it.
    pub fn drop_fill(&mut self, fill: Fill, at: Pos2) -> bool {
        // A flat colour let go on a palette joins it (discussion #5217).
        if let Fill::Solid(c) = fill {
            if matches!(
                self.color_target(at),
                ColorTarget::MainPalette(_) | ColorTarget::Palette(_) | ColorTarget::DocumentPalette
            ) {
                return self.drop_color(Some(c), at);
            }
        }
        let Some(id) = self.fill_target(at) else {
            return false;
        };
        let saved = std::mem::replace(&mut self.selection, vec![id]);
        self.apply_fill(fill);
        self.selection = saved;
        true
    }

    /// Drop `color` (`None`: No Color) at `at` (screen); false when
    /// nothing took it.
    pub fn drop_color(&mut self, color: Option<Color>, at: Pos2) -> bool {
        if let Some(c) = color {
            if self.drop_on_fill_line(c, self.view.to_page(at)) || self.drop_on_color_point(c, at) {
                return true;
            }
        }
        match self.color_target(at) {
            ColorTarget::Palette(i) => match color {
                Some(c) => self.add_colors_to_palette(i, &[c]),
                None => false,
            },
            ColorTarget::MainPalette(k) => match color {
                Some(c) => self.add_color_to_main_palette(c, k),
                None => false,
            },
            ColorTarget::DocumentPalette => match color {
                Some(c) => {
                    self.add_to_document_palette(c);
                    true
                }
                None => false,
            },
            ColorTarget::Fill(id) => {
                let saved = std::mem::replace(&mut self.selection, vec![id]);
                self.apply_fill(color.map(Fill::Solid).unwrap_or(Fill::None));
                self.selection = saved;
                true
            }
            ColorTarget::Outline(id) => {
                let saved = std::mem::replace(&mut self.selection, vec![id]);
                self.apply_outline_color(color);
                self.selection = saved;
                true
            }
            ColorTarget::Shadow(id) => match color {
                Some(c) => {
                    self.set_shadow_color(id, c);
                    true
                }
                None => false,
            },
            ColorTarget::Nothing => false,
        }
    }
}

impl App {
    /// `color` goes into the default palette's colours at place `at`
    /// (discussion #5217). A built-in palette cannot change, so the bar
    /// first gets a copy of it of the user's, kept with their palettes,
    /// and shows that from then on. A colour the palette has moves to
    /// the place. False when the palette is locked or nothing changed.
    pub fn add_color_to_main_palette(&mut self, color: Color, at: usize) -> bool {
        let Some(mut main) = self.visible_palettes.first().copied() else {
            return false;
        };
        if self.palette_locked(main) {
            return false;
        }
        if let Some(p) = self.palettes.get(main).filter(|p| p.builtin) {
            // A colour dragged within the built-in palette leaves it be.
            if p.colors.iter().any(|(_, c)| *c == color) {
                return false;
            }
            let Some(copy) = self.duplicate_palette(main) else {
                return false;
            };
            if let Some(p) = self.palettes.get(copy) {
                self.settings.main_palette = crate::settings::palette_id(p);
            }
            main = copy;
        }
        if !self.palette_takes_colors(main) {
            return false;
        }
        let name = crate::ui::palette::name_of(self, color);
        let Some(p) = self.palettes.get_mut(main) else {
            return false;
        };
        let mut at = at.min(p.colors.len());
        if let Some(had) = p.colors.iter().position(|(_, c)| *c == color) {
            if had == at || had + 1 == at {
                return false;
            }
            let entry = p.colors.remove(had);
            if had < at {
                at -= 1;
            }
            p.colors.insert(at, entry);
        } else {
            p.colors.insert(at, (name, color));
        }
        if let Some(path) = p.path.clone() {
            if let Err(e) = crate::palette::save_palette(p, &path) {
                log::warn!("palette {}: {e}", path.display());
            }
        }
        self.store_user_palettes();
        self.visible_palettes.clear();
        self.rebuild_palette();
        self.settings.save();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::geometry::{Point, Rect};
    use tracedraw_core::ShapeKind;

    fn app_with_rect() -> (App, ShapeId) {
        let mut app = App::headless();
        app.canvas_rect = egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 600.0));
        let page = app.page_rect();
        app.view.fit(page, app.canvas_rect);
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 60.0, 40.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        app.select(vec![id]);
        app.apply_fill(Fill::Solid(Color::rgb8(0, 0, 255)));
        app.select(Vec::new());
        (app, id)
    }

    #[test]
    fn a_fill_dropped_on_an_object_replaces_its_fill() {
        let (mut app, id) = app_with_rect();
        let inside = app.view.to_screen(Point::new(35.0, 25.0));
        let green = Fill::Solid(Color::rgb8(0, 200, 0));
        assert!(app.drop_fill(green.clone(), inside));
        assert_eq!(
            app.doc().find_shape(id).map(|s| s.fill.clone()),
            Some(green)
        );
        assert!(app.selection.is_empty());
        let outside = app.view.to_screen(Point::new(150.0, 150.0));
        assert!(!app.drop_fill(Fill::None, outside));
    }

    #[test]
    fn colours_dropped_inside_fill_and_on_the_outline_colour_the_outline() {
        let (mut app, id) = app_with_rect();
        let red = Color::rgb8(255, 0, 0);
        let inside = app.view.to_screen(Point::new(35.0, 25.0));
        assert_eq!(app.color_target(inside), ColorTarget::Fill(id));
        assert!(app.drop_color(Some(red), inside));
        let s = app.doc().find_shape(id).cloned().expect("shape");
        assert_eq!(s.fill, Fill::Solid(red));
        // The selection stays as it was (nothing).
        assert!(app.selection.is_empty());
        // On the edge: the outline.
        let green = Color::rgb8(0, 160, 0);
        let edge = app.view.to_screen(Point::new(35.0, 10.0));
        assert_eq!(app.color_target(edge), ColorTarget::Outline(id));
        assert!(app.drop_color(Some(green), edge));
        let s = app.doc().find_shape(id).cloned().expect("shape");
        assert_eq!(s.stroke.map(|st| st.color), Some(green));
        assert_eq!(s.fill, Fill::Solid(red));
        // No Color inside takes the fill away; one undo brings it back.
        assert!(app.drop_color(None, inside));
        assert_eq!(
            app.doc().find_shape(id).map(|s| s.fill.clone()),
            Some(Fill::None)
        );
        app.undo();
        assert_eq!(
            app.doc().find_shape(id).map(|s| s.fill.clone()),
            Some(Fill::Solid(red))
        );
        // Empty page and outside the drawing: nothing.
        let empty = app.view.to_screen(Point::new(150.0, 200.0));
        assert_eq!(app.color_target(empty), ColorTarget::Nothing);
        assert!(!app.drop_color(Some(red), empty));
        assert!(!app.drop_color(Some(red), Pos2::new(5000.0, 5000.0)));
    }

    #[test]
    fn an_object_without_a_fill_takes_one_inside() {
        let (mut app, _filled) = app_with_rect();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(100.0, 100.0, 150.0, 140.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rect");
        let s = app.doc().find_shape(id).cloned().expect("shape");
        assert_eq!(s.fill, Fill::None);
        let inside = app.view.to_screen(Point::new(125.0, 120.0));
        assert_eq!(app.color_target(inside), ColorTarget::Fill(id));
        let red = Color::rgb8(255, 0, 0);
        assert!(app.drop_color(Some(red), inside));
        assert_eq!(
            app.doc().find_shape(id).map(|s| s.fill.clone()),
            Some(Fill::Solid(red))
        );
    }

    #[test]
    fn colours_dropped_on_the_document_palette_join_it() {
        let (mut app, _id) = app_with_rect();
        let row = egui::Rect::from_min_size(Pos2::new(0.0, 700.0), egui::vec2(800.0, 24.0));
        app.doc_palette_rect = Some(row);
        let at = row.center();
        assert_eq!(app.color_target(at), ColorTarget::DocumentPalette);
        let teal = Color::rgb8(0, 128, 128);
        assert!(app.drop_color(Some(teal), at));
        assert!(app.doc().palette.contains(&teal));
        // No Color has nothing to add.
        assert!(!app.drop_color(None, at));
    }

    /// Discussion #5217: a colour dropped on the default palette joins
    /// it where it was let go; the built-in palette becomes a copy of the
    /// user's that the bar shows from then on, and a colour it has moves.
    #[test]
    fn a_colour_dropped_on_the_default_palette_joins_it_there() {
        let (mut app, _) = app_with_rect();
        let main = app.visible_palettes[0];
        assert!(app.palettes[main].builtin);
        let n = app.palettes[main].colors.len();
        let geom = crate::ui::palette::StripGeom {
            rect: egui::Rect::from_min_size(egui::pos2(0.0, 700.0), egui::vec2(800.0, 26.0)),
            origin: egui::pos2(0.0, 700.0),
            vertical: false,
            stride: 18.0,
            cols: 30,
            lines: 1,
            scroll: 0,
            no_color: true,
        };
        app.main_palette_strip = Some(geom);
        // On the left half of the fourth slot (the No Color well first):
        // before the third colour.
        let at = egui::pos2(77.0 + 1.0 + 3.0 * 18.0 + 4.0, 712.0);
        assert_eq!(geom.insert_index(at), Some(2));
        let odd = Color::rgb8(12, 34, 56);
        assert_eq!(app.color_target(at), ColorTarget::MainPalette(2));
        assert!(app.drop_color(Some(odd), at));
        let now = app.visible_palettes[0];
        assert_ne!(now, main, "a copy of the user's");
        assert!(!app.palettes[now].builtin);
        assert!(app.palettes[main].builtin && app.palettes[main].colors.len() == n);
        assert_eq!(app.palettes[now].colors.len(), n + 1);
        assert_eq!(app.palettes[now].colors[2].1, odd);
        assert_eq!(app.palette.get(2).map(|e| e.1), Some(odd));
        // Moved to the front by a second drop.
        let front = egui::pos2(77.0 + 1.0 + 18.0 + 2.0, 712.0);
        assert!(app.drop_color(Some(odd), front));
        assert_eq!(app.palettes[now].colors[0].1, odd);
        assert_eq!(app.palettes[now].colors.len(), n + 1);
        // A whole flat fill dragged there goes the same way.
        let teal = Color::rgb8(0, 128, 128);
        assert!(app.drop_fill(Fill::Solid(teal), at));
        assert_eq!(app.palettes[now].colors[2].1, teal);
    }
}
