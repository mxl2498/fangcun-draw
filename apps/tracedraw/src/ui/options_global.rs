//! Options > Global: Printing, File Formats, Bitmap Tracing and Warnings
//! (see `prefs.rs` for what each choice does and docs/behavior/options.md).

use crate::app::App;
use crate::i18n::tr;
use crate::prefs::ImportPlace;
use crate::theme::Tokens;
use crate::ui::chrome;
use crate::ui::dialogs::{sheet_name, EXPORT_FORMATS, PDF_STANDARDS, SHEETS};
use crate::ui::options::{advanced, combo, grid, row_label};
use crate::ui::tips::RichTip;
use egui::Ui;

fn hint(ui: &mut Ui, key: &str) {
    ui.label(egui::RichText::new(tr(key)).color(Tokens::text_dim()));
}

/// Options > Global > Printing: what the Print dialog starts with, whether
/// printing keeps its choices, and the preflight summary.
pub fn printing_page(app: &mut App, ui: &mut Ui) {
    let adv = advanced(app);
    let p = &mut app.settings.printing;
    chrome::section(ui, &tr("options.print_starts_with"));
    ui.checkbox(&mut p.fit_to_page, tr("dialog.fit_to_page"))
        .rich_tip(crate::ui::tips::pair(
            "dialog.fit_to_page",
            "dialog.fit_to_page_tip",
        ));
    ui.checkbox(&mut p.separations, tr("dialog.separations"))
        .rich_tip(crate::ui::tips::pair(
            "dialog.separations",
            "dialog.separations_tip",
        ));
    ui.checkbox(&mut p.bleed, tr("dialog.print_bleed"))
        .rich_tip(crate::ui::tips::pair(
            "dialog.print_bleed",
            "dialog.print_bleed_tip",
        ));
    ui.checkbox(&mut p.crop_marks, tr("dialog.crop_marks"))
        .rich_tip(crate::ui::tips::pair(
            "dialog.crop_marks",
            "dialog.crop_marks_tip",
        ));
    ui.checkbox(&mut p.registration_marks, tr("dialog.registration_marks"))
        .rich_tip(crate::ui::tips::pair(
            "dialog.registration_marks",
            "dialog.registration_marks_tip",
        ));
    ui.checkbox(&mut p.color_bars, tr("print.color_bars"))
        .rich_tip(crate::ui::tips::pair(
            "print.color_bars",
            "print.color_bars_tip",
        ));
    ui.checkbox(&mut p.densitometer, tr("print.densitometer"))
        .rich_tip(crate::ui::tips::pair(
            "print.densitometer",
            "print.densitometer_tip",
        ));
    ui.checkbox(&mut p.page_info, tr("print.page_info_mark"))
        .rich_tip(crate::ui::tips::pair(
            "print.page_info_mark",
            "print.page_info_mark_tip",
        ));
    // Only the page being worked on, unless another range is picked (#4957).
    ui.checkbox(&mut p.current_page, tr("options.print_current_page"))
        .rich_tip(crate::ui::tips::pair(
            "options.print_current_page",
            "options.print_current_page_tip",
        ));
    grid("printing_layout").show(ui, |ui| {
        row_label(ui, &tr("print.sheet"));
        crate::ui::tips::tip_over(
            ui,
            crate::ui::tips::pair("print.sheet", "print.sheet_tip"),
            |ui| {
                ui.horizontal(|ui| {
                    // The named sheets and Custom (its size is the one last used).
                    let sheets: Vec<usize> = (0..=SHEETS.len()).collect();
                    if p.sheet > SHEETS.len() {
                        p.sheet = 0;
                    }
                    combo(
                        ui,
                        "opt_print_sheet",
                        &mut p.sheet,
                        &sheets,
                        sheet_name,
                        130.0,
                    );
                    ui.add_enabled(
                        p.sheet > 0,
                        egui::Checkbox::new(&mut p.landscape, tr("print.landscape")),
                    )
                    .rich_tip_always(crate::ui::tips::pair(
                        "print.landscape",
                        "print.landscape_tip",
                    ));
                });
            },
        );

        ui.end_row();
        row_label(ui, &tr("print.gutter"));
        crate::ui::tips::tip_over(
            ui,
            crate::ui::tips::pair("print.gutter", "print.gutter_tip"),
            |ui| {
                ui.horizontal(|ui| {
                    ui.add(
                        crate::ui::field::NumField::new(&mut p.gutter)
                            .range(0.0..=50.0)
                            .speed(0.5)
                            .suffix(" mm"),
                    );
                    ui.label(tr("print.gap_across"));
                });
            },
        );

        ui.end_row();
        // The gap between the rows, set apart (#1795).
        ui.label("");
        let mut gy = p.gutter_y.unwrap_or(p.gutter);
        crate::ui::tips::tip_over(
            ui,
            crate::ui::tips::pair("print.gap_down", "print.gap_down_tip"),
            |ui| {
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            crate::ui::field::NumField::new(&mut gy)
                                .range(0.0..=50.0)
                                .speed(0.5)
                                .suffix(" mm"),
                        )
                        .changed()
                    {
                        p.gutter_y = Some(gy);
                    }
                    ui.label(tr("print.gap_down"));
                });
            },
        );
        ui.end_row();
    });
    ui.add_space(6.0);
    ui.checkbox(&mut p.remember_last, tr("options.print_remember"))
        .rich_tip(crate::ui::tips::pair(
            "options.print_remember",
            "options.print_remember_tip",
        ));
    if adv {
        chrome::section(ui, &tr("options.print_checks"));
        ui.checkbox(&mut p.preflight, tr("options.print_preflight"))
            .rich_tip(crate::ui::tips::pair(
                "options.print_preflight",
                "options.print_preflight_tip",
            ));
    }
}

