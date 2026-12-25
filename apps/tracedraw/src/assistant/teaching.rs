//! U07: teach the exact move without introducing a second execution path.
use crate::app::App;
use crate::assistant::movement::parse_distance;
use crate::assistant::preview::{self, PreviewState};
use crate::i18n::{tr, trf};
use crate::ui::btn_icons::Ib;

pub enum Lesson {
    Explain,
    Confirm,
    Demo(Box<PreviewState>),
}

pub fn exit(app: &mut App) {
    if matches!(app.move_lesson.take(), Some(Lesson::Confirm)) && app.assistant_preview.is_some() {
        crate::assistant::panel_input::cancel_pending(app);
    }
}

fn start(app: &mut App, demo: bool) {
    if app.assistant_preview.is_some() || app.assistant_sequence.is_some() {
        return;
    }
    let Ok(mm) = parse_distance(&app.assistant_move.distance_text) else {
        return;
    };
    let Ok(plan) = preview::build(app, app.assistant_move.direction, mm) else {
        app.status = tr("assistant.status_failed");
        return;
    };
    if demo {
        // Never put the demo in the slot consumed by preview::apply.
        app.move_lesson = Some(Lesson::Demo(Box::new(plan)));
    } else {
        app.move_lesson = Some(Lesson::Confirm);
        app.assistant_preview = Some(plan);
        crate::assistant::panel_input::remember_move_preview(app);
    }
}

fn box_label(ui: &mut egui::Ui, key: &str, b: tracedraw_core::geometry::Rect) {
    let side = tr(key);
    ui.label(trf(
        "assistant.preview_box",
        &[
            ("side", &side),
            ("x", &format!("{:.2}", b.x0)),
            ("y", &format!("{:.2}", b.y0)),
            ("w", &format!("{:.2}", b.width())),
            ("h", &format!("{:.2}", b.height())),
        ],
    ));
}

// Project both boxes at one scale. Only the diagram occupies UI space.
fn diagram(ui: &mut egui::Ui, plan: &PreviewState) {
    let bounds = plan.before.union(plan.after);
    let width = ui.available_width().min(320.);
    if width < 32. || !bounds.width().is_finite() || !bounds.height().is_finite() {
        return;
    }
    let (area, _) = ui.allocate_exact_size(egui::vec2(width, 62.), egui::Sense::hover());
    let scale = ((width - 12.) / bounds.width().max(0.01) as f32)
        .min(50. / bounds.height().max(0.01) as f32);
    let project = |b: tracedraw_core::geometry::Rect| {
        let offset = b.center() - bounds.center();
        egui::Rect::from_center_size(
            area.center() + egui::vec2(offset.x as f32, offset.y as f32) * scale,
            egui::vec2(
                (b.width() as f32 * scale).max(2.),
                (b.height() as f32 * scale).max(2.),
            ),
        )
    };
    let before = project(plan.before);
    let after = project(plan.after);
    let painter = ui.painter_at(area);
    let accent = ui.visuals().selection.stroke.color;
    painter.rect_filled(after, 1., ui.visuals().selection.bg_fill);
    painter.rect_stroke(
        before,
        1.,
        ui.visuals().widgets.inactive.fg_stroke,
        egui::StrokeKind::Inside,
    );
    let delta = after.center() - before.center();
    if delta.length() > 0.01 {
        painter.arrow(before.center(), delta, egui::Stroke::new(1.5, accent));
    }
}

