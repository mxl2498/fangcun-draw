use super::*;
use crate::assistant::{
    batch::{self, Plan, PlanStep},
    movement::{self, MoveDirection::Right},
    preview,
    snapshot::SelectionSnapshot,
    style,
};
use tracedraw_core::{Color, Command, Document, Rect, ShapeId, ShapeKind};

fn rect(app: &mut App, x: f64) -> ShapeId {
    app.new_shape(ShapeKind::Rect {
        rect: Rect::new(x, 10.0, x + 12.0, 20.0),
        radius: 0.0,
        corners: None,
    })
    .expect("rectangle")
}

fn move_one(app: &mut App, id: ShapeId) -> Target {
    app.select(vec![id]);
    assert_eq!(movement::apply(app, Right, 2.0), Some(1));
    target(app).expect("assistant step")
}

#[test]
fn history_records_one_row_per_commit_and_follows_undo_redo() {
    let mut app = App::headless();
    let a = rect(&mut app, 10.0);
    let b = rect(&mut app, 40.0);
    app.select(vec![a, b]);
    let start = app.doc().clone();
    let depth = app.engine.undo_len();
    app.assistant_preview = Some(preview::build(&app, Right, 3.0).unwrap());
    assert_eq!(recent(&app).count(), 0);
    assert_eq!(preview::apply(&mut app), Some(2));
    let moved = app.doc().clone();
    let first = target(&app).unwrap();
    let step = |id| PlanStep::Move {
        ids: vec![id],
        dx_mm: 1.0,
        dy_mm: 0.0,
    };
    let plan = Plan::new(
        17,
        SelectionSnapshot::take(&app),
        vec![step(a), step(b), step(a)],
    )
    .unwrap();
    assert_eq!(batch::execute(&mut app, &plan), Ok(2));
    let last = target(&app).unwrap();
    assert_eq!(app.engine.undo_len(), depth + 2);
    let names: Vec<_> = recent(&app)
        .map(|entry| (entry.name, entry.count))
        .collect();
    assert_eq!(
        names,
        [("assistant.history_plan", 2), ("assistant.move_section", 2)]
    );
    assert!(recent(&app).all(|entry| entry.time.len() == 8));
    let end = app.doc().clone();
    assert!(!undo(&mut app, first));
    assert!(undo(&mut app, last));
    assert_eq!(status(&app), "assistant.history_undone");
    assert_eq!(app.doc(), &moved);
    let previous = target(&app).unwrap();
    assert_eq!(first.step, previous.step);
    assert!(undo(&mut app, previous));
    assert_eq!(app.doc(), &start);
    assert!(target(&app).is_none());
    app.redo();
    app.redo();
    assert_eq!(app.doc(), &end);
    assert_eq!(recent(&app).count(), 2);
    assert!(!undo(&mut app, last));
    let redone = target(&app).unwrap();
    assert_eq!(redone.step, last.step);
    assert!(undo(&mut app, redone));
    assert_eq!(app.doc(), &moved);
}

#[test]
fn history_logs_panel_apply_once_and_clears_the_applied_notice_on_undo() {
    use crate::assistant::panel_input::{self, ApplyOutcome, PanelStatus, SubmitOutcome};
    let mut app = App::headless();
    let id = rect(&mut app, 10.0);
    app.select(vec![id]);
    let start = app.doc().clone();
    let depth = app.engine.undo_len();
    app.assistant_panel.input = "上移 3 毫米，右移 2 毫米".into();
    assert!(matches!(
        panel_input::submit(&mut app),
        SubmitOutcome::Previewed { steps: 2, .. }
    ));
    assert!(recent(&app).next().is_none());
    assert_eq!(
        panel_input::apply_current(&mut app),
        ApplyOutcome::Applied { steps: 2, count: 1 }
    );
    assert_eq!(app.engine.undo_len(), depth + 1);
    let end = app.doc().clone();
    assert_ne!(start, end);
    assert_eq!(panel_input::apply_current(&mut app), ApplyOutcome::Nothing);
    assert_eq!(recent(&app).count(), 1);
    let item = target(&app).unwrap();
    assert!(undo(&mut app, item));
    assert_eq!(app.doc(), &start);
    assert!(!matches!(
        panel_input::status(&app),
        PanelStatus::Applied { .. }
    ));
    app.redo();
    assert_eq!(app.doc(), &end);
    assert_eq!(recent(&app).count(), 1);
    assert!(target(&app).is_some());
}

