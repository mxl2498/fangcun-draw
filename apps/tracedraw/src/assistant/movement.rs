//! Exact move (A07): the local form in the Fangcun Assistant that moves
//! the selected objects by a distance in millimetres in one of the four
//! directions, through the same `App::nudge` -> `App::transform_selection`
//! -> `Command::TransformShapes` chain as the arrow keys (see
//! `docs/fangcun/a03-command-map.md`).
//!
//! Page coordinates are millimetres with the origin at the top left:
//! right and down are positive, left and up negative. A negative distance
//! reverses the chosen direction, and moving past the top or left edge
//! keeps the resulting negative coordinates as they are (nothing is
//! clamped). Every move is one undo step, and the target guard (A06)
//! decides whether the selection may be moved at all.

use crate::app::App;
use crate::assistant::guard::{check_app, GuardPolicy};
use tracedraw_core::Vec2;

/// The largest distance the form accepts, in mm (well past the largest
/// banner sizes in the specification). Anything further is surely a typo.
pub const MAX_DISTANCE_MM: f64 = 100_000.0;

/// The four directions of the local move form.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MoveDirection {
    #[default]
    Up,
    Down,
    Left,
    Right,
}

impl MoveDirection {
    /// All four directions, in the order the form shows them.
    pub const ALL: [MoveDirection; 4] = [
        MoveDirection::Up,
        MoveDirection::Down,
        MoveDirection::Left,
        MoveDirection::Right,
    ];

    /// The language-file key naming the direction.
    pub fn name_key(self) -> &'static str {
        match self {
            MoveDirection::Up => "assistant.move_up",
            MoveDirection::Down => "assistant.move_down",
            MoveDirection::Left => "assistant.move_left",
            MoveDirection::Right => "assistant.move_right",
        }
    }

    /// The unit vector of the direction in page coordinates (right and
    /// down positive).
    pub fn unit(self) -> (f64, f64) {
        match self {
            MoveDirection::Up => (0.0, -1.0),
            MoveDirection::Down => (0.0, 1.0),
            MoveDirection::Left => (-1.0, 0.0),
            MoveDirection::Right => (1.0, 0.0),
        }
    }
}

/// Why the typed distance cannot be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveError {
    /// Nothing was typed.
    Empty,
    /// The text is not a number.
    NotANumber,
    /// The distance is exactly zero, which would move nothing.
    Zero,
    /// The distance is not finite or past [`MAX_DISTANCE_MM`].
    OutOfRange,
}

impl MoveError {
    /// The language-file key explaining the error.
    pub fn key(self) -> &'static str {
        match self {
            MoveError::Empty => "assistant.move_err_empty",
            MoveError::NotANumber => "assistant.move_err_number",
            MoveError::Zero => "assistant.move_err_zero",
            MoveError::OutOfRange => "assistant.move_err_range",
        }
    }
}

/// The local form's settings, kept on the App across frames.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MoveForm {
    pub direction: MoveDirection,
    /// The distance as typed, in mm. Negative values reverse the
    /// direction.
    pub distance_text: String,
}

impl MoveForm {
    /// The displacement `(dx, dy)` in mm the form currently asks for.
    pub fn plan(&self) -> Result<(f64, f64), MoveError> {
        let distance = parse_distance(&self.distance_text)?;
        plan(self.direction, distance)
    }
}

/// Parse a distance in mm: a signed decimal number; a middle dot or comma
/// is accepted as the decimal mark and the typographic minus as a minus.
/// Zero, non-numbers, non-finite values and distances past
/// [`MAX_DISTANCE_MM`] are refused with their own reasons.
pub fn parse_distance(text: &str) -> Result<f64, MoveError> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(MoveError::Empty);
    }
    let normalized = trimmed
        .replace(',', ".")
        .replace('，', ".")
        .replace('−', "-")
        .replace('－', "-");
    let value: f64 = normalized.parse().map_err(|_| MoveError::NotANumber)?;
    if !value.is_finite() || value.abs() > MAX_DISTANCE_MM {
        return Err(MoveError::OutOfRange);
    }
    if value == 0.0 {
        return Err(MoveError::Zero);
    }
    Ok(value)
}