// While a lesson is open, hide the ordinary one-click move control.
pub fn show(app: &mut App, ui: &mut egui::Ui, ready: bool) -> bool {
    if matches!(app.move_lesson, Some(Lesson::Confirm)) && app.assistant_preview.is_none() {
        app.move_lesson = None;
    }
    if let Some(lesson) = &app.move_lesson {
        match lesson {
            Lesson::Confirm => return true,
            Lesson::Explain => {
                ui.strong(tr("assistant.teach_explain"));
                ui.label(tr("assistant.teach_steps"));
                ui.label(tr("assistant.move_hint"));
            }
            Lesson::Demo(plan) => {
                ui.strong(tr("assistant.teach_demo"));
                if let Some(reason) = plan.stale_reason(app) {
                    ui.label(tr(reason));
                } else {
                    diagram(ui, plan);
                    box_label(ui, "assistant.preview_before", plan.before);
                    box_label(ui, "assistant.preview_after", plan.after);
                    ui.label(tr("assistant.preview_isolated_note"));
                }
            }
        }
        if ui
            .add(Ib::with_text(
                "assistant.preview_cancel",
                tr("dialog.close"),
            ))
            .clicked()
        {
            app.move_lesson = None;
        }
        return true;
    }
    // Do not discard or replace a pending confirmation to enter a lesson.
    let free = app.assistant_preview.is_none() && app.assistant_sequence.is_none();
    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(
                free,
                Ib::with_text("assistant.clarify_reopen", tr("assistant.teach_explain")),
            )
            .clicked()
        {
            app.move_lesson = Some(Lesson::Explain);
        }
        if ui
            .add_enabled(
                free && ready,
                Ib::with_text("assistant.input_submit", tr("assistant.teach_demo")),
            )
            .clicked()
        {
            start(app, true);
        }
        if ui
            .add_enabled(
                free && ready,
                Ib::with_text("assistant.preview_btn", tr("assistant.teach_prepare")),
            )
            .clicked()
        {
            start(app, false);
        }
    });
    app.move_lesson.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::movement::MoveDirection;
    use tracedraw_core::{geometry::Rect, ShapeKind};

    fn sample() -> App {
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(10., 10., 40., 30.),
                radius: 0.,
                corners: None,
            })
            .expect("sample rectangle");
        app.select(vec![id]);
        app.assistant_move.direction = MoveDirection::Right;
        app.assistant_move.distance_text = "3".into();
        app
    }

    #[test]
    fn demo_has_no_apply_target_and_exit_preserves_drawing_and_history() {
        let mut app = sample();
        let state = |a: &App| {
            (
                a.selection_bounds(),
                a.engine.revision(),
                a.engine.undo_len(),
                a.engine.is_dirty(),
                a.selection.clone(),
            )
        };
        let before = state(&app);
        start(&mut app, true);
        let Some(Lesson::Demo(plan)) = &app.move_lesson else {
            panic!("demo")
        };
        assert!((plan.after.x0 - plan.before.x0 - 3.).abs() < 0.01);
        assert_eq!(preview::apply(&mut app), None);
        app.move_lesson = None;
        assert_eq!(state(&app), before);
    }

    #[test]
    fn delegation_needs_confirmation_and_is_single_use() {
        let mut app = sample();
        let before = app.engine.revision();
        start(&mut app, false);
        assert_eq!(app.engine.revision(), before);
        assert_eq!(preview::apply(&mut app), Some(1));
        assert_eq!(preview::apply(&mut app), None);
        app.undo();
        assert!((app.selection_bounds().expect("selection").x0 - 10.).abs() < 0.01);
    }

    #[test]
    fn cancelling_or_changing_targets_cannot_move_the_original() {
        let mut app = sample();
        let before = app.engine.revision();
        start(&mut app, false);
        exit(&mut app);
        assert!(app.assistant_preview.is_none());
        assert!(app.assistant_panel.last_batch.is_none());
        start(&mut app, false);
        app.select(vec![]);
        assert_eq!(preview::apply(&mut app), None);
        assert_eq!(app.engine.revision(), before);
    }

    #[test]
    fn demo_does_not_follow_document_switches() {
        let mut app = sample();
        start(&mut app, true);
        assert!(app.move_lesson.is_some());
        app.new_document();
        assert!(app.move_lesson.is_none());
        assert!(app.assistant_preview.is_none());
    }
}
