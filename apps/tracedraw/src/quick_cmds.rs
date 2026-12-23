//! Small selection commands asked for in 0.60: Add to Group and Extract
//! from Group (#5718), Extract Selected from a clip frame (#5617), Highlight and Remove Highlight on characters
//! (#5619) and Ctrl+A by kind
//! (#5441). Each is one step on the Undo list.

use crate::app::App;
use tracedraw_core::{Color, Command, Fill, Shape, ShapeId, ShapeKind};

/// The group the selected objects go into with Add to Group: the last
/// group picked, so a click on the group after the objects says which.
pub(crate) fn target_group(selected: &[Shape], order: &[ShapeId]) -> Option<ShapeId> {
    order.iter().rev().copied().find(|id| {
        selected
            .iter()
            .any(|s| s.id == *id && matches!(s.kind, ShapeKind::Group { .. }))
    })
}

impl App {
    /// Object > Group > Add to Group: the selected objects go into the
    /// selected group (the last one picked), over its objects.
    pub fn can_add_to_group(&self) -> bool {
        self.selection.len() >= 2 && target_group(&self.selected_shapes(), &self.selection).is_some()
    }

    pub fn add_to_group(&mut self) {
        let Some(group) = target_group(&self.selected_shapes(), &self.selection) else {
            return;
        };
        let shapes: Vec<ShapeId> = self.selection.iter().copied().filter(|id| *id != group).collect();
        if shapes.is_empty() {
            return;
        }
        self.run(Command::PlaceInGroup { shapes, group });
        self.select(vec![group]);
    }

    /// The selected objects that sit in a group, with that group.
    fn grouped_selection(&self) -> Vec<(ShapeId, ShapeId)> {
        let doc = self.doc();
        self.selection
            .iter()
            .filter_map(|id| {
                let parent = *doc.ancestors(*id).last()?;
                matches!(doc.find_shape(parent)?.kind, ShapeKind::Group { .. }).then_some((*id, parent))
            })
            .collect()
    }

    /// Object > Group > Extract from Group: the selected objects inside a
    /// group come out of it, just above it, where they show; a group left
    /// empty goes.
    pub fn can_extract_from_group(&self) -> bool {
        !self.grouped_selection().is_empty()
    }

    pub fn extract_from_group(&mut self) {
        let pairs = self.grouped_selection();
        if pairs.is_empty() {
            return;
        }
        let mark = self.engine.begin_group();
        let mut out = Vec::new();
        let mut groups: Vec<ShapeId> = pairs.iter().map(|p| p.1).collect();
        groups.dedup();
        for g in groups {
            let shapes: Vec<ShapeId> = pairs.iter().filter(|p| p.1 == g).map(|p| p.0).collect();
            out.extend(shapes.iter().copied());
            self.run(Command::PlaceBeside {
                shapes,
                reference: g,
                in_front: true,
            });
            let empty = matches!(
                self.doc().find_shape(g).map(|s| &s.kind),
                Some(ShapeKind::Group { children }) if children.is_empty()
            );
            if empty {
                self.run(Command::DeleteShapes { shapes: vec![g] });
            }
        }
        self.engine.end_group(mark, "Extract from Group");
        self.select(out);
    }

    /// The selected objects inside a clip frame's contents, with the
    /// innermost clip frame holding each.
    fn clipped_selection(&self) -> Vec<(ShapeId, ShapeId)> {
        let doc = self.doc();
        self.selection
            .iter()
            .filter_map(|id| {
                let clip = doc.ancestors(*id).into_iter().rev().find(|a| {
                    doc.find_shape(*a).is_some_and(|s| match &s.kind {
                        ShapeKind::ClipFrame { frame, .. } => frame.id != *id,
                        _ => false,
                    })
                })?;
                Some((*id, clip))
            })
            .collect()
    }

    /// Object > Clip Frame > Extract Selected (#5617): only the selected
    /// objects of the contents come out, the rest stay clipped.
    pub fn can_extract_selected_from_clip(&self) -> bool {
        !self.clipped_selection().is_empty()
    }

    pub fn extract_selected_from_clip(&mut self) {
        let pairs = self.clipped_selection();
        if pairs.is_empty() {
            return;
        }
        let mut clips: Vec<ShapeId> = pairs.iter().map(|p| p.1).collect();
        clips.dedup();
        let cmds: Vec<Command> = clips
            .iter()
            .map(|c| Command::ExtractFromClip {
                clip: *c,
                shapes: pairs.iter().filter(|p| p.1 == *c).map(|p| p.0).collect(),
            })
            .collect();
        let out: Vec<ShapeId> = pairs.iter().map(|p| p.0).collect();
        let mark = self.engine.begin_group();
        for c in cmds {
            self.run(c);
        }
        self.engine.end_group(mark, "Extract Selected Contents");
        self.select(out);
    }