/// The displacement `(dx, dy)` in mm for a direction and a signed
/// distance: a negative distance moves the opposite way.
pub fn displacement(direction: MoveDirection, distance_mm: f64) -> (f64, f64) {
    let (ux, uy) = direction.unit();
    (ux * distance_mm, uy * distance_mm)
}

/// Check a distance that did not come from the text form (tests, future
/// callers) and turn it into a displacement.
pub fn plan(direction: MoveDirection, distance_mm: f64) -> Result<(f64, f64), MoveError> {
    if !distance_mm.is_finite() || distance_mm.abs() > MAX_DISTANCE_MM {
        return Err(MoveError::OutOfRange);
    }
    if distance_mm == 0.0 {
        return Err(MoveError::Zero);
    }
    Ok(displacement(direction, distance_mm))
}

/// Move the current selection by `distance_mm` in `direction`, returning
/// how many objects moved, or `None` when the move could not run (bad
/// distance, or the A06 target guard refuses the selection: empty,
/// locked, hidden, read-only, group or clip member). One call is one
/// undo step through `App::nudge`.
pub fn apply(app: &mut App, direction: MoveDirection, distance_mm: f64) -> Option<usize> {
    super::history::track(app, "assistant.move_section", |app| {
        move_selection(app, direction, distance_mm).ok_or(())
    })
    .ok()
}

