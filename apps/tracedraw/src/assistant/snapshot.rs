//! The selection snapshot (A05): an immutable picture of what the
//! assistant's plan will act on.
//!
//! A snapshot records the drawing it was taken from, its revision, the
//! page, the objects chosen and what was true about them. A plan made
//! against a snapshot may only be applied while the snapshot still holds:
//! another page, another drawing, an undo or a change to the objects
//! themselves makes it stale, and the plan is refused rather than applied
//! to whatever is selected now (the spec's rule: a late answer must never
//! land on a new selection).

use crate::app::App;
use tracedraw_core::document::{Shape, ShapeKind};
use tracedraw_core::geometry::Rect;
use tracedraw_core::{Fill, PageId, ShapeId, Stroke};

/// What one object was when the snapshot was taken.
#[derive(Debug, Clone, PartialEq)]
pub struct ObjectSnapshot {
    pub id: ShapeId,
    /// Its name, as the drawing gives it.
    pub name: Option<String>,
    /// Its box on the page, in mm.
    pub bounds: Rect,
    /// Whether it was locked, and whether it was shown.
    pub locked: bool,
    pub visible: bool,
    /// Its transparency, 1.0 = opaque.
    pub opacity: f64,
    /// What kind of object it was: a rectangle, a text, a group and so
    /// on, named for the interface.
    pub kind: ObjectKind,
    /// Its fill and its outline, as they were.
    pub fill: Option<String>,
    pub stroke: Option<String>,
    /// The font size of a text object, in pt.
    pub font_size_pt: Option<f64>,
    /// The text of a text object, as it was.
    pub text: Option<String>,
}

/// The kind of an object, named the way the interface names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectKind {
    Rectangle,
    Ellipse,
    Polygon,
    Curve,
    Text,
    Group,
    ClipFrame,
    Bitmap,
    Other,
}

impl ObjectKind {
    /// The kind of `kind`.
    pub fn of(kind: &ShapeKind) -> Self {
        match kind {
            ShapeKind::Rect { .. } => ObjectKind::Rectangle,
            ShapeKind::Ellipse { .. } => ObjectKind::Ellipse,
            ShapeKind::Polygon { .. } => ObjectKind::Polygon,
            ShapeKind::Path { .. } => ObjectKind::Curve,
            ShapeKind::Text { .. } => ObjectKind::Text,
            ShapeKind::Group { .. } => ObjectKind::Group,
            ShapeKind::ClipFrame { .. } => ObjectKind::ClipFrame,
            ShapeKind::Bitmap { .. } => ObjectKind::Bitmap,
            _ => ObjectKind::Other,
        }
    }

    /// The interface's name of the kind.
    pub fn name(self) -> &'static str {
        match self {
            ObjectKind::Rectangle => "assistant.kind_rectangle",
            ObjectKind::Ellipse => "assistant.kind_ellipse",
            ObjectKind::Polygon => "assistant.kind_polygon",
            ObjectKind::Curve => "assistant.kind_curve",
            ObjectKind::Text => "assistant.kind_text",
            ObjectKind::Group => "assistant.kind_group",
            ObjectKind::ClipFrame => "assistant.kind_clip_frame",
            ObjectKind::Bitmap => "assistant.kind_bitmap",
            ObjectKind::Other => "assistant.kind_other",
        }
    }
}

/// A picture of the selection, with the drawing it belongs to.
#[derive(Debug, Clone, PartialEq)]
pub struct SelectionSnapshot {
    /// The drawing (its engine instance), so a snapshot of another
    /// drawing is never mistaken for this one.
    pub instance: u64,
    /// The revision of the drawing the snapshot was taken at.
    pub revision: u64,
    /// The page the objects were on.
    pub page: PageId,
    /// The objects, in the drawing's order.
    pub objects: Vec<ObjectSnapshot>,
}

impl SelectionSnapshot {
    /// Take a snapshot of the current selection.
    pub fn take(app: &App) -> Self {
        let objects = app.selected_rc().iter().map(object_snapshot).collect();
        SelectionSnapshot {
            instance: app.engine.instance(),
            revision: app.engine.revision(),
            page: app.page,
            objects,
        }
    }

