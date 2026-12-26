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

mod history;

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
        crate::assistant::panel_input::restore_canvas_focus(
            ui.ctx(),
            egui::Id::new("assistant_instruction_box"),
        );
        return;
    }
    ui.add_space(4.0);
    hero_card(app, ui);
    ui.add_space(10.0);
    crate::assistant::reminder::show(app, ui);
    panel_card(app, ui);
    ui.add_space(10.0);
    instruction_section(app, ui);
    ui.add_space(10.0);
    card(ui, |ui| preset_section(app, ui));
    ui.add_space(10.0);
    selection_card(app, ui);
    ui.add_space(10.0);
    guard_section(app, ui);
    ui.add_space(10.0);
    move_form(app, ui);
    ui.add_space(10.0);
    sequence_section(app, ui);
    preview_section(app, ui);
    ui.add_space(10.0);
    history::show(app, ui);
    ui.add_space(10.0);
    proof_section(app, ui);
    ui.add_space(10.0);
    connections_card(app, ui);
}

// ---- Fangcun Assistant look: rounded cards, chips, badges and banners ----

/// A colour token at partial opacity, for tinted cards and banners that
/// stay readable in every light or dark theme.
fn with_alpha(color: egui::Color32, alpha: u8) -> egui::Color32 {
    egui::Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
}

/// One section of the panel in a rounded card: the panel colour, a 1 px
/// border and a 12 px inner margin.
fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .fill(Tokens::panel())
        .stroke(egui::Stroke::new(1.0, Tokens::border()))
        .corner_radius(10.0)
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// A section heading: a short accent bar and the title in bold.
fn section_header(ui: &mut Ui, title: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 7.0;
        let (bar, _) = ui.allocate_exact_size(egui::vec2(4.0, 15.0), egui::Sense::hover());
        ui.painter()
            .rect_filled(bar, egui::CornerRadius::same(2), Tokens::ACCENT);
        ui.label(
            egui::RichText::new(title)
                .font(crate::theme::bold(13.5))
                .color(Tokens::text()),
        );
    });
    ui.add_space(6.0);
}

/// A small coloured status dot inside a banner or chip.
fn dot(ui: &mut Ui, color: egui::Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(9.0, 9.0), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), 3.5, color);
}

/// A rounded, tinted notice bar with a coloured dot.
fn banner(ui: &mut Ui, tone: egui::Color32, text: impl Into<egui::WidgetText>) {
    egui::Frame::new()
        .fill(with_alpha(tone, 26))
        .stroke(egui::Stroke::new(1.0, with_alpha(tone, 96)))
        .corner_radius(8.0)
        .inner_margin(egui::Margin::symmetric(9, 7))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                dot(ui, tone);
                ui.add(egui::Label::new(text).wrap());
            });
        });
}

/// A rounded inset box for a value, a hint or an empty state.
fn note(ui: &mut Ui, text: impl Into<egui::WidgetText>) {
    egui::Frame::new()
        .fill(Tokens::control_fill())
        .stroke(egui::Stroke::new(1.0, Tokens::border()))
        .corner_radius(8.0)
        .inner_margin(egui::Margin::symmetric(9, 7))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(egui::Label::new(text).wrap());
        });
}

/// A timeline or step row: a rounded inset box with a coloured dot and
/// the entry's text.
fn timeline_row(ui: &mut Ui, marker: egui::Color32, text: impl Into<egui::WidgetText>) {
    egui::Frame::new()
        .fill(Tokens::control_fill())
        .corner_radius(8.0)
        .inner_margin(egui::Margin::symmetric(9, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                dot(ui, marker);
                ui.add(egui::Label::new(text).wrap());
            });
        });
}

/// Small dim helper text.
fn hint(ui: &mut Ui, text: &str) {
    ui.add(
        egui::Label::new(
            egui::RichText::new(text)
                .color(Tokens::text_dim())
                .size(11.5),
        )
        .wrap(),
    );
}

/// A full-width primary action: accent tint, accent outline and bold
/// accent text, with the button's usual picture when it has one.
fn primary_button(
    ui: &mut Ui,
    enabled: bool,
    key: &str,
    text: impl Into<String>,
    height: f32,
) -> egui::Response {
    let width = ui.available_width();
    let text = text.into();
    let response = if enabled {
        let label = egui::RichText::new(text)
            .color(crate::theme::link_color())
            .font(crate::theme::bold(13.5));
        let fill = with_alpha(Tokens::ACCENT, 34);
        let hover = with_alpha(Tokens::ACCENT, 68);
        let stroke = egui::Stroke::new(1.25, Tokens::ACCENT);
        ui.scope(|ui| {
            let widgets = &mut ui.visuals_mut().widgets;
            let hovered_fill = hover;
            widgets.inactive.weak_bg_fill = fill;
            widgets.inactive.bg_fill = fill;
            widgets.inactive.bg_stroke = stroke;
            widgets.inactive.corner_radius = egui::CornerRadius::same(10);
            widgets.hovered.weak_bg_fill = hovered_fill;
            widgets.hovered.bg_fill = hovered_fill;
            widgets.hovered.bg_stroke = stroke;
            widgets.hovered.corner_radius = egui::CornerRadius::same(10);
            widgets.active.weak_bg_fill = hovered_fill;
            widgets.active.bg_fill = hovered_fill;
            widgets.active.bg_stroke = stroke;
            widgets.active.corner_radius = egui::CornerRadius::same(10);
            ui.add(
                crate::ui::btn_icons::Ib::with_text(key, label)
                    .min_size(egui::vec2(width, height)),
            )
        })
        .inner
    } else {
        let label = egui::RichText::new(text)
            .color(Tokens::text_dim())
            .size(13.0);
        ui.add_enabled(
            false,
            crate::ui::btn_icons::Ib::with_text(key, label).min_size(egui::vec2(width, height)),
        )
    };
    super::keyboard_actions::mark(ui, &response);
    response
}

/// A full-width secondary action in the ordinary button look.
fn secondary_button(
    ui: &mut Ui,
    enabled: bool,
    key: &str,
    text: impl Into<egui::WidgetText>,
    height: f32,
) -> egui::Response {
    let width = ui.available_width();
    let response = ui.add_enabled(
        enabled,
        crate::ui::btn_icons::Ib::with_text(key, text).min_size(egui::vec2(width, height)),
    );
    super::keyboard_actions::mark(ui, &response);
    response
}

/// The hero header: the brand icon, the panel's name and tagline, the
/// drawing context as rounded chips, and the edit-readiness badge.
fn hero_card(app: &App, ui: &mut Ui) {
    use crate::assistant::guard::{check_app, GuardPolicy};

    let (title, page_no, selected, locked) = context(app);
    let report = check_app(app, &GuardPolicy::default());
    egui::Frame::new()
        .fill(Tokens::ACCENT)
        .stroke(egui::Stroke::new(
            1.0,
            with_alpha(egui::Color32::WHITE, 64),
        ))
        .corner_radius(12.0)
        .inner_margin(egui::Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 11.0;
                let (tile, _) =
                    ui.allocate_exact_size(egui::vec2(42.0, 42.0), egui::Sense::hover());
                ui.painter().rect(
                    tile,
                    egui::CornerRadius::same(10),
                    with_alpha(egui::Color32::WHITE, 34),
                    egui::Stroke::new(1.0, with_alpha(egui::Color32::WHITE, 88)),
                    egui::StrokeKind::Inside,
                );
                let icon = crate::ui::brand::icon(ui.ctx());
                crate::ui::brand::paint_icon(ui.painter(), icon.as_ref(), tile.shrink(5.0));
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(tr("docker.assistant"))
                                .color(egui::Color32::WHITE)
                                .font(crate::theme::bold(17.0)),
                        )
                        .truncate(),
                    );
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(tr("assistant.tagline"))
                                .color(crate::ui::brand::TAGLINE)
                                .size(11.0),
                        )
                        .wrap(),
                    );
                });
            });
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                hero_chip(ui, &tr("assistant.context_file"), &title);
                hero_chip(ui, &tr("assistant.context_page"), &page_no);
                hero_chip(ui, &tr("assistant.context_selected"), &selected);
                hero_chip(ui, &tr("assistant.context_locked"), &locked);
            });
            ui.add_space(9.0);
            let ready = report.can_apply();
            let badge = if ready || !app.selection.is_empty() {
                report.headline()
            } else {
                tr("assistant.status_waiting_selection")
            };
            hero_status(ui, ready, &badge);
        });
}

/// One rounded chip of the hero: a dim label and its bold value.
fn hero_chip(ui: &mut Ui, label: &str, value: &str) {
    egui::Frame::new()
        .fill(with_alpha(egui::Color32::WHITE, 30))
        .stroke(egui::Stroke::new(
            1.0,
            with_alpha(egui::Color32::WHITE, 68),
        ))
        .corner_radius(12.0)
        .inner_margin(egui::Margin::symmetric(9, 4))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            ui.horizontal(|ui| {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(label)
                            .color(crate::ui::brand::TAGLINE)
                            .size(10.5),
                    )
                    .truncate(),
                );
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(value)
                            .color(egui::Color32::WHITE)
                            .size(12.0)
                            .strong(),
                    )
                    .truncate(),
                );
            });
        });
}

/// The hero's edit-readiness badge: white pill, coloured dot and the
/// guard headline.
fn hero_status(ui: &mut Ui, ready: bool, text: &str) {
    let accent = Tokens::ACCENT;
    let warn = ui.visuals().warn_fg_color;
    let marker = if ready { accent } else { warn };
    egui::Frame::new()
        .fill(Tokens::PAGE)
        .stroke(egui::Stroke::new(1.0, with_alpha(marker, 140)))
        .corner_radius(9.0)
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                dot(ui, marker);
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(text)
                            .color(accent)
                            .font(crate::theme::bold(11.5)),
                    )
                    .wrap(),
                );
            });
        });
}

