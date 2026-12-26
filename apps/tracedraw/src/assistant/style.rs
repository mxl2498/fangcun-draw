//! Font size and fill (B02).
//!
//! Two deterministic local operations, each one undo step, over the
//! objects the target guard (A06) still lets be edited:
//! - [`scale_fonts`] multiplies the size of every selected text's
//!   spans by `factor` (24 pt with +20% is 28.8 pt) through the
//!   `Command::SetShapeKind` + `run_batch("Text Style", ...)` chain of
//!   `docs/fangcun/a03-command-map.md`;
//! - [`fill_solid`] puts a solid colour on the selected objects through
//!   `Command::SetFill`, which leaves the object's own transparency
//!   (the `opacity` field) alone, as the specification asks.

use crate::app::App;
use crate::assistant::guard::{check_app, GuardPolicy};
use crate::assistant::intent::MAX_FONT_PERCENT;
use tracedraw_core::document::ShapeKind;
use tracedraw_core::{Color, Command, Fill};

/// The factor range is the one the B01 parser admits: up to +1000% and
/// down to just above 0.
pub const MAX_FONT_FACTOR: f64 = 1.0 + MAX_FONT_PERCENT / 100.0;

/// Why a style operation was refused or failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StyleError {
    /// The selection was empty or the A06 guard blocks it.
    Blocked,
    /// The font-size factor is non-finite, zero, negative or too large.
    InvalidFactor,
    /// The host command did not apply.
    Failed,
}

/// Multiply the font size of every selected text object by `factor` and
/// return how many texts were changed.
///
/// `factor` follows the B01 intent scale (20% increase is 1.2). The
/// whole selection is written in one `run_batch("Text Style", ...)`, so
/// one Undo takes all the sizes back and one Redo puts them there
/// again. Only the `size_pt` of each span changes; the text, its font,
/// bold, italic and the rest of the drawing stay as they were.
pub fn scale_fonts(app: &mut App, factor: f64) -> Result<usize, StyleError> {
    super::history::track(app, "assistant.font_choice", |app| {
        scale_selected_fonts(app, factor)
    })
}

fn scale_selected_fonts(app: &mut App, factor: f64) -> Result<usize, StyleError> {
    if !factor.is_finite() || !(factor > 0.0) || factor > MAX_FONT_FACTOR {
        return Err(StyleError::InvalidFactor);
    }
    let report = check_app(app, &GuardPolicy::default());
    if !report.can_apply() {
        return Err(StyleError::Blocked);
    }
    let mut commands = Vec::new();
    for id in app.selection.iter().copied() {
        let Some(shape) = app.doc().find_shape(id) else {
            continue;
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
            continue;
        };
        let spans: Vec<tracedraw_core::TextSpan> = spans
            .iter()
            .map(|s| {
                let mut span = s.clone();
                span.size_pt = span.size_pt * factor;
                span
            })
            .collect();
        commands.push(Command::SetShapeKind {
            shape: id,
            kind: ShapeKind::Text {
                spans,
                origin,
                frame,
                align,
                para,
                on_path,
            },
        });
    }
    if commands.is_empty() {
        return Ok(0);
    }
    app.engine
        .run_batch("Text Style", &commands)
        .map_err(|_| StyleError::Failed)?;
    Ok(commands.len())
}

/// Put a solid colour on every selected object and return how many
/// objects were changed.
///
/// `Command::SetFill` writes the fill and nothing else: an object that
/// had `opacity < 1.0` keeps exactly the transparency it had before,
/// so a transparent red stays a transparent red (spec: 纯色填充保留透明度).
pub fn fill_solid(app: &mut App, color: Color) -> Result<usize, StyleError> {
    super::history::track(app, "assistant.history_fill", |app| fill_selection(app, color))
}

