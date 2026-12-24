//! The Fangcun Assistant panel: the native home of the assistant's
//! context, instruction box and preview. This first step (A04) gives the
//! panel its place in the docker system and a read-only context bar; the
//! instruction box, the preview and the apply step come with A05 to A10.
//!
//! The panel is switched off as a whole by Options > General >
//! "Fangcun Assistant panel": with the setting off the tab is not listed
//! in Window > Panels, cannot be opened, and the rest of the interface is
//! exactly as it was.

use crate::app::{App, DockerTab};
use crate::i18n::tr;
use crate::theme::Tokens;
use crate::ui::tips::RichTip;
use egui::Ui;

/// Whether the panel may be opened: the setting is on.
pub fn enabled(app: &App) -> bool {
    app.settings.assistant_panel
}

/// The panel's page.
pub fn assistant(app: &mut App, ui: &mut Ui) {
    // With the setting off nothing is drawn, even if a saved workspace
    // still lists the tab: the panel closes itself in that case.
    if !enabled(app) {
        close(app);
        return;
    }
    ui.add_space(4.0);
    ui.label(
        egui::RichText::new(tr("assistant.tagline"))
            .color(Tokens::text_dim())
            .size(11.0),
    );
    ui.add_space(6.0);
    context_bar(app, ui);
    crate::assistant::panel::show(app, ui);
    let locate_key = "assistant.locate_selection";
    if ui
        .add_enabled(
            !app.selection.is_empty(),
            crate::ui::btn_icons::Ib::with_text(locate_key, tr(locate_key)),
        )
        .clicked()
    {
        app.zoom_to_selection();
    }
    ui.add_space(8.0);
    ui.separator();
    ui.add_space(6.0);
    selection_list(app, ui);
    ui.add_space(8.0);
    guard_section(app, ui);
    ui.add_space(8.0);
    ui.separator();
    ui.add_space(6.0);
    move_form(app, ui);
    ui.add_space(8.0);
    ui.separator();
    ui.add_space(6.0);
    preview_section(app, ui);
    ui.add_space(8.0);
    ui.separator();
    ui.add_space(6.0);
    proof_section(app, ui);
    crate::ui::connections::section(app, ui);
}

/// The context bar: the drawing's name, the page, how many objects are
/// selected and how many of them are locked. Read-only in this step.
fn context_bar(app: &App, ui: &mut Ui) {
    let (title, page_no, selected, locked) = context(app);
    egui::Grid::new("assistant_context")
        .num_columns(2)
        .spacing([10.0, 4.0])
        .show(ui, |ui| {
            ui.label(tr("assistant.context_file"));
            ui.label(title);
            ui.end_row();
            ui.label(tr("assistant.context_page"));
            ui.label(page_no);
            ui.end_row();
            ui.label(tr("assistant.context_selected"));
            ui.label(selected);
            ui.end_row();
            ui.label(tr("assistant.context_locked"));
            ui.label(locked);
            ui.end_row();
        });
}

/// The list of the selected objects, each with its kind and its size,
/// read from a snapshot of the selection (A05).
fn selection_list(app: &App, ui: &mut Ui) {
    let snapshot = crate::assistant::snapshot::SelectionSnapshot::take(app);
    if snapshot.is_empty() {
        ui.label(egui::RichText::new(tr("assistant.nothing_selected")).color(Tokens::text_dim()));
        return;
    }
    ui.label(
        egui::RichText::new(tr("assistant.objects"))
            .color(Tokens::text_dim())
            .size(11.0),
    );
    egui::Grid::new("assistant_objects")
        .num_columns(3)
        .spacing([10.0, 3.0])
        .show(ui, |ui| {
            for object in &snapshot.objects {
                ui.label(egui::RichText::new(tr(object.kind.name())).size(12.0));
                ui.label(egui::RichText::new(format_size(object.bounds)).size(12.0));
                ui.label(
                    egui::RichText::new(if object.locked {
                        tr("assistant.locked").to_string()
                    } else {
                        String::new()
                    })
                    .size(12.0)
                    .color(Tokens::text_dim()),
                );
                ui.end_row();
            }
        });
}