/// The offline instruction panel in a card.
fn panel_card(app: &mut App, ui: &mut Ui) {
    card(ui, |ui| crate::assistant::panel::show(app, ui));
}

/// The connections manager in a card.
fn connections_card(app: &mut App, ui: &mut Ui) {
    card(ui, |ui| crate::ui::connections::section(app, ui));
}

/// The instruction box (B08): Enter submits, Shift+Enter adds a line, an
/// input method's Enter only confirms its candidate, Esc closes an open
/// overlay first and only then cancels the pending request, and losing
/// the panel's focus gives the canvas its shortcuts back.
fn instruction_section(app: &mut App, ui: &mut Ui) {
    use crate::assistant::panel_input::{self, BoxAction, BoxContext, PanelStatus};

    let box_id = egui::Id::new("assistant_instruction_box");
    let has_focus_now = ui.memory(|memory| memory.has_focus(box_id));
    let composing = if has_focus_now {
        ui.input(|input| app.assistant_panel.ime.observe(&input.events))
    } else {
        app.assistant_panel.ime.reset();
        false
    };
    let overlay_open = app
        .assistant_panel
        .clarification
        .as_ref()
        .is_some_and(|clarification| clarification.overlay_open);
    // Bind both stop controls to the same id before handling this frame.
    let current_request = panel_input::current_request(app);
    let request_pending = current_request.is_some();
    let preview_open = app.assistant_sequence.is_some() || app.assistant_preview.is_some();
    let context = BoxContext {
        composing,
        overlay_open,
        request_pending,
        preview_open,
    };
    // Esc makes egui surrender the focus before the widgets run, so the
    // box remembers that it had the keyboard in the previous frame.
    let action = if has_focus_now || app.assistant_panel.was_focused {
        panel_input::take_box_action(ui, context, has_focus_now)
    } else {
        BoxAction::None
    };

    let title = tr("assistant.input_section");
    card(ui, |ui| {
        section_header(ui, &title);
        let edit_frame = egui::Frame::new()
            .fill(Tokens::field())
            .stroke(egui::Stroke::new(
                if has_focus_now { 1.5 } else { 1.0 },
                if has_focus_now {
                    Tokens::ACCENT
                } else {
                    Tokens::control_border()
                },
            ))
            .corner_radius(10.0)
            .inner_margin(egui::Margin::symmetric(9, 8));
        let edit = egui::TextEdit::multiline(&mut app.assistant_panel.input)
            .id(box_id)
            .desired_width(f32::INFINITY)
            .desired_rows(3)
            .font(egui::FontId::proportional(14.0))
            .frame(edit_frame)
            // Keep one overflow character so a clipped paste cannot become a
            // valid instruction after losing its final placeholder.
            .char_limit(crate::assistant::variables::MAX_TEMPLATE_LEN + 1)
            .hint_text(tr("assistant.input_hint"));
        let response = ui.add(edit);
        let has_focus = response.has_focus();
        if app.assistant_panel.was_focused && !has_focus {
            panel_input::restore_canvas_focus(ui.ctx(), box_id);
        }
        app.assistant_panel.was_focused = has_focus;
        let anchor = egui::pos2(response.rect.left(), response.rect.bottom() + 4.0);

        ui.add_space(6.0);
        let mut stop_clicked = false;
        let mut submit_clicked = false;
        let mut cancel_clicked = false;
        let valid_template = variable_preview(app, ui);
        let can_submit =
            valid_template && !composing && !app.assistant_panel.input.trim().is_empty();
        let submit_key = "assistant.input_submit";
        let cancel_key = "assistant.preview_cancel";
        ui.add_space(6.0);
        if primary_button(ui, can_submit, submit_key, tr(submit_key), 36.0).clicked() {
            submit_clicked = true;
        }
        if request_pending || preview_open || app.assistant_panel.clarification.is_some() {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if request_pending {
                    stop_clicked = ui
                        .add(
                            crate::ui::btn_icons::Ib::new("docker.stop")
                                .min_size(egui::vec2(0.0, 30.0)),
                        )
                        .clicked();
                }
                if preview_open || app.assistant_panel.clarification.is_some() {
                    if ui
                        .add(
                            crate::ui::btn_icons::Ib::with_text(cancel_key, tr(cancel_key))
                                .min_size(egui::vec2(0.0, 30.0)),
                        )
                        .clicked()
                    {
                        cancel_clicked = true;
                    }
                }
            });
        }

        let status = panel_input::status(app);
        // A previous "applied" notice should not read like a result of this draft.
        let idle = matches!(
            status,
            PanelStatus::Ready { .. } | PanelStatus::Applied { .. }
        );
        if !idle || !app.assistant_panel.input.contains(['{', '}']) {
            ui.add_space(6.0);
            let text = panel_input::status_text(app);
            let warn = ui.visuals().warn_fg_color;
            match status {
                PanelStatus::NeedsClarification
                | PanelStatus::PreviewStale
                | PanelStatus::Failed => {
                    banner(
                        ui,
                        warn,
                        egui::RichText::new(text).color(Tokens::text()).size(12.0),
                    );
                }
                PanelStatus::WaitingForApply { .. } | PanelStatus::Applied { .. } => {
                    banner(
                        ui,
                        Tokens::ACCENT,
                        egui::RichText::new(text)
                            .color(crate::theme::link_color())
                            .size(12.0),
                    );
                }
                _ => {
                    note(
                        ui,
                        egui::RichText::new(text)
                            .color(Tokens::text_dim())
                            .size(12.0),
                    );
                }
            }
        }
        if let Some(notice) = app.assistant_panel.notice {
            if let Some(text) = panel_input::notice_text(notice) {
                ui.add_space(6.0);
                note(
                    ui,
                    egui::RichText::new(text)
                        .color(Tokens::text_dim())
                        .size(11.5),
                );
            }
        }

        if stop_clicked || action == BoxAction::CancelRequest {
            if current_request.is_some_and(|id| app.assistant_requests.cancel(id)) {
                app.assistant_panel.notice = Some(panel_input::Notice::Cancelled);
                panel_input::restore_canvas_focus(ui.ctx(), box_id);
            }
            return;
        }
        match action {
            BoxAction::CloseOverlay => {
                if let Some(clarification) = app.assistant_panel.clarification.as_mut() {
                    clarification.overlay_open = false;
                }
                // egui surrendered the focus on Esc; keep typing in the box so
                // the next Esc can cancel the pending request.
                ui.memory_mut(|memory| memory.request_focus(box_id));
                app.assistant_panel.was_focused = true;
            }
            BoxAction::CancelPreview => {
                panel_input::cancel_pending(app);
                panel_input::restore_canvas_focus(ui.ctx(), box_id);
            }
            _ => {}
        }
        if cancel_clicked {
            app.assistant_panel.clarification = None;
            panel_input::cancel_pending(app);
        }
        if can_submit && (submit_clicked || action == BoxAction::Submit) {
            let _ = panel_input::submit(app);
        }

        clarification_ui(app, ui, anchor);
    });
}

