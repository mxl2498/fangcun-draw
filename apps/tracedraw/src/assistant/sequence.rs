//! Multi-step instructions (B06): one sentence, several steps, a
//! per-step difference preview.
//!
//! The spec asks that one sentence may move first and then change the
//! font size, with the preview showing each step's difference (同一句内先
//! 移动再改字号；预览显示逐项差异). This module joins the three pieces:
//! - [`intent::parse_all`] splits a sentence at its separators and parses
//!   each clause into an [`Intent`];
//! - [`build`] turns the intents into `batch::PlanStep`s for the selected
//!   objects and simulates them in order on an isolated `Engine` over a
//!   clone of the drawing — the original document, its history and its
//!   saved state are never touched. A font scale acts on the selected
//!   text objects only (the same rule as `style::scale_fonts`);
//! - [`SequencePreview`] keeps, for every step, the objects it changes,
//!   its displacement or font factor, the box before and after it and
//!   the largest font size before and after it — the per-step difference
//!   for the panel to show — plus the whole-selection box before and
//!   after and a before/after toggle. It is bound to the A05 selection
//!   snapshot: a changed drawing, page or selection makes it stale;
//! - [`apply`] runs the steps as one `batch::Plan` (A09/A10): one undo
//!   step restores the whole sequence, a plan id succeeds once, and a
//!   stale or blocked plan changes nothing.

use crate::app::App;
use crate::assistant::batch::{self, BatchError, Plan, PlanStep, MAX_STEPS};
use crate::assistant::guard::{check_app, GuardPolicy};
use crate::assistant::intent::{self, Intent, ParseError};
use crate::assistant::movement::displacement;
use crate::assistant::snapshot::SelectionSnapshot;
use tracedraw_core::document::{Document, Shape, ShapeKind};
use tracedraw_core::geometry::Rect;
use tracedraw_core::{Affine, Command, Engine, ShapeId};

/// What one step of a multi-step preview changes: the per-step
/// difference shown next to the before/after boxes.
#[derive(Debug, Clone, PartialEq)]
pub struct StepPreview {
    /// The instruction this step came from.
    pub intent: Intent,
    /// The objects this step changes. A move changes every selected
    /// object; a font scale changes the selected text objects only.
    pub ids: Vec<ShapeId>,
    /// The box around `ids` before this step (after the earlier steps).
    pub before: Rect,
    /// The box around `ids` after this step.
    pub after: Rect,
    /// Displacement of a move in mm (`0, 0` for a font scale).
    pub dx: f64,
    pub dy: f64,
    /// Font-size factor of a font scale (`1.0` for a move).
    pub factor: f64,
    /// The largest font size of `ids` before and after this step, when
    /// `ids` holds a text object.
    pub font_before: Option<f64>,
    pub font_after: Option<f64>,
}

/// An isolated preview of a multi-step instruction, with each step's
/// difference and the boxes before and after the whole sequence.
#[derive(Debug, Clone, PartialEq)]
pub struct SequencePreview {
    /// The selection as it was when the preview was built; the preview
    /// only holds while this snapshot still holds.
    pub snapshot: SelectionSnapshot,
    /// The steps for `batch::execute`, with real object ids.
    pub plan_steps: Vec<PlanStep>,
    /// One entry per step, in order, for the difference display.
    pub steps: Vec<StepPreview>,
    /// The box around the whole selection on the original drawing.
    pub before: Rect,
    /// The box around the whole selection after every step, on the
    /// isolated copy.
    pub after: Rect,
    /// true shows the old box, false the previewed new box.
    pub show_before: bool,
}

/// Why a multi-step preview could not be built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SequenceError {
    /// No instruction at all.
    Empty,
    /// The sentence could not be parsed.
    Parse(ParseError),
    /// The A06 target guard refuses the selection, or it is empty.
    Blocked,
    /// More than [`MAX_STEPS`] steps.
    TooManySteps,
    /// More than [`batch::MAX_TARGETS`] distinct targets.
    TooManyTargets,
    /// Step `index` cannot be applied (an invalid number, a font scale
    /// with no selected text, or the isolated copy refused it).
    StepFailed(usize),
}