#[test]
fn history_never_follows_matching_step_numbers_into_another_drawing() {
    let mut app = App::headless();
    let a = rect(&mut app, 10.0);
    let first = move_one(&mut app, a);
    app.open_document(Document::default(), None);
    assert_eq!(status(&app), "assistant.history_empty");
    let b = rect(&mut app, 30.0);
    let second = move_one(&mut app, b);
    assert_eq!(first.step, second.step);
    assert_ne!(first.drawing, second.drawing);
    let other = app.doc().clone();
    assert!(!undo(&mut app, first));
    assert_eq!(app.doc(), &other);
    app.switch_document(0);
    assert_eq!(recent(&app).count(), 1);
    assert!(undo(&mut app, first));
    app.switch_document(1);
    assert_eq!(app.doc(), &other);
    assert_eq!(target(&app), Some(second));
    for _ in 0..LIMIT {
        move_one(&mut app, b);
    }
    assert_eq!(recent(&app).count(), LIMIT);
    app.switch_document(0);
    assert_eq!(recent(&app).count(), 1);
    assert_eq!(status(&app), "assistant.history_undone");
}

#[test]
fn history_respects_selection_undo_and_does_not_cross_manual_edits_or_branches() {
    let mut app = App::headless();
    let a = rect(&mut app, 10.0);
    let b = rect(&mut app, 30.0);
    let start = app.doc().clone();
    let old = move_one(&mut app, a);
    app.selection_command("menu.edit.select_all", vec![a, b]);
    assert!(target(&app).is_none());
    assert!(!undo(&mut app, old));
    assert_eq!(app.selection, [a, b]);
    app.undo();
    assert_eq!(app.selection, [a]);
    app.select(vec![b]);
    app.nudge(tracedraw_core::Vec2::new(4.0, 0.0));
    let manual = app.doc().clone();
    assert!(target(&app).is_none());
    assert!(!undo(&mut app, old));
    assert_eq!(app.doc(), &manual);
    app.undo();
    app.select(vec![b]);
    let again = target(&app).unwrap();
    assert!(undo(&mut app, again));
    assert_eq!(app.doc(), &start);
    app.select(vec![b]);
    app.nudge(tracedraw_core::Vec2::new(2.0, 0.0));
    assert!(app.engine.redo_label().is_none());
    assert!(target(&app).is_none());
    assert!(!undo(&mut app, old));
    assert_eq!(recent(&app).count(), 1);
}

#[test]
fn history_does_not_record_failed_empty_stale_or_duplicate_actions() {
    let mut app = App::headless();
    assert_eq!(status(&app), "assistant.history_empty");
    assert_eq!(movement::apply(&mut app, Right, 0.0), None);
    assert_eq!(status(&app), "assistant.history_failed");
    let id = rect(&mut app, 10.0);
    app.select(vec![id]);
    assert_eq!(style::scale_fonts(&mut app, 1.1), Ok(0));
    assert_eq!(status(&app), "assistant.history_no_change");
    app.assistant_preview = Some(preview::build(&app, Right, 3.0).unwrap());
    app.select(Vec::new());
    assert_eq!(preview::apply(&mut app), None);
    assert_eq!(status(&app), "assistant.history_failed");
    assert_eq!(recent(&app).count(), 0);
    app.select(vec![id]);
    let plan = Plan::new(
        41,
        SelectionSnapshot::take(&app),
        vec![PlanStep::Move {
            ids: vec![id],
            dx_mm: 1.0,
            dy_mm: 0.0,
        }],
    )
    .unwrap();
    assert_eq!(batch::execute(&mut app, &plan), Ok(1));
    assert_eq!(status(&app), "assistant.applied");
    assert_eq!(
        batch::execute(&mut app, &plan),
        Err(batch::BatchError::AlreadyApplied)
    );
    assert_eq!(status(&app), "assistant.history_failed");
    assert_eq!(recent(&app).count(), 1);
}

