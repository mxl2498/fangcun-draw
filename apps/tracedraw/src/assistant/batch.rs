//! Atomic batch execution and plan history rules (A09, A10).
//!
//! A plan is a short list of steps bound to the selection snapshot (A05)
//! it was built from. Executing it:
//! - validates the steps up front (at most 20 steps and 200 distinct
//!   targets; finite, non-zero, in-range displacements; finite font
//!   factors above zero and within the B02 range);
//! - refuses stale plans (the drawing, page or selection changed) and
//!   targets the A06 guard blocks;
//! - runs every step inside an engine preview and one history group: if
//!   any step fails, everything recorded so far is withdrawn, so the
//!   document, selection, dirty state, undo and redo stacks come back as
//!   they were before the first step (A09);
//! - succeeds at most once per plan id, so a double click or a repeated
//!   request commits only once, and a successful batch is exactly one
//!   undo step and one redo step (A10).

use crate::app::App;
use crate::assistant::guard::{check_app, GuardPolicy};
use crate::assistant::movement::MAX_DISTANCE_MM;
use crate::assistant::snapshot::SelectionSnapshot;
use crate::assistant::style::MAX_FONT_FACTOR;
use std::collections::BTreeSet;
use tracedraw_core::document::ShapeKind;
use tracedraw_core::geometry::Rect;
use tracedraw_core::{Affine, Command, ShapeId};

/// Most steps one plan may carry (spec: 首版一次最多 20 步).
pub const MAX_STEPS: usize = 20;
/// Most distinct targets one plan may touch (spec: 200 个目标).
pub const MAX_TARGETS: usize = 200;
/// How many applied plan ids the ledger remembers for duplicate refusal.
pub const REMEMBERED_PLANS: usize = 64;
/// Longest prefix, source or replacement text a rename rule accepts, in
/// characters (E18).
pub const MAX_RENAME_CHARS: usize = 120;

/// Which edge or centre a batch align lines the targets up on (E18).
/// The target is the box around every target of the step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlignHow {
    /// Left edges on the left edge of the selection's box.
    Left,
    /// Horizontal centres on the centre of the selection's box.
    CenterH,
    /// Right edges on the right edge of the selection's box.
    Right,
    /// Top edges on the top edge of the selection's box.
    Top,
    /// Vertical centres on the centre of the selection's box.
    CenterV,
    /// Bottom edges on the bottom edge of the selection's box.
    Bottom,
}

/// Along which axis an equal-gap distribution spreads the targets (E18).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DistributeAxis {
    /// Left to right: the gaps between horizontal extents become equal.
    Horizontal,
    /// Top to bottom: the gaps between vertical extents become equal.
    Vertical,
}

/// How a batch rename names the targets (E18).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenameRule {
    /// Put `prefix` before the current name; an unnamed target becomes
    /// `prefix` alone.
    Prefix(String),
    /// Name the targets in order `{prefix}{number}`: the first is
    /// numbered `start`, every following one `step` more.
    Sequence { prefix: String, start: u32, step: u32 },
    /// Replace every occurrence of `from` with `to` in the current name;
    /// unnamed targets stay unnamed.
    Replace { from: String, to: String },
}

/// One step of a plan. Moves are in page millimetres (right and down
/// positive), acting on the explicit target ids bound by the host.
/// Font scales multiply the size of each target text's spans by `factor`
/// (+20% is 1.2), the same rule as `style::scale_fonts` (B02).
/// Align, Distribute and Rename act on the targets' boxes and names
/// (E18): the step is computed once and runs as part of the same atomic
/// batch, so it is one undo step and the A06 guard still refuses the
/// whole selection.
#[derive(Debug, Clone, PartialEq)]
pub enum PlanStep {
    Move {
        ids: Vec<ShapeId>,
        dx_mm: f64,
        dy_mm: f64,
    },
    ScaleFont {
        ids: Vec<ShapeId>,
        factor: f64,
    },
    /// Line the targets up on the box around all of them (E18).
    Align { ids: Vec<ShapeId>, how: AlignHow },
    /// Spread the targets with equal gaps along the axis, the outermost
    /// two staying where they are (E18).
    Distribute {
        ids: Vec<ShapeId>,
        axis: DistributeAxis,
    },
    /// Rename the targets with the rule (E18).
    Rename { ids: Vec<ShapeId>, rule: RenameRule },
}

