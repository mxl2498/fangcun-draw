//! The active drawing's recent assistant edits and a single guarded Undo.
use crate::app::App;
use crate::assistant::history;
use crate::i18n::{tr, trf};
use crate::theme::Tokens;
use crate::ui::btn_icons::Ib;
use crate::ui::tips::RichTip;
use egui::{RichText, Ui};

pub(super) fn show(app: &mut App, ui: &mut Ui) -> egui::Response {
    let target = history::target(app);
    let title = tr("assistant.history_section");
    let status_text = tr(history::status(app));
    super::card(ui, |ui| {
        super::section_header(ui, &title);
        // The full-width pill keeps its label on one line in narrow dockers.
        let undo = ui
            .push_id(("assistant_history", app.engine.instance(), target), |ui| {
                let width = ui.available_width();
                let response = ui.add_enabled(
                    target.is_some(),
                    Ib::new("assistant.history_undo").min_size(egui::vec2(width, 32.0)),
                );
                crate::ui::keyboard_actions::mark(ui, &response);
                response.rich_tip_always(tr("assistant.history_undo_desc"))
            })
            .inner;
        if let Some(step) = target.filter(|_| undo.clicked()) {
            history::undo(app, step);
        }
        if history::recent(app).next().is_none() {
            ui.add_space(6.0);
            super::note(
                ui,
                RichText::new(status_text)
                    .size(12.0)
                    .color(Tokens::text_dim()),
            );
            return undo;
        }
        ui.add_space(6.0);
        super::hint(ui, &status_text);
        ui.add_space(4.0);
        egui::ScrollArea::vertical()
            .id_salt(("assistant_entries", app.engine.instance()))
            .max_height(ui.text_style_height(&egui::TextStyle::Small) * 8.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for entry in history::recent(app) {
                    let summary = trf(
                        "assistant.history_row",
                        &[
                            ("time", &entry.time),
                            ("action", &tr(entry.name)),
                            ("n", &entry.count.to_string()),
                        ],
                    );
                    if app.engine.step_in_effect(entry.step) {
                        super::timeline_row(
                            ui,
                            Tokens::ACCENT,
                            RichText::new(summary).size(12.0).color(Tokens::text()),
                        );
                    } else {
                        let text = trf("assistant.history_inactive", &[("row", &summary)]);
                        super::timeline_row(
                            ui,
                            Tokens::text_dim(),
                            RichText::new(text).size(12.0).color(Tokens::text_dim()),
                        );
                    }
                    ui.add_space(4.0);
                }
            });
        undo
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::movement::{apply, MoveDirection};
    use egui::{Event, PointerButton, Pos2};
    use tracedraw_core::{Document, Rect, ShapeKind};

    fn frame(ctx: &egui::Context, app: &mut App, click: Option<(Pos2, bool)>) -> egui::Response {
        let mut input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                Pos2::ZERO,
                egui::vec2(220.0, 320.0),
            )),
            ..Default::default()
        };
        if let Some((pos, pressed)) = click {
            input.events.push(Event::PointerMoved(pos));
            input.events.push(Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            });
        }
        let mut button = None;
        let mut out = ctx.run_ui(input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| button = Some(show(app, ui)));
        });
        out.textures_delta.clear();
        button.unwrap()
    }

    fn edit(app: &mut App) {
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(4.0, 4.0, 14.0, 14.0),
                radius: 0.0,
                corners: None,
            })
            .unwrap();
        app.select(vec![id]);
        assert_eq!(apply(app, MoveDirection::Right, 2.0), Some(1));
    }

    #[test]
    fn history_button_only_undoes_the_step_pressed_in_the_same_drawing() {
        let mut app = App::headless();
        let ctx = crate::theme::ui_context();
        assert!(!frame(&ctx, &mut app, None).enabled());
        edit(&mut app);
        let button = frame(&ctx, &mut app, None);
        assert!(button.enabled());
        assert!(button.rect.height() < 40.0);
        let pos = button.rect.center();
        frame(&ctx, &mut app, Some((pos, true)));
        app.open_document(Document::default(), None);
        edit(&mut app);
        let depth = app.engine.undo_len();
        frame(&ctx, &mut app, Some((pos, false)));
        assert_eq!(app.engine.undo_len(), depth);
        let pos = frame(&ctx, &mut app, None).rect.center();
        frame(&ctx, &mut app, Some((pos, true)));
        frame(&ctx, &mut app, Some((pos, false)));
        assert_eq!(app.engine.undo_len(), depth - 1);
        assert_eq!(history::status(&app), "assistant.history_undone");
        assert!(!frame(&ctx, &mut app, None).enabled());
        app.redo();
        assert!(frame(&ctx, &mut app, None).enabled());
    }
}