/// Options > Global > File Formats: what File > Export starts with,
/// where imported objects go and the `.cdr` version new drawings are
/// saved in.
pub fn file_formats_page(app: &mut App, ui: &mut Ui) {
    let adv = advanced(app);
    let f = &mut app.settings.formats;
    chrome::section(ui, &tr("options.export_starts_with"));
    if f.export_format >= EXPORT_FORMATS.len() {
        f.export_format = 0;
    }
    if f.pdf_standard >= PDF_STANDARDS.len() {
        f.pdf_standard = 0;
    }
    grid("formats_export").show(ui, |ui| {
        row_label(ui, &tr("dialog.format"));
        let formats: Vec<usize> = (0..EXPORT_FORMATS.len()).collect();
        crate::ui::tips::tip_over(
            ui,
            crate::ui::tips::pair("dialog.format", "options.export_format_tip"),
            |ui| {
                combo(
                    ui,
                    "opt_export_format",
                    &mut f.export_format,
                    &formats,
                    |i| EXPORT_FORMATS[i].0.to_string(),
                    130.0,
                )
            },
        );
        ui.end_row();
        row_label(ui, &tr("dialog.resolution"));
        crate::ui::tips::tip_over(
            ui,
            crate::ui::tips::pair("dialog.resolution", "dialog.resolution_tip"),
            |ui| {
                ui.add(
                    crate::ui::field::NumField::new(&mut f.export_dpi)
                        .range(crate::ui::dialogs::MIN_EXPORT_DPI..=2400.0)
                        .suffix(" dpi"),
                );
            },
        );

        ui.end_row();
        row_label(ui, &tr("dialog.quality"));
        crate::ui::tips::tip_over(ui, crate::ui::tips::keyed("dialog.quality"), |ui| {
            ui.add(crate::ui::field::NumField::new(&mut f.export_quality).range(1..=100));
        });

        ui.end_row();
        row_label(ui, &tr("dialog.pdf_standard"));
        let standards: Vec<usize> = (0..PDF_STANDARDS.len()).collect();
        crate::ui::tips::tip_over(ui, crate::ui::tips::keyed("dialog.pdf_standard"), |ui| {
            combo(
                ui,
                "opt_pdf_standard",
                &mut f.pdf_standard,
                &standards,
                |i| PDF_STANDARDS[i].to_string(),
                130.0,
            )
        });
        ui.end_row();
        row_label(ui, &tr("dialog.output_condition"));
        crate::ui::tips::tip_over(
            ui,
            crate::ui::tips::keyed("dialog.output_condition"),
            |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut f.output_condition)
                        .hint_text(tr("dialog.output_condition_drawing"))
                        .desired_width(130.0),
                );
            },
        );

        ui.end_row();
        row_label(ui, &tr("dialog.bleed"));
        crate::ui::tips::tip_over(ui, crate::ui::tips::keyed("dialog.bleed"), |ui| {
            ui.add(
                crate::ui::field::NumField::new(&mut f.pdf_bleed_mm)
                    .range(0.0..=50.0)
                    .speed(0.5)
                    .suffix(" mm"),
            );
        });

        ui.end_row();
    });
    ui.checkbox(
        &mut f.export_transparent,
        tr("dialog.transparent_background"),
    )
    .rich_tip(crate::ui::tips::pair(
        "dialog.transparent_background",
        "dialog.transparent_background_tip",
    ));
    ui.checkbox(&mut f.remember_last, tr("options.export_remember"))
        .rich_tip(crate::ui::tips::pair(
            "options.export_remember",
            "options.export_remember_tip",
        ));
    // The Export dialog's "Do not show this dialog again", where it can
    // be found again once the dialog no longer shows.
    if adv {
        ui.checkbox(&mut f.skip_export_dialog, tr("options.skip_export_dialog"))
            .rich_tip(crate::ui::tips::pair(
                "options.skip_export_dialog",
                "options.skip_export_dialog_tip",
            ));
    }
    hint(ui, "options.export_presets_hint");
    chrome::section(ui, &tr("options.import_section"));
    // Both on one row, so the page keeps its height.
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut f.import_with_cursor, tr("options.import_with_cursor"))
            .rich_tip(crate::ui::tips::pair(
                "options.import_with_cursor",
                "options.import_with_cursor_tip",
            ));
        if adv {
            ui.checkbox(
                &mut f.import_link_pictures,
                tr("options.import_link_pictures"),
            )
            .rich_tip(crate::ui::tips::pair(
                "options.import_link_pictures",
                "options.import_link_pictures_tip",
            ));
        }
    });
    // On one row, so the section keeps its height with the check box
    // above it.
    ui.horizontal_wrapped(|ui| {
        ui.label(tr("options.import_place"));
        ui.radio_value(
            &mut f.import_place,
            ImportPlace::AsInFile,
            tr("options.import_as_in_file"),
        )
        .rich_tip(crate::ui::tips::pair(
            "options.import_as_in_file",
            "options.import_as_in_file_tip",
        ));
        ui.radio_value(
            &mut f.import_place,
            ImportPlace::ViewCenter,
            tr("options.import_view_center"),
        )
        .rich_tip(crate::ui::tips::pair(
            "options.import_view_center",
            "options.import_view_center_tip",
        ));
    });
    ui.horizontal_wrapped(|ui| {
        ui.label(tr("pdf_import.text_as"));
        crate::ui::pdf_import_dialog::read_as_choices(
            ui,
            &mut f.pdf_text_as_curves,
            Some((&mut f.pdf_as_picture, &mut f.pdf_picture_dpi)),
        );
    });
    ui.horizontal_wrapped(|ui| {
        if adv {
            ui.checkbox(&mut f.pdf_ask_text, tr("pdf_import.ask"))
                .rich_tip(crate::ui::tips::pair(
                    "pdf_import.ask",
                    "pdf_import.ask_tip",
                ));
        }
        let text = !f.pdf_text_as_curves && !f.pdf_as_picture;
        crate::ui::pdf_import_dialog::paragraphs_checkbox(ui, &mut f.pdf_text_paragraphs, text);
    });
    crate::ui::pdf_import_dialog::reduce_pictures_checkbox(ui, &mut f.pdf_reduce_pictures);
    chrome::section(ui, &tr("options.cdr_save_section"));
    f.cdr_version = f.cdr_version.clamp(
        tracedraw_cdr::write::CHECKED_SINCE,
        tracedraw_cdr::write::NEWEST_VERSION,
    );
    grid("formats_cdr").show(ui, |ui| {
        row_label(ui, &tr("dialog.cdr_version"));
        crate::ui::tips::tip_over(
            ui,
            crate::ui::tips::pair("dialog.cdr_version", "dialog.cdr_version_tip"),
            |ui| {
                combo(
                    ui,
                    "opt_cdr_version",
                    &mut f.cdr_version,
                    &crate::ui::save_as::version_choices(),
                    crate::ui::save_as::version_label,
                    130.0,
                );
            },
        );

        ui.end_row();
    });
    if adv {
        ui.checkbox(&mut f.save_new_as_cdr, tr("options.save_new_as_cdr"))
            .rich_tip(crate::ui::tips::pair(
                "options.save_new_as_cdr",
                "options.save_new_as_cdr_tip",
            ));
    }
    hint(ui, "options.cdr_version_hint");
    if adv {
        ui.checkbox(&mut f.remember_save_options, tr("options.remember_save_options"))
            .rich_tip(crate::ui::tips::pair(
                "options.remember_save_options",
                "options.remember_save_options_tip",
            ));
        ui.checkbox(&mut f.cdr_workbook_tables, tr("options.cdr_workbook_tables"))
            .rich_tip(crate::ui::tips::pair(
                "options.cdr_workbook_tables",
                "options.cdr_workbook_tables_tip",
            ));
    }
    // At the end, so the page's rows above keep their places (#5261).
    if adv {
        ui.checkbox(&mut f.drop_files_grouped, tr("options.drop_files_grouped"))
            .rich_tip(crate::ui::tips::pair(
                "options.drop_files_grouped",
                "options.drop_files_grouped_tip",
            ));
    }
}