fn fill_selection(app: &mut App, color: Color) -> Result<usize, StyleError> {
    let report = check_app(app, &GuardPolicy::default());
    if !report.can_apply() {
        return Err(StyleError::Blocked);
    }
    let shapes = app.selection.clone();
    app.engine
        .run(&Command::SetFill {
            shapes,
            fill: Fill::Solid(color),
        })
        .map_err(|_| StyleError::Failed)?;
    Ok(app.selection.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::geometry::Rect;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    fn text_id(app: &mut App) -> tracedraw_core::ShapeId {
        app.new_shape(ShapeKind::Text {
            spans: vec![tracedraw_core::TextSpan::new("标题", "Arial", 24.0)],
            origin: tracedraw_core::Point::new(30.0, 40.0),
            frame: None,
            align: Default::default(),
            para: Default::default(),
            on_path: None,
        })
        .expect("a text")
    }

    fn text_size(app: &App, id: tracedraw_core::ShapeId) -> f64 {
        let shape = app.doc().find_shape(id).expect("text");
        let ShapeKind::Text { spans, .. } = &shape.kind else {
            panic!("text expected");
        };
        let size = spans.iter().map(|s| s.size_pt).fold(f64::MIN, f64::max);
        assert_ne!(size, f64::MIN);
        size
    }

    fn rect_id(app: &mut App) -> tracedraw_core::ShapeId {
        app.new_shape(ShapeKind::Rect {
            rect: Rect::new(10.0, 10.0, 40.0, 30.0),
            radius: 0.0,
            corners: None,
        })
        .expect("a shape")
    }

    /// 24 pt plus 20% is 28.8 pt, one Undo brings 24 back, one Redo puts
    /// 28.8 there again.
    #[test]
    fn scaling_a_text_by_20_percent_gives_28_8_pt_in_one_undo_step() {
        let mut app = App::headless();
        let id = text_id(&mut app);
        app.select(vec![id]);
        assert_eq!(scale_fonts(&mut app, 1.2), Ok(1));
        assert!(close(text_size(&app, id), 28.8), "{}", text_size(&app, id));
        app.undo();
        assert!(close(text_size(&app, id), 24.0), "{}", text_size(&app, id));
        app.redo();
        assert!(close(text_size(&app, id), 28.8), "{}", text_size(&app, id));
    }

    #[test]
    fn a_reduction_scales_down_and_keeps_everything_else_of_the_span() {
        let mut app = App::headless();
        let id = text_id(&mut app);
        app.select(vec![id]);
        assert_eq!(scale_fonts(&mut app, 0.75), Ok(1));
        assert!(close(text_size(&app, id), 18.0));
        let shape = app.doc().find_shape(id).expect("text");
        let ShapeKind::Text { spans, origin, .. } = &shape.kind else {
            panic!("text expected");
        };
        assert_eq!(spans[0].text, "标题");
        assert_eq!(spans[0].font_family, "Arial");
        assert!(close(origin.x, 30.0) && close(origin.y, 40.0));
    }

    #[test]
    fn a_solid_fill_keeps_the_object_transparency() {
        let mut app = App::headless();
        let id = rect_id(&mut app);
        app.select(vec![id]);
        app.run(Command::SetOpacity {
            shapes: vec![id],
            opacity: 0.5,
        });
        let before_opacity = app.doc().find_shape(id).expect("shape").opacity;
        assert_eq!(before_opacity, 0.5);

        let color = Color::rgb8(200, 30, 40);
        assert_eq!(fill_solid(&mut app, color), Ok(1));
        let shape = app.doc().find_shape(id).expect("shape");
        assert_eq!(shape.fill, Fill::Solid(color));
        assert_eq!(
            shape.opacity, 0.5,
            "the fill must not change the transparency"
        );

        app.undo();
        let shape = app.doc().find_shape(id).expect("shape");
        assert_eq!(shape.opacity, 0.5);
        assert!(shape.fill != Fill::Solid(color));
    }

    #[test]
    fn bad_factors_and_blocked_targets_are_refused() {
        let mut app = App::headless();
        assert_eq!(
            scale_fonts(&mut app, f64::NAN),
            Err(StyleError::InvalidFactor)
        );
        assert_eq!(scale_fonts(&mut app, 0.0), Err(StyleError::InvalidFactor));
        assert_eq!(scale_fonts(&mut app, -2.0), Err(StyleError::InvalidFactor));
        assert_eq!(
            scale_fonts(&mut app, MAX_FONT_FACTOR + 1.0),
            Err(StyleError::InvalidFactor)
        );
        let id = text_id(&mut app);
        app.select(vec![id]);
        assert_eq!(fill_solid(&mut app, Color::WHITE), Ok(1));
        app.run(Command::SetLocked {
            shapes: vec![id],
            locked: true,
        });
        assert_eq!(scale_fonts(&mut app, 1.2), Err(StyleError::Blocked));
        assert_eq!(fill_solid(&mut app, Color::WHITE), Err(StyleError::Blocked));
    }
}