#[test]
fn history_remains_bounded_and_refuses_preview_and_amended_steps() {
    let mut app = App::headless();
    let id = rect(&mut app, 10.0);
    app.select(vec![id]);
    app.engine.set_max_history(2);
    for _ in 0..=LIMIT {
        assert_eq!(style::fill_solid(&mut app, Color::WHITE), Ok(1));
    }
    assert_eq!(recent(&app).count(), LIMIT);
    let last = target(&app).unwrap();
    app.engine.begin_preview();
    assert!(!undo(&mut app, last));
    app.engine.withdraw_preview();
    app.engine
        .amend(&Command::SetOpacity {
            shapes: vec![id],
            opacity: 0.5,
        })
        .unwrap();
    assert!(target(&app).is_none());
    assert!(!undo(&mut app, last));
    assert_eq!(app.doc().find_shape(id).unwrap().opacity, 0.5);
}

#[test]
fn history_refuses_an_amended_step_even_after_undo_and_redo() {
    let mut app = App::headless();
    let id = rect(&mut app, 10.0);
    let original = move_one(&mut app, id);
    app.engine
        .amend(&Command::SetOpacity {
            shapes: vec![id],
            opacity: 0.4,
        })
        .unwrap();
    let composite = app.doc().clone();
    app.undo();
    app.redo();
    assert_eq!(app.engine.last_step_id(), Some(original.step));
    assert!(target(&app).is_none());
    assert!(!undo(&mut app, original));
    assert_eq!(app.doc(), &composite);
}

#[test]
fn history_refuses_a_batch_amendment_after_a_later_edit_is_undone() {
    let mut app = App::headless();
    let id = rect(&mut app, 10.0);
    let original = move_one(&mut app, id);
    app.engine
        .amend_batch(
            "Manual style",
            &[Command::SetOpacity {
                shapes: vec![id],
                opacity: 0.4,
            }],
        )
        .unwrap();
    let composite = app.doc().clone();
    app.nudge(tracedraw_core::Vec2::new(3.0, 0.0));
    app.undo();
    assert_eq!(app.engine.last_step_id(), Some(original.step));
    assert!(target(&app).is_none());
    assert!(!undo(&mut app, original));
    assert_eq!(app.doc(), &composite);
}

#[test]
fn history_refuses_a_step_joined_to_an_earlier_manual_edit() {
    let mut app = App::headless();
    let id = rect(&mut app, 10.0);
    let mark = app.engine.begin_group();
    app.select(vec![id]);
    app.nudge(tracedraw_core::Vec2::new(3.0, 0.0));
    let original = move_one(&mut app, id);
    app.engine.join_group(mark, "Mixed group");
    app.engine.end_group(mark, "Mixed group");
    assert_eq!(app.engine.last_step_id(), Some(original.step));
    assert!(target(&app).is_none());
    assert!(!undo(&mut app, original));
}

#[test]
fn history_survives_withdrawn_preview_and_view_or_timer_changes() {
    use tracedraw_core::{document::SavedView, TimeTracker, TrackedTask};
    let mut app = App::headless();
    let id = rect(&mut app, 10.0);
    let original = move_one(&mut app, id);
    app.engine.begin_preview();
    app.engine
        .run(&Command::SetOpacity {
            shapes: vec![id],
            opacity: 0.4,
        })
        .unwrap();
    app.engine.withdraw_preview();
    assert_eq!(target(&app).unwrap().step, original.step);
    assert!(!undo(&mut app, original));
    let view = SavedView {
        page: 0,
        x: 7.0,
        y: -3.0,
        zoom_percent: 150.0,
    };
    app.engine
        .run(&Command::SetSavedView { view: Some(view) })
        .unwrap();
    let step = target(&app).unwrap();
    assert!(undo(&mut app, step));
    let mut tracker = TimeTracker::default();
    tracker.tasks.push(TrackedTask {
        name: "Demo".into(),
        seconds: 10.0,
        ..Default::default()
    });
    app.engine
        .run(&Command::SetTimeTracker {
            tracker: tracker.clone(),
        })
        .unwrap();
    app.redo();
    let restored = target(&app).unwrap();
    assert_eq!(restored.step, original.step);
    assert!(undo(&mut app, restored));
    assert_eq!(app.doc().saved_view, Some(view));
    assert_eq!(app.doc().time_tracker, tracker);
}