/// Quick instruction presets (E11, #181): the built-in common
/// instructions, the user's saved presets filtered by category, saving
/// the instruction box as a preset, deleting, and JSON import and
/// export. Choosing a preset only fills the instruction box; submitting
/// it still goes through the preview confirmation.
fn preset_section(app: &mut App, ui: &mut Ui) {
    use crate::assistant::presets::{self, Builtin, Preset, PresetNotice, BUILTINS};
    use crate::ui::btn_icons::Ib;

    ui.label(
        egui::RichText::new(tr("preset.section"))
            .color(Tokens::text_dim())
            .size(11.0),
    );
    let box_id = egui::Id::new("assistant_instruction_box");

    // The name and optional category for saving what the instruction box
    // holds now.
    ui.horizontal_wrapped(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut app.assistant_panel.preset_name)
                .id(egui::Id::new("assistant_preset_name"))
                .desired_width(120.0)
                .char_limit(presets::MAX_NAME_CHARS + 1)
                .hint_text(tr("preset.name_hint")),
        );
        ui.add(
            egui::TextEdit::singleline(&mut app.assistant_panel.preset_category)
                .id(egui::Id::new("assistant_preset_category"))
                .desired_width(96.0)
                .char_limit(presets::MAX_CATEGORY_CHARS + 1)
                .hint_text(tr("preset.category_hint")),
        );
    });
    let save_key = "preset.save";
    let save_clicked = ui
        .add(Ib::with_text(save_key, tr(save_key)))
        .on_hover_text(tr("preset.save_hint"))
        .clicked();

    // The category chips: All, the built-in categories, then the saved
    // ones. A chosen category that no longer exists goes back to All.
    let categories = presets::categories(&app.settings.assistant_presets);
    if app
        .assistant_panel
        .preset_filter
        .as_deref()
        .is_some_and(|chosen| !categories.iter().any(|c| c.as_str() == chosen))
    {
        app.assistant_panel.preset_filter = None;
    }
    let filter = app.assistant_panel.preset_filter.clone();
    ui.horizontal_wrapped(|ui| {
        let all_key = "preset.category_all";
        if ui
            .add(Ib::selectable_text(filter.is_none(), all_key, tr(all_key)))
            .clicked()
        {
            app.assistant_panel.preset_filter = None;
        }
        for category in &categories {
            let on = filter.as_deref() == Some(category.as_str());
            if ui
                .add(Ib::selectable_text(on, "preset.category", category.clone()))
                .clicked()
            {
                app.assistant_panel.preset_filter = Some(category.clone());
            }
        }
    });

    // The presets themselves: the built-ins first, then the saved ones
    // whose fields are valid, each in its category filter.
    let mut pending_builtin: Option<Builtin> = None;
    let mut pending_custom: Option<Preset> = None;
    let mut pending_delete: Option<String> = None;
    let filter = app.assistant_panel.preset_filter.clone();
    for builtin in BUILTINS {
        if !presets::builtin_matches(&builtin, filter.as_deref()) {
            continue;
        }
        ui.horizontal_wrapped(|ui| {
            let name = tr(builtin.name_key);
            if ui
                .add(Ib::with_text(builtin.name_key, name))
                .on_hover_text(builtin.instruction)
                .clicked()
            {
                pending_builtin = Some(builtin);
            }
            ui.label(
                egui::RichText::new(builtin.instruction)
                    .color(Tokens::text_dim())
                    .size(11.0),
            );
        });
    }
    let saved: Vec<Preset> = app
        .settings
        .assistant_presets
        .iter()
        .filter(|preset| preset.validate().is_ok())
        .cloned()
        .collect();
    let shown: Vec<Preset> = saved
        .iter()
        .filter(|preset| presets::matches_filter(preset, filter.as_deref()))
        .cloned()
        .collect();
    if shown.is_empty() {
        ui.label(
            egui::RichText::new(tr("preset.empty"))
                .color(Tokens::text_dim())
                .size(11.0),
        );
    }
    for preset in &shown {
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(Ib::with_text("preset.item", preset.name.clone()))
                .on_hover_text(preset.instruction.clone())
                .clicked()
            {
                pending_custom = Some(preset.clone());
            }
            ui.label(
                egui::RichText::new(preset.instruction.clone())
                    .color(Tokens::text_dim())
                    .size(11.0),
            );
            let delete_key = "preset.delete";
            if ui
                .add(Ib::with_text(delete_key, tr(delete_key)).small())
                .clicked()
            {
                pending_delete = Some(preset.name.clone());
            }
        });
    }

    let import_key = "preset.import";
    let export_key = "preset.export";
    let mut import_clicked = false;
    let mut export_clicked = false;
    ui.horizontal_wrapped(|ui| {
        if ui
            .add(Ib::with_text(import_key, tr(import_key)))
            .on_hover_text(tr("preset.import_hint"))
            .clicked()
        {
            import_clicked = true;
        }
        if ui
            .add_enabled(!saved.is_empty(), Ib::with_text(export_key, tr(export_key)))
            .on_hover_text(tr("preset.export_hint"))
            .clicked()
        {
            export_clicked = true;
        }
    });

    if let Some(builtin) = pending_builtin {
        presets::use_builtin(&builtin, &mut app.assistant_panel);
        ui.memory_mut(|memory| memory.request_focus(box_id));
    }
    if let Some(preset) = pending_custom {
        presets::use_preset(&preset, &mut app.assistant_panel);
        ui.memory_mut(|memory| memory.request_focus(box_id));
    }
    if let Some(name) = pending_delete {
        if let Some(removed) = presets::remove_custom(&mut app.settings.assistant_presets, &name) {
            app.assistant_panel.preset_notice = Some(PresetNotice::Deleted { name: removed });
            app.save_settings();
        }
    }
    if save_clicked {
        let name = app.assistant_panel.preset_name.clone();
        let category = app.assistant_panel.preset_category.clone();
        let instruction = app.assistant_panel.input.clone();
        match presets::save_custom(
            &mut app.settings.assistant_presets,
            &name,
            &category,
            &instruction,
        ) {
            Ok(notice) => {
                app.assistant_panel.preset_notice = Some(notice);
                // The name and the category are of the preset just saved,
                // so the fields are empty for the next one and the saved
                // name does not stay on screen.
                app.assistant_panel.preset_name.clear();
                app.assistant_panel.preset_category.clear();
                app.save_settings();
            }
            Err(error) => app.assistant_panel.preset_notice = Some(PresetNotice::Error(error)),
        }
    }
    if import_clicked {
        let filter_name = format!(
            "{} (*.{})",
            tr("preset.json_filter"),
            presets::FILE_EXTENSION
        );
        crate::files::Dialog::new()
            .add_filter(filter_name, &[presets::FILE_EXTENSION])
            .pick_file(app, |app, path| {
                let incoming = match crate::files::read_to_string(&path) {
                    Ok(text) => match presets::parse_import(text.as_bytes()) {
                        Ok(incoming) => incoming,
                        Err(error) => {
                            app.assistant_panel.preset_notice =
                                Some(PresetNotice::Error(error));
                            return;
                        }
                    },
                    Err(_) => {
                        app.assistant_panel.preset_notice = Some(PresetNotice::ReadFailed);
                        return;
                    }
                };
                match presets::merge_import(&mut app.settings.assistant_presets, &incoming) {
                    Ok((added, replaced)) => {
                        app.assistant_panel.preset_notice =
                            Some(PresetNotice::Imported { added, replaced });
                        app.save_settings();
                    }
                    Err(error) => {
                        app.assistant_panel.preset_notice = Some(PresetNotice::Error(error));
                    }
                }
            });
    }
    if export_clicked {
        match presets::export_json(&saved) {
            Ok(text) => {
                let filter_name = format!(
                    "{} (*.{})",
                    tr("preset.json_filter"),
                    presets::FILE_EXTENSION
                );
                crate::files::Dialog::new()
                    .add_filter(filter_name, &[presets::FILE_EXTENSION])
                    .set_file_name(presets::DEFAULT_FILE_NAME)
                    .save_file(app, move |app, path| {
                        let notice = match crate::files::write(&path, text.as_bytes()) {
                            Ok(()) => PresetNotice::Exported,
                            Err(_) => PresetNotice::WriteFailed,
                        };
                        app.assistant_panel.preset_notice = Some(notice);
                    });
            }
            Err(error) => app.assistant_panel.preset_notice = Some(PresetNotice::Error(error)),
        }
    }
    if let Some(notice) = &app.assistant_panel.preset_notice {
        ui.label(
            egui::RichText::new(notice.text())
                .color(Tokens::text_dim())
                .size(11.0),
        );
    }
}

/// Render only local data. A literal or malformed template stays editable,
/// but neither Enter nor the submit button can build a command from it.
fn variable_preview(app: &mut App, ui: &mut Ui) -> bool {
    use crate::assistant::panel_input::{template_preview, TemplatePreview};
    use crate::assistant::variables::{VarError, DEFAULT_N};

    if app.assistant_panel.input.is_empty()
        && app.assistant_sequence.is_none()
        && app.assistant_preview.is_none()
    {
        hint(ui, &tr("assistant.variable_help"));
    }
    if app.assistant_panel.input.contains("{n}") {
        ui.horizontal_wrapped(|ui| {
            ui.label(tr("assistant.variable_count"));
            let mut count = app.assistant_panel.variable_count.unwrap_or(DEFAULT_N);
            let edit = egui::DragValue::new(&mut count).range(1..=usize::MAX);
            if ui
                .add_sized([76.0, 28.0], edit)
                .rich_tip(tr("assistant.variable_help"))
                .changed()
            {
                app.assistant_panel.variable_count = Some(count);
            }
        });
    }
    let (key, value, ready) = match template_preview(app) {
        TemplatePreview::Plain => return true,
        TemplatePreview::Resolved(text) => ("assistant.variable_result", Some(text), true),
        TemplatePreview::Literal(text) => ("assistant.variable_literal", Some(text), false),
        TemplatePreview::Invalid(error) => {
            let key = match error {
                VarError::UnknownVariable(_) => "assistant.variable_unknown",
                VarError::InvalidDistance => "assistant.variable_distance",
                VarError::TemplateTooLong | VarError::OutputTooLong => "assistant.variable_long",
                VarError::UnclosedBrace | VarError::UnexpectedClose | VarError::EmptyName => {
                    "assistant.variable_syntax"
                }
            };
            (key, None, false)
        }
    };
    if ready {
        note(
            ui,
            egui::RichText::new(tr(key))
                .color(Tokens::text_dim())
                .size(11.5),
        );
    } else {
        let warn = ui.visuals().warn_fg_color;
        banner(
            ui,
            warn,
            egui::RichText::new(tr(key)).color(Tokens::text()).size(12.0),
        );
    }
    if let Some(value) = value {
        ui.add_space(4.0);
        note(ui, egui::RichText::new(value).color(Tokens::text()).size(12.5));
    }
    ready
}

/// The clarification overlay (B08): "放大"/"缩小" asks whether the font
/// size or the object size is meant and keeps the original untouched
/// until a choice is made. Esc closes the overlay first; the question
/// stays with a button to reopen the options.
fn clarification_ui(app: &mut App, ui: &mut Ui, anchor: egui::Pos2) {
    use crate::assistant::panel_input::{self, ClarifyChoice};
    use crate::ui::btn_icons::Ib;

    let Some(clarification) = app.assistant_panel.clarification.clone() else {
        return;
    };
    let question = crate::i18n::trf(
        "assistant.clarify_scale_question",
        &[("text", &clarification.text)],
    );
    let box_id = egui::Id::new("assistant_instruction_box");
    let mut chosen: Option<ClarifyChoice> = None;
    let mut reopen = false;
    let mut cancel = false;
    if clarification.overlay_open {
        egui::Area::new(egui::Id::new("assistant_clarify_overlay"))
            .order(egui::Order::Foreground)
            .fixed_pos(anchor)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_max_width(300.0);
                    ui.label(egui::RichText::new(question.clone()).size(12.0));
                    ui.horizontal_wrapped(|ui| {
                        for choice in ClarifyChoice::ALL {
                            let key = match choice {
                                ClarifyChoice::FontSize => {
                                    clarification.direction.font_choice_key()
                                }
                                ClarifyChoice::ObjectSize => "assistant.clarify_object_size",
                            };
                            if ui.add(Ib::new(key)).clicked() {
                                chosen = Some(choice);
                            }
                        }
                        if ui.add(Ib::new("assistant.clarify_cancel")).clicked() {
                            cancel = true;
                        }
                    });
                });
            });
    } else {
        ui.add_space(6.0);
        banner(
            ui,
            Tokens::ACCENT,
            egui::RichText::new(question)
                .color(crate::theme::link_color())
                .size(11.5),
        );
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(
                    Ib::new("assistant.clarify_reopen").min_size(egui::vec2(0.0, 30.0)),
                )
                .clicked()
            {
                reopen = true;
            }
            if ui
                .add(
                    Ib::new("assistant.clarify_cancel").min_size(egui::vec2(0.0, 30.0)),
                )
                .clicked()
            {
                cancel = true;
            }
        });
    }
    if reopen {
        if let Some(clarification) = app.assistant_panel.clarification.as_mut() {
            clarification.overlay_open = true;
        }
    }
    if cancel {
        app.assistant_panel.clarification = None;
        app.assistant_panel.input.clear();
        panel_input::restore_canvas_focus(ui.ctx(), box_id);
    }
    if let Some(choice) = chosen {
        let _ = panel_input::choose(app, choice);
        panel_input::restore_canvas_focus(ui.ctx(), box_id);
    }
}