/// The target guard (A06): why the selection cannot be edited yet, or
/// that every selected object can be edited. Never widens an empty
/// selection to the page and never hides blocked objects.
fn guard_section(app: &App, ui: &mut Ui) {
    use crate::assistant::guard::{check_app, GuardPolicy};

    let report = check_app(app, &GuardPolicy::default());
    ui.label(
        egui::RichText::new(tr("assistant.guard_section"))
            .color(Tokens::text_dim())
            .size(11.0),
    );
    let headline_color = if report.can_apply() {
        Tokens::ACCENT
    } else {
        Tokens::text()
    };
    ui.label(
        egui::RichText::new(report.headline())
            .color(headline_color)
            .size(12.0),
    );

    let with_issues: Vec<_> = report
        .objects
        .iter()
        .filter(|o| !o.issues.is_empty())
        .collect();
    for object in with_issues.iter().take(8) {
        let messages: Vec<String> = object.issues.iter().map(|i| i.message()).collect();
        ui.label(
            egui::RichText::new(format!("{}: {}", object.label(), messages.join("; ")))
                .size(12.0)
                .color(Tokens::text()),
        );
    }
    if with_issues.len() > 8 {
        let more = (with_issues.len() - 8).to_string();
        ui.label(
            egui::RichText::new(crate::i18n::trf("assistant.guard_more", &[("n", &more)]))
                .size(11.0)
                .color(Tokens::text_dim()),
        );
    }
}

/// The exact move form (A07): a local form that moves the selected
/// objects by a typed distance in mm in one of four directions, through
/// `App::nudge` and one undo step. Negative distances reverse the
/// direction; the target guard (A06) decides whether Move is enabled.
fn move_form(app: &mut App, ui: &mut Ui) {
    use crate::assistant::guard::{check_app, GuardPolicy};
    use crate::assistant::movement::{apply, displacement, parse_distance, MoveDirection};

    ui.label(
        egui::RichText::new(tr("assistant.move_section"))
            .color(Tokens::text_dim())
            .size(11.0),
    );
    let mut input_changed = false;
    ui.horizontal_wrapped(|ui| {
        for direction in MoveDirection::ALL {
            if ui
                .selectable_value(
                    &mut app.assistant_move.direction,
                    direction,
                    tr(direction.name_key()),
                )
                .clicked()
            {
                input_changed = true;
            }
        }
    });
    ui.horizontal(|ui| {
        ui.label(tr("assistant.move_distance"));
        if ui
            .add(
                egui::TextEdit::singleline(&mut app.assistant_move.distance_text)
                    .desired_width(72.0)
                    .hint_text("3.00"),
            )
            .changed()
        {
            input_changed = true;
        }
        ui.label("mm");
    });
    if input_changed {
        crate::assistant::preview::cancel(app);
    }

    let parsed = parse_distance(&app.assistant_move.distance_text);
    let report = check_app(app, &GuardPolicy::default());
    let direction = app.assistant_move.direction;
    match parsed {
        Ok(distance) => {
            let (dx, dy) = displacement(direction, distance);
            let dx_text = format!("{:+.2}", dx);
            let dy_text = format!("{:+.2}", dy);
            let offsets = crate::i18n::trf(
                "assistant.move_offsets",
                &[("dx", &dx_text), ("dy", &dy_text)],
            );
            ui.label(
                egui::RichText::new(offsets)
                    .color(Tokens::text_dim())
                    .size(11.0),
            );
        }
        Err(error) if !app.assistant_move.distance_text.trim().is_empty() => {
            ui.label(
                egui::RichText::new(tr(error.key()))
                    .color(Tokens::text())
                    .size(11.0),
            );
        }
        Err(_) => {
            ui.label(
                egui::RichText::new(tr("assistant.move_hint"))
                    .color(Tokens::text_dim())
                    .size(11.0),
            );
        }
    }

    let ready = parsed.is_ok() && report.can_apply();
    let apply_key = "assistant.move_apply";
    let preview_key = "assistant.preview_btn";
    let mut preview_clicked = false;
    ui.horizontal(|ui| {
        if ui
            .add_enabled(
                ready,
                crate::ui::btn_icons::Ib::with_text(apply_key, tr(apply_key)),
            )
            .clicked()
        {
            if let Ok(distance) = parsed {
                if let Some(moved) = apply(app, direction, distance) {
                    let dir = tr(direction.name_key());
                    let mm = format!("{:.2}", distance);
                    let n = moved.to_string();
                    app.status = crate::i18n::trf(
                        "assistant.move_done",
                        &[("dir", &dir), ("mm", &mm), ("n", &n)],
                    );
                    crate::assistant::preview::cancel(app);
                }
            }
        }
        if ui
            .add_enabled(
                ready,
                crate::ui::btn_icons::Ib::with_text(preview_key, tr(preview_key)),
            )
            .clicked()
        {
            preview_clicked = true;
        }
    });
    if preview_clicked {
        if let Ok(distance) = parsed {
            let built = crate::assistant::preview::build(app, direction, distance);
            app.assistant_preview = built.ok();
        }
    }
}