/// Options > Global > Bitmap Tracing: the automatic trace's preset and what every
/// trace starts with.
pub fn bitmap_tracing_page(app: &mut App, ui: &mut Ui) {
    let adv = advanced(app);
    let t = &mut app.settings.tracing;
    grid("tracing").show(ui, |ui| {
        row_label(ui, &tr("options.quick_trace_with"));
        crate::ui::tips::tip_over(
            ui,
            crate::ui::tips::pair("options.quick_trace_with", "options.quick_trace_with_tip"),
            |ui| {
                combo(
                    ui,
                    "opt_quick_trace",
                    &mut t.quick_preset,
                    &crate::trace::Preset::ALL,
                    // The menu's names, without the dots of a menu item.
                    |p| {
                        tr(p.key())
                            .trim_end_matches("...")
                            .trim_end_matches('\u{2026}')
                            .to_string()
                    },
                    200.0,
                );
            },
        );

        ui.end_row();
    });
    chrome::section(ui, &tr("options.trace_starts_with"));
    ui.checkbox(&mut t.remove_background, tr("dialog.remove_background"))
        .rich_tip(crate::ui::tips::pair(
            "dialog.remove_background",
            "dialog.remove_background_tip",
        ));
    ui.checkbox(&mut t.delete_original, tr("dialog.delete_original"))
        .rich_tip(crate::ui::tips::keyed("dialog.delete_original"));
    // A Noise slider in Image > Trace Bitmap (#5448), off at first.
    if adv {
        ui.checkbox(&mut app.settings.trace_noise, tr("options.trace_noise"))
            .rich_tip(crate::ui::tips::pair(
                "options.trace_noise",
                "options.trace_noise_tip",
            ));
    }
    hint(ui, "options.trace_hint");
}