/// The instruction preview (B06/B08): each step's difference, the
/// before/after boxes and Apply / Cancel. The original stays untouched
/// until Apply; a stale preview disables Apply and keeps the input.
fn sequence_section(app: &mut App, ui: &mut Ui) {
    use crate::assistant::intent::Intent;
    use crate::assistant::panel_input::{self, ApplyOutcome};

    let Some(preview) = app.assistant_sequence.clone() else {
        return;
    };
    let title = tr("assistant.sequence_section");
    card(ui, |ui| {
        section_header(ui, &title);
        let steps = preview.len().to_string();
        let objects = preview.snapshot.len().to_string();
        note(
            ui,
            egui::RichText::new(crate::i18n::trf(
                "assistant.sequence_summary",
                &[("steps", &steps), ("n", &objects)],
            ))
            .color(Tokens::text())
            .size(12.0),
        );
        ui.add_space(6.0);
        for (index, step) in preview.steps.iter().enumerate() {
            let i = (index + 1).to_string();
            let n = step.ids.len().to_string();
            let text = match step.intent {
                Intent::Move {
                    direction,
                    distance_mm,
                } => {
                    let dir = tr(direction.name_key());
                    let mm = format!("{:.2}", distance_mm);
                    crate::i18n::trf(
                        "assistant.sequence_step_move",
                        &[("i", &i), ("dir", &dir), ("mm", &mm), ("n", &n)],
                    )
                }
                Intent::ScaleFont { factor } => {
                    let factor = format!("{:.2}", factor);
                    crate::i18n::trf(
                        "assistant.sequence_step_font",
                        &[("i", &i), ("factor", &factor), ("n", &n)],
                    )
                }
            };
            timeline_row(
                ui,
                Tokens::ACCENT,
                egui::RichText::new(text).color(Tokens::text()).size(12.0),
            );
            ui.add_space(4.0);
        }
        ui.add_space(2.0);
        if let Some(reason) = preview.stale_reason(app) {
            let warn = ui.visuals().warn_fg_color;
            banner(
                ui,
                warn,
                egui::RichText::new(tr(reason)).color(Tokens::text()).size(12.0),
            );
            ui.add_space(6.0);
            let cancel_key = "assistant.preview_cancel";
            if secondary_button(ui, true, cancel_key, tr(cancel_key), 32.0).clicked() {
                panel_input::cancel_pending(app);
            }
            return;
        }
        let mut set_before: Option<bool> = None;
        egui::Frame::new()
            .fill(Tokens::control_fill())
            .stroke(egui::Stroke::new(1.0, Tokens::border()))
            .corner_radius(10.0)
            .inner_margin(egui::Margin::same(4))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for (flag, key) in [
                        (true, "assistant.preview_before"),
                        (false, "assistant.preview_after"),
                    ] {
                        let selected = preview.show_before == flag;
                        if ui
                            .add(
                                egui::Button::selectable(
                                    selected,
                                    egui::RichText::new(tr(key)).size(12.0),
                                )
                                .min_size(egui::vec2(0.0, 26.0))
                                .corner_radius(8.0),
                            )
                            .clicked()
                        {
                            set_before = Some(flag);
                        }
                    }
                });
            });
        if let Some(flag) = set_before {
            if let Some(state) = app.assistant_sequence.as_mut() {
                state.show_before = flag;
            }
        }
        let show_before = app
            .assistant_sequence
            .as_ref()
            .map(|state| state.show_before)
            .unwrap_or(preview.show_before);
        let bounds = if show_before {
            preview.before
        } else {
            preview.after
        };
        let side = tr(if show_before {
            "assistant.preview_before"
        } else {
            "assistant.preview_after"
        });
        let x = format!("{:.2}", bounds.x0);
        let y = format!("{:.2}", bounds.y0);
        let w = format!("{:.2}", bounds.x1 - bounds.x0);
        let h = format!("{:.2}", bounds.y1 - bounds.y0);
        ui.add_space(6.0);
        note(
            ui,
            egui::RichText::new(crate::i18n::trf(
                "assistant.preview_box",
                &[("side", &side), ("x", &x), ("y", &y), ("w", &w), ("h", &h)],
            ))
            .color(Tokens::text())
            .size(12.0),
        );
        ui.add_space(8.0);
        let [do_apply, do_cancel] = preview_actions(ui, &objects);
        if do_cancel {
            panel_input::cancel_pending(app);
            return;
        }
        if do_apply {
            let box_id = egui::Id::new("assistant_instruction_box");
            if let ApplyOutcome::Applied { steps, count } = panel_input::apply_current(app) {
                let steps_text = steps.to_string();
                let count_text = count.to_string();
                app.status = crate::i18n::trf(
                    "assistant.sequence_applied",
                    &[("steps", &steps_text), ("n", &count_text)],
                );
                panel_input::restore_canvas_focus(ui.ctx(), box_id);
            }
        }
    });
    ui.add_space(10.0);
}

/// The list of the selected objects, each with its kind and its size,
/// read from a snapshot of the selection (A05), with the button that
/// brings the selection into view. An empty selection is an empty-state
/// card of its own.
fn selection_card(app: &mut App, ui: &mut Ui) {
    let snapshot = crate::assistant::snapshot::SelectionSnapshot::take(app);
    let title = tr("assistant.objects");
    let empty_text = tr("assistant.nothing_selected");
    let locate_key = "assistant.locate_selection";
    card(ui, |ui| {
        if snapshot.is_empty() {
            note(
                ui,
                egui::RichText::new(empty_text)
                    .color(Tokens::text_dim())
                    .size(12.0),
            );
        } else {
            section_header(ui, &title);
            egui::Frame::new()
                .fill(Tokens::control_fill())
                .stroke(egui::Stroke::new(1.0, Tokens::border()))
                .corner_radius(8.0)
                .inner_margin(egui::Margin::symmetric(9, 7))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    egui::Grid::new("assistant_objects")
                        .num_columns(3)
                        .spacing([10.0, 4.0])
                        .show(ui, |ui| {
                            for object in &snapshot.objects {
                                ui.label(egui::RichText::new(tr(object.kind.name())).size(12.0));
                                ui.label(
                                    egui::RichText::new(format_size(object.bounds)).size(12.0),
                                );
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
                });
        }
        ui.add_space(8.0);
        let width = ui.available_width();
        let enabled = !app.selection.is_empty();
        let locate = ui.add_enabled(
            enabled,
            crate::ui::btn_icons::Ib::with_text(locate_key, tr(locate_key))
                .min_size(egui::vec2(width, 32.0)),
        );
        super::keyboard_actions::mark(ui, &locate);
        if locate.clicked() {
            app.zoom_to_selection();
        }
    });
    ui.add_space(10.0);
}

/// The target guard (A06): why the selection cannot be edited yet, or
/// that every selected object can be edited. Never widens an empty
/// selection to the page and never hides blocked objects.
fn guard_section(app: &App, ui: &mut Ui) {
    use crate::assistant::guard::{check_app, GuardPolicy};

    let report = check_app(app, &GuardPolicy::default());
    let ready = report.can_apply();
    let title = tr("assistant.guard_section");
    card(ui, |ui| {
        section_header(ui, &title);
        let warn = ui.visuals().warn_fg_color;
        if ready {
            banner(
                ui,
                Tokens::ACCENT,
                egui::RichText::new(report.headline())
                    .color(crate::theme::link_color())
                    .size(12.0),
            );
        } else {
            banner(
                ui,
                warn,
                egui::RichText::new(report.headline())
                    .color(Tokens::text())
                    .size(12.0),
            );
        }
        let with_issues: Vec<_> = report
            .objects
            .iter()
            .filter(|o| !o.issues.is_empty())
            .collect();
        if !with_issues.is_empty() {
            ui.add_space(6.0);
        }
        for object in with_issues.iter().take(8) {
            let messages: Vec<String> = object.issues.iter().map(|i| i.message()).collect();
            let text = format!("{}: {}", object.label(), messages.join("; "));
            egui::Frame::new()
                .fill(with_alpha(warn, 22))
                .stroke(egui::Stroke::new(1.0, with_alpha(warn, 84)))
                .corner_radius(8.0)
                .inner_margin(egui::Margin::symmetric(9, 6))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 7.0;
                        dot(ui, warn);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(text.as_str())
                                    .size(12.0)
                                    .color(Tokens::text()),
                            )
                            .wrap(),
                        );
                    });
                });
            ui.add_space(4.0);
        }
        if with_issues.len() > 8 {
            let more = (with_issues.len() - 8).to_string();
            ui.add_space(2.0);
            hint(
                ui,
                &crate::i18n::trf("assistant.guard_more", &[("n", &more)]),
            );
        }
    });
    ui.add_space(10.0);
}