    /// How many objects the snapshot holds.
    pub fn len(&self) -> usize {
        self.objects.len()
    }

    /// Whether the snapshot holds no object.
    pub fn is_empty(&self) -> bool {
        self.objects.is_empty()
    }

    /// The box around all the objects, if there are any.
    pub fn bounds(&self) -> Option<Rect> {
        self.objects
            .iter()
            .map(|o| o.bounds)
            .reduce(|a, b| a.union(b))
    }

    /// Whether the snapshot still holds: the same drawing, the same page,
    /// the same revision and the same objects, each as it was.
    pub fn still_holds(&self, app: &App) -> bool {
        if self.instance != app.engine.instance() {
            return false;
        }
        if self.page != app.page {
            return false;
        }
        if self.revision != app.engine.revision() {
            return false;
        }
        if self.objects.len() != app.selection.len() {
            return false;
        }
        // The same objects, in the same order.
        if !self
            .objects
            .iter()
            .map(|o| o.id)
            .eq(app.selection.iter().copied())
        {
            return false;
        }
        // And each of them as it was: a shape that changed under the
        // plan (its box, its lock, its text) makes the plan stale.
        let now: Vec<ObjectSnapshot> = app.selected_rc().iter().map(object_snapshot).collect();
        now == self.objects
    }

    /// Why the snapshot no longer holds, for the user.
    pub fn stale_reason(&self, app: &App) -> &'static str {
        if self.instance != app.engine.instance() {
            return "assistant.stale_other_drawing";
        }
        if self.page != app.page {
            return "assistant.stale_other_page";
        }
        if self.revision != app.engine.revision() {
            return "assistant.stale_changed";
        }
        if self.objects.len() != app.selection.len() {
            return "assistant.stale_selection";
        }
        if !self
            .objects
            .iter()
            .map(|o| o.id)
            .eq(app.selection.iter().copied())
        {
            return "assistant.stale_selection";
        }
        "assistant.stale_changed"
    }
}

/// What one object was, read from its own data.
fn object_snapshot(shape: &Shape) -> ObjectSnapshot {
    let kind = ObjectKind::of(&shape.kind);
    let (font_size_pt, text) = match &shape.kind {
        ShapeKind::Text { spans, .. } => {
            let size = spans.iter().map(|s| s.size_pt).fold(f64::MIN, f64::max);
            let size = if size == f64::MIN { None } else { Some(size) };
            let text: String = spans.iter().map(|s| s.text.as_str()).collect();
            (size, Some(text))
        }
        _ => (None, None),
    };
    ObjectSnapshot {
        id: shape.id,
        name: shape.name.clone(),
        bounds: shape.bounds(),
        locked: shape.locked,
        visible: shape.visible,
        opacity: shape.opacity,
        kind,
        fill: fill_name(&shape.fill),
        stroke: stroke_name(shape.stroke.as_ref()),
        font_size_pt,
        text,
    }
}

/// The fill as it is written down, or None for no fill.
fn fill_name(fill: &Fill) -> Option<String> {
    match fill {
        Fill::None => None,
        Fill::Solid(c) => Some(format!("{:?}", c)),
        other => Some(format!("{:?}", other)),
    }
}