/// Whether `rule` is a rename rule a plan may carry for `count` targets.
pub fn rename_rule_valid(rule: &RenameRule, count: usize) -> bool {
    let fits = |text: &str| text.chars().count() <= MAX_RENAME_CHARS;
    match rule {
        RenameRule::Prefix(prefix) => !prefix.trim().is_empty() && fits(prefix),
        RenameRule::Sequence { prefix, start, step } => {
            fits(prefix)
                && *step >= 1
                && count <= MAX_TARGETS
                && start
                    .checked_add(step.saturating_mul(count.saturating_sub(1) as u32))
                    .is_some()
        }
        RenameRule::Replace { from, to } => !from.is_empty() && fits(from) && fits(to),
    }
}

/// Why a plan was refused or failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchError {
    /// The plan has no steps.
    Empty,
    /// More than [`MAX_STEPS`] steps.
    TooManySteps,
    /// More than [`MAX_TARGETS`] distinct targets.
    TooManyTargets,
    /// A step targets no object.
    EmptyTargets,
    /// A step has a non-finite, zero or out-of-range displacement, or a
    /// font factor that is non-finite, zero, negative or too large.
    BadStep,
    /// The selection was empty or the A06 guard blocks it.
    Blocked,
    /// The plan's snapshot no longer holds (old plan).
    Stale,
    /// This plan id already succeeded once (double click).
    AlreadyApplied,
    /// Step `index` failed; everything before it was rolled back.
    StepFailed(usize),
}

/// One plan bound to the selection snapshot it was made for.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// The plan's identifier: a plan id succeeds at most once.
    pub id: u64,
    /// The selection the plan was built from; it only runs while this
    /// snapshot still holds.
    pub snapshot: SelectionSnapshot,
    pub steps: Vec<PlanStep>,
}

/// Check the steps of a plan against the protocol limits.
pub fn validate_steps(steps: &[PlanStep]) -> Result<(), BatchError> {
    if steps.is_empty() {
        return Err(BatchError::Empty);
    }
    if steps.len() > MAX_STEPS {
        return Err(BatchError::TooManySteps);
    }
    let mut targets: BTreeSet<ShapeId> = BTreeSet::new();
    for step in steps {
        match step {
            PlanStep::Move { ids, dx_mm, dy_mm } => {
                if ids.is_empty() {
                    return Err(BatchError::EmptyTargets);
                }
                targets.extend(ids.iter().copied());
                let finite = dx_mm.is_finite() && dy_mm.is_finite();
                let in_range = dx_mm.abs() <= MAX_DISTANCE_MM && dy_mm.abs() <= MAX_DISTANCE_MM;
                if !finite || !in_range || (*dx_mm == 0.0 && *dy_mm == 0.0) {
                    return Err(BatchError::BadStep);
                }
            }
            PlanStep::ScaleFont { ids, factor } => {
                if ids.is_empty() {
                    return Err(BatchError::EmptyTargets);
                }
                targets.extend(ids.iter().copied());
                let finite = factor.is_finite();
                let in_range = *factor > 0.0 && *factor <= MAX_FONT_FACTOR;
                if !finite || !in_range {
                    return Err(BatchError::BadStep);
                }
            }
            PlanStep::Align { ids, .. } => {
                if ids.is_empty() {
                    return Err(BatchError::EmptyTargets);
                }
                if ids.len() < 2 || !all_distinct(ids) {
                    return Err(BatchError::BadStep);
                }
                targets.extend(ids.iter().copied());
            }
            PlanStep::Distribute { ids, .. } => {
                if ids.is_empty() {
                    return Err(BatchError::EmptyTargets);
                }
                if ids.len() < 3 || !all_distinct(ids) {
                    return Err(BatchError::BadStep);
                }
                targets.extend(ids.iter().copied());
            }
            PlanStep::Rename { ids, rule } => {
                if ids.is_empty() {
                    return Err(BatchError::EmptyTargets);
                }
                if !all_distinct(ids) || !rename_rule_valid(rule, ids.len()) {
                    return Err(BatchError::BadStep);
                }
                targets.extend(ids.iter().copied());
            }
        }
    }
    if targets.len() > MAX_TARGETS {
        return Err(BatchError::TooManyTargets);
    }
    Ok(())
}

