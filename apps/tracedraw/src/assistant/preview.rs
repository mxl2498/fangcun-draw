//! Isolated preview (A08): simulate the move on a copy of the drawing
//! before anything is committed.
//!
//! The preview is built on a fresh `Engine` over a clone of the current
//! `Document`, so showing it, switching between the old and the new box
//! and cancelling it never touch the original document, its undo history
//! or its saved state. The preview is bound to the selection snapshot it
//! was built from (A05): when the drawing, page or selection changes it
//! becomes stale, Apply is refused and the input is kept for a new
//! preview (spec: 预览失效 | 禁用应用，保留输入).

use crate::app::App;
use crate::assistant::guard::{check_app, GuardPolicy};
use crate::assistant::movement::{plan, MoveDirection, MoveError};
use crate::assistant::snapshot::SelectionSnapshot;
use tracedraw_core::document::Document;
use tracedraw_core::geometry::Rect;
use tracedraw_core::{Affine, Command, Engine, ShapeId};

/// Why a preview could not be built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewError {
    /// The direction and distance cannot be planned.
    Distance(MoveError),
    /// The A06 target guard refuses the selection.
    Blocked,
    /// The isolated copy could not be transformed or read back.
    Failed,
}

/// One isolated preview of a move, with its before and after boxes.
#[derive(Debug, Clone)]
pub struct PreviewState {
    /// The selection as it was when the preview was built; the preview
    /// only holds while this snapshot still holds.
    pub snapshot: SelectionSnapshot,
    pub direction: MoveDirection,
    pub distance_mm: f64,
    /// The displacement of the move in mm.
    pub dx: f64,
    pub dy: f64,
    /// The box of the selection on the original drawing, in mm.
    pub before: Rect,
    /// The box of the same objects after the move on the isolated copy.
    pub after: Rect,
    /// true shows the old box, false the previewed new box.
    pub show_before: bool,
}

impl PreviewState {
    /// How many objects the preview covers.
    pub fn len(&self) -> usize {
        self.snapshot.len()
    }

    /// Whether the preview covers no object.
    pub fn is_empty(&self) -> bool {
        self.snapshot.is_empty()
    }

    /// Whether the preview holds: the drawing, page, revision and the
    /// selected objects are still what they were when it was built.
    pub fn is_valid(&self, app: &App) -> bool {
        self.snapshot.still_holds(app)
    }

    /// Why the preview is stale, as a language key, or `None` while it
    /// still holds.
    pub fn stale_reason(&self, app: &App) -> Option<&'static str> {
        if self.is_valid(app) {
            None
        } else {
            Some(self.snapshot.stale_reason(app))
        }
    }

    /// The box shown now: the original box in the before view, the
    /// previewed box in the after view.
    pub fn shown_bounds(&self) -> Rect {
        if self.show_before {
            self.before
        } else {
            self.after
        }
    }

    /// Switch between the before and after views; returns whether the
    /// before view is shown now.
    pub fn toggle(&mut self) -> bool {
        self.show_before = !self.show_before;
        self.show_before
    }
}

/// The page-space box around `ids` in `doc`, if any of them is there.
fn bounds_of(doc: &Document, ids: &[ShapeId]) -> Option<Rect> {
    ids.iter()
        .filter_map(|id| doc.shape_on_page(*id))
        .map(|shape| shape.bounds())
        .reduce(|a, b| a.union(b))
}

/// Build an isolated preview of moving the selection by `distance_mm` in
/// `direction`. Reads the App only; the original document, history and
/// save state are not touched.
pub fn build(
    app: &App,
    direction: MoveDirection,
    distance_mm: f64,
) -> Result<PreviewState, PreviewError> {
    let (dx, dy) = plan(direction, distance_mm).map_err(PreviewError::Distance)?;
    let report = check_app(app, &GuardPolicy::default());
    if !report.can_apply() {
        return Err(PreviewError::Blocked);
    }
    let snapshot = SelectionSnapshot::take(app);
    if snapshot.is_empty() {
        return Err(PreviewError::Blocked);
    }
    let before = snapshot.bounds().ok_or(PreviewError::Failed)?;
    let ids: Vec<ShapeId> = snapshot.objects.iter().map(|o| o.id).collect();
    let mut isolated = Engine::new(app.doc().clone());
    isolated
        .run(&Command::TransformShapes {
            shapes: ids.clone(),
            transform: Affine::translate((dx, dy)),
        })
        .map_err(|_| PreviewError::Failed)?;
    let after = bounds_of(isolated.document(), &ids).ok_or(PreviewError::Failed)?;
    Ok(PreviewState {
        snapshot,
        direction,
        distance_mm,
        dx,
        dy,
        before,
        after,
        show_before: false,
    })
}

/// Apply the previewed move to the real drawing, consuming the preview.
/// Returns how many objects moved, or `None` when the preview was stale
/// or the target guard refuses the selection now; in either case the
/// original drawing is unchanged when `None` is returned.
pub fn apply(app: &mut App) -> Option<usize> {
    let preview = app.assistant_preview.take()?;
    if !preview.is_valid(app) {
        super::history::failed(app);
        return None;
    }
    crate::assistant::movement::apply(app, preview.direction, preview.distance_mm)
}