/// The exact move form (A07): a local form that moves the selected
/// objects by a typed distance in mm in one of four directions, through
/// `App::nudge` and one undo step. Negative distances reverse the
/// direction; the target guard (A06) decides whether Move is enabled.
fn move_form(app: &mut App, ui: &mut Ui) {
    use crate::assistant::guard::{check_app, GuardPolicy};
    use crate::assistant::movement::{apply, displacement, parse_distance, MoveDirection};

    let title = tr("assistant.move_section");
    card(ui, |ui| {
        section_header(ui, &title);
        let mut input_changed = false;
        egui::Frame::new()
            .fill(Tokens::control_fill())
            .stroke(egui::Stroke::new(1.0, Tokens::border()))
            .corner_radius(10.0)
            .inner_margin(egui::Margin::same(4))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                    for direction in MoveDirection::ALL {
                        let selected = app.assistant_move.direction == direction;
                        if ui
                            .add(
                                egui::Button::selectable(
                                    selected,
                                    egui::RichText::new(tr(direction.name_key())).size(12.5),
                                )
                                .min_size(egui::vec2(0.0, 28.0))
                                .corner_radius(8.0),
                            )
                            .clicked()
                        {
                            app.assistant_move.direction = direction;
                            input_changed = true;
                        }
                    }
                });
            });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(tr("assistant.move_distance"))
                    .color(Tokens::text_dim())
                    .size(12.0),
            );
            let field = egui::Frame::new()
                .fill(Tokens::field())
                .stroke(egui::Stroke::new(1.0, Tokens::control_border()))
                .corner_radius(8.0)
                .inner_margin(egui::Margin::symmetric(9, 6));
            if ui
                .add(
                    egui::TextEdit::singleline(&mut app.assistant_move.distance_text)
                        .desired_width(76.0)
                        .font(egui::FontId::proportional(14.0))
                        .frame(field)
                        .hint_text("3.00"),
                )
                .changed()
            {
                input_changed = true;
            }
            ui.label(
                egui::RichText::new("mm")
                    .color(Tokens::text_dim())
                    .size(12.0),
            );
        });
        if input_changed {
            crate::assistant::teaching::exit(app);
            crate::assistant::preview::cancel(app);
        }

        let parsed = parse_distance(&app.assistant_move.distance_text);
        let report = check_app(app, &GuardPolicy::default());
        let direction = app.assistant_move.direction;
        ui.add_space(6.0);
        match parsed {
            Ok(distance) => {
                let (dx, dy) = displacement(direction, distance);
                let dx_text = format!("{:+.2}", dx);
                let dy_text = format!("{:+.2}", dy);
                let offsets = crate::i18n::trf(
                    "assistant.move_offsets",
                    &[("dx", &dx_text), ("dy", &dy_text)],
                );
                note(
                    ui,
                    egui::RichText::new(offsets)
                        .color(Tokens::text())
                        .size(12.0),
                );
            }
            Err(error) if !app.assistant_move.distance_text.trim().is_empty() => {
                let warn = ui.visuals().warn_fg_color;
                banner(
                    ui,
                    warn,
                    egui::RichText::new(tr(error.key()))
                        .color(Tokens::text())
                        .size(12.0),
                );
            }
            Err(_) => {
                hint(ui, &tr("assistant.move_hint"));
            }
        }

        let ready = parsed.is_ok() && report.can_apply();
        if crate::assistant::teaching::show(app, ui, ready) {
            return;
        }
        ui.add_space(8.0);
        let apply_key = "assistant.move_apply";
        let preview_key = "assistant.preview_btn";
        if primary_button(ui, ready, apply_key, tr(apply_key), 36.0).clicked() {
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
                    crate::assistant::panel_input::remember_move_applied(
                        app, direction, distance, moved,
                    );
                }
            }
        }
        ui.add_space(6.0);
        if secondary_button(ui, ready, preview_key, tr(preview_key), 32.0).clicked() {
            if let Ok(distance) = parsed {
                let built = crate::assistant::preview::build(app, direction, distance);
                app.assistant_preview = built.ok();
                crate::assistant::panel_input::remember_move_preview(app);
            }
        }
    });
    ui.add_space(10.0);
}

fn preview_actions(ui: &mut Ui, count: &str) -> [bool; 2] {
    let apply = "assistant.preview_apply";
    let cancel = "assistant.preview_cancel";
    let do_apply =
        primary_button(ui, true, apply, crate::i18n::trf(apply, &[("n", count)]), 36.0).clicked();
    ui.add_space(6.0);
    let do_cancel = secondary_button(ui, true, cancel, tr(cancel), 32.0).clicked();
    [do_apply, do_cancel]
}

/// The isolated preview area (A08): shows the old and the previewed boxes
/// of the move on a copy of the drawing, lets the user switch between
/// them, and applies or cancels. Previewing changes nothing in the
/// original drawing, its history or its saved state.
fn preview_section(app: &mut App, ui: &mut Ui) {
    use crate::assistant::preview::{apply, cancel};

    let title = tr("assistant.preview_section");
    let empty_text = tr("assistant.preview_hint");
    card(ui, |ui| {
        let Some(preview) = app.assistant_preview.as_ref() else {
            note(
                ui,
                egui::RichText::new(empty_text)
                    .color(Tokens::text_dim())
                    .size(11.5),
            );
            return;
        };
        section_header(ui, &title);
        let direction = preview.direction;
        let distance = preview.distance_mm;
        let count = preview.len();
        let n = count.to_string();
        let dir = tr(direction.name_key());
        let mm = format!("{:.2}", distance);
        note(
            ui,
            egui::RichText::new(crate::i18n::trf(
                "assistant.preview_summary",
                &[("dir", &dir), ("mm", &mm), ("n", &n)],
            ))
            .color(Tokens::text())
            .size(12.0),
        );
        ui.add_space(4.0);
        hint(ui, &tr("assistant.preview_isolated_note"));

        let stale = preview.stale_reason(app);
        let mut set_before: Option<bool> = None;
        let mut do_apply = false;
        let do_cancel;
        let cancel_key = "assistant.preview_cancel";
        ui.add_space(8.0);
        if let Some(reason) = stale {
            let warn = ui.visuals().warn_fg_color;
            banner(
                ui,
                warn,
                egui::RichText::new(tr(reason)).color(Tokens::text()).size(12.0),
            );
            ui.add_space(6.0);
            do_cancel = secondary_button(ui, true, cancel_key, tr(cancel_key), 32.0).clicked();
        } else {
            egui::Frame::new()
                .fill(Tokens::control_fill())
                .stroke(egui::Stroke::new(1.0, Tokens::border()))
                .corner_radius(10.0)
                .inner_margin(egui::Margin::same(4))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        for (flag, key) in [
                            (true, "assistant.preview_before"),
                            (false, "assistant.preview_after"),
                        ] {
                            let selected = preview.show_before == flag;
                            if ui
                                .add(
                                    egui::Button::selectable(
                                        selected,
                                        egui::RichText::new(tr(key)).size(12.0),
                                    )
                                    .min_size(egui::vec2(0.0, 26.0))
                                    .corner_radius(8.0),
                                )
                                .clicked()
                            {
                                set_before = Some(flag);
                            }
                        }
                    });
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
            ui.add_space(6.0);
            note(
                ui,
                egui::RichText::new(crate::i18n::trf(
                    "assistant.preview_box",
                    &[("side", &side), ("x", &x), ("y", &y), ("w", &w), ("h", &h)],
                ))
                .color(Tokens::text())
                .size(12.0),
            );
            ui.add_space(8.0);
            [do_apply, do_cancel] = preview_actions(ui, &n);
        }
        if let Some(flag) = set_before {
            if let Some(state) = app.assistant_preview.as_mut() {
                state.show_before = flag;
            }
        }
        if do_cancel {
            crate::assistant::teaching::exit(app);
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
                crate::assistant::panel_input::remember_move_applied(
                    app, direction, distance, moved,
                );
            }
        }
    });
    ui.add_space(10.0);
}

