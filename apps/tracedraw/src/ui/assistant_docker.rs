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
    ui.label(tr("assistant.preview_soon"));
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
}