    /// Text > Highlight (#5619): the selected characters (or the whole
    /// selected texts) get the highlight colour behind them, the colour
    /// last used for it.
    pub fn highlight_text(&mut self) {
        let c = self.settings.highlight_color;
        crate::ui::text_docker::edit_spans(self, move |sp| sp.background = Some(Fill::Solid(c)));
    }

    /// Text > Remove Highlight: the background behind the characters goes.
    pub fn remove_highlight(&mut self) {
        crate::ui::text_docker::edit_spans(self, |sp| sp.background = None);
    }

    /// Whether Highlight and Remove Highlight have a text to work on.
    pub fn can_highlight(&self) -> bool {
        self.editing_text()
            || self.table_edit.is_some()
            || self
                .selected_shapes()
                .iter()
                .any(|s| matches!(s.kind, ShapeKind::Text { .. }))
    }

    /// Ctrl+A with Options > Edit > "Ctrl+A selects the same kind first"
    /// (#5441): with objects selected, the first press takes every object
    /// of the page of the same kinds; when that is what is selected
    /// already, all objects. False when it chose nothing different, so
    /// the plain Select All runs.
    pub fn select_all_same_kind(&mut self) -> bool {
        if !self.settings.select_all_same_kind_first || self.selection.is_empty() {
            return false;
        }
        let selected = self.selected_shapes();
        let mut ids = self.similar_ids(&selected, crate::select_similar::Similar::Kind);
        ids.sort();
        ids.dedup();
        let mut now = self.selection.clone();
        now.sort();
        if ids.is_empty() || ids == now {
            return false;
        }
        self.select(ids);
        true
    }
}

impl App {
    /// Whether the preview step of Space by rows and columns is still the
    /// last step on the Undo list (nothing was done to the drawing since).
    fn rows_columns_preview_on_top(&self) -> bool {
        self.rows_columns_preview == Some(self.engine.revision())
            && self.engine.undo_label() == Some(ROWS_COLUMNS_LABEL)
    }

    /// Space by rows and columns shown with the gaps as they stand
    /// (#5437): the step of the last preview is taken back first, so the
    /// objects move from where they were; Apply does the same and keeps
    /// the panel open for more changes.
    pub fn preview_rows_and_columns(&mut self) {
        if self.rows_columns_preview_on_top() {
            self.undo();
        }
        self.rows_columns_preview = None;
        let [gx, gy] = self.rows_columns_gap;
        let before = self.engine.revision();
        self.space_rows_and_columns(gx, gy);
        if self.engine.revision() != before {
            self.rows_columns_preview = Some(self.engine.revision());
        }
    }

    /// OK: the spacing shown stays, one step on the Undo list.
    pub fn keep_rows_and_columns(&mut self) {
        if self.rows_columns_preview.is_none() {
            self.preview_rows_and_columns();
        }
        self.rows_columns_preview = None;
    }

    /// Cancel: the objects go back where they were before the preview,
    /// Apply included.
    pub fn cancel_rows_and_columns(&mut self) {
        if self.rows_columns_preview_on_top() {
            self.undo();
        }
        self.rows_columns_preview = None;
    }
}

/// The name of the Space by rows and columns step.
pub(crate) const ROWS_COLUMNS_LABEL: &str = "Space Rows and Columns";

