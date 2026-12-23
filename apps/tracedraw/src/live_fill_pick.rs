//! A live fill chosen on its own (#4300): the areas the Area Fill tool
//! paints with Live on are drawn by their group, not objects of their
//! own, so the Pick tool could not take one to change its colour. A
//! Ctrl+click on a live fill (where none of the group's lines is) chooses
//! it: the group is selected, the fill outlined, and the colour a palette
//! or the colour panels give goes to that fill alone; No Color takes it
//! away.

use crate::app::App;
use tracedraw_core::geometry::Point;
use tracedraw_core::live::Effect;
use tracedraw_core::{Color, Command, Fill, Shape, ShapeId, ShapeKind};

/// The live paint of `s`: its fills and whether the lines count as wide
/// as drawn.
fn live_paint(s: &Shape) -> Option<(&[(f64, f64, Color)], bool)> {
    s.effects.iter().find_map(|e| match e {
        Effect::LivePaint { fills, edges, .. } => Some((fills.as_slice(), *edges)),
        _ => None,
    })
}

impl App {
    /// Ctrl+click with the Pick tool at `p` (page): choose the live fill
    /// drawn there, the topmost group's, when no object of the group is
    /// under the pointer. Whether a fill was chosen.
    pub fn pick_live_fill(&mut self, p: Point) -> bool {
        self.live_fill_pick = None;
        let tol = self.object_pick_tol();
        let found = self
            .page_layers()
            .into_iter()
            .rev()
            .filter(|l| l.visible && !l.locked && self.layer_in_reach(l.id))
            .flat_map(|l| l.shapes.iter().rev())
            .filter(|s| s.visible && !s.locked)
            .find_map(|s| {
                let (fills, edges) = live_paint(s)?;
                if !matches!(s.kind, ShapeKind::Group { .. }) || !self.children_hit(s, p, tol).is_empty() {
                    return None;
                }
                let local = s.transform.inverse() * p;
                tracedraw_core::live_paint::fill_at(s, fills, local, edges).map(|i| (s.id, i))
            });
        let Some((group, index)) = found else {
            return false;
        };
        self.select(vec![group]);
        self.live_fill_pick = Some((group, index));
        self.status = crate::i18n::tr("status.live_fill_chosen");
        true
    }

    /// Whether `id` is a group with live fills.
    pub fn has_live_paint(&self, id: ShapeId) -> bool {
        self.doc()
            .find_shape(id)
            .and_then(live_paint)
            .is_some_and(|(fills, _)| !fills.is_empty())
    }

    /// The live fill chosen, while its group is the selection.
    pub fn chosen_live_fill(&self) -> Option<(ShapeId, usize)> {
        let (group, index) = self.live_fill_pick?;
        if self.selection != [group] {
            return None;
        }
        let s = self.doc().find_shape(group)?;
        let (fills, _) = live_paint(s)?;
        (index < fills.len()).then_some((group, index))
    }

    /// The colour of a palette or a colour panel for the chosen live
    /// fill: a plain colour recolours it, No Color takes it away; other
    /// fills leave it. Whether the fill took it.
    pub fn color_live_fill(&mut self, fill: &Fill) -> bool {
        let Some((group, index)) = self.chosen_live_fill() else {
            return false;
        };
        let color = match fill {
            Fill::Solid(c) => Some(*c),
            Fill::None => None,
            _ => return false,
        };
        let Some(mut effects) = self.doc().find_shape(group).map(|s| s.effects.clone()) else {
            return false;
        };
        for e in &mut effects {
            if let Effect::LivePaint { fills, .. } = e {
                match color {
                    Some(c) => {
                        if let Some(f) = fills.get_mut(index) {
                            f.2 = c;
                        }
                    }
                    None => {
                        if index < fills.len() {
                            fills.remove(index);
                        }
                    }
                }
            }
        }
        effects.retain(|e| !matches!(e, Effect::LivePaint { fills, .. } if fills.is_empty()));
        self.run(Command::SetEffects {
            shape: group,
            effects,
        });
        if color.is_none() {
            self.live_fill_pick = None;
        }
        true
    }

    /// The outline of the chosen live fill on the page, for the canvas to
    /// mark it.
    pub fn chosen_live_fill_path(&self) -> Option<tracedraw_core::geometry::BezPath> {
        let (group, index) = self.chosen_live_fill()?;
        let s = self.doc().shape_on_page(group)?;
        let (fills, edges) = live_paint(&s)?;
        let &(x, y, _) = fills.get(index)?;
        let walls = self.symbols_drawn(&s);
        let area = tracedraw_core::live_paint::fill_region_with(&walls, Point::new(x, y), edges)?;
        Some(s.transform * area)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::geometry::BezPath;

    fn line(app: &mut App, a: (f64, f64), b: (f64, f64)) -> ShapeId {
        let mut p = BezPath::new();
        p.move_to(a);
        p.line_to(b);
        app.new_shape(ShapeKind::Path {
            path: p,
            closed: false,
        })
        .expect("line")
    }

    /// #4300: Ctrl+click on a live fill chooses it; a palette colour then
    /// recolours that fill alone, not the group's lines; No Color takes
    /// it away.
    #[test]
    fn a_live_fill_is_chosen_and_recoloured_on_its_own() {
        let mut app = App::headless();
        app.view.zoom = 2.0;
        let ids = vec![
            line(&mut app, (100.0, 100.0), (160.0, 100.0)),
            line(&mut app, (160.0, 100.0), (160.0, 160.0)),
            line(&mut app, (160.0, 160.0), (100.0, 160.0)),
            line(&mut app, (100.0, 160.0), (100.0, 100.0)),
            line(&mut app, (130.0, 90.0), (130.0, 170.0)),
        ];
        app.select(ids);
        app.group_selection();
        let group = app.selection[0];
        app.area_fill_live = true;
        app.area_fill_mode = 1;
        app.area_fill_color = Color::rgb8(255, 0, 0);
        assert!(app.live_paint_at(Point::new(115.0, 130.0)));
        assert!(app.live_paint_at(Point::new(145.0, 130.0)));
        let kids_fill = |app: &App| match &app.doc().find_shape(group).expect("group").kind {
            ShapeKind::Group { children } => children.iter().map(|c| c.fill.clone()).collect::<Vec<_>>(),
            _ => Vec::new(),
        };
        let before = kids_fill(&app);
        app.select(Vec::new());
        // Not on a fill: nothing chosen.
        assert!(!app.pick_live_fill(Point::new(300.0, 300.0)));
        assert!(app.pick_live_fill(Point::new(145.0, 120.0)));
        assert_eq!(app.selection, vec![group]);
        assert!(app.chosen_live_fill_path().is_some());
        let blue = Color::rgb8(0, 0, 255);
        app.apply_fill(Fill::Solid(blue));
        let s = app.doc().find_shape(group).expect("group").clone();
        let (fills, _) = live_paint(&s).expect("live paint");
        assert_eq!(fills.len(), 2);
        assert_eq!(fills[0].2, Color::rgb8(255, 0, 0));
        assert_eq!(fills[1].2, blue);
        // The lines keep their look.
        assert_eq!(kids_fill(&app), before);
        // No Color takes the chosen fill away.
        app.apply_fill(Fill::None);
        let s = app.doc().find_shape(group).expect("group").clone();
        assert_eq!(live_paint(&s).map(|(f, _)| f.len()), Some(1));
        // Another selection lets the fill go.
        assert!(app.pick_live_fill(Point::new(115.0, 120.0)));
        app.select(Vec::new());
        assert!(app.chosen_live_fill().is_none());
    }
}
