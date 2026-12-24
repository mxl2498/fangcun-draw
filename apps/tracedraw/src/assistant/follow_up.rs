//! Resolve a follow-up before building a preview. Never execute a command here.
use super::intent::Intent;
use super::movement::MAX_DISTANCE_MM;
use super::snapshot::SelectionSnapshot;

#[derive(Debug, PartialEq)]
pub enum Decision {
    ClarifyScale,
    Stale,
    NoChange,
    OutOfRange,
    Preview(Vec<Intent>),
}

pub enum Previous<'a> {
    Pending(&'a SelectionSnapshot, &'a [Intent]),
    // Capture after a successful apply, never on a later user selection.
    Applied(&'a SelectionSnapshot),
}

/// Ask before interpreting an ambiguous scale request. The caller presents
/// the font/object choices without touching the drawing.
pub fn clarification(text: &str) -> Option<Decision> {
    match text.trim().trim_end_matches(['。', '！', '!']).trim() {
        "放大" | "缩小" | "再放大" | "再缩小" => Some(Decision::ClarifyScale),
        _ => None,
    }
}

/// Use a freshly taken snapshot; discard the old context on page or
/// document switches, cancellation or undo. Validate the returned intents
/// through the normal sequence builder before displaying them.
pub fn continue_edit(
    previous: Option<Previous<'_>>,
    current: &SelectionSnapshot,
    next: Intent,
) -> Decision {
    let Some(previous) = previous else {
        return Decision::Stale;
    };
    let (snapshot, pending) = match previous {
        Previous::Pending(snapshot, steps) => (snapshot, steps),
        Previous::Applied(snapshot) => (snapshot, &[][..]),
    };
    if current.is_empty() || current != snapshot {
        return Decision::Stale;
    }
    let mut steps = pending.to_vec();
    if let Intent::Move {
        direction,
        distance_mm,
    } = next
    {
        if !distance_mm.is_finite() || distance_mm.abs() > MAX_DISTANCE_MM {
            return Decision::OutOfRange;
        }
        if let Some(Intent::Move {
            direction: last,
            distance_mm: old,
        }) = steps.last_mut()
        {
            if *last == direction {
                let total = *old + distance_mm;
                if !total.is_finite() || total.abs() > MAX_DISTANCE_MM {
                    return Decision::OutOfRange;
                }
                if total == 0.0 {
                    steps.pop();
                } else {
                    *old = total;
                }
                return if steps.is_empty() {
                    Decision::NoChange
                } else {
                    Decision::Preview(steps)
                };
            }
        }
    }
    steps.push(next);
    Decision::Preview(steps)
}