/// The isolated preview area (A08): shows the old and the previewed boxes
/// of the move on a copy of the drawing, lets the user switch between
/// them, and applies or cancels. Previewing changes nothing in the
/// original drawing, its history or its saved state.
fn preview_section(app: &mut App, ui: &mut Ui) {
    use crate::assistant::preview::{apply, cancel};

    let Some(preview) = app.assistant_preview.as_ref() else {
        ui.label(
            egui::RichText::new(tr("assistant.preview_hint"))
                .color(Tokens::text_dim())
                .size(11.0),
        );
        return;
    };
    ui.label(
        egui::RichText::new(tr("assistant.preview_section"))
            .color(Tokens::text_dim())
            .size(11.0),
    );
    let direction = preview.direction;
    let distance = preview.distance_mm;
    let count = preview.len();
    let n = count.to_string();
    let dir = tr(direction.name_key());
    let mm = format!("{:.2}", distance);
    ui.label(
        egui::RichText::new(crate::i18n::trf(
            "assistant.preview_summary",
            &[("dir", &dir), ("mm", &mm), ("n", &n)],
        ))
        .size(12.0),
    );
    ui.label(
        egui::RichText::new(tr("assistant.preview_isolated_note"))
            .color(Tokens::text_dim())
            .size(11.0),
    );

    let stale = preview.stale_reason(app);
    let mut set_before: Option<bool> = None;
    let mut do_apply = false;
    let mut do_cancel = false;
    let cancel_key = "assistant.preview_cancel";
    if let Some(reason) = stale {
        ui.label(
            egui::RichText::new(tr(reason))
                .color(Tokens::text())
                .size(12.0),
        );
        do_cancel = ui
            .add_enabled(
                true,
                crate::ui::btn_icons::Ib::with_text(cancel_key, tr(cancel_key)),
            )
            .clicked();
    } else {
        ui.horizontal(|ui| {
            if ui
                .selectable_label(preview.show_before, tr("assistant.preview_before"))
                .clicked()
            {
                set_before = Some(true);
            }
            if ui
                .selectable_label(!preview.show_before, tr("assistant.preview_after"))
                .clicked()
            {
                set_before = Some(false);
            }
        });
        let side_key = if preview.show_before {
            "assistant.preview_before"
        } else {
            "assistant.preview_after"
        };
        let side = tr(side_key);
        let bounds = preview.shown_bounds();
        let x = format!("{:.2}", bounds.x0);
        let y = format!("{:.2}", bounds.y0);
        let w = format!("{:.2}", bounds.x1 - bounds.x0);
        let h = format!("{:.2}", bounds.y1 - bounds.y0);
        ui.label(
            egui::RichText::new(crate::i18n::trf(
                "assistant.preview_box",
                &[("side", &side), ("x", &x), ("y", &y), ("w", &w), ("h", &h)],
            ))
            .size(12.0),
        );
        ui.horizontal(|ui| {
            let apply_key = "assistant.preview_apply";
            let apply_text = crate::i18n::trf(apply_key, &[("n", &n)]);
            if ui
                .add_enabled(
                    true,
                    crate::ui::btn_icons::Ib::with_text(apply_key, apply_text),
                )
                .clicked()
            {
                do_apply = true;
            }
            if ui
                .add_enabled(
                    true,
                    crate::ui::btn_icons::Ib::with_text(cancel_key, tr(cancel_key)),
                )
                .clicked()
            {
                do_cancel = true;
            }
        });
    }
    if let Some(flag) = set_before {
        if let Some(state) = app.assistant_preview.as_mut() {
            state.show_before = flag;
        }
    }
    if do_cancel {
        cancel(app);
        return;
    }
    if do_apply {
        if let Some(moved) = apply(app) {
            let applied = moved.to_string();
            app.status = crate::i18n::trf(
                "assistant.preview_applied",
                &[("dir", &dir), ("mm", &mm), ("n", &applied)],
            );
        }
    }
}