/// Whether every id appears at most once.
fn all_distinct(ids: &[ShapeId]) -> bool {
    let mut seen = BTreeSet::new();
    ids.iter().all(|id| seen.insert(*id))
}

/// The distinct targets of `steps`, in sorted order.
pub fn targets_of(steps: &[PlanStep]) -> BTreeSet<ShapeId> {
    let mut targets = BTreeSet::new();
    for step in steps {
        match step {
            PlanStep::Move { ids, .. } => targets.extend(ids.iter().copied()),
            PlanStep::ScaleFont { ids, .. } => targets.extend(ids.iter().copied()),
            PlanStep::Align { ids, .. }
            | PlanStep::Distribute { ids, .. }
            | PlanStep::Rename { ids, .. } => targets.extend(ids.iter().copied()),
        }
    }
    targets
}

impl Plan {
    /// Build a plan bound to `snapshot`, validating its steps.
    pub fn new(
        id: u64,
        snapshot: SelectionSnapshot,
        steps: Vec<PlanStep>,
    ) -> Result<Plan, BatchError> {
        validate_steps(&steps)?;
        if snapshot.is_empty() {
            return Err(BatchError::Blocked);
        }
        Ok(Plan {
            id,
            snapshot,
            steps,
        })
    }
}

/// Which plan ids already succeeded, so a plan only commits once (A10).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlanLedger {
    applied: Vec<u64>,
}

impl PlanLedger {
    /// Whether plan `id` already succeeded.
    pub fn was_applied(&self, id: u64) -> bool {
        self.applied.contains(&id)
    }

    /// Remember that plan `id` succeeded, keeping the newest
    /// [`REMEMBERED_PLANS`] ids.
    pub fn mark_applied(&mut self, id: u64) {
        if self.was_applied(id) {
            return;
        }
        if self.applied.len() >= REMEMBERED_PLANS {
            self.applied.remove(0);
        }
        self.applied.push(id);
    }

    /// How many applied plan ids are remembered.
    pub fn len(&self) -> usize {
        self.applied.len()
    }

    /// Whether no plan id is remembered.
    pub fn is_empty(&self) -> bool {
        self.applied.is_empty()
    }
}

/// Execute `plan` atomically on `app`, returning the number of distinct
/// targets it moved.
///
/// Order of refusal: an already applied plan id ([`BatchError::AlreadyApplied`]),
/// a stale snapshot ([`BatchError::Stale`]), the A06 guard
/// ([`BatchError::Blocked`]). While it runs, the engine preview holds
/// everything recorded: a failing step withdraws the whole batch, puts
/// the selection back and leaves the undo and redo stacks, the dirty
/// state and every object as they were. A successful batch is one undo
/// step and one redo step, and its id is remembered in the ledger.
pub fn execute(app: &mut App, plan: &Plan) -> Result<usize, BatchError> {
    let name = match plan.steps.as_slice() {
        [PlanStep::Move { .. }] => "assistant.move_section",
        [PlanStep::ScaleFont { .. }] => "assistant.font_choice",
        _ => "assistant.history_plan",
    };
    super::history::track(app, name, |app| execute_plan(app, plan))
}

fn execute_plan(app: &mut App, plan: &Plan) -> Result<usize, BatchError> {
    validate_steps(&plan.steps)?;
    if app.assistant_plans.was_applied(plan.id) {
        return Err(BatchError::AlreadyApplied);
    }
    if !plan.snapshot.still_holds(app) {
        return Err(BatchError::Stale);
    }
    let report = check_app(app, &GuardPolicy::default());
    if !report.can_apply() {
        return Err(BatchError::Blocked);
    }

    atomic_edit(app, "Assistant Plan", |app| run_steps(app, plan))?;
    app.assistant_plans.mark_applied(plan.id);
    Ok(targets_of(&plan.steps).len())
}

pub(super) fn atomic_edit<E>(
    app: &mut App,
    label: &'static str,
    edit: impl FnOnce(&mut App) -> Result<(), E>,
) -> Result<(), E> {
    let previous_selection = app.selection.clone();
    app.engine.begin_preview();
    let mark = app.engine.begin_group();
    if let Err(error) = edit(app) {
        app.engine.withdraw_preview();
        app.engine.end_group(mark, label);
        app.selection = previous_selection;
        return Err(error);
    }
    app.engine.end_group(mark, label);
    app.engine.keep_preview();
    Ok(())
}