/// Cancel the preview: the input stays, nothing else changes.
pub fn cancel(app: &mut App) {
    app.assistant_preview = None;
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::document::ShapeKind;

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

    fn bounds(app: &App, id: ShapeId) -> Rect {
        app.doc().find_shape(id).expect("shape").bounds()
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.01
    }

    fn same_rect(a: Rect, b: Rect) -> bool {
        close(a.x0, b.x0) && close(a.y0, b.y0) && close(a.x1, b.x1) && close(a.y1, b.y1)
    }

    // The DesignSuite performance case: 50 columns by 20 rows, selecting
    // the last rectangle of each row so the selection spans the drawing.
    fn thousand_rectangles() -> App {
        let mut doc = Document::default();
        let mut selection = Vec::new();
        for row in 0..20 {
            for column in 0..50 {
                let id = doc.ids_mut().shape();
                let x = f64::from(column) * 4.0;
                let y = f64::from(row) * 4.0;
                let shape = tracedraw_core::Shape::new(
                    id,
                    ShapeKind::Rect {
                        rect: Rect::new(x, y, x + 2.0, y + 2.0),
                        radius: 0.0,
                        corners: None,
                    },
                );
                doc.pages[0].layers[0].shapes.push(shape);
                if column == 49 {
                    selection.push(id);
                }
            }
        }
        let mut app = App::headless();
        app.page = doc.pages[0].id;
        app.engine = Engine::new(doc);
        app.select(selection);
        app
    }

    #[test]
    fn twenty_of_a_thousand_move_only_in_the_preview() {
        let app = thousand_rectangles();
        let original = app.doc().clone();
        let selection = app.selection.clone();
        let revision = app.engine.revision();
        let undo = app.engine.undo_len();
        let dirty = app.engine.is_dirty();
        assert_eq!(original.pages[0].layers[0].shapes.len(), 1_000);
        let preview = build(&app, MoveDirection::Right, 3.0).expect("preview");
        assert_eq!(preview.len(), 20);
        assert!(same_rect(
            preview.before,
            Rect::new(196.0, 0.0, 198.0, 78.0)
        ));
        assert!(same_rect(preview.after, Rect::new(199.0, 0.0, 201.0, 78.0)));
        assert!(preview.is_valid(&app));
        assert_eq!(app.doc(), &original);
        assert_eq!(app.selection, selection);
        assert_eq!(app.engine.revision(), revision);
        assert_eq!(app.engine.undo_len(), undo);
        assert_eq!(app.engine.is_dirty(), dirty);
    }

    // Time only the local build. The first preview on this drawing is
    // separate from the 30 warm samples, and the shared CI clock is no gate.
    #[test]
    #[ignore = "manual timing: run in release mode with --ignored --nocapture"]
    fn thousand_object_preview_latency() {
        let app = thousand_rectangles();
        let measure = || {
            let start = web_time::Instant::now();
            let preview = build(&app, MoveDirection::Right, 3.0).expect("preview");
            let elapsed = start.elapsed();
            assert_eq!(preview.len(), 20);
            assert!(same_rect(preview.after, Rect::new(199.0, 0.0, 201.0, 78.0)));
            elapsed
        };
        let first = measure();
        let mut samples: Vec<_> = (0..30).map(|_| measure()).collect();
        samples.sort_unstable();
        // Nearest rank: 15th and 29th of 30, respectively.
        let percentile = |p: usize| samples[(samples.len() * p).div_ceil(100) - 1];
        eprintln!(
            "preview {}/{}: 1000 objects, 20 selected, first {first:?}, n={}, P50 {:?}, P95 {:?} (target 250 ms)",
            std::env::consts::OS,
            std::env::consts::ARCH,
            samples.len(),
            percentile(50),
            percentile(95),
        );
    }

    /// A preview shows the old and the new box; switching between them,
    /// and just holding the preview, leaves the original document, its
    /// history and its saved state exactly as they were.
    #[test]
    fn a_preview_leaves_the_document_history_and_save_state_alone() {
        let (app, id) = app_with_rect();
        let instance = app.engine.instance();
        let revision = app.engine.revision();
        let undo_len = app.engine.undo_len();
        let dirty = app.engine.is_dirty();
        let selection = app.selection.clone();

        let mut preview = build(&app, MoveDirection::Up, 3.0).expect("preview");
        assert_eq!(preview.len(), 1);
        assert!(same_rect(preview.before, Rect::new(10.0, 10.0, 40.0, 30.0)));
        assert!(same_rect(preview.after, Rect::new(10.0, 7.0, 40.0, 27.0)));
        assert!(!preview.show_before, "the preview view comes first");
        assert!(same_rect(preview.shown_bounds(), preview.after));

        assert!(preview.toggle(), "switches to the before view");
        assert!(same_rect(preview.shown_bounds(), preview.before));
        assert!(!preview.toggle());
        assert!(same_rect(preview.shown_bounds(), preview.after));
        assert!(preview.is_valid(&app));
        assert_eq!(preview.stale_reason(&app), None);

        assert_eq!(app.engine.instance(), instance);
        assert_eq!(app.engine.revision(), revision);
        assert_eq!(app.engine.undo_len(), undo_len);
        assert_eq!(app.engine.is_dirty(), dirty);
        assert_eq!(app.selection, selection);
        assert!(same_rect(
            bounds(&app, id),
            Rect::new(10.0, 10.0, 40.0, 30.0)
        ));
    }

    /// Applying a valid preview moves once and one undo restores it.
    #[test]
    fn applying_a_preview_moves_once_and_one_undo_restores() {
        let (mut app, id) = app_with_rect();
        let preview = build(&app, MoveDirection::Up, 3.0).expect("preview");
        app.assistant_preview = Some(preview);
        let moved = apply(&mut app).expect("applied");
        assert_eq!(moved, 1);
        assert!(app.assistant_preview.is_none(), "the preview is consumed");
        assert!(same_rect(
            bounds(&app, id),
            Rect::new(10.0, 7.0, 40.0, 27.0)
        ));
        assert!(
            apply(&mut app).is_none(),
            "a consumed preview cannot apply twice"
        );
        assert!(same_rect(
            bounds(&app, id),
            Rect::new(10.0, 7.0, 40.0, 27.0)
        ));

        app.undo();
        assert!(same_rect(
            bounds(&app, id),
            Rect::new(10.0, 10.0, 40.0, 30.0)
        ));
    }

    /// Cancelling keeps the document, the history and the typed input.
    #[test]
    fn cancelling_a_preview_changes_nothing_else() {
        let (mut app, id) = app_with_rect();
        app.assistant_move.direction = MoveDirection::Left;
        app.assistant_move.distance_text = "2.5".to_string();
        let revision = app.engine.revision();
        let undo_len = app.engine.undo_len();
        app.assistant_preview = Some(build(&app, MoveDirection::Left, 2.5).expect("preview"));
        assert!(app.assistant_preview.is_some());
        cancel(&mut app);
        assert!(app.assistant_preview.is_none());
        assert_eq!(app.assistant_move.distance_text, "2.5");
        assert_eq!(app.assistant_move.direction, MoveDirection::Left);
        assert_eq!(app.engine.revision(), revision);
        assert_eq!(app.engine.undo_len(), undo_len);
        assert!(same_rect(
            bounds(&app, id),
            Rect::new(10.0, 10.0, 40.0, 30.0)
        ));
    }

    /// A preview turns stale when the selection or the drawing changes,
    /// and applying it then does nothing.
    #[test]
    fn a_stale_preview_is_refused_and_changes_nothing() {
        let (mut app, id) = app_with_rect();
        let preview = build(&app, MoveDirection::Up, 3.0).expect("preview");
        app.assistant_preview = Some(preview);
        app.select(vec![]);
        let preview = app.assistant_preview.as_ref().expect("still there");
        assert!(!preview.is_valid(&app));
        assert_eq!(
            preview.stale_reason(&app),
            Some("assistant.stale_selection")
        );
        assert!(apply(&mut app).is_none());
        assert!(same_rect(
            bounds(&app, id),
            Rect::new(10.0, 10.0, 40.0, 30.0)
        ));
        assert!(app.assistant_preview.is_none());

        app.select(vec![id]);
        let revision = app.engine.revision();
        app.assistant_preview = Some(build(&app, MoveDirection::Up, 3.0).expect("preview"));
        app.run(Command::SetTitle {
            title: "edited".to_string(),
        });
        let preview = app.assistant_preview.as_ref().expect("still there");
        assert_eq!(preview.stale_reason(&app), Some("assistant.stale_changed"));
        assert!(apply(&mut app).is_none());
        assert!(app.engine.revision() > revision);
        assert!(same_rect(
            bounds(&app, id),
            Rect::new(10.0, 10.0, 40.0, 30.0)
        ));
    }

    /// A preview is refused for an empty or locked selection and for a
    /// distance that cannot be planned.
    #[test]
    fn a_preview_refuses_blocked_targets_and_bad_distances() {
        let mut app = App::headless();
        assert_eq!(
            build(&app, MoveDirection::Up, 3.0).err(),
            Some(PreviewError::Blocked)
        );
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 40.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("a shape");
        app.select(vec![id]);
        assert_eq!(
            build(&app, MoveDirection::Up, 0.0).err(),
            Some(PreviewError::Distance(MoveError::Zero))
        );
        app.run(Command::SetLocked {
            shapes: vec![id],
            locked: true,
        });
        assert_eq!(
            build(&app, MoveDirection::Up, 3.0).err(),
            Some(PreviewError::Blocked)
        );
        assert!(app.assistant_preview.is_none());
    }
}
