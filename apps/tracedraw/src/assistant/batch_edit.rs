//! Batch align, equal-gap distribution and rename (E18, issue #188).
//!
//! Three edits for a multi-object selection, each carried as one
//! [`PlanStep`] of an A09 [`Plan`]:
//! - align: the left, horizontal centre, right, top, vertical centre or
//!   bottom edges of the targets on the box around every target of the
//!   step (at least two targets);
//! - distribute: equal gaps between neighbours along x or along y, the
//!   outermost two targets staying where they are (at least three);
//! - rename: a prefix before the current name, a numbered sequence in
//!   target order, or a find-and-replace rule on the current name.
//!
//! A plan is built from the A05 selection snapshot and runs through
//! [`batch::execute`], so it shares every A09/A10 rule: the whole batch
//! is one undo step and one redo step, a plan id succeeds only once, a
//! changed drawing, page or selection makes the plan stale, and the A06
//! guard refuses the whole selection (locked, hidden, read-only source,
//! group or clip-frame member) without changing anything. Moving and
//! renaming targets that are already where the edit puts them are
//! skipped. The offsets and names are worked out from the drawing when
//! the plan runs; a plan whose snapshot still holds sees the same objects
//! as when it was built.

use crate::app::App;
use crate::assistant::batch::{
    self, AlignHow, BatchError, DistributeAxis, Plan, PlanStep, RenameRule,
};
use crate::assistant::snapshot::SelectionSnapshot;
use tracedraw_core::ShapeId;

/// One batch edit E18 offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BatchEdit {
    /// Line the targets up on the box around all of them.
    Align(AlignHow),
    /// Spread the targets with equal gaps along the axis.
    Distribute(DistributeAxis),
    /// Rename the targets with the rule.
    Rename(RenameRule),
}

/// Why a batch edit could not be built or applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditError {
    /// Nothing is selected, or the A06 guard blocks the selection.
    Blocked,
    /// Align needs at least two selected objects.
    TooFewForAlign,
    /// Equal-gap distribution needs at least three selected objects.
    TooFewForDistribute,
    /// The rename rule is empty, too long or has a zero step.
    BadRule,
    /// The plan was refused or a step failed; nothing was changed.
    Batch(BatchError),
}

impl From<BatchError> for EditError {
    fn from(error: BatchError) -> Self {
        EditError::Batch(error)
    }
}

/// Build the plan that carries out `edit` on the current selection under
/// `plan_id`. Reads the App only; the drawing is not changed until the
/// plan runs.
pub fn plan(app: &App, plan_id: u64, edit: &BatchEdit) -> Result<Plan, EditError> {
    let snapshot = SelectionSnapshot::take(app);
    if snapshot.is_empty() {
        return Err(EditError::Blocked);
    }
    let ids: Vec<ShapeId> = snapshot.objects.iter().map(|o| o.id).collect();
    let step = step_for(&ids, edit)?;
    Ok(Plan::new(plan_id, snapshot, vec![step])?)
}

/// Build the plan for `edit` and run it as one atomic A09 batch under
/// `plan_id`, returning how many distinct objects it targets. One undo
/// restores every target, and a refused or failed plan changes nothing.
pub fn apply(app: &mut App, plan_id: u64, edit: &BatchEdit) -> Result<usize, EditError> {
    let plan = plan(app, plan_id, edit)?;
    Ok(batch::execute(app, &plan)?)
}