fn run_steps(app: &mut App, plan: &Plan) -> Result<(), BatchError> {
    let mut failed: Option<usize> = None;
    for (index, step) in plan.steps.iter().enumerate() {
        match step {
            PlanStep::Move { ids, dx_mm, dy_mm } => {
                let command = Command::TransformShapes {
                    shapes: ids.clone(),
                    transform: Affine::translate((*dx_mm, *dy_mm)),
                };
                if app.engine.run(&command).is_err() {
                    failed = Some(index);
                    break;
                }
            }
            PlanStep::ScaleFont { ids, factor } => {
                let mut failed_step = false;
                for id in ids.iter().copied() {
                    let Some(shape) = app.doc().find_shape(id) else {
                        failed_step = true;
                        break;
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
                        // Only text objects have a font size (B02).
                        failed_step = true;
                        break;
                    };
                    let spans: Vec<tracedraw_core::TextSpan> = spans
                        .iter()
                        .map(|s| {
                            let mut span = s.clone();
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
                    if app.engine.run(&command).is_err() {
                        failed_step = true;
                        break;
                    }
                }
                if failed_step {
                    failed = Some(index);
                    break;
                }
            }
            PlanStep::Align { ids, how } => {
                if run_align(app, ids, *how).is_err() {
                    failed = Some(index);
                    break;
                }
            }
            PlanStep::Distribute { ids, axis } => {
                if run_distribute(app, ids, *axis).is_err() {
                    failed = Some(index);
                    break;
                }
            }
            PlanStep::Rename { ids, rule } => {
                if run_rename(app, ids, rule).is_err() {
                    failed = Some(index);
                    break;
                }
            }
        }
    }
    match failed {
        Some(index) => Err(BatchError::StepFailed(index)),
        None => Ok(()),
    }
}

/// The page-space box of every target, or `None` when one is missing or
/// its box has a non-finite edge.
fn page_boxes(app: &App, ids: &[ShapeId]) -> Option<Vec<Rect>> {
    let doc = app.doc();
    let mut boxes = Vec::with_capacity(ids.len());
    for id in ids {
        let bounds = doc.shape_on_page(*id)?.bounds();
        let finite = bounds.x0.is_finite()
            && bounds.y0.is_finite()
            && bounds.x1.is_finite()
            && bounds.y1.is_finite();
        if !finite {
            return None;
        }
        boxes.push(bounds);
    }
    Some(boxes)
}

/// Move every target by its offset in page millimetres, skipping offsets
/// that are zero within `1e-9` mm.
fn move_by(app: &mut App, ids: &[ShapeId], offsets: &[(f64, f64)]) -> Result<(), ()> {
    for (id, &(dx, dy)) in ids.iter().zip(offsets.iter()) {
        if !dx.is_finite() || !dy.is_finite() {
            return Err(());
        }
        if dx.abs() <= 1e-9 && dy.abs() <= 1e-9 {
            continue;
        }
        let command = Command::TransformShapes {
            shapes: vec![*id],
            transform: Affine::translate((dx, dy)),
        };
        if app.engine.run(&command).is_err() {
            return Err(());
        }
    }
    Ok(())
}

/// Line the targets up on the box around all of them.
fn run_align(app: &mut App, ids: &[ShapeId], how: AlignHow) -> Result<(), ()> {
    let boxes = page_boxes(app, ids).ok_or(())?;
    let union = boxes
        .iter()
        .copied()
        .reduce(|a, b| a.union(b))
        .ok_or(())?;
    let offsets: Vec<(f64, f64)> = boxes
        .iter()
        .map(|b| match how {
            AlignHow::Left => (union.x0 - b.x0, 0.0),
            AlignHow::CenterH => (union.center().x - b.center().x, 0.0),
            AlignHow::Right => (union.x1 - b.x1, 0.0),
            AlignHow::Top => (0.0, union.y0 - b.y0),
            AlignHow::CenterV => (0.0, union.center().y - b.center().y),
            AlignHow::Bottom => (0.0, union.y1 - b.y1),
        })
        .collect();
    move_by(app, ids, &offsets)
}

/// Spread the targets with equal gaps along the axis; the outermost two
/// stay where they are.
fn run_distribute(app: &mut App, ids: &[ShapeId], axis: DistributeAxis) -> Result<(), ()> {
    let boxes = page_boxes(app, ids).ok_or(())?;
    let offsets = distribute_offsets(&boxes, axis).ok_or(())?;
    move_by(app, ids, &offsets)
}

/// Offsets that leave the outermost two targets where they are and make
/// every gap between neighbours along `axis` the same. `None` for fewer
/// than three targets or a non-finite gap.
fn distribute_offsets(boxes: &[Rect], axis: DistributeAxis) -> Option<Vec<(f64, f64)>> {
    let n = boxes.len();
    if n < 3 {
        return None;
    }
    let horizontal = axis == DistributeAxis::Horizontal;
    let lo = |b: &Rect| if horizontal { b.x0 } else { b.y0 };
    let hi = |b: &Rect| if horizontal { b.x1 } else { b.y1 };
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| {
        let by_lo = lo(&boxes[a])
            .partial_cmp(&lo(&boxes[b]))
            .unwrap_or(std::cmp::Ordering::Equal);
        by_lo
            .then_with(|| {
                hi(&boxes[a])
                    .partial_cmp(&hi(&boxes[b]))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .then_with(|| a.cmp(&b))
    });
    let total: f64 = boxes.iter().map(|b| hi(b) - lo(b)).sum();
    let span = hi(&boxes[order[n - 1]]) - lo(&boxes[order[0]]);
    let gap = (span - total) / (n - 1) as f64;
    if !gap.is_finite() {
        return None;
    }
    let mut offsets = vec![(0.0, 0.0); n];
    let mut cursor = lo(&boxes[order[0]]);
    for &index in &order {
        let extent = hi(&boxes[index]) - lo(&boxes[index]);
        let delta = cursor - lo(&boxes[index]);
        if !delta.is_finite() {
            return None;
        }
        offsets[index] = if horizontal {
            (delta, 0.0)
        } else {
            (0.0, delta)
        };
        cursor += extent + gap;
    }
    Some(offsets)
}

/// Rename every target with the rule, in target order.
fn run_rename(app: &mut App, ids: &[ShapeId], rule: &RenameRule) -> Result<(), ()> {
    let mut commands: Vec<Command> = Vec::new();
    for (index, id) in ids.iter().copied().enumerate() {
        let Some(shape) = app.doc().find_shape(id) else {
            return Err(());
        };
        let current = shape.name.clone();
        let next = renamed(current.as_deref(), rule, index);
        if next == current {
            continue;
        }
        commands.push(Command::SetShapeName { shape: id, name: next });
    }
    for command in commands {
        if app.engine.run(&command).is_err() {
            return Err(());
        }
    }
    Ok(())
}

/// The new name of the target at `index` under `rule`; `None` leaves it
/// unnamed. Names are trimmed, and an empty result leaves it unnamed.
fn renamed(current: Option<&str>, rule: &RenameRule, index: usize) -> Option<String> {
    let next = match rule {
        RenameRule::Prefix(prefix) => Some(format!("{prefix}{}", current.unwrap_or(""))),
        RenameRule::Sequence { prefix, start, step } => {
            let number = u64::from(*start) + u64::from(*step) * index as u64;
            Some(format!("{prefix}{number}"))
        }
        RenameRule::Replace { from, to } => {
            current.map(|name| name.replace(from.as_str(), to.as_str()))
        }
    };
    next.map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(range: std::ops::Range<u64>) -> Vec<ShapeId> {
        range.map(ShapeId).collect()
    }

    #[test]
    fn validation_refuses_empty_bad_and_oversized_plans() {
        assert_eq!(validate_steps(&[]), Err(BatchError::Empty));
        assert_eq!(
            validate_steps(&[PlanStep::Move {
                ids: vec![],
                dx_mm: 0.0,
                dy_mm: -3.0
            }]),
            Err(BatchError::EmptyTargets)
        );
        for (dx, dy) in [
            (0.0, 0.0),
            (f64::NAN, -3.0),
            (1.0, f64::INFINITY),
            (MAX_DISTANCE_MM + 1.0, 0.0),
        ] {
            assert_eq!(
                validate_steps(&[PlanStep::Move {
                    ids: ids(1..2),
                    dx_mm: dx,
                    dy_mm: dy
                }]),
                Err(BatchError::BadStep),
                "{dx} {dy}"
            );
        }
        let step = PlanStep::Move {
            ids: ids(1..2),
            dx_mm: 0.0,
            dy_mm: -1.0,
        };
        assert_eq!(
            validate_steps(&vec![step.clone(); MAX_STEPS + 1]),
            Err(BatchError::TooManySteps)
        );
        // 201 distinct targets over 20 steps.
        let mut steps = Vec::new();
        for i in 0..MAX_STEPS {
            let start = i as u64 * 11 + 1;
            let take = if i == 0 { 12 } else { 10 };
            steps.push(PlanStep::Move {
                ids: ids(start..start + take),
                dx_mm: 1.0,
                dy_mm: 0.0,
            });
        }
        assert_eq!(targets_of(&steps).len(), 201);
        assert_eq!(validate_steps(&steps), Err(BatchError::TooManyTargets));
        // 200 distinct targets over 20 steps are accepted.
        if let Some(PlanStep::Move { ids: last, .. }) = steps.last_mut() {
            ids_cap(last, 9);
        }
        assert_eq!(targets_of(&steps).len(), 200);
        assert_eq!(validate_steps(&steps), Ok(()));
    }

    fn ids_cap(ids: &mut Vec<ShapeId>, max: usize) {
        ids.sort();
        ids.truncate(max);
    }

    #[test]
    fn the_ledger_remembers_at_most_the_newest_plan_ids() {
        let mut ledger = PlanLedger::default();
        assert!(ledger.is_empty());
        for id in 0..(REMEMBERED_PLANS as u64 + 5) {
            ledger.mark_applied(id);
        }
        assert_eq!(ledger.len(), REMEMBERED_PLANS);
        assert!(!ledger.was_applied(0));
        assert!(ledger.was_applied(REMEMBERED_PLANS as u64 + 4));
        ledger.mark_applied(10);
        assert_eq!(ledger.len(), REMEMBERED_PLANS);
    }

    #[test]
    fn font_scale_steps_are_validated() {
        let targets = ids(1..2);
        for factor in [0.0, -1.0, f64::NAN, f64::INFINITY, MAX_FONT_FACTOR + 1.0] {
            assert_eq!(
                validate_steps(&[PlanStep::ScaleFont {
                    ids: targets.clone(),
                    factor
                }]),
                Err(BatchError::BadStep),
                "{factor}"
            );
        }
        assert_eq!(
            validate_steps(&[PlanStep::ScaleFont {
                ids: vec![],
                factor: 1.2
            }]),
            Err(BatchError::EmptyTargets)
        );
        assert_eq!(
            validate_steps(&[PlanStep::ScaleFont {
                ids: targets,
                factor: 1.2
            }]),
            Ok(())
        );
    }
}

#[cfg(test)]
mod app_tests {
    use super::*;
    use tracedraw_core::document::ShapeKind;
    use tracedraw_core::geometry::Rect;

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

    fn move_step(ids: Vec<ShapeId>, dx: f64, dy: f64) -> PlanStep {
        PlanStep::Move {
            ids,
            dx_mm: dx,
            dy_mm: dy,
        }
    }

    fn plan_of(app: &App, id: u64, steps: Vec<PlanStep>) -> Plan {
        Plan::new(id, SelectionSnapshot::take(app), steps).expect("valid plan")
    }

    /// A two-step plan applies both steps, is one undo step and one redo
    /// step (A09, A10).
    #[test]
    fn a_two_step_plan_is_one_undo_and_one_redo_step() {
        let (mut app, id) = app_with_rect();
        let plan = plan_of(
            &app,
            1,
            vec![
                move_step(vec![id], 0.0, -3.0),
                move_step(vec![id], 2.0, 0.0),
            ],
        );
        let undo_before = app.engine.undo_len();
        let moved = execute(&mut app, &plan).expect("executed");
        assert_eq!(moved, 1);
        assert_eq!(app.engine.undo_len(), undo_before + 1);
        assert!(same_rect(
            bounds(&app, id),
            Rect::new(12.0, 7.0, 42.0, 27.0)
        ));
        assert_eq!(app.selection, vec![id]);

        app.undo();
        assert!(same_rect(
            bounds(&app, id),
            Rect::new(10.0, 10.0, 40.0, 30.0)
        ));
        app.redo();
        assert!(same_rect(
            bounds(&app, id),
            Rect::new(12.0, 7.0, 42.0, 27.0)
        ));
    }

    /// A failing second step restores every target, the selection, the
    /// dirty state, the undo history and the redo stack (A09).
    #[test]
    fn a_failing_second_step_restores_targets_selection_dirty_and_history() {
        let (mut app, id) = app_with_rect();
        app.run(Command::SetTitle {
            title: "first".to_string(),
        });
        app.undo();
        let history_before = app.engine.history_labels();
        assert!(!history_before.1.is_empty(), "a redo step is waiting");
        let undo_before = app.engine.undo_len();
        let dirty_before = app.engine.is_dirty();
        let selection_before = app.selection.clone();
        let revision_before = app.engine.revision();
        let bounds_before = bounds(&app, id);

        let plan = plan_of(
            &app,
            2,
            vec![
                move_step(vec![id], 0.0, -3.0),
                move_step(vec![ShapeId(999_999)], 1.0, 0.0),
            ],
        );
        let result = execute(&mut app, &plan);
        assert_eq!(result, Err(BatchError::StepFailed(1)));
        assert!(same_rect(bounds(&app, id), bounds_before));
        assert_eq!(app.selection, selection_before);
        assert_eq!(app.engine.undo_len(), undo_before);
        assert_eq!(app.engine.history_labels(), history_before);
        assert_eq!(app.engine.is_dirty(), dirty_before);
        assert!(app.engine.revision() >= revision_before);
        assert!(!app.assistant_plans.was_applied(2));

        // A valid plan with the same first step still works afterwards.
        let good = plan_of(
            &app,
            3,
            vec![
                move_step(vec![id], 0.0, -3.0),
                move_step(vec![id], 1.0, 0.0),
            ],
        );
        assert_eq!(execute(&mut app, &good), Ok(1));
        assert!(same_rect(
            bounds(&app, id),
            Rect::new(11.0, 7.0, 41.0, 27.0)
        ));
    }

    /// Double-clicking Apply (executing the same plan twice) commits only
    /// once (A10).
    #[test]
    fn a_plan_succeeds_only_once() {
        let (mut app, id) = app_with_rect();
        let plan = plan_of(&app, 4, vec![move_step(vec![id], 0.0, -3.0)]);
        assert_eq!(execute(&mut app, &plan), Ok(1));
        assert_eq!(execute(&mut app, &plan), Err(BatchError::AlreadyApplied));
        assert_eq!(execute(&mut app, &plan), Err(BatchError::AlreadyApplied));
        assert!(same_rect(
            bounds(&app, id),
            Rect::new(10.0, 7.0, 40.0, 27.0)
        ));
        assert!(app.assistant_plans.was_applied(4));
    }

    /// Old plans turn stale when the selection or the drawing changes
    /// (A10).
    #[test]
    fn an_old_plan_is_refused_after_selection_or_drawing_changes() {
        let (mut app, id) = app_with_rect();
        let plan = plan_of(&app, 5, vec![move_step(vec![id], 0.0, -3.0)]);
        app.select(vec![]);
        assert_eq!(execute(&mut app, &plan), Err(BatchError::Stale));
        assert!(same_rect(
            bounds(&app, id),
            Rect::new(10.0, 10.0, 40.0, 30.0)
        ));

        app.select(vec![id]);
        let plan = plan_of(&app, 6, vec![move_step(vec![id], 0.0, -3.0)]);
        app.run(Command::SetTitle {
            title: "changed".to_string(),
        });
        assert_eq!(execute(&mut app, &plan), Err(BatchError::Stale));
        assert!(same_rect(
            bounds(&app, id),
            Rect::new(10.0, 10.0, 40.0, 30.0)
        ));
        assert!(app.assistant_plans.is_empty());
    }

    /// The guard refuses plans for locked or read-only targets, and an
    /// empty snapshot cannot form a plan (A06, A09).
    #[test]
    fn blocked_targets_are_refused() {
        let (mut app, id) = app_with_rect();
        assert_eq!(
            Plan::new(
                7,
                SelectionSnapshot::take(&App::headless()),
                vec![move_step(vec![id], 0.0, -3.0)]
            ),
            Err(BatchError::Blocked)
        );
        app.run(Command::SetLocked {
            shapes: vec![id],
            locked: true,
        });
        let plan = plan_of(&app, 8, vec![move_step(vec![id], 0.0, -3.0)]);
        assert_eq!(execute(&mut app, &plan), Err(BatchError::Blocked));
        app.run(Command::SetLocked {
            shapes: vec![id],
            locked: false,
        });

        let path = std::env::temp_dir().join(format!("fc-batch-ro-{}.tdraw", std::process::id()));
        std::fs::write(&path, b"x").expect("temp file");
        let mut perms = std::fs::metadata(&path).expect("meta").permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&path, perms).expect("readonly");
        app.file = Some(path.clone());
        let plan = plan_of(&app, 9, vec![move_step(vec![id], 0.0, -3.0)]);
        assert_eq!(execute(&mut app, &plan), Err(BatchError::Blocked));
        app.file = None;
        let mut perms = std::fs::metadata(&path).expect("meta").permissions();
        perms.set_readonly(false);
        std::fs::set_permissions(&path, perms).expect("writable");
        let _ = std::fs::remove_file(&path);
    }

    fn text_with_size(app: &mut App, size: f64) -> ShapeId {
        app.new_shape(ShapeKind::Text {
            spans: vec![tracedraw_core::TextSpan::new("标题", "Arial", size)],
            origin: tracedraw_core::Point::new(30.0, 40.0),
            frame: None,
            align: Default::default(),
            para: Default::default(),
            on_path: None,
        })
        .expect("a text")
    }

    fn font_size(app: &App, id: ShapeId) -> f64 {
        let shape = app.doc().find_shape(id).expect("text");
        let ShapeKind::Text { spans, .. } = &shape.kind else {
            panic!("text expected");
        };
        spans.iter().map(|s| s.size_pt).fold(f64::MIN, f64::max)
    }

    /// A plan that moves one object and scales a text is one undo step
    /// and one redo step (A09, A10, B02, B03).
    #[test]
    fn a_move_and_font_scale_plan_is_one_undo_and_one_redo_step() {
        let (mut app, rect) = app_with_rect();
        let text = text_with_size(&mut app, 24.0);
        app.select(vec![rect, text]);
        let plan = plan_of(
            &app,
            10,
            vec![
                move_step(vec![rect], 1.0, -3.0),
                PlanStep::ScaleFont {
                    ids: vec![text],
                    factor: 1.2,
                },
            ],
        );
        let undo_before = app.engine.undo_len();
        assert_eq!(execute(&mut app, &plan), Ok(2));
        assert_eq!(app.engine.undo_len(), undo_before + 1);
        assert!(same_rect(
            bounds(&app, rect),
            Rect::new(11.0, 7.0, 41.0, 27.0)
        ));
        assert!(close(font_size(&app, text), 28.8));

        app.undo();
        assert!(same_rect(
            bounds(&app, rect),
            Rect::new(10.0, 10.0, 40.0, 30.0)
        ));
        assert!(close(font_size(&app, text), 24.0));
        app.redo();
        assert!(same_rect(
            bounds(&app, rect),
            Rect::new(11.0, 7.0, 41.0, 27.0)
        ));
        assert!(close(font_size(&app, text), 28.8));
    }

    /// A scale_font step on a non-text object fails the batch and rolls
    /// the earlier move back (A09, B03).
    #[test]
    fn a_scale_font_step_on_a_non_text_fails_and_rolls_back() {
        let (mut app, rect) = app_with_rect();
        let text = text_with_size(&mut app, 24.0);
        app.select(vec![rect, text]);
        let rect_before = bounds(&app, rect);
        let plan = plan_of(
            &app,
            11,
            vec![
                move_step(vec![rect, text], 1.0, 0.0),
                PlanStep::ScaleFont {
                    ids: vec![rect],
                    factor: 1.2,
                },
            ],
        );
        assert_eq!(execute(&mut app, &plan), Err(BatchError::StepFailed(1)));
        assert!(same_rect(bounds(&app, rect), rect_before));
        assert!(close(font_size(&app, text), 24.0));
        assert_eq!(app.selection, vec![rect, text]);
        assert!(!app.assistant_plans.was_applied(11));
    }
}