impl SequencePreview {
    /// How many steps the sequence has.
    pub fn len(&self) -> usize {
        self.steps.len()
    }

    /// Whether the sequence has no step.
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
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

/// Parse one sentence and build its preview on `app`. Parse errors come
/// back as [`SequenceError::Empty`] or [`SequenceError::Parse`].
pub fn from_text(app: &App, text: &str) -> Result<SequencePreview, SequenceError> {
    let intents = intent::parse_all(text).map_err(|error| match error {
        ParseError::Empty => SequenceError::Empty,
        other => SequenceError::Parse(other),
    })?;
    build(app, &intents)
}

/// Build an isolated preview of `intents` on the current selection. Reads
/// the App only; the original document, history and save state are not
/// touched.
pub fn build(app: &App, intents: &[Intent]) -> Result<SequencePreview, SequenceError> {
    if intents.is_empty() {
        return Err(SequenceError::Empty);
    }
    if intents.len() > MAX_STEPS {
        return Err(SequenceError::TooManySteps);
    }
    let report = check_app(app, &GuardPolicy::default());
    if !report.can_apply() {
        return Err(SequenceError::Blocked);
    }
    let snapshot = SelectionSnapshot::take(app);
    if snapshot.is_empty() {
        return Err(SequenceError::Blocked);
    }
    let before = snapshot.bounds().ok_or(SequenceError::Blocked)?;
    let ids: Vec<ShapeId> = snapshot.objects.iter().map(|o| o.id).collect();

    // Turn each intent into a step for the selected objects. A font
    // scale names the selected text objects only; with no text selected
    // the step cannot be applied.
    let mut plan_steps: Vec<PlanStep> = Vec::with_capacity(intents.len());
    let mut targets: Vec<Vec<ShapeId>> = Vec::with_capacity(intents.len());
    for (index, intent) in intents.iter().enumerate() {
        match intent {
            Intent::Move {
                direction,
                distance_mm,
            } => {
                let (dx_mm, dy_mm) = displacement(*direction, *distance_mm);
                plan_steps.push(PlanStep::Move {
                    ids: ids.clone(),
                    dx_mm,
                    dy_mm,
                });
                targets.push(ids.clone());
            }
            Intent::ScaleFont { factor } => {
                let text_ids: Vec<ShapeId> = ids
                    .iter()
                    .copied()
                    .filter(|id| is_text(app.doc().find_shape(*id)))
                    .collect();
                if text_ids.is_empty() {
                    return Err(SequenceError::StepFailed(index));
                }
                plan_steps.push(PlanStep::ScaleFont {
                    ids: text_ids.clone(),
                    factor: *factor,
                });
                targets.push(text_ids);
            }
        }
    }
    for (index, step) in plan_steps.iter().enumerate() {
        if let Err(error) = batch::validate_steps(std::slice::from_ref(step)) {
            return Err(match error {
                BatchError::TooManySteps => SequenceError::TooManySteps,
                BatchError::TooManyTargets => SequenceError::TooManyTargets,
                _ => SequenceError::StepFailed(index),
            });
        }
    }
    match batch::validate_steps(&plan_steps) {
        Ok(()) => {}
        Err(BatchError::TooManyTargets) => return Err(SequenceError::TooManyTargets),
        Err(_) => return Err(SequenceError::StepFailed(0)),
    }

    // Simulate the steps in order on a copy of the drawing.
    let mut isolated = Engine::new(app.doc().clone());
    let mut steps: Vec<StepPreview> = Vec::with_capacity(intents.len());
    for (index, (intent, step)) in intents.iter().zip(plan_steps.iter()).enumerate() {
        let step_ids = &targets[index];
        let step_before =
            bounds_of(isolated.document(), step_ids).ok_or(SequenceError::StepFailed(index))?;
        let font_before = font_size_of(isolated.document(), step_ids);
        let (dx, dy, factor) = match step {
            PlanStep::Move { dx_mm, dy_mm, .. } => {
                let command = Command::TransformShapes {
                    shapes: step_ids.clone(),
                    transform: Affine::translate((*dx_mm, *dy_mm)),
                };
                isolated
                    .run(&command)
                    .map_err(|_| SequenceError::StepFailed(index))?;
                (*dx_mm, *dy_mm, 1.0)
            }
            PlanStep::ScaleFont { factor, .. } => {
                for id in step_ids.iter().copied() {
                    let Some(shape) = isolated.document().find_shape(id) else {
                        return Err(SequenceError::StepFailed(index));
                    };
                    let ShapeKind::Text {
                        spans,
                        origin,
                        frame,
                        align,
                        para,
                        on_path,
                    } = shape.kind.clone()
                    else {
                        return Err(SequenceError::StepFailed(index));
                    };
                    let spans: Vec<tracedraw_core::TextSpan> = spans
                        .iter()
                        .map(|span| {
                            let mut span = span.clone();
                            span.size_pt = span.size_pt * *factor;
                            span
                        })
                        .collect();
                    let command = Command::SetShapeKind {
                        shape: id,
                        kind: ShapeKind::Text {
                            spans,
                            origin,
                            frame,
                            align,
                            para,
                            on_path,
                        },
                    };
                    isolated
                        .run(&command)
                        .map_err(|_| SequenceError::StepFailed(index))?;
                }
                (0.0, 0.0, *factor)
            }
            PlanStep::Align { .. } | PlanStep::Distribute { .. } | PlanStep::Rename { .. } => {
                // Local instructions do not build these steps yet (E18).
                return Err(SequenceError::StepFailed(index));
            }
        };
        let step_after =
            bounds_of(isolated.document(), step_ids).ok_or(SequenceError::StepFailed(index))?;
        let font_after = font_size_of(isolated.document(), step_ids);
        steps.push(StepPreview {
            intent: *intent,
            ids: step_ids.clone(),
            before: step_before,
            after: step_after,
            dx,
            dy,
            factor,
            font_before,
            font_after,
        });
    }
    let after = bounds_of(isolated.document(), &ids).ok_or(SequenceError::StepFailed(0))?;
    Ok(SequencePreview {
        snapshot,
        plan_steps,
        steps,
        before,
        after,
        show_before: false,
    })
}

/// Apply the previewed steps to the real drawing as one batch plan under
/// `plan_id`, consuming the preview. Returns how many distinct objects
/// were changed, or the batch error: a stale preview is
/// [`BatchError::Stale`], a plan id that already succeeded is
/// [`BatchError::AlreadyApplied`], and nothing is changed in either case.
/// A successful sequence is one undo step and one redo step.
pub fn apply(app: &mut App, preview: SequencePreview, plan_id: u64) -> Result<usize, BatchError> {
    let plan = Plan::new(plan_id, preview.snapshot, preview.plan_steps)
        .inspect_err(|_| super::history::failed(app))?;
    batch::execute(app, &plan)
}

/// The page-space box around `ids` in `doc`, if any of them is there.
fn bounds_of(doc: &Document, ids: &[ShapeId]) -> Option<Rect> {
    ids.iter()
        .filter_map(|id| doc.shape_on_page(*id))
        .map(|shape| shape.bounds())
        .reduce(|a, b| a.union(b))
}

/// The largest font size among the text objects of `ids`, if any.
fn font_size_of(doc: &Document, ids: &[ShapeId]) -> Option<f64> {
    let mut largest: Option<f64> = None;
    for id in ids.iter().copied() {
        let Some(shape) = doc.find_shape(id) else {
            continue;
        };
        if let ShapeKind::Text { spans, .. } = &shape.kind {
            for span in spans {
                largest = Some(match largest {
                    Some(current) => current.max(span.size_pt),
                    None => span.size_pt,
                });
            }
        }
    }
    largest
}

/// Whether `shape` is a text object.
fn is_text(shape: Option<&Shape>) -> bool {
    matches!(shape.map(|s| &s.kind), Some(ShapeKind::Text { .. }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::movement::MoveDirection;
    use tracedraw_core::Point;

    fn text(app: &mut App, content: &str, size: f64) -> ShapeId {
        app.new_shape(ShapeKind::Text {
            spans: vec![tracedraw_core::TextSpan::new(content, "Arial", size)],
            origin: Point::new(30.0, 40.0),
            frame: None,
            align: Default::default(),
            para: Default::default(),
            on_path: None,
        })
        .expect("a text")
    }

    fn rect(app: &mut App) -> ShapeId {
        app.new_shape(ShapeKind::Rect {
            rect: Rect::new(10.0, 10.0, 40.0, 30.0),
            radius: 0.0,
            corners: None,
        })
        .expect("a shape")
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.01
    }

    fn same_rect(a: Rect, b: Rect) -> bool {
        close(a.x0, b.x0) && close(a.y0, b.y0) && close(a.x1, b.x1) && close(a.y1, b.y1)
    }

    fn page_bounds(app: &App, id: ShapeId) -> Rect {
        app.doc().shape_on_page(id).expect("shape").bounds()
    }

    fn font_size(app: &App, id: ShapeId) -> f64 {
        let shape = app.doc().find_shape(id).expect("text");
        let ShapeKind::Text { spans, .. } = &shape.kind else {
            panic!("text expected");
        };
        spans.iter().map(|s| s.size_pt).fold(f64::MIN, f64::max)
    }

    /// "Move up 3 mm, then increase the font size by 20%": each step
    /// shows its own difference, the original is untouched, and applying
    /// lands both steps as one undo step.
    #[test]
    fn a_move_then_font_scale_sentence_previews_each_step() {
        let mut app = App::headless();
        let text_id = text(&mut app, "标题", 24.0);
        app.select(vec![text_id]);
        let initial = page_bounds(&app, text_id);
        let undo_before = app.engine.undo_len();
        let revision_before = app.engine.revision();
        let dirty_before = app.engine.is_dirty();

        let preview =
            from_text(&app, "把标题上移 3 毫米，字号增加 20%").expect("a sequence preview");
        assert_eq!(preview.len(), 2);
        assert_eq!(preview.plan_steps.len(), 2);
        assert!(same_rect(preview.before, initial));
        assert!(!preview.show_before);
        assert!(preview.is_valid(&app));
        assert_eq!(preview.stale_reason(&app), None);
        assert!(same_rect(preview.shown_bounds(), preview.after));

        // Step 1: the move, 3 mm up, font unchanged.
        let first = &preview.steps[0];
        assert_eq!(
            first.intent,
            Intent::Move {
                direction: MoveDirection::Up,
                distance_mm: 3.0
            }
        );
        assert_eq!(first.ids, vec![text_id]);
        assert!(close(first.dx, 0.0) && close(first.dy, -3.0));
        assert!(close(first.factor, 1.0));
        assert!(same_rect(first.before, initial));
        assert!(
            close(first.after.y0, initial.y0 - 3.0),
            "{} -> {}",
            initial.y0,
            first.after.y0
        );
        assert!(close(first.after.x0, initial.x0));
        assert_eq!(first.font_before, Some(24.0));
        assert_eq!(first.font_after, Some(24.0));

        // Step 2: the font scale, 24 -> 28.8 pt, starting from the moved
        // box.
        let second = &preview.steps[1];
        assert!(matches!(second.intent, Intent::ScaleFont { .. }));
        assert_eq!(second.ids, vec![text_id]);
        assert!(close(second.dx, 0.0) && close(second.dy, 0.0));
        assert!(close(second.factor, 1.2));
        assert!(same_rect(second.before, first.after));
        assert_eq!(second.font_before, Some(24.0));
        assert!(close(second.font_after.expect("font after"), 28.8));
        let height_before = second.before.y1 - second.before.y0;
        let height_after = second.after.y1 - second.after.y0;
        assert!(
            height_after > height_before + 0.01,
            "{height_before} -> {height_after}"
        );
        assert!(same_rect(preview.after, second.after));

        // Previewing leaves the document, its history and save state alone.
        assert!(same_rect(page_bounds(&app, text_id), initial));
        assert!(close(font_size(&app, text_id), 24.0));
        assert_eq!(app.engine.undo_len(), undo_before);
        assert_eq!(app.engine.revision(), revision_before);
        assert_eq!(app.engine.is_dirty(), dirty_before);

        // Switching to the before view shows the original box.
        let mut preview = preview;
        assert!(preview.toggle());
        assert!(same_rect(preview.shown_bounds(), initial));
        assert!(!preview.toggle());
        assert!(same_rect(preview.shown_bounds(), preview.after));

        // Apply: both steps land, one undo restores position and size.
        let expected_after = preview.after;
        assert_eq!(apply(&mut app, preview, 1), Ok(1));
        assert!(close(font_size(&app, text_id), 28.8));
        assert!(same_rect(page_bounds(&app, text_id), expected_after));
        app.undo();
        assert!(close(font_size(&app, text_id), 24.0));
        assert!(same_rect(page_bounds(&app, text_id), initial));
        app.redo();
        assert!(close(font_size(&app, text_id), 28.8));
        assert!(same_rect(page_bounds(&app, text_id), expected_after));
    }

    /// With a mixed selection the move takes every object and the font
    /// scale takes the text objects only; both steps land as one batch.
    #[test]
    fn a_mixed_selection_moves_everything_and_scales_only_the_text() {
        let mut app = App::headless();
        let rect_id = rect(&mut app);
        let text_id = text(&mut app, "标题", 24.0);
        app.select(vec![rect_id, text_id]);

        let preview = from_text(&app, "上移 3 毫米，字号增加 20%").expect("a sequence preview");
        assert_eq!(preview.steps.len(), 2);
        assert_eq!(preview.steps[0].ids, vec![rect_id, text_id]);
        assert_eq!(preview.steps[1].ids, vec![text_id]);
        assert_eq!(preview.steps[1].font_before, Some(24.0));
        assert!(close(preview.steps[1].font_after.expect("font"), 28.8));
        // The font step's box is the text's box, not the whole selection.
        let text_before = page_bounds(&app, text_id);
        assert!(close(preview.steps[1].before.y0, text_before.y0 - 3.0));
        let height_before = preview.steps[1].before.y1 - preview.steps[1].before.y0;
        let height_after = preview.steps[1].after.y1 - preview.steps[1].after.y0;
        assert!(
            height_after > height_before + 0.01,
            "{height_before} -> {height_after}"
        );

        let expected_after = preview.after;
        assert_eq!(apply(&mut app, preview, 2), Ok(2));
        assert!(close(font_size(&app, text_id), 28.8));
        assert!(same_rect(
            page_bounds(&app, rect_id),
            Rect::new(10.0, 7.0, 40.0, 27.0)
        ));
        let union = page_bounds(&app, rect_id).union(page_bounds(&app, text_id));
        assert!(same_rect(union, expected_after));

        app.undo();
        assert!(close(font_size(&app, text_id), 24.0));
        assert!(same_rect(
            page_bounds(&app, rect_id),
            Rect::new(10.0, 10.0, 40.0, 30.0)
        ));
        assert!(same_rect(page_bounds(&app, text_id), text_before));
    }

    /// A sentence with only a font scale is one step and one undo.
    #[test]
    fn a_font_scale_sentence_is_one_step_and_one_undo() {
        let mut app = App::headless();
        let text_id = text(&mut app, "标题", 24.0);
        app.select(vec![text_id]);
        let initial = page_bounds(&app, text_id);

        let preview = from_text(&app, "字号增加 20%").expect("a sequence preview");
        assert_eq!(preview.steps.len(), 1);
        let step = &preview.steps[0];
        assert!(close(step.dx, 0.0) && close(step.dy, 0.0));
        assert!(close(step.factor, 1.2));
        assert_eq!(step.font_before, Some(24.0));
        assert!(close(step.font_after.expect("font"), 28.8));
        assert!(same_rect(step.before, initial));

        let expected_after = preview.after;
        assert_eq!(apply(&mut app, preview, 3), Ok(1));
        assert!(close(font_size(&app, text_id), 28.8));
        assert!(same_rect(page_bounds(&app, text_id), expected_after));
        app.undo();
        assert!(close(font_size(&app, text_id), 24.0));
        assert!(same_rect(page_bounds(&app, text_id), initial));
    }

    /// Blocked, stale, impossible and unparsable sequences are refused
    /// and change nothing.
    #[test]
    fn blocked_stale_and_impossible_sequences_are_refused() {
        let mut app = App::headless();
        let intents = intent::parse_all("上移 3 毫米").expect("one");
        assert_eq!(build(&app, &intents), Err(SequenceError::Blocked));
        assert_eq!(build(&app, &[]), Err(SequenceError::Empty));

        let rect_id = rect(&mut app);
        let text_id = text(&mut app, "标题", 24.0);
        app.select(vec![rect_id]);
        // A font scale with no text selected fails at that step.
        let intents = intent::parse_all("字号增加 20%").expect("one");
        assert_eq!(build(&app, &intents), Err(SequenceError::StepFailed(0)));
        let intents = intent::parse_all("上移 3 毫米，字号增加 20%").expect("two");
        assert_eq!(build(&app, &intents), Err(SequenceError::StepFailed(1)));

        // A zero move is refused at its step.
        let zero = [Intent::Move {
            direction: MoveDirection::Up,
            distance_mm: 0.0,
        }];
        assert_eq!(build(&app, &zero), Err(SequenceError::StepFailed(0)));

        // A locked target blocks the whole sequence (A06).
        app.run(Command::SetLocked {
            shapes: vec![rect_id],
            locked: true,
        });
        let intents = intent::parse_all("上移 3 毫米").expect("one");
        assert_eq!(build(&app, &intents), Err(SequenceError::Blocked));
        app.run(Command::SetLocked {
            shapes: vec![rect_id],
            locked: false,
        });

        // A stale preview cannot be applied and changes nothing.
        app.select(vec![text_id]);
        let initial = page_bounds(&app, text_id);
        let preview = from_text(&app, "上移 3 毫米，字号增加 20%").expect("a preview");
        app.select(vec![]);
        assert!(!preview.is_valid(&app));
        assert_eq!(
            preview.stale_reason(&app),
            Some("assistant.stale_selection")
        );
        assert_eq!(apply(&mut app, preview, 4), Err(BatchError::Stale));
        assert!(same_rect(page_bounds(&app, text_id), initial));
        assert!(close(font_size(&app, text_id), 24.0));

        app.select(vec![text_id]);
        let preview = from_text(&app, "上移 3 毫米").expect("a preview");
        app.run(Command::SetTitle {
            title: "changed".to_string(),
        });
        assert!(!preview.is_valid(&app));
        assert_eq!(
            preview.stale_reason(&app),
            Some("assistant.stale_changed")
        );
        assert_eq!(apply(&mut app, preview, 5), Err(BatchError::Stale));
        assert!(same_rect(page_bounds(&app, text_id), initial));

        // Parse errors of a sentence come back as such.
        assert_eq!(from_text(&app, "   "), Err(SequenceError::Empty));
        assert_eq!(
            from_text(&app, "随便说点什么"),
            Err(SequenceError::Parse(ParseError::Unrecognized))
        );
    }

    /// More than 20 steps or more than 200 targets are refused, never
    /// truncated.
    #[test]
    fn oversized_sequences_are_refused() {
        let mut app = App::headless();
        let id = rect(&mut app);
        app.select(vec![id]);
        let many = vec![
            Intent::Move {
                direction: MoveDirection::Up,
                distance_mm: 1.0
            };
            MAX_STEPS + 1
        ];
        assert_eq!(build(&app, &many), Err(SequenceError::TooManySteps));

        // 201 selected objects: more targets than a plan may carry.
        let mut app = App::headless();
        let mut ids = Vec::new();
        for _ in 0..(batch::MAX_TARGETS + 1) {
            ids.push(rect(&mut app));
        }
        app.select(ids);
        let intents = intent::parse_all("上移 1 毫米").expect("one");
        assert_eq!(build(&app, &intents), Err(SequenceError::TooManyTargets));
    }
}