/// The proof copy section (B09): save the current page as a PDF at a new
/// path. The drawing's own file is never written to; its SHA-256 is
/// shown unchanged after the proof is saved.
fn proof_section(app: &mut App, ui: &mut Ui) {
    use crate::assistant::proof;

    ui.label(
        egui::RichText::new(tr("assistant.proof_section"))
            .color(Tokens::text_dim())
            .size(11.0),
    );
    ui.label(
        egui::RichText::new(tr("assistant.proof_hint"))
            .color(Tokens::text_dim())
            .size(11.0),
    );
    let ready = app.drawing_shown() && !app.doc().pages.is_empty();
    let button_key = "assistant.proof_button";
    if ui
        .add_enabled(
            ready,
            crate::ui::btn_icons::Ib::with_text(button_key, tr(button_key)),
        )
        .clicked()
    {
        let dir = app.settings.last_export_dir.clone().or_else(|| {
            app.file
                .as_deref()
                .and_then(|p| p.parent())
                .map(|p| p.to_path_buf())
        });
        let name = proof::suggested_name(app, dir.as_deref());
        let mut dialog = crate::files::Dialog::new()
            .set_title(tr("assistant.proof_dialog_title"))
            .add_filter("PDF", &["pdf"])
            .set_file_name(name);
        if let Some(dir) = dir {
            dialog = dialog.set_directory(dir);
        }
        dialog.save_file(app, move |app, path| {
            let outcome = match proof::save_proof(app, &path) {
                Ok(saved) => {
                    app.status = proof::saved_message(&saved);
                    proof::ProofOutcome::Saved(saved)
                }
                Err(error) => {
                    app.status = error.message();
                    proof::ProofOutcome::Failed(error)
                }
            };
            app.assistant_proof = Some(outcome);
        });
    }
    let Some(outcome) = app.assistant_proof.as_ref() else {
        return;
    };
    match outcome {
        proof::ProofOutcome::Saved(saved) => {
            ui.label(
                egui::RichText::new(proof::saved_message(saved))
                    .color(Tokens::ACCENT)
                    .size(12.0),
            );
            let note = match saved.before.as_deref() {
                Some(hash) => {
                    let short: String = hash.chars().take(12).collect();
                    crate::i18n::trf("assistant.proof_original_unchanged", &[("hash", &short)])
                }
                None => tr("assistant.proof_no_original"),
            };
            ui.label(
                egui::RichText::new(note)
                    .color(Tokens::text_dim())
                    .size(11.0),
            );
        }
        proof::ProofOutcome::Failed(error) => {
            ui.label(
                egui::RichText::new(error.message())
                    .color(Tokens::text())
                    .size(12.0),
            );
        }
    }
}

/// A box in mm, as the interface writes it: two decimals.
fn format_size(bounds: tracedraw_core::geometry::Rect) -> String {
    format!(
        "{:.2} × {:.2} mm",
        bounds.x1 - bounds.x0,
        bounds.y1 - bounds.y0
    )
}