/// The outline as it is written down, or None for no outline.
fn stroke_name(stroke: Option<&Stroke>) -> Option<String> {
    stroke.map(|s| format!("{:?}", s.width))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::geometry::Rect;

    fn snapshot_of(objects: Vec<ObjectSnapshot>) -> SelectionSnapshot {
        SelectionSnapshot {
            instance: 1,
            revision: 7,
            page: PageId(1),
            objects,
        }
    }

    fn object(id: u32) -> ObjectSnapshot {
        ObjectSnapshot {
            id: ShapeId(id as u64),
            name: None,
            bounds: Rect::new(0.0, 0.0, 10.0, 10.0),
            locked: false,
            visible: true,
            opacity: 1.0,
            kind: ObjectKind::Rectangle,
            fill: None,
            stroke: None,
            font_size_pt: None,
            text: None,
        }
    }

    #[test]
    fn a_snapshot_of_nothing_is_empty() {
        let s = snapshot_of(vec![]);
        assert!(s.is_empty());
        assert_eq!(s.len(), 0);
        assert!(s.bounds().is_none());
    }

    #[test]
    fn the_bounds_of_a_snapshot_cover_its_objects() {
        let mut a = object(1);
        a.bounds = Rect::new(0.0, 0.0, 10.0, 10.0);
        let mut b = object(2);
        b.bounds = Rect::new(20.0, 0.0, 30.0, 10.0);
        let s = snapshot_of(vec![a, b]);
        let r = s.bounds().unwrap();
        assert_eq!(r.x0, 0.0);
        assert_eq!(r.x1, 30.0);
    }

    #[test]
    fn a_change_of_the_objects_makes_the_snapshot_different() {
        let a = object(1);
        let mut b = a.clone();
        b.locked = true;
        assert_ne!(a, b);
    }
}

#[cfg(test)]
mod app_tests {
    use super::*;
    use crate::app::App;
    use tracedraw_core::document::ShapeKind;
    use tracedraw_core::geometry::Rect;

    /// A drawing with one rectangle on it, chosen.
    fn app_with_rect() -> (App, ShapeId) {
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 40.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("a shape");
        app.select(vec![id]);
        (app, id)
    }

    /// The snapshot of a selection holds while nothing changes (A05).
    #[test]
    fn a_snapshot_holds_while_the_drawing_stands_still() {
        let (app, id) = app_with_rect();
        let snapshot = SelectionSnapshot::take(&app);
        assert_eq!(snapshot.len(), 1);
        assert_eq!(snapshot.objects[0].id, id);
        assert!(snapshot.still_holds(&app));
        assert_eq!(snapshot.stale_reason(&app), "assistant.stale_changed");
    }

    /// Another page: the snapshot no longer holds, and says so.
    #[test]
    fn a_snapshot_does_not_hold_after_another_page() {
        let (mut app, _) = app_with_rect();
        app.add_page();
        app.goto_page(1);
        let snapshot = SelectionSnapshot::take(&app);
        app.goto_page(0);
        assert!(!snapshot.still_holds(&app));
        assert_eq!(snapshot.stale_reason(&app), "assistant.stale_other_page");
    }

    /// An undo: the drawing changed, so the snapshot no longer holds.
    #[test]
    fn a_snapshot_does_not_hold_after_an_undo() {
        let (mut app, _) = app_with_rect();
        let snapshot = SelectionSnapshot::take(&app);
        app.undo();
        assert!(!snapshot.still_holds(&app));
        assert_eq!(snapshot.stale_reason(&app), "assistant.stale_changed");
    }

    /// Another selection: the snapshot no longer holds, and says that
    /// the selection changed rather than the drawing.
    #[test]
    fn a_snapshot_does_not_hold_after_the_selection_changed() {
        let (mut app, id) = app_with_rect();
        let snapshot = SelectionSnapshot::take(&app);
        app.select(vec![]);
        assert!(!snapshot.still_holds(&app));
        assert_eq!(snapshot.stale_reason(&app), "assistant.stale_selection");
        app.select(vec![id]);
        assert!(snapshot.still_holds(&app));
    }

    /// The snapshot says what the objects were: their kind, their box
    /// and their size.
    #[test]
    fn a_snapshot_says_what_the_objects_were() {
        let (app, _) = app_with_rect();
        let snapshot = SelectionSnapshot::take(&app);
        let object = &snapshot.objects[0];
        assert_eq!(object.kind, ObjectKind::Rectangle);
        assert_eq!(object.bounds.x0, 10.0);
        assert_eq!(object.bounds.x1, 40.0);
        assert_eq!(object.bounds.y1, 30.0);
        assert!(!object.locked);
    }
}