fn move_selection(app: &mut App, direction: MoveDirection, distance_mm: f64) -> Option<usize> {
    let (dx, dy) = plan(direction, distance_mm).ok()?;
    let report = check_app(app, &GuardPolicy::default());
    if !report.can_apply() {
        return None;
    }
    let count = report.total;
    app.nudge(Vec2::new(dx, dy));
    Some(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_four_directions_map_to_signed_page_offsets() {
        assert_eq!(displacement(MoveDirection::Up, 3.0), (0.0, -3.0));
        assert_eq!(displacement(MoveDirection::Down, 3.0), (0.0, 3.0));
        assert_eq!(displacement(MoveDirection::Left, 2.5), (-2.5, 0.0));
        assert_eq!(displacement(MoveDirection::Right, 2.5), (2.5, 0.0));
    }

    #[test]
    fn a_negative_distance_reverses_the_direction() {
        assert_eq!(displacement(MoveDirection::Up, -3.0), (0.0, 3.0));
        assert_eq!(displacement(MoveDirection::Down, -1.5), (0.0, -1.5));
        assert_eq!(displacement(MoveDirection::Left, -2.0), (2.0, 0.0));
        assert_eq!(displacement(MoveDirection::Right, -0.25), (-0.25, 0.0));
        assert_eq!(
            plan(MoveDirection::Left, -4.0),
            Ok((4.0, 0.0)),
            "plan accepts a negative distance too"
        );
    }

    #[test]
    fn parse_distance_accepts_signed_decimals_and_rejects_bad_input() {
        assert_eq!(parse_distance("3"), Ok(3.0));
        assert_eq!(parse_distance(" 2.5 "), Ok(2.5));
        assert_eq!(parse_distance("-4.25"), Ok(-4.25));
        assert_eq!(parse_distance("0.005"), Ok(0.005));
        assert_eq!(parse_distance("1,5"), Ok(1.5));
        assert_eq!(parse_distance("−2"), Ok(-2.0));

        assert_eq!(parse_distance(""), Err(MoveError::Empty));
        assert_eq!(parse_distance("   "), Err(MoveError::Empty));
        assert_eq!(parse_distance("abc"), Err(MoveError::NotANumber));
        assert_eq!(parse_distance("3 mm"), Err(MoveError::NotANumber));
        assert_eq!(parse_distance("0"), Err(MoveError::Zero));
        assert_eq!(parse_distance("-0.0"), Err(MoveError::Zero));
        assert_eq!(parse_distance("NaN"), Err(MoveError::OutOfRange));
        assert_eq!(parse_distance("inf"), Err(MoveError::OutOfRange));
        assert_eq!(parse_distance("100001"), Err(MoveError::OutOfRange));
        assert_eq!(parse_distance("-100001"), Err(MoveError::OutOfRange));
    }

    #[test]
    fn the_form_plan_combines_direction_and_distance() {
        let form = MoveForm {
            direction: MoveDirection::Up,
            distance_text: "3".to_string(),
        };
        assert_eq!(form.plan(), Ok((0.0, -3.0)));
        let empty = MoveForm::default();
        assert_eq!(empty.direction, MoveDirection::Up);
        assert_eq!(empty.plan(), Err(MoveError::Empty));
    }

    #[test]
    fn precision_stays_within_one_hundredth_of_a_millimetre() {
        let start = (30.0_f64, 40.0_f64);
        for (direction, distance, expect) in [
            (MoveDirection::Up, 3.0, (30.0, 37.0)),
            (MoveDirection::Right, 2.35, (32.35, 40.0)),
            (MoveDirection::Left, 0.1, (29.9, 40.0)),
            (MoveDirection::Down, -1.25, (30.0, 38.75)),
        ] {
            let (dx, dy) = plan(direction, distance).expect("valid plan");
            let moved = (start.0 + dx, start.1 + dy);
            assert!(
                (moved.0 - expect.0).abs() < 0.01 && (moved.1 - expect.1).abs() < 0.01,
                "{direction:?} {distance}: {moved:?} != {expect:?}"
            );
        }
    }

    #[test]
    fn zero_and_out_of_range_plans_are_refused() {
        assert_eq!(plan(MoveDirection::Up, 0.0), Err(MoveError::Zero));
        assert_eq!(
            plan(MoveDirection::Up, f64::NAN),
            Err(MoveError::OutOfRange)
        );
        assert_eq!(
            plan(MoveDirection::Up, f64::INFINITY),
            Err(MoveError::OutOfRange)
        );
        assert_eq!(
            plan(MoveDirection::Up, MAX_DISTANCE_MM + 1.0),
            Err(MoveError::OutOfRange)
        );
    }
}

#[cfg(test)]
mod app_tests {
    use super::*;
    use tracedraw_core::document::ShapeKind;
    use tracedraw_core::geometry::Rect;
    use tracedraw_core::ShapeId;

    fn rect_id(app: &mut App, rect: Rect) -> ShapeId {
        app.new_shape(ShapeKind::Rect {
            rect,
            radius: 0.0,
            corners: None,
        })
        .expect("a shape")
    }

    fn bounds(app: &App, id: ShapeId) -> Rect {
        app.doc().find_shape(id).expect("shape").bounds()
    }

    /// The box of an object in page space: moving a text changes its
    /// transform, while its local `origin` stays where the text was
    /// written, so the move is read from the page-space box.
    fn page_bounds(app: &App, id: ShapeId) -> Rect {
        app.doc().shape_on_page(id).expect("shape").bounds()
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.01
    }

    fn same_rect(a: Rect, b: Rect) -> bool {
        close(a.x0, b.x0) && close(a.y0, b.y0) && close(a.x1, b.x1) && close(a.y1, b.y1)
    }

    /// The stage demo (T01's move): a title 3 mm up, one undo takes it
    /// back, one redo puts it there again.
    #[test]
    fn moving_a_title_up_three_millimetres_is_one_undo_step() {
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Text {
                spans: vec![tracedraw_core::TextSpan::new("标题", "Arial", 24.0)],
                origin: tracedraw_core::Point::new(30.0, 40.0),
                frame: None,
                align: Default::default(),
                para: Default::default(),
                on_path: None,
            })
            .expect("a text");
        app.select(vec![id]);
        let before_box = page_bounds(&app, id);
        let before = app.engine.revision();
        let moved = apply(&mut app, MoveDirection::Up, 3.0).expect("moved");
        assert_eq!(moved, 1);
        let moved_box = page_bounds(&app, id);
        assert!(
            same_rect(
                moved_box,
                Rect::new(
                    before_box.x0,
                    before_box.y0 - 3.0,
                    before_box.x1,
                    before_box.y1 - 3.0
                )
            ),
            "{before_box:?} -> {moved_box:?}"
        );
        assert!(app.engine.revision() > before);
        assert_eq!(app.selection, vec![id]);

        app.undo();
        assert!(
            same_rect(page_bounds(&app, id), before_box),
            "undo restored the title"
        );
        app.redo();
        assert!(
            same_rect(page_bounds(&app, id), moved_box),
            "redo put the title back"
        );
    }

    #[test]
    fn moving_in_all_four_directions_updates_the_bounds() {
        let mut app = App::headless();
        let id = rect_id(&mut app, Rect::new(10.0, 10.0, 40.0, 30.0));
        app.select(vec![id]);

        apply(&mut app, MoveDirection::Right, 2.0).expect("right");
        let b = bounds(&app, id);
        assert!(close(b.x0, 12.0) && close(b.x1, 42.0), "{b:?}");

        apply(&mut app, MoveDirection::Down, 4.0).expect("down");
        let b = bounds(&app, id);
        assert!(close(b.y0, 14.0) && close(b.y1, 34.0), "{b:?}");

        apply(&mut app, MoveDirection::Left, 5.0).expect("left");
        let b = bounds(&app, id);
        assert!(close(b.x0, 7.0) && close(b.x1, 37.0), "{b:?}");

        apply(&mut app, MoveDirection::Up, 1.5).expect("up");
        let b = bounds(&app, id);
        assert!(close(b.y0, 12.5) && close(b.y1, 32.5), "{b:?}");
    }

    #[test]
    fn negative_coordinates_past_the_origin_are_kept() {
        let mut app = App::headless();
        let id = rect_id(&mut app, Rect::new(1.0, 1.0, 5.0, 5.0));
        app.select(vec![id]);

        apply(&mut app, MoveDirection::Left, 4.0).expect("left");
        apply(&mut app, MoveDirection::Up, 2.5).expect("up");
        let b = bounds(&app, id);
        assert!(close(b.x0, -3.0) && close(b.x1, 1.0), "{b:?}");
        assert!(close(b.y0, -1.5) && close(b.y1, 2.5), "{b:?}");
    }

    #[test]
    fn a_negative_distance_reverses_the_move_on_the_canvas() {
        let mut app = App::headless();
        let id = rect_id(&mut app, Rect::new(10.0, 10.0, 40.0, 30.0));
        app.select(vec![id]);
        apply(&mut app, MoveDirection::Up, -3.0).expect("reversed up");
        let b = bounds(&app, id);
        assert!(close(b.y0, 13.0) && close(b.y1, 33.0), "{b:?}");
    }

    #[test]
    fn the_guard_blocks_moving_an_empty_locked_or_read_only_target() {
        let mut app = App::headless();
        let revision = app.engine.revision();
        assert!(apply(&mut app, MoveDirection::Up, 3.0).is_none());
        assert_eq!(app.engine.revision(), revision);

        let id = rect_id(&mut app, Rect::new(10.0, 10.0, 40.0, 30.0));
        app.select(vec![id]);
        app.run(tracedraw_core::Command::SetLocked {
            shapes: vec![id],
            locked: true,
        });
        let before = bounds(&app, id);
        assert!(apply(&mut app, MoveDirection::Up, 3.0).is_none());
        assert!(same_rect(bounds(&app, id), before));

        app.run(tracedraw_core::Command::SetLocked {
            shapes: vec![id],
            locked: false,
        });
        let path = std::env::temp_dir().join(format!("fc-move-ro-{}.tdraw", std::process::id()));
        std::fs::write(&path, b"x").expect("temp file");
        let mut perms = std::fs::metadata(&path).expect("meta").permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&path, perms).expect("readonly");
        app.file = Some(path.clone());
        let before = bounds(&app, id);
        assert!(apply(&mut app, MoveDirection::Up, 3.0).is_none());
        assert!(same_rect(bounds(&app, id), before));
        app.file = None;
        let mut perms = std::fs::metadata(&path).expect("meta").permissions();
        perms.set_readonly(false);
        std::fs::set_permissions(&path, perms).expect("writable");
        let _ = std::fs::remove_file(&path);
    }
}