/// Options > Global > Warnings: the messages that show.
pub fn warnings_page(app: &mut App, ui: &mut Ui) {
    let adv = advanced(app);
    let w = &mut app.settings.warnings;
    ui.label(tr("options.warnings_show"));
    ui.add_space(4.0);
    ui.checkbox(&mut w.unread_objects, tr("options.warn_unread_objects"))
        .rich_tip(crate::ui::tips::pair(
            "options.warn_unread_objects",
            "options.warn_unread_objects_tip",
        ));
    ui.checkbox(&mut w.missing_fonts, tr("options.warn_missing_fonts"))
        .rich_tip(crate::ui::tips::pair(
            "options.warn_missing_fonts",
            "options.warn_missing_fonts_tip",
        ));
    ui.checkbox(&mut w.ask_missing_fonts, tr("options.ask_missing_fonts"))
        .rich_tip(crate::ui::tips::pair(
            "options.ask_missing_fonts",
            "options.ask_missing_fonts_tip",
        ));
    if adv {
        ui.checkbox(&mut w.accept_missing_fonts, tr("options.accept_missing_fonts"))
            .rich_tip(crate::ui::tips::pair(
                "options.accept_missing_fonts",
                "options.accept_missing_fonts_tip",
            ));
        if w.accept_missing_fonts {
            ui.indent("accept_missing_fonts", |ui| {
                ui.radio_value(
                    &mut w.accept_missing_fonts_keep,
                    false,
                    tr("missing_fonts.session"),
                );
                ui.radio_value(
                    &mut w.accept_missing_fonts_keep,
                    true,
                    tr("missing_fonts.keep"),
                );
            });
        }
        ui.checkbox(&mut w.shelf_remove, tr("options.warn_shelf_remove"))
            .rich_tip(crate::ui::tips::pair(
                "options.warn_shelf_remove",
                "options.warn_shelf_remove_tip",
            ));
    }
    ui.checkbox(&mut w.pixel_flatten, tr("options.warn_pixel_flatten"))
        .rich_tip(crate::ui::tips::pair(
            "options.warn_pixel_flatten",
            "options.warn_pixel_flatten_tip",
        ));
    // Duotone Photoshop files are told about (#3025, off at first).
    if adv {
        ui.checkbox(&mut w.psd_duotone, tr("options.import_duotone_notice"))
            .rich_tip(crate::ui::tips::pair(
                "options.import_duotone_notice",
                "options.import_duotone_notice_tip",
            ));
        if crate::ui::options::DesktopOnly::HardwareAcceleration.shown() {
            ui.checkbox(
                &mut w.hardware_acceleration,
                tr("options.warn_hardware_acceleration"),
            )
            .rich_tip(crate::ui::tips::pair(
                "options.warn_hardware_acceleration",
                "options.warn_hardware_acceleration_tip",
            ));
        }
    }
    ui.add_space(6.0);
    hint(ui, "options.warnings_hint");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every new page draws, with nonsense values put right.
    #[test]
    fn the_global_pages_draw() {
        let ctx = crate::theme::ui_context();
        let mut app = App::headless();
        app.settings.printing.sheet = 99;
        app.settings.formats.export_format = 99;
        app.settings.formats.pdf_standard = 42;
        for page in [
            printing_page as fn(&mut App, &mut Ui),
            file_formats_page,
            bitmap_tracing_page,
            warnings_page,
        ] {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| page(&mut app, ui));
            out.textures_delta.clear();
        }
        assert_eq!(app.settings.printing.sheet, 0);
        assert_eq!(app.settings.formats.export_format, 0);
        assert_eq!(app.settings.formats.pdf_standard, 0);
    }
}