/// The single step that carries out `edit` on `ids`.
fn step_for(ids: &[ShapeId], edit: &BatchEdit) -> Result<PlanStep, EditError> {
    match edit {
        BatchEdit::Align(how) => {
            if ids.len() < 2 {
                return Err(EditError::TooFewForAlign);
            }
            Ok(PlanStep::Align {
                ids: ids.to_vec(),
                how: *how,
            })
        }
        BatchEdit::Distribute(axis) => {
            if ids.len() < 3 {
                return Err(EditError::TooFewForDistribute);
            }
            Ok(PlanStep::Distribute {
                ids: ids.to_vec(),
                axis: *axis,
            })
        }
        BatchEdit::Rename(rule) => {
            if !batch::rename_rule_valid(rule, ids.len()) {
                return Err(EditError::BadRule);
            }
            Ok(PlanStep::Rename {
                ids: ids.to_vec(),
                rule: rule.clone(),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::document::ShapeKind;
    use tracedraw_core::geometry::Rect;
    use tracedraw_core::Command;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.01
    }

    fn same_rect(a: Rect, b: Rect) -> bool {
        close(a.x0, b.x0) && close(a.y0, b.y0) && close(a.x1, b.x1) && close(a.y1, b.y1)
    }

    fn rect_kind(rect: Rect) -> ShapeKind {
        ShapeKind::Rect {
            rect,
            radius: 0.0,
            corners: None,
        }
    }

    fn app_with(rects: &[Rect]) -> (App, Vec<ShapeId>) {
        let mut app = App::headless();
        let ids: Vec<ShapeId> = rects
            .iter()
            .map(|rect| app.new_shape(rect_kind(*rect)).expect("a rectangle"))
            .collect();
        app.select(ids.clone());
        (app, ids)
    }

    fn bounds(app: &App, id: ShapeId) -> Rect {
        app.doc().find_shape(id).expect("shape").bounds()
    }

    fn name(app: &App, id: ShapeId) -> Option<String> {
        app.doc().find_shape(id).expect("shape").name.clone()
    }

    /// Each of the six alignments puts the targets on the selection's
    /// box (10, 10)-(70, 50), centre (40, 30), is one undo step and one
    /// redo step (E18).
    #[test]
    fn every_alignment_lines_the_targets_up_and_is_one_undo_step() {
        let a = Rect::new(10.0, 10.0, 30.0, 20.0);
        let b = Rect::new(50.0, 30.0, 70.0, 50.0);
        let cases: [(AlignHow, Rect, Rect); 6] = [
            (
                AlignHow::Left,
                Rect::new(10.0, 10.0, 30.0, 20.0),
                Rect::new(10.0, 30.0, 30.0, 50.0),
            ),
            (
                AlignHow::CenterH,
                Rect::new(30.0, 10.0, 50.0, 20.0),
                Rect::new(30.0, 30.0, 50.0, 50.0),
            ),
            (
                AlignHow::Right,
                Rect::new(50.0, 10.0, 70.0, 20.0),
                Rect::new(50.0, 30.0, 70.0, 50.0),
            ),
            (
                AlignHow::Top,
                Rect::new(10.0, 10.0, 30.0, 20.0),
                Rect::new(50.0, 10.0, 70.0, 30.0),
            ),
            (
                AlignHow::CenterV,
                Rect::new(10.0, 25.0, 30.0, 35.0),
                Rect::new(50.0, 20.0, 70.0, 40.0),
            ),
            (
                AlignHow::Bottom,
                Rect::new(10.0, 40.0, 30.0, 50.0),
                Rect::new(50.0, 30.0, 70.0, 50.0),
            ),
        ];
        for (index, (how, want_a, want_b)) in cases.into_iter().enumerate() {
            let (mut app, ids) = app_with(&[a, b]);
            let undo_before = app.engine.undo_len();
            let moved = apply(&mut app, index as u64 + 1, &BatchEdit::Align(how))
                .expect("align applies");
            assert_eq!(moved, 2, "{how:?}");
            assert_eq!(app.engine.undo_len(), undo_before + 1, "{how:?}");
            assert!(
                same_rect(bounds(&app, ids[0]), want_a),
                "{how:?}: first target is {:?}",
                bounds(&app, ids[0])
            );
            assert!(
                same_rect(bounds(&app, ids[1]), want_b),
                "{how:?}: second target is {:?}",
                bounds(&app, ids[1])
            );

            app.undo();
            assert!(same_rect(bounds(&app, ids[0]), a), "{how:?} undo");
            assert!(same_rect(bounds(&app, ids[1]), b), "{how:?} undo");
            app.redo();
            assert!(same_rect(bounds(&app, ids[0]), want_a), "{how:?} redo");
            assert!(same_rect(bounds(&app, ids[1]), want_b), "{how:?} redo");
        }
    }

    /// Equal gaps along x: the first and last targets stay, the middle
    /// one moves to the equal gap; one undo restores all (E18).
    #[test]
    fn horizontal_distribution_leaves_the_ends_and_equalises_the_gaps() {
        let a = Rect::new(0.0, 0.0, 10.0, 10.0);
        let b = Rect::new(20.0, 0.0, 30.0, 10.0);
        let c = Rect::new(100.0, 0.0, 110.0, 10.0);
        let (mut app, ids) = app_with(&[a, b, c]);
        let undo_before = app.engine.undo_len();
        let moved = apply(&mut app, 1, &BatchEdit::Distribute(DistributeAxis::Horizontal))
            .expect("distribute applies");
        assert_eq!(moved, 3);
        assert_eq!(app.engine.undo_len(), undo_before + 1);
        assert!(same_rect(bounds(&app, ids[0]), a));
        assert!(same_rect(
            bounds(&app, ids[1]),
            Rect::new(50.0, 0.0, 60.0, 10.0)
        ));
        assert!(same_rect(bounds(&app, ids[2]), c));

        app.undo();
        assert!(same_rect(bounds(&app, ids[1]), b));
        app.redo();
        assert!(same_rect(
            bounds(&app, ids[1]),
            Rect::new(50.0, 0.0, 60.0, 10.0)
        ));
    }

    /// Equal gaps along y: the first and last targets stay, the middle
    /// one moves to the equal gap (E18).
    #[test]
    fn vertical_distribution_leaves_the_ends_and_equalises_the_gaps() {
        let a = Rect::new(0.0, 0.0, 10.0, 10.0);
        let b = Rect::new(0.0, 20.0, 10.0, 30.0);
        let c = Rect::new(0.0, 100.0, 10.0, 110.0);
        let (mut app, ids) = app_with(&[a, b, c]);
        apply(&mut app, 1, &BatchEdit::Distribute(DistributeAxis::Vertical))
            .expect("distribute applies");
        assert!(same_rect(bounds(&app, ids[0]), a));
        assert!(same_rect(
            bounds(&app, ids[1]),
            Rect::new(0.0, 50.0, 10.0, 60.0)
        ));
        assert!(same_rect(bounds(&app, ids[2]), c));
    }

    /// The targets are ordered by their leading edge, not by the
    /// selection order, and objects of different sizes keep their size.
    #[test]
    fn distribution_orders_by_position_and_keeps_each_size() {
        let narrow = Rect::new(0.0, 0.0, 10.0, 10.0);
        let middle = Rect::new(15.0, 0.0, 25.0, 10.0);
        let wide = Rect::new(100.0, 0.0, 140.0, 10.0);
        let (mut app, ids) = app_with(&[middle, wide, narrow]);
        apply(&mut app, 1, &BatchEdit::Distribute(DistributeAxis::Horizontal))
            .expect("distribute applies");
        // The span is 0..140 and the widths total 60, so each of the two
        // gaps is 40: narrow 0..10, middle 50..60, wide 100..140.
        assert!(same_rect(bounds(&app, ids[2]), narrow));
        assert!(same_rect(
            bounds(&app, ids[0]),
            Rect::new(50.0, 0.0, 60.0, 10.0)
        ));
        assert!(same_rect(bounds(&app, ids[1]), wide));
    }

    /// Prefix, numbered sequence and replace rename in target order,
    /// leave objects outside the selection alone, and one undo restores
    /// every old name (E18).
    #[test]
    fn rename_prefix_sequence_and_replace_rules_are_one_undo_step() {
        let (mut app, ids) = app_with(&[
            Rect::new(0.0, 0.0, 10.0, 10.0),
            Rect::new(20.0, 0.0, 30.0, 10.0),
            Rect::new(40.0, 0.0, 50.0, 10.0),
            Rect::new(60.0, 0.0, 70.0, 10.0),
        ]);
        let outside = ids[3];
        app.select(vec![ids[0], ids[1], ids[2]]);
        app.run(Command::SetShapeName {
            shape: ids[0],
            name: Some("旧标题".to_string()),
        });
        app.run(Command::SetShapeName {
            shape: ids[1],
            name: Some("旧图形".to_string()),
        });
        app.run(Command::SetShapeName {
            shape: outside,
            name: Some("别动".to_string()),
        });

        let undo_before = app.engine.undo_len();
        apply(
            &mut app,
            1,
            &BatchEdit::Rename(RenameRule::Prefix("图标-".to_string())),
        )
        .expect("prefix applies");
        assert_eq!(name(&app, ids[0]).as_deref(), Some("图标-旧标题"));
        assert_eq!(name(&app, ids[1]).as_deref(), Some("图标-旧图形"));
        assert_eq!(name(&app, ids[2]).as_deref(), Some("图标-"));
        assert_eq!(name(&app, outside).as_deref(), Some("别动"));
        assert_eq!(app.engine.undo_len(), undo_before + 1);
        app.undo();
        assert_eq!(name(&app, ids[0]).as_deref(), Some("旧标题"));
        assert_eq!(name(&app, ids[2]), None);
        app.redo();
        assert_eq!(name(&app, ids[2]).as_deref(), Some("图标-"));

        apply(
            &mut app,
            2,
            &BatchEdit::Rename(RenameRule::Sequence {
                prefix: "图形 ".to_string(),
                start: 1,
                step: 2,
            }),
        )
        .expect("sequence applies");
        assert_eq!(name(&app, ids[0]).as_deref(), Some("图形 1"));
        assert_eq!(name(&app, ids[1]).as_deref(), Some("图形 3"));
        assert_eq!(name(&app, ids[2]).as_deref(), Some("图形 5"));

        apply(
            &mut app,
            3,
            &BatchEdit::Rename(RenameRule::Replace {
                from: "图形".to_string(),
                to: "形状".to_string(),
            }),
        )
        .expect("replace applies");
        assert_eq!(name(&app, ids[0]).as_deref(), Some("形状 1"));
        assert_eq!(name(&app, ids[1]).as_deref(), Some("形状 3"));
        assert_eq!(name(&app, ids[2]).as_deref(), Some("形状 5"));
        assert_eq!(name(&app, outside).as_deref(), Some("别动"));
    }

    /// The A06 guard refuses the whole batch for a locked, hidden or
    /// read-only target, and for a group member, without moving or
    /// renaming anything (E18).
    #[test]
    fn the_guard_refuses_locked_hidden_readonly_and_group_members() {
        let a = Rect::new(0.0, 0.0, 10.0, 10.0);
        let b = Rect::new(40.0, 0.0, 50.0, 10.0);

        // Locked object: the other target is not aligned on its own.
        let (mut app, ids) = app_with(&[a, b]);
        app.run(Command::SetLocked {
            shapes: vec![ids[1]],
            locked: true,
        });
        let undo_before = app.engine.undo_len();
        assert_eq!(
            apply(&mut app, 1, &BatchEdit::Align(AlignHow::Left)),
            Err(EditError::Batch(BatchError::Blocked))
        );
        assert!(same_rect(bounds(&app, ids[0]), a));
        assert!(same_rect(bounds(&app, ids[1]), b));
        assert_eq!(app.engine.undo_len(), undo_before);
        assert!(!app.assistant_plans.was_applied(1));

        // Hidden object.
        let (mut app, ids) = app_with(&[a, b]);
        app.run(Command::SetVisible {
            shapes: vec![ids[1]],
            visible: false,
        });
        assert_eq!(
            apply(
                &mut app,
                2,
                &BatchEdit::Rename(RenameRule::Prefix("x".to_string()))
            ),
            Err(EditError::Batch(BatchError::Blocked))
        );
        assert_eq!(name(&app, ids[0]), None);
        assert_eq!(name(&app, ids[1]), None);

        // Read-only source file: three targets, so the distribution has
        // enough targets and the guard is what refuses the batch.
        let c = Rect::new(80.0, 0.0, 90.0, 10.0);
        let (mut app, ids) = app_with(&[a, b, c]);
        let path = std::env::temp_dir().join(format!("fc-e18-ro-{}.tdraw", std::process::id()));
        std::fs::write(&path, b"x").expect("temp file");
        let mut perms = std::fs::metadata(&path).expect("meta").permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&path, perms).expect("readonly");
        app.file = Some(path.clone());
        assert_eq!(
            apply(&mut app, 3, &BatchEdit::Distribute(DistributeAxis::Horizontal)),
            Err(EditError::Batch(BatchError::Blocked))
        );
        app.file = None;
        let mut perms = std::fs::metadata(&path).expect("meta").permissions();
        perms.set_readonly(false);
        std::fs::set_permissions(&path, perms).expect("writable");
        let _ = std::fs::remove_file(&path);
        assert!(same_rect(bounds(&app, ids[0]), a));
        assert!(same_rect(bounds(&app, ids[1]), b));
        assert!(same_rect(bounds(&app, ids[2]), c));

        // The children of a group are group members: selecting both
        // gives the alignment enough targets, and the guard refuses them.
        let (mut app, ids) = app_with(&[a, b]);
        app.run(Command::Group {
            shapes: vec![ids[0], ids[1]],
        });
        app.select(vec![ids[0], ids[1]]);
        assert_eq!(
            apply(&mut app, 4, &BatchEdit::Align(AlignHow::Left)),
            Err(EditError::Batch(BatchError::Blocked))
        );
        assert!(same_rect(bounds(&app, ids[0]), a));
        assert!(same_rect(bounds(&app, ids[1]), b));
    }

    /// Align needs two targets, distribute needs three, and an empty
    /// selection is blocked before any plan is made (E18).
    #[test]
    fn too_few_targets_and_an_empty_selection_are_refused() {
        let (mut app, _ids) = app_with(&[Rect::new(0.0, 0.0, 10.0, 10.0)]);
        assert_eq!(
            plan(&app, 1, &BatchEdit::Align(AlignHow::Left)).err(),
            Some(EditError::TooFewForAlign)
        );

        let (mut two, ids_two) = app_with(&[
            Rect::new(0.0, 0.0, 10.0, 10.0),
            Rect::new(40.0, 0.0, 50.0, 10.0),
        ]);
        assert_eq!(
            apply(&mut two, 1, &BatchEdit::Distribute(DistributeAxis::Horizontal)),
            Err(EditError::TooFewForDistribute)
        );
        assert!(same_rect(
            bounds(&two, ids_two[1]),
            Rect::new(40.0, 0.0, 50.0, 10.0)
        ));

        app.select(vec![]);
        assert_eq!(
            apply(&mut app, 2, &BatchEdit::Align(AlignHow::Left)),
            Err(EditError::Blocked)
        );
    }

    /// An empty, oversized or zero-step rename rule is refused and no
    /// name changes (E18).
    #[test]
    fn an_empty_or_unusable_rename_rule_is_refused() {
        let (mut app, ids) = app_with(&[
            Rect::new(0.0, 0.0, 10.0, 10.0),
            Rect::new(40.0, 0.0, 50.0, 10.0),
        ]);
        let too_long = "x".repeat(batch::MAX_RENAME_CHARS + 1);
        let rules = [
            RenameRule::Prefix(String::new()),
            RenameRule::Prefix("   ".to_string()),
            RenameRule::Prefix(too_long.clone()),
            RenameRule::Sequence {
                prefix: "x".to_string(),
                start: 1,
                step: 0,
            },
            RenameRule::Replace {
                from: String::new(),
                to: "x".to_string(),
            },
            RenameRule::Replace {
                from: "a".to_string(),
                to: too_long,
            },
        ];
        for (index, rule) in rules.into_iter().enumerate() {
            assert_eq!(
                apply(&mut app, index as u64 + 1, &BatchEdit::Rename(rule.clone())),
                Err(EditError::BadRule),
                "{rule:?}"
            );
        }
        assert_eq!(name(&app, ids[0]), None);
        assert_eq!(name(&app, ids[1]), None);
    }

    /// A plan id succeeds once, and a plan made for another selection is
    /// stale (A09, A10).
    #[test]
    fn a_plan_runs_once_and_a_changed_selection_makes_it_stale() {
        let a = Rect::new(0.0, 0.0, 10.0, 10.0);
        let b = Rect::new(40.0, 0.0, 50.0, 10.0);
        let (mut app, ids) = app_with(&[a, b]);
        assert_eq!(apply(&mut app, 7, &BatchEdit::Align(AlignHow::Left)), Ok(2));
        assert_eq!(
            apply(&mut app, 7, &BatchEdit::Align(AlignHow::Left)),
            Err(EditError::Batch(BatchError::AlreadyApplied))
        );

        let stale = plan(&app, 8, &BatchEdit::Align(AlignHow::Right)).expect("a plan");
        app.select(vec![ids[0]]);
        assert_eq!(batch::execute(&mut app, &stale), Err(BatchError::Stale));
    }
}