/// What the context bar shows: the drawing's title, the page number as
/// text, the number of selected objects and the number of locked ones.
fn context(app: &App) -> (String, String, String, String) {
    let title = app.document_tab_title(app.active_doc);
    let page = (app.page_index() + 1).to_string();
    let mut count = 0usize;
    let mut locked = 0usize;
    for id in &app.selection {
        if let Ok((_, shape)) = app.doc().shape(*id) {
            count += 1;
            if shape.locked {
                locked += 1;
            }
        }
    }
    (title, page, count.to_string(), locked.to_string())
}

/// Take the panel out of every docker column and floating window.
pub fn close(app: &mut App) {
    app.close_docker(DockerTab::Assistant);
}

/// Window > Panels lists the tab only while the setting is on.
pub fn listed(app: &App) -> bool {
    enabled(app)
}

/// The Options > General checkbox. Turning the panel off takes it out of
/// the layout at once, so the rest of the interface is as it was.
pub fn option(app: &mut App, ui: &mut Ui) {
    let mut on = app.settings.assistant_panel;
    let changed = ui
        .checkbox(&mut on, tr("options.assistant_panel"))
        .rich_tip(crate::ui::tips::keyed("options.assistant_panel"))
        .changed();
    if changed {
        app.settings.assistant_panel = on;
        if !on {
            close(app);
        } else if app.docker_place(DockerTab::Assistant).is_none() {
            // Switched back on: the panel comes back into sight at once.
            app.open_docker(DockerTab::Assistant);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_panel_is_listed_only_while_the_setting_is_on() {
        let mut app = App::headless();
        app.settings.assistant_panel = true;
        assert!(listed(&app));
        app.settings.assistant_panel = false;
        assert!(!listed(&app));
        assert!(!enabled(&app));
    }
}

#[cfg(test)]
mod open_tests {
    use super::*;
    use crate::app::DockerTab;

    /// The panel opens and closes like any other, and turning the
    /// setting off takes it out of the layout (A04).
    #[test]
    fn the_panel_opens_and_closes_and_leaves_the_setting_off() {
        let mut app = App::headless();
        app.settings.assistant_panel = true;
        app.open_docker(DockerTab::Assistant);
        assert!(
            app.docker_open(DockerTab::Assistant),
            "the panel should open"
        );
        app.close_docker(DockerTab::Assistant);
        assert!(
            !app.docker_open(DockerTab::Assistant),
            "the panel should close"
        );
    }

    /// The setting off keeps the panel out of the layout, whatever a
    /// saved workspace says.
    #[test]
    fn the_setting_off_keeps_the_panel_out_of_a_saved_layout() {
        let mut app = App::headless();
        app.settings.assistant_panel = false;
        let setup = crate::settings::DockerSetup {
            open: vec!["docker.assistant".to_string()],
            front: "docker.assistant".to_string(),
            ..Default::default()
        };
        app.set_docker_setup(&setup);
        assert!(
            !app.docker_open(DockerTab::Assistant),
            "the panel must not open while its setting is off"
        );
    }
}

#[cfg(test)]
mod render_tests {
    use super::*;
    use crate::app::App;
    use tracedraw_core::geometry::Rect;
    use tracedraw_core::ShapeKind;

    /// Every text the panel draws, in a panel `width` wide.
    fn texts(app: &mut App, width: f32) -> Vec<String> {
        let ctx = crate::theme::ui_context();
        let mut found = Vec::new();
        for _ in 0..2 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 2000.0),
                )),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| assistant(app, ui));
            out.textures_delta.clear();
            found.clear();
            fn walk(s: &egui::Shape, texts: &mut Vec<String>) {
                match s {
                    egui::Shape::Text(t) => texts.push(t.galley.text().to_string()),
                    egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, texts)),
                    _ => {}
                }
            }
            out.shapes.iter().for_each(|c| walk(&c.shape, &mut found));
        }
        found
    }

    #[test]
    fn stop_is_visible_only_for_a_pending_request() {
        let mut app = App::headless();
        let stop = tr("docker.stop");
        assert!(!texts(&mut app, 320.0).contains(&stop));
        let ctx = crate::assistant::protocol::PlanContext::take(&app, "panel");
        let id = app.assistant_requests.begin(&ctx, app.engine.instance());
        assert!(texts(&mut app, 320.0).contains(&stop));
        assert!(app.assistant_requests.cancel(id));
        assert!(!texts(&mut app, 320.0).contains(&stop));
    }

    /// With nothing chosen the panel says so (A05).
    #[test]
    fn the_panel_says_when_nothing_is_selected() {
        let mut app = App::headless();
        let drawn = texts(&mut app, 320.0);
        assert!(
            drawn.iter().any(|t| *t == tr("assistant.nothing_selected")),
            "{drawn:?}"
        );
    }

    /// With a rectangle chosen the panel names it and gives its size.
    #[test]
    fn the_panel_lists_the_selected_objects() {
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 40.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("a shape");
        app.select(vec![id]);
        let drawn = texts(&mut app, 320.0);
        assert!(drawn.iter().any(|t| *t == tr("assistant.locate_selection")));
        assert!(
            drawn.iter().any(|t| *t == tr("assistant.kind_rectangle")),
            "{drawn:?}"
        );
        assert!(
            drawn
                .iter()
                .any(|t| t.contains("30.00") && t.contains("20.00")),
            "{drawn:?}"
        );
    }

    /// The guard section explains an empty selection without suggesting
    /// or applying to the whole page (A06).
    #[test]
    fn the_guard_section_explains_an_empty_selection() {
        let mut app = App::headless();
        let drawn = texts(&mut app, 320.0);
        assert!(
            drawn
                .iter()
                .any(|t| *t == tr("assistant.guard_empty_selection")),
            "{drawn:?}"
        );
    }

    /// A clean selection is confirmed ready by the guard section (A06).
    #[test]
    fn the_guard_section_confirms_a_clean_selection() {
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 40.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("a shape");
        app.select(vec![id]);
        let drawn = texts(&mut app, 320.0);
        let ready = crate::i18n::trf("assistant.guard_ready_count", &[("n", "1")]);
        assert!(drawn.iter().any(|t| *t == ready), "{drawn:?}");
    }

    /// An object locked after being selected is named with its specific
    /// lock reason rather than a generic permission error (A06).
    #[test]
    fn the_guard_section_gives_the_lock_reason_for_a_locked_object() {
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 40.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("a shape");
        app.select(vec![id]);
        app.run(tracedraw_core::Command::SetLocked {
            shapes: vec![id],
            locked: true,
        });
        let drawn = texts(&mut app, 320.0);
        let reason = tr("assistant.guard_object_locked");
        assert!(
            drawn.iter().any(|t| t.contains(&reason)),
            "missing {reason} in {drawn:?}"
        );
    }

    /// The exact move form draws its four directions, distance field and
    /// the computed offsets for the typed distance (A07).
    #[test]
    fn the_move_form_shows_four_directions_and_the_typed_offset() {
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 40.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("a shape");
        app.select(vec![id]);
        app.assistant_move.direction = crate::assistant::movement::MoveDirection::Up;
        app.assistant_move.distance_text = "3".to_string();
        let drawn = texts(&mut app, 320.0);
        assert!(
            drawn.iter().any(|t| *t == tr("assistant.move_section")),
            "{drawn:?}"
        );
        for direction in crate::assistant::movement::MoveDirection::ALL {
            assert!(
                drawn.iter().any(|t| *t == tr(direction.name_key())),
                "missing {direction:?} in {drawn:?}"
            );
        }
        assert!(drawn.iter().any(|t| t.contains("-3.00")), "{drawn:?}");
        assert!(
            drawn.iter().any(|t| *t == tr("assistant.move_apply")),
            "{drawn:?}"
        );
    }

    /// A bad distance is explained in the move form (A07).
    #[test]
    fn the_move_form_explains_an_invalid_distance() {
        let mut app = App::headless();
        app.assistant_move.distance_text = "abc".to_string();
        let drawn = texts(&mut app, 320.0);
        assert!(
            drawn.iter().any(|t| *t == tr("assistant.move_err_number")),
            "{drawn:?}"
        );
    }

    /// The preview area shows the old and the previewed box of an
    /// isolated move, and drawing it does not touch the drawing (A08).
    #[test]
    fn the_preview_section_shows_before_and_after_boxes_without_moving() {
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 40.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("a shape");
        app.select(vec![id]);
        let revision = app.engine.revision();
        let preview = crate::assistant::preview::build(
            &app,
            crate::assistant::movement::MoveDirection::Up,
            3.0,
        )
        .expect("preview");
        app.assistant_preview = Some(preview);

        let drawn = texts(&mut app, 320.0);
        assert!(
            drawn.iter().any(|t| *t == tr("assistant.preview_btn")),
            "{drawn:?}"
        );
        assert!(
            drawn.iter().any(|t| *t == tr("assistant.preview_section")),
            "{drawn:?}"
        );
        let apply_text = crate::i18n::trf("assistant.preview_apply", &[("n", "1")]);
        assert!(
            drawn.iter().any(|t| *t == apply_text),
            "missing {apply_text} in {drawn:?}"
        );
        // After view: the moved box (y 7.00, height 20.00) is named.
        assert!(
            drawn
                .iter()
                .any(|t| t.contains("7.00") && t.contains("20.00")),
            "{drawn:?}"
        );
        // Switching to the before view shows the original box (y 10.00).
        app.assistant_preview.as_mut().expect("preview").show_before = true;
        let drawn = texts(&mut app, 320.0);
        assert!(
            drawn
                .iter()
                .any(|t| t.contains("10.00") && t.contains("20.00")),
            "{drawn:?}"
        );
        assert_eq!(app.engine.revision(), revision);
        let b = app.doc().find_shape(id).expect("shape").bounds();
        assert!(
            (b.y0 - 10.0).abs() < 0.01 && (b.y1 - 30.0).abs() < 0.01,
            "{b:?}"
        );
    }

    /// The proof copy section offers saving the current page as a PDF
    /// (B09), and a saved proof reports the page and the unchanged
    /// original hash.
    #[test]
    fn the_proof_section_offers_a_copy_and_reports_the_unchanged_original() {
        use crate::assistant::proof::{ProofOutcome, SavedProof};
        use std::path::PathBuf;

        let mut app = App::headless();
        let drawn = texts(&mut app, 320.0);
        assert!(
            drawn.iter().any(|t| *t == tr("assistant.proof_section")),
            "{drawn:?}"
        );
        assert!(
            drawn.iter().any(|t| *t == tr("assistant.proof_button")),
            "{drawn:?}"
        );
        assert!(
            drawn.iter().any(|t| *t == tr("assistant.proof_hint")),
            "{drawn:?}"
        );

        let saved = SavedProof {
            path: PathBuf::from("C:/out/poster-proof.pdf"),
            page: 2,
            pages: 3,
            bytes: 1234,
            original: Some(PathBuf::from("C:/in/poster.tdraw")),
            before: Some("0123456789abcdef0123456789abcdef".to_string()),
            after: Some("0123456789abcdef0123456789abcdef".to_string()),
        };
        let message = crate::assistant::proof::saved_message(&saved);
        app.assistant_proof = Some(ProofOutcome::Saved(saved));
        let drawn = texts(&mut app, 320.0);
        assert!(drawn.iter().any(|t| *t == message), "{drawn:?}");
        let hash = crate::i18n::trf(
            "assistant.proof_original_unchanged",
            &[("hash", "0123456789ab")],
        );
        assert!(drawn.iter().any(|t| *t == hash), "{drawn:?}");
    }

    /// A refused proof copy is explained in the panel (B09).
    #[test]
    fn the_proof_section_explains_a_refused_copy() {
        use crate::assistant::proof::{ProofError, ProofOutcome};

        let mut app = App::headless();
        let error = ProofError::Exists(std::path::PathBuf::from("C:/out/taken.pdf"));
        let message = error.message();
        app.assistant_proof = Some(ProofOutcome::Failed(error));
        let drawn = texts(&mut app, 320.0);
        assert!(drawn.iter().any(|t| *t == message), "{drawn:?}");
    }
}