/// The proof copy section (B09): save the current page as a PDF at a new
/// path. The drawing's own file is never written to; its SHA-256 is
/// shown unchanged after the proof is saved.
fn proof_section(app: &mut App, ui: &mut Ui) {
    use crate::assistant::proof;

    let title = tr("assistant.proof_section");
    let hint_text = tr("assistant.proof_hint");
    card(ui, |ui| {
        section_header(ui, &title);
        hint(ui, &hint_text);
        ui.add_space(8.0);
        let ready = app.drawing_shown() && !app.doc().pages.is_empty();
        let button_key = "assistant.proof_button";
        if primary_button(ui, ready, button_key, tr(button_key), 34.0).clicked() {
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
        ui.add_space(8.0);
        match outcome {
            proof::ProofOutcome::Saved(saved) => {
                banner(
                    ui,
                    Tokens::ACCENT,
                    egui::RichText::new(proof::saved_message(saved))
                        .color(crate::theme::link_color())
                        .size(12.0),
                );
                if let Some(note_text) = saved.original_note() {
                    ui.add_space(6.0);
                    if saved.original_unchanged() {
                        note(
                            ui,
                            egui::RichText::new(note_text)
                                .color(Tokens::text_dim())
                                .size(11.0),
                        );
                    } else {
                        let warn = ui.visuals().warn_fg_color;
                        banner(
                            ui,
                            warn,
                            egui::RichText::new(note_text)
                                .color(Tokens::text())
                                .size(11.5),
                        );
                    }
                }
            }
            proof::ProofOutcome::Failed(error) => {
                let warn = ui.visuals().warn_fg_color;
                banner(
                    ui,
                    warn,
                    egui::RichText::new(error.message())
                        .color(Tokens::text())
                        .size(12.0),
                );
            }
        }
    });
    ui.add_space(10.0);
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
    crate::assistant::teaching::exit(app);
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
        texts_in(app, width, &crate::theme::ui_context())
    }

    fn texts_in(app: &mut App, width: f32, ctx: &egui::Context) -> Vec<String> {
        section_texts(app, width, ctx, assistant)
    }

    fn section_texts(
        app: &mut App,
        width: f32,
        ctx: &egui::Context,
        draw: fn(&mut App, &mut Ui),
    ) -> Vec<String> {
        let mut found = Vec::new();
        for _ in 0..2 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 2000.0),
                )),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| draw(app, ui));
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

    #[test]
    fn u06_drag_warns_only_after_release_and_undo_clears_it() {
        use crate::app::Drag;
        use tracedraw_core::geometry::{Point, Vec2};
        let mut app = App::headless();
        app.settings.assistant_panel = true;
        let rect = Rect::new(10.0, 10.0, 40.0, 30.0);
        let id = app
            .new_shape(ShapeKind::Rect {
                rect,
                radius: 0.0,
                corners: None,
            })
            .expect("rectangle");
        app.select(vec![id]);
        let key = tr("preflight.check.off_page");
        for _ in 0..2 {
            app.drag = Drag::Move {
                start: Point::new(20.0, 20.0),
                last: Point::new(8.0, 20.0),
                total: Vec2::new(-12.0, 0.0),
                start_bounds: app.selection_bounds().expect("selected rectangle"),
                source: None,
                start_geometry: None,
            };
            assert!(!texts(&mut app, 360.0).contains(&key));
            app.end_drag();
            assert!(texts(&mut app, 360.0).contains(&key));
            app.undo();
            assert!(!texts(&mut app, 360.0).contains(&key));
        }
    }

    #[test]
    fn a05_cloud_switch_keeps_panel_context_and_selection_isolated() {
        let mut app = App::headless();
        let rectangle = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 40.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("document A rectangle");
        app.select(vec![rectangle]);
        let title_a = app.document_tab_title(app.active_doc);

        app.new_document();
        app.add_page();
        app.goto_page(1);
        let ellipse = app
            .new_shape(ShapeKind::Ellipse {
                rect: Rect::new(11.0, 12.0, 41.0, 22.0),
                arc: None,
            })
            .expect("document B ellipse");
        let second_rectangle = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(50.0, 60.0, 70.0, 100.0),
                radius: 0.0,
                corners: None,
            })
            .expect("document B rectangle");
        app.select(vec![ellipse, second_rectangle]);
        app.run(tracedraw_core::Command::SetLocked {
            shapes: vec![ellipse],
            locked: true,
        });
        let title_b = app.document_tab_title(app.active_doc);

        let assert_context = |drawn: &[String], key: &str, expected: &str| {
            let label = tr(key);
            let index = drawn
                .iter()
                .position(|text| text == &label)
                .unwrap_or_else(|| panic!("missing {label} in {drawn:?}"));
            assert_eq!(
                drawn.get(index + 1).map(String::as_str),
                Some(expected),
                "{drawn:?}"
            );
        };

        let ctx = crate::theme::ui_context();
        let b = crate::assistant::snapshot::SelectionSnapshot::take(&app);
        for _ in 0..3 {
            app.switch_document(0);
            assert_eq!(b.stale_reason(&app), "assistant.stale_other_drawing");
            let a = texts_in(&mut app, 320.0, &ctx);
            assert_context(&a, "assistant.context_selected", "1");
            assert!(a.iter().any(|text| text == "30.00 × 20.00 mm"));
            assert!(!a.iter().any(|text| text == &tr("assistant.locked")));
            app.select(Vec::new());
            let snapshot = crate::assistant::snapshot::SelectionSnapshot::take(&app);
            assert!(snapshot.is_empty(), "{snapshot:?}");
            let drawn = texts_in(&mut app, 320.0, &ctx);
            assert_context(&drawn, "assistant.context_file", &title_a);
            assert_context(&drawn, "assistant.context_page", "1");
            assert_context(&drawn, "assistant.context_selected", "0");
            assert_context(&drawn, "assistant.context_locked", "0");
            assert!(drawn
                .iter()
                .any(|text| text == &tr("assistant.nothing_selected")));
            assert!(
                !drawn.iter().any(|text| {
                    text == &tr("assistant.kind_rectangle")
                        || text == &tr("assistant.kind_ellipse")
                        || text.contains("30.00 × 20.00 mm")
                        || text.contains("30.00 × 10.00 mm")
                        || text.contains("20.00 × 40.00 mm")
                }),
                "{drawn:?}"
            );

            app.select(vec![rectangle]);
            app.switch_document(1);
            let snapshot = crate::assistant::snapshot::SelectionSnapshot::take(&app);
            assert_eq!(snapshot.objects.len(), 2, "{snapshot:?}");
            assert_eq!(snapshot.objects[0].id, ellipse);
            assert_eq!(
                snapshot.objects[0].kind,
                crate::assistant::snapshot::ObjectKind::Ellipse
            );
            assert_eq!(
                snapshot.objects[0].bounds,
                Rect::new(11.0, 12.0, 41.0, 22.0)
            );
            assert!(snapshot.objects[0].locked);
            assert_eq!(snapshot.objects[1].id, second_rectangle);
            assert_eq!(
                snapshot.objects[1].kind,
                crate::assistant::snapshot::ObjectKind::Rectangle
            );
            assert_eq!(
                snapshot.objects[1].bounds,
                Rect::new(50.0, 60.0, 70.0, 100.0)
            );
            assert!(!snapshot.objects[1].locked);
            let drawn = texts_in(&mut app, 320.0, &ctx);
            assert_context(&drawn, "assistant.context_file", &title_b);
            assert_context(&drawn, "assistant.context_page", "2");
            assert_context(&drawn, "assistant.context_selected", "2");
            assert_context(&drawn, "assistant.context_locked", "1");
            assert!(drawn
                .iter()
                .any(|text| text == &tr("assistant.kind_ellipse")));
            assert!(drawn
                .iter()
                .any(|text| text == &tr("assistant.kind_rectangle")));
            assert!(drawn.iter().any(|text| text == "30.00 × 10.00 mm"));
            assert!(drawn.iter().any(|text| text == "20.00 × 40.00 mm"));
            assert!(drawn.iter().any(|text| text == &tr("assistant.locked")));
        }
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

    #[test]
    fn u07_shows_three_routes_and_hides_direct_move_in_a_lesson() {
        let mut app = App::headless();
        app.settings.assistant_panel = true;
        let drawn = texts(&mut app, 320.0);
        for key in [
            "assistant.teach_explain",
            "assistant.teach_demo",
            "assistant.teach_prepare",
        ] {
            assert!(drawn.contains(&tr(key)), "{drawn:?}");
        }
        // The preset category can have the same label as the Move button.
        let ctx = crate::theme::ui_context();
        let controls = section_texts(&mut app, 320.0, &ctx, move_form);
        assert!(
            controls.contains(&tr("assistant.move_apply")),
            "{controls:?}"
        );
        app.move_lesson = Some(crate::assistant::teaching::Lesson::Explain);
        let explanation = texts(&mut app, 320.0);
        assert!(explanation.contains(&tr("assistant.teach_steps")));
        let controls = section_texts(&mut app, 320.0, &ctx, move_form);
        assert!(
            controls.contains(&tr("assistant.teach_steps")),
            "{controls:?}"
        );
        assert!(
            !controls.contains(&tr("assistant.move_apply")),
            "{controls:?}"
        );
        close(&mut app);
        assert!(app.move_lesson.is_none());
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

        // A stale or unreadable original must not get that same reassurance.
        for after in [Some("0123456789ab0000".to_string()), None] {
            let changed = after.is_some();
            if let Some(ProofOutcome::Saved(proof)) = &mut app.assistant_proof {
                proof.after = after;
            }
            let drawn = texts(&mut app, 320.0);
            assert!(!drawn.contains(&hash), "{drawn:?}");
            assert!(!drawn.contains(&tr("assistant.proof_no_original")));
            assert_eq!(drawn.contains(&tr("assistant.stale_changed")), changed);
        }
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

    fn key_event(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    /// Run the panel for three frames on one context (a warm-up frame, a
    /// frame that focuses the instruction box and one frame with `events`),
    /// returning the context so focus can be checked afterwards.
    fn panel_frame(app: &mut App, width: f32, events: Vec<egui::Event>) -> egui::Context {
        let ctx = crate::theme::ui_context();
        run_panel_frame(app, &ctx, width, Vec::new());
        ctx.memory_mut(|memory| {
            memory.request_focus(egui::Id::new("assistant_instruction_box"));
        });
        run_panel_frame(app, &ctx, width, Vec::new());
        run_panel_frame(app, &ctx, width, events);
        ctx
    }

    // Keep TextEdit's composition range and key state between IME frames.
    fn run_panel_frame(app: &mut App, ctx: &egui::Context, width: f32, events: Vec<egui::Event>) {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width, 2000.0),
            )),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| assistant(app, ui));
        out.textures_delta.clear();
    }

    /// The instruction box draws its section, submit button and the
    /// waiting-for-selection status when nothing is chosen (B08).
    #[test]
    fn the_instruction_box_shows_its_section_submit_and_status() {
        let mut app = App::headless();
        let drawn = texts(&mut app, 320.0);
        assert!(
            drawn.iter().any(|t| *t == tr("assistant.input_section")),
            "{drawn:?}"
        );
        assert!(
            drawn.iter().any(|t| *t == tr("assistant.input_submit")),
            "{drawn:?}"
        );
        assert!(
            drawn
                .iter()
                .any(|t| *t == tr("assistant.status_waiting_selection")),
            "{drawn:?}"
        );
    }

    #[test]
    fn variable_preview_tracks_selection_pages_and_document_switches() {
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 40.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rectangle");
        app.select(vec![id]);
        app.assistant_panel.input = "{selection} | {page}/{pages} | {mm} | {n}".into();
        app.assistant_panel.variable_count = Some(4);
        let ctx = crate::theme::ui_context();
        let rendered = |app: &mut App| texts_in(app, 260.0, &ctx);
        assert!(rendered(&mut app).contains(&"1 | 1/1 | 3 | 4".into()));
        app.select(Vec::new());
        assert!(rendered(&mut app).contains(&"0 | 1/1 | 3 | 4".into()));
        app.new_document();
        app.add_page();
        app.goto_page(1);
        assert!(rendered(&mut app).contains(&"0 | 2/2 | 3 | 4".into()));
        app.switch_document(0);
        assert!(rendered(&mut app).contains(&"0 | 1/1 | 3 | 4".into()));
        assert!(app.assistant_sequence.is_none());
    }

    #[test]
    fn invalid_or_literal_variables_show_the_reason_and_ignore_enter() {
        let mut app = App::headless();
        for (input, key) in [
            ("{oops} 上移 3 毫米", "assistant.variable_unknown"),
            ("{} 上移 3 毫米", "assistant.variable_syntax"),
            ("{{page}} 上移 3 毫米", "assistant.variable_literal"),
        ] {
            app.assistant_panel.input = input.into();
            assert!(texts(&mut app, 260.0).contains(&tr(key)));
            let enter = key_event(egui::Key::Enter, egui::Modifiers::NONE);
            panel_frame(&mut app, 260.0, vec![enter]);
            assert_eq!(app.assistant_panel.input, input);
            assert!(app.assistant_panel.notice.is_none());
            assert!(app.assistant_sequence.is_none());
        }
    }

    #[test]
    fn a_paste_never_submits_a_truncated_template_or_plain_command() {
        use crate::assistant::variables::MAX_TEMPLATE_LEN;
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 40.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("rectangle");
        app.select(vec![id]);
        let revision = app.engine.revision();
        let enter = || key_event(egui::Key::Enter, egui::Modifiers::NONE);
        let template = "上移 {mm} 毫米";
        let plain = "上移 3 毫米";
        let boundary = format!(
            "{template}{}",
            " ".repeat(MAX_TEMPLATE_LEN - template.len())
        );
        for input in [
            // The old input box discarded the final unknown placeholder.
            format!("{template:<2000}{{oops}}"),
            format!("{plain:<4096}{{oops}}"),
            format!("{plain:<4096}"),
            format!("{boundary} "),
        ] {
            app.assistant_panel.input.clear();
            let ctx = panel_frame(&mut app, 320.0, vec![egui::Event::Paste(input)]);
            run_panel_frame(&mut app, &ctx, 320.0, vec![enter()]);
            assert!(
                app.assistant_sequence.is_none(),
                "submitted a partial command"
            );
            assert!(!app.assistant_panel.input.is_empty());
            assert!(app.assistant_panel.notice.is_none());
            assert_eq!(app.engine.revision(), revision);
        }
        // A multibyte template at exactly the byte limit is still valid.
        app.assistant_panel.input.clear();
        let ctx = panel_frame(&mut app, 320.0, vec![egui::Event::Paste(boundary.clone())]);
        assert_eq!(app.assistant_panel.input, boundary);
        run_panel_frame(&mut app, &ctx, 320.0, vec![enter()]);
        assert!(app.assistant_sequence.is_some());
        assert_eq!(app.engine.revision(), revision);
    }

    /// A sequence preview lists each step with its difference and offers
    /// Apply and Cancel; the original stays untouched (B06/B08).
    #[test]
    fn the_sequence_preview_lists_steps_and_offers_apply_and_cancel() {
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 40.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("a shape");
        app.select(vec![id]);
        app.assistant_panel.input = "上移 3 毫米".to_string();
        assert!(matches!(
            crate::assistant::panel_input::submit(&mut app),
            crate::assistant::panel_input::SubmitOutcome::Previewed { .. }
        ));
        let revision = app.engine.revision();
        let drawn = texts(&mut app, 320.0);
        assert!(
            drawn.iter().any(|t| *t == tr("assistant.sequence_section")),
            "{drawn:?}"
        );
        let step = crate::i18n::trf(
            "assistant.sequence_step_move",
            &[
                ("i", "1"),
                ("dir", &tr("assistant.move_up")),
                ("mm", "3.00"),
                ("n", "1"),
            ],
        );
        assert!(
            drawn.iter().any(|t| *t == step),
            "missing {step} in {drawn:?}"
        );
        let apply_text = crate::i18n::trf("assistant.preview_apply", &[("n", "1")]);
        assert!(drawn.iter().any(|t| *t == apply_text), "{drawn:?}");
        assert!(
            drawn.iter().any(|t| *t == tr("assistant.preview_cancel")),
            "{drawn:?}"
        );
        assert_eq!(app.engine.revision(), revision);
    }

    /// "放大" asks whether the font size or the object size is meant and
    /// leaves the original alone (B08).
    #[test]
    fn the_clarification_overlay_asks_font_or_object_size() {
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
            .expect("text");
        app.select(vec![id]);
        let revision = app.engine.revision();
        app.assistant_panel.input = "放大".to_string();
        assert_eq!(
            crate::assistant::panel_input::submit(&mut app),
            crate::assistant::panel_input::SubmitOutcome::NeedsClarification
        );
        let drawn = texts(&mut app, 320.0);
        let question = crate::i18n::trf("assistant.clarify_scale_question", &[("text", "放大")]);
        assert!(
            drawn.iter().any(|t| *t == question),
            "missing {question} in {drawn:?}"
        );
        assert!(
            drawn
                .iter()
                .any(|t| *t == tr("assistant.clarify_font_grow")),
            "{drawn:?}"
        );
        assert!(
            drawn
                .iter()
                .any(|t| *t == tr("assistant.clarify_object_size")),
            "{drawn:?}"
        );
        assert!(
            drawn
                .iter()
                .any(|t| *t == tr("assistant.status_needs_clarification")),
            "{drawn:?}"
        );
        assert_eq!(app.engine.revision(), revision);
        assert!(app.assistant_sequence.is_none());
    }

    /// Enter submits, Shift+Enter only adds a line, and a composing input
    /// method's Enter neither submits nor adds a newline; committing the
    /// candidate and pressing Enter then submits (B08/T08).
    #[test]
    fn enter_submits_shift_enter_adds_a_line_and_ime_enter_does_not_submit() {
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 40.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("a shape");
        app.select(vec![id]);
        app.assistant_panel.input = "上移 3 毫米".to_string();
        let _ctx = panel_frame(
            &mut app,
            320.0,
            vec![key_event(egui::Key::Enter, egui::Modifiers::SHIFT)],
        );
        assert_eq!(app.assistant_panel.input, "上移 3 毫米\n");
        assert!(app.assistant_sequence.is_none());

        // A composing Enter: no submit and no newline.
        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 40.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("a shape");
        app.select(vec![id]);
        let ctx = panel_frame(
            &mut app,
            320.0,
            vec![
                egui::Event::Ime(egui::ImeEvent::Preedit {
                    text: "上移 3 毫米".into(),
                    active_range_chars: None,
                }),
                key_event(egui::Key::Enter, egui::Modifiers::NONE),
            ],
        );
        assert_eq!(app.assistant_panel.input, "上移 3 毫米");
        assert!(!app.assistant_panel.input.contains('\n'));
        assert!(app.assistant_sequence.is_none());
        assert!(app.assistant_panel.notice.is_none());

        // A new frame must keep the composition range from the first one.
        let mut release = key_event(egui::Key::Enter, egui::Modifiers::NONE);
        if let egui::Event::Key { pressed, .. } = &mut release {
            *pressed = false;
        }
        run_panel_frame(&mut app, &ctx, 320.0, vec![release.clone()]);
        let enter = || key_event(egui::Key::Enter, egui::Modifiers::NONE);
        let commit = egui::Event::Ime(egui::ImeEvent::Commit("上移 3 毫米".into()));
        run_panel_frame(&mut app, &ctx, 320.0, vec![commit, enter()]);
        assert!(app.assistant_sequence.is_none());
        assert!(!app.assistant_panel.ime.is_composing());
        assert_eq!(app.assistant_panel.input, "上移 3 毫米");
        run_panel_frame(&mut app, &ctx, 320.0, vec![release]);
        run_panel_frame(&mut app, &ctx, 320.0, vec![enter()]);
        assert!(app.assistant_sequence.is_some(), "Enter submitted");
        assert_eq!(app.assistant_panel.input, "");
    }

    #[test]
    fn cancelling_preedit_removes_only_the_candidate() {
        let mut app = App::headless();
        let preedit = |text: &str| {
            egui::Event::Ime(egui::ImeEvent::Preedit {
                text: text.into(),
                active_range_chars: None,
            })
        };
        let ctx = panel_frame(&mut app, 320.0, vec![preedit("shang")]);
        assert_eq!(app.assistant_panel.input, "shang");
        assert!(app.assistant_panel.ime.is_composing());
        run_panel_frame(&mut app, &ctx, 320.0, vec![preedit("")]);
        assert_eq!(app.assistant_panel.input, "");
        assert!(!app.assistant_panel.ime.is_composing());
        assert!(app.assistant_sequence.is_none());
        assert!(app.assistant_panel.notice.is_none());
    }

    /// Esc closes the clarification overlay first, then cancels the
    /// pending request, and gives the keyboard back to the canvas (B08/T08).
    #[test]
    fn escape_closes_the_overlay_then_cancels_the_request_and_restores_focus() {
        use crate::assistant::protocol::PlanContext;

        let mut app = App::headless();
        let id = app
            .new_shape(ShapeKind::Rect {
                rect: Rect::new(10.0, 10.0, 40.0, 30.0),
                radius: 0.0,
                corners: None,
            })
            .expect("a shape");
        app.select(vec![id]);
        app.assistant_panel.input = "放大".to_string();
        assert_eq!(
            crate::assistant::panel_input::submit(&mut app),
            crate::assistant::panel_input::SubmitOutcome::NeedsClarification
        );
        let plan = PlanContext::take(&app, "s8");
        let instance = app.engine.instance();
        let earlier = app.assistant_requests.begin(&plan, instance);
        let request = app.assistant_requests.begin(&plan, instance);
        assert!(texts(&mut app, 320.0).contains(&tr("docker.stop")));
        assert!(app.assistant_requests.is_pending(request));

        // First Esc: the overlay closes, the clarification and the
        // request stay, and the box keeps the keyboard.
        let _ctx = panel_frame(
            &mut app,
            320.0,
            vec![key_event(egui::Key::Escape, egui::Modifiers::NONE)],
        );
        let clarification = app
            .assistant_panel
            .clarification
            .as_ref()
            .expect("clarification stays");
        assert!(!clarification.overlay_open);
        assert!(app.assistant_requests.is_pending(request));

        // Second Esc: the pending request is cancelled and the canvas gets
        // its shortcuts back.
        let ctx = panel_frame(
            &mut app,
            320.0,
            vec![key_event(egui::Key::Escape, egui::Modifiers::NONE)],
        );
        assert!(!app.assistant_requests.is_pending(request));
        assert!(app.assistant_requests.is_pending(earlier));
        assert_eq!(
            app.assistant_requests.accept(request, &plan, instance),
            Err(crate::assistant::request::RejectReason::Cancelled)
        );
        assert!(!ctx.egui_wants_keyboard_input(), "back to the drawing");
    }

    /// E11: the preset section lists the built-in instructions, saves the
    /// instruction box under a name and category, filters by category and
    /// deletes a saved preset.
    #[test]
    fn the_preset_section_lists_saves_filters_and_deletes_presets() {
        use crate::assistant::presets::{self, BUILTINS};

        let mut app = App::headless();
        let drawn = texts(&mut app, 320.0);
        for key in [
            "preset.section",
            "preset.save",
            "preset.import",
            "preset.export",
            "preset.category_all",
            "preset.empty",
        ] {
            assert!(
                drawn.iter().any(|t| *t == tr(key)),
                "missing {key} in {drawn:?}"
            );
        }
        for builtin in BUILTINS {
            assert!(
                drawn.iter().any(|t| *t == tr(builtin.name_key)),
                "missing {} in {drawn:?}",
                builtin.name_key
            );
            assert!(
                drawn.iter().any(|t| *t == builtin.instruction),
                "missing {} in {drawn:?}",
                builtin.instruction
            );
        }

        // Saving the instruction box as a preset under a name and category.
        app.assistant_panel.input = "右移 5 毫米".into();
        app.assistant_panel.preset_name = "Shift".into();
        app.assistant_panel.preset_category = "Move".into();
        let name = app.assistant_panel.preset_name.clone();
        let category = app.assistant_panel.preset_category.clone();
        let instruction = app.assistant_panel.input.clone();
        let saved = presets::save_custom(
            &mut app.settings.assistant_presets,
            &name,
            &category,
            &instruction,
        );
        assert!(saved.is_ok(), "{saved:?}");
        if let Ok(notice) = saved {
            app.assistant_panel.preset_notice = Some(notice);
        }
        // Only the saved row should supply the name and instruction below.
        app.assistant_panel.preset_name.clear();
        app.assistant_panel.input.clear();
        let drawn = texts(&mut app, 320.0);
        assert!(drawn.iter().any(|t| *t == "Shift"), "{drawn:?}");
        assert!(drawn.iter().any(|t| *t == "右移 5 毫米"), "{drawn:?}");
        assert!(
            drawn.iter().any(|t| *t == tr("preset.notice_saved")),
            "{drawn:?}"
        );

        // Filtering by the Font size category hides the saved Move preset
        // and the Move built-ins, and keeps the font-size built-ins.
        app.assistant_panel.preset_filter = Some(tr("preset.category_text"));
        let drawn = texts(&mut app, 320.0);
        assert!(!drawn.iter().any(|t| *t == "Shift"), "{drawn:?}");
        assert!(!drawn.contains(&instruction), "{drawn:?}");
        assert!(
            !drawn
                .iter()
                .any(|t| *t == tr("preset.builtin_move_up_3_mm")),
            "{drawn:?}"
        );
        assert!(
            drawn
                .iter()
                .any(|t| *t == tr("preset.builtin_font_up_20")),
            "{drawn:?}"
        );

        // Back to All: the saved preset is listed again; deleting removes it.
        app.assistant_panel.preset_filter = None;
        assert!(texts(&mut app, 320.0).iter().any(|t| *t == "Shift"));
        let removed = presets::remove_custom(&mut app.settings.assistant_presets, "Shift");
        assert_eq!(removed.as_deref(), Some("Shift"));
        if let Some(name) = removed {
            app.assistant_panel.preset_notice = Some(presets::PresetNotice::Deleted { name });
        }
        let drawn = texts(&mut app, 320.0);
        assert!(!drawn.iter().any(|t| *t == "Shift"), "{drawn:?}");
        assert!(!drawn.contains(&instruction), "{drawn:?}");
        assert!(
            drawn
                .iter()
                .any(|t| *t == crate::i18n::trf("preset.notice_deleted", &[("name", "Shift")])),
            "{drawn:?}"
        );
        assert!(
            drawn.iter().any(|t| *t == tr("preset.empty")),
            "{drawn:?}"
        );
    }

    /// E11: choosing a preset only fills the instruction box; submitting
    /// it still builds a preview and the drawing waits for the user.
    #[test]
    fn choosing_a_preset_fills_the_box_and_keeps_the_preview_confirmation() {
        use crate::assistant::presets::{self, Preset, BUILTINS};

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
        let saved = Preset {
            name: "Shift".into(),
            category: "Move".into(),
            instruction: "右移 5 毫米".into(),
        };
        presets::use_preset(&saved, &mut app.assistant_panel);
        assert_eq!(app.assistant_panel.input, "右移 5 毫米");
        assert!(app.assistant_sequence.is_none());
        assert!(app.assistant_preview.is_none());
        assert_eq!(app.engine.revision(), revision, "nothing is applied yet");

        presets::use_builtin(&BUILTINS[0], &mut app.assistant_panel);
        assert_eq!(app.assistant_panel.input, "上移 3 毫米");
        assert!(app.assistant_sequence.is_none());
        assert_eq!(app.engine.revision(), revision, "nothing is applied yet");

        // Submitting the filled instruction builds a preview only; the
        // original stays as it was until Apply is confirmed.
        let enter = key_event(egui::Key::Enter, egui::Modifiers::NONE);
        let _ctx = panel_frame(&mut app, 320.0, vec![enter]);
        assert!(app.assistant_sequence.is_some());
        assert_eq!(
            app.engine.revision(),
            revision,
            "the preview leaves the drawing untouched"
        );
        let b = app.doc().find_shape(id).expect("shape").bounds();
        assert!(
            (b.y0 - 10.0).abs() < 0.01 && (b.y1 - 30.0).abs() < 0.01,
            "{b:?}"
        );
    }

    /// The buttons of the panel with their text and their rectangle.
    fn buttons(
        ctx: &egui::Context,
        app: &mut App,
        width: f32,
        events: Vec<egui::Event>,
    ) -> Vec<(String, egui::Rect)> {
        ctx.enable_accesskit();
        // One settling frame, so the accessibility tree has every node
        // placed before the frame with the events.
        let settle = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width, 2000.0),
            )),
            ..Default::default()
        };
        let mut settle_out = ctx.run_ui(settle, |ui| assistant(app, ui));
        settle_out.textures_delta.clear();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width, 2000.0),
            )),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| assistant(app, ui));
        out.textures_delta.clear();
        out.platform_output
            .accesskit_update
            .map(|update| {
                update
                    .nodes
                    .iter()
                    .filter_map(|(_, node)| {
                        if node.role() != egui::accesskit::Role::Button {
                            return None;
                        }
                        let bounds = node.bounds()?;
                        Some((
                            node.label().unwrap_or_default().to_string(),
                            egui::Rect::from_min_max(
                                egui::Pos2::new(bounds.x0 as f32, bounds.y0 as f32),
                                egui::Pos2::new(bounds.x1 as f32, bounds.y1 as f32),
                            ),
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Press the button with the given text in the panel, and report
    /// whether there was one.
    fn press_button(app: &mut App, width: f32, label: &str) -> bool {
        let ctx = crate::theme::ui_context();
        let found = buttons(&ctx, app, width, Vec::new())
            .into_iter()
            .find(|(text, _)| text == label);
        let Some((_, rect)) = found else {
            return false;
        };
        let at = rect.center();
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        buttons(&ctx, app, width, vec![egui::Event::PointerMoved(at)]);
        buttons(&ctx, app, width, vec![press(true)]);
        buttons(&ctx, app, width, vec![press(false)]);
        true
    }

    /// E11: the fields of the name and the category are of the preset
    /// just saved, so they are empty for the next one.
    ///
    /// The save button of the panel is pressed, so the panel's own way
    /// of saving is the one under test.
    #[test]
    fn saving_a_preset_empties_the_name_and_the_category() {
        use crate::assistant::presets;

        let mut app = App::headless();
        app.assistant_panel.input = "右移 5 毫米".into();
        app.assistant_panel.preset_name = "Shift".into();
        app.assistant_panel.preset_category = "Move".into();
        assert!(
            press_button(&mut app, 320.0, &tr("preset.save")),
            "the save button is in the panel"
        );
        assert!(
            app.settings.assistant_presets.iter().any(|p| p.name == "Shift"),
            "the preset is saved"
        );
        assert!(
            app.assistant_panel.preset_name.is_empty(),
            "the name field is empty: {:?}",
            app.assistant_panel.preset_name
        );
        assert!(
            app.assistant_panel.preset_category.is_empty(),
            "the category field is empty: {:?}",
            app.assistant_panel.preset_category
        );

        // A preset that cannot be saved leaves the fields as they were.
        let mut app = App::headless();
        app.assistant_panel.input = "右移 5 毫米".into();
        app.assistant_panel.preset_name = "Shift".into();
        app.assistant_panel.preset_category = "Move".into();
        app.settings
            .assistant_presets
            .push(presets::Preset {
                name: "Shift".into(),
                category: "Move".into(),
                instruction: "上移 3 毫米".into(),
            });
        assert!(
            press_button(&mut app, 320.0, &tr("preset.save")),
            "the save button is in the panel"
        );
        assert_eq!(app.assistant_panel.preset_name, "Shift", "the name is kept");
        assert_eq!(
            app.assistant_panel.preset_category, "Move",
            "the category is kept"
        );
    }
}