/// The highlight colour new settings start with: a light yellow.
pub fn default_highlight() -> Color {
    Color::rgb8(255, 240, 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::geometry::{Point, Rect};
    use tracedraw_core::TextSpan;

    fn span(t: &str, font: &str) -> TextSpan {
        TextSpan::new(t, font, 12.0)
    }

    fn rect_at(app: &mut App, x: f64) -> ShapeId {
        let id = app.engine.new_shape_id();
        let shape = Shape::new(
            id,
            ShapeKind::Rect {
                rect: Rect::new(x, 0.0, x + 10.0, 10.0),
                radius: 0.0,
                corners: Default::default(),
            },
        );
        let layer = app.active_layer().unwrap();
        app.run(Command::AddShape { layer, shape });
        id
    }

    #[test]
    fn add_to_group_and_extract_from_group() {
        let mut app = App::headless();
        let a = rect_at(&mut app, 0.0);
        let b = rect_at(&mut app, 20.0);
        let c = rect_at(&mut app, 40.0);
        app.select(vec![a, b]);
        app.group_selection();
        let g = app.selection[0];
        // c, then the group: c joins it, in one step.
        app.select(vec![c, g]);
        assert!(app.can_add_to_group());
        app.add_to_group();
        match &app.doc().find_shape(g).unwrap().kind {
            ShapeKind::Group { children } => assert_eq!(children.len(), 3),
            _ => panic!("group"),
        }
        // a and b come out above the group; c alone stays in it.
        app.select(vec![a, b]);
        assert!(app.can_extract_from_group());
        app.extract_from_group();
        assert!(app.doc().shape(a).is_ok() && app.doc().shape(b).is_ok());
        match &app.doc().find_shape(g).unwrap().kind {
            ShapeKind::Group { children } => assert_eq!(children.len(), 1),
            _ => panic!("group"),
        }
        // The last one out takes the empty group with it, one Undo back.
        app.select(vec![c]);
        app.extract_from_group();
        assert!(app.doc().find_shape(g).is_none());
        assert!(app.doc().shape(c).is_ok());
        app.undo();
        assert!(app.doc().find_shape(g).is_some());
        let _ = Point::ZERO;
    }

    #[test]
    fn extract_selected_leaves_the_rest_clipped() {
        let mut app = App::headless();
        let a = rect_at(&mut app, 0.0);
        let b = rect_at(&mut app, 2.0);
        let frame = rect_at(&mut app, 1.0);
        app.run(Command::PlaceInside {
            contents: vec![a, b],
            frame,
        });
        app.select(vec![a]);
        assert!(app.can_extract_selected_from_clip());
        app.extract_selected_from_clip();
        assert!(app.doc().shape(a).is_ok());
        assert_eq!(app.selection, vec![a]);
        match &app.doc().shape(frame).unwrap().1.kind {
            ShapeKind::ClipFrame { contents, .. } => assert_eq!(contents.len(), 1),
            _ => panic!("clip frame"),
        }
    }

    #[test]
    fn ctrl_a_by_kind_takes_the_same_kind_then_everything() {
        let mut app = App::headless();
        let a = rect_at(&mut app, 0.0);
        let b = rect_at(&mut app, 20.0);
        let id = app.engine.new_shape_id();
        let mut path = tracedraw_core::geometry::BezPath::new();
        path.move_to((0.0, 0.0));
        path.line_to((5.0, 5.0));
        let layer = app.active_layer().unwrap();
        app.run(Command::AddShape {
            layer,
            shape: Shape::new(id, ShapeKind::Path { path, closed: false }),
        });
        app.select(vec![a]);
        // Off: nothing changes Ctrl+A.
        assert!(!app.select_all_same_kind());
        app.settings.select_all_same_kind_first = true;
        assert!(app.select_all_same_kind());
        let mut sel = app.selection.clone();
        sel.sort();
        assert_eq!(sel, vec![a, b]);
        // The second press: the plain Select All.
        assert!(!app.select_all_same_kind());
    }

    #[test]
    fn rows_and_columns_preview_apply_ok_and_cancel() {
        let mut app = App::headless();
        let a = rect_at(&mut app, 0.0);
        let b = rect_at(&mut app, 30.0);
        app.select(vec![a, b]);
        let x_of = |app: &App, id| app.doc().shape_on_page(id).unwrap().bounds().x0;
        let b0 = x_of(&app, b);
        app.rows_columns_gap = [5.0, 5.0];
        app.preview_rows_and_columns();
        assert!((x_of(&app, b) - 15.0).abs() < 1e-6);
        // A new gap moves them from where they were, still one step.
        app.rows_columns_gap = [8.0, 5.0];
        app.preview_rows_and_columns();
        assert!((x_of(&app, b) - 18.0).abs() < 1e-6);
        // Cancel: back where they were.
        app.cancel_rows_and_columns();
        assert!((x_of(&app, b) - b0).abs() < 1e-9);
        // OK keeps it as one Undo step.
        app.preview_rows_and_columns();
        app.keep_rows_and_columns();
        assert!(app.rows_columns_preview.is_none());
        app.undo();
        assert!((x_of(&app, b) - b0).abs() < 1e-9);
    }

    #[test]
    fn highlight_puts_the_colour_behind_the_text_and_takes_it_away() {
        let mut app = App::headless();
        let id = app.engine.new_shape_id();
        let layer = app.active_layer().unwrap();
        app.run(Command::AddShape {
            layer,
            shape: Shape::new(
                id,
                ShapeKind::Text {
                    spans: vec![span("Hello", "A")],
                    origin: Point::new(0.0, 0.0),
                    frame: None,
                    align: Default::default(),
                    para: Default::default(),
                    on_path: None,
                },
            ),
        });
        app.select(vec![id]);
        assert!(app.can_highlight());
        app.highlight_text();
        let bg = |app: &App| match &app.doc().find_shape(id).unwrap().kind {
            ShapeKind::Text { spans, .. } => spans[0].background.clone(),
            _ => None,
        };
        assert_eq!(bg(&app), Some(Fill::Solid(default_highlight())));
        app.remove_highlight();
        assert_eq!(bg(&app), None);
    }
}
