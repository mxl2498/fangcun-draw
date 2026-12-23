//! The Pattern Along Path panel (#4586): with nothing laid yet, how to
//! lay a pattern and the Apply button; with a path object that has the
//! effect selected, its settings, live (see `path_pattern_app.rs`).

use crate::app::App;
use crate::ui::btn_icons::IconUi;
use crate::i18n::tr;
use crate::ui::docker_form::{indented, row, section};
use crate::ui::field::NumField;
use crate::ui::tips::{pair, RichTip};
use egui::Ui;
use tracedraw_core::live::Effect;
use tracedraw_core::path_pattern::{PathPatternOptions, PatternCopies};

/// A length field (mm in the document's unit), or a share of the
/// pattern's size with `relative`.
fn amount(app: &App, ui: &mut Ui, key: &str, v: &mut f64, relative: bool) -> bool {
    let desc = format!("{key}_desc");
    let r = if relative {
        ui.add(NumField::new(v).range(-100.0..=100.0).step(0.05).max_decimals(3).width(80.0))
    } else {
        let mut w = app.units.world_from_mm(*v);
        let lim = app.units.world_from_mm(2000.0);
        let r = ui.add(
            NumField::new(&mut w)
                .range(-lim..=lim)
                .length_decimals(app.settings.precision.min(10) as usize)
                .unit_mm(app.units.world_to_mm(1.0))
                .suffix(format!(" {}", app.units.short()))
                .width(80.0),
        );
        if r.changed() {
            *v = app.units.world_to_mm(w).clamp(-2000.0, 2000.0);
        }
        r
    };
    r.rich_tip(pair(key, &desc)).changed()
}

/// A percent or degree field of the brush settings, 0 to `max`.
fn share(ui: &mut Ui, key: &str, v: &mut f64, max: f64, suffix: &str) {
    row(ui, &tr(key), |ui| {
        ui.add(NumField::new(v).range(0.0..=max).suffix(suffix).width(80.0))
            .rich_tip(crate::ui::tips::keyed(key));
    });
}

/// The brush settings (#5233, Options > Edit): the stretched brush's
/// kept ends, the scattered brush's random amounts and seed, and the
/// tiled brush's sides fitted from corner to corner.
pub(crate) fn brush_section(ui: &mut Ui, o: &mut PathPatternOptions) {
    section(ui, Some(&tr("path_pattern.brush")));
    share(ui, "path_pattern.end_length", &mut o.end_length, 49.0, " %");
    share(ui, "path_pattern.size_jitter", &mut o.size_jitter, 100.0, " %");
    share(ui, "path_pattern.turn_jitter", &mut o.turn_jitter, 180.0, " °");
    share(ui, "path_pattern.spacing_jitter", &mut o.spacing_jitter, 100.0, " %");
    share(ui, "path_pattern.offset_jitter", &mut o.offset_jitter, 500.0, " %");
    share(ui, "path_pattern.hue_jitter", &mut o.hue_jitter, 180.0, " °");
    row(ui, &tr("path_pattern.seed"), |ui| {
        let mut seed = o.seed as f64;
        let r = ui
            .add(NumField::new(&mut seed).range(0.0..=99_999.0).max_decimals(0).width(80.0))
            .rich_tip(crate::ui::tips::keyed("path_pattern.seed"));
        if r.changed() {
            o.seed = seed.round().clamp(0.0, 99_999.0) as u32;
        }
        if ui
            .ibutton("path_pattern.new_seed")
            .rich_tip(crate::ui::tips::keyed("path_pattern.new_seed"))
            .clicked()
        {
            o.seed = (o.seed.wrapping_mul(1_103_515_245).wrapping_add(12_345) >> 8) % 100_000;
        }
    });
    indented(ui, |ui| {
        ui.checkbox(&mut o.fit_sides, tr("path_pattern.fit_sides"))
            .rich_tip(crate::ui::tips::keyed("path_pattern.fit_sides"));
    });
}

pub fn path_pattern(app: &mut App, ui: &mut Ui) {
    crate::ui::docker_form::begin_page(ui);
    crate::ui::docker_form::fit_sliders(ui);
    let Some((id, effect)) = app.selected_path_pattern() else {
        ui.label(
            egui::RichText::new(tr("path_pattern.how"))
                .small()
                .color(crate::theme::Tokens::text_dim()),
        );
        let can = app.path_pattern_roles().is_some();
        if crate::ui::docker_form::wide_button(
            ui,
            "path_pattern.apply",
            can,
            &crate::ui::tips::keyed("path_pattern.apply"),
        ) {
            app.apply_path_pattern();
        }
        crate::ui::docker_form::end_page(ui);
        return;
    };
    let Effect::PathPattern {
        pattern,
        pattern_id,
        options,
    } = effect
    else {
        return;
    };
    let mut o: PathPatternOptions = options;
    let before = o;
    section(ui, Some(&tr("path_pattern.copies")));
    row(ui, &tr("path_pattern.copies"), |ui| {
        crate::ui::keynav::ComboBox::from_id_salt("path_pattern_copies")
            .selected_text(tr(o.copies.key()))
            .width(crate::ui::docker_form::fit_w(ui, 170.0))
            .show_ui(ui, |ui| {
                for c in PatternCopies::ALL {
                    if ui
                        .selectable_label(o.copies == c, tr(c.key()))
                        .rich_tip(crate::ui::tips::keyed(c.key()))
                        .clicked()
                    {
                        o.copies = c;
                    }
                }
            })
            .response
            .rich_tip(crate::ui::tips::keyed("path_pattern.copies"));
    });
    row(ui, &tr("path_pattern.width"), |ui| {
        ui.add(NumField::new(&mut o.width).range(-1000.0..=1000.0).suffix(" %").width(80.0))
            .rich_tip(crate::ui::tips::keyed("path_pattern.width"));
    });
    let rel = o.relative;
    row(ui, &tr("path_pattern.spacing"), |ui| {
        amount(app, ui, "path_pattern.spacing", &mut o.spacing, rel);
    });
    row(ui, &tr("path_pattern.normal_offset"), |ui| {
        amount(app, ui, "path_pattern.normal_offset", &mut o.normal_offset, rel);
    });
    row(ui, &tr("path_pattern.tangent_offset"), |ui| {
        amount(app, ui, "path_pattern.tangent_offset", &mut o.tangent_offset, rel);
    });
    let check = |ui: &mut Ui, v: &mut bool, key: &str| {
        indented(ui, |ui| {
            ui.checkbox(v, tr(key)).rich_tip(crate::ui::tips::keyed(key));
        });
    };
    if indented(ui, |ui| {
        ui.checkbox(&mut o.relative, tr("path_pattern.relative"))
            .rich_tip(crate::ui::tips::keyed("path_pattern.relative"))
            .changed()
    }) {
        // The values keep their place on the page when their unit
        // changes.
        let b = tracedraw_core::geometry::Shape::bounding_box(&pattern.page_path());
        let (pw, ph) = if o.vertical { (b.height(), b.width()) } else { (b.width(), b.height()) };
        let conv = |v: f64, size: f64, to_rel: bool| {
            if size <= 1e-9 {
                v
            } else if to_rel {
                v / size
            } else {
                v * size
            }
        };
        o.spacing = conv(o.spacing, pw, o.relative);
        o.tangent_offset = conv(o.tangent_offset, pw, o.relative);
        o.normal_offset = conv(o.normal_offset, ph, o.relative);
    }
    check(ui, &mut o.vertical, "path_pattern.vertical");
    check(ui, &mut o.keep_shape, "path_pattern.keep_shape");
    check(ui, &mut o.flip, "path_pattern.flip");
    check(ui, &mut o.reverse, "path_pattern.reverse");
    check(ui, &mut o.show_path, "path_pattern.show_path");
    if app.settings.pattern_brush {
        brush_section(ui, &mut o);
    }
    if o != before {
        let e = Effect::PathPattern {
            pattern: pattern.clone(),
            pattern_id,
            options: o,
        };
        let continuing = ui.input(|i| i.pointer.any_down());
        app.set_path_pattern(id, e, continuing);
    }
    if app.path_pattern_too_tight(id) {
        ui.label(
            egui::RichText::new(tr("path_pattern.too_tight"))
                .small()
                .color(egui::Color32::from_rgb(0xC0, 0x60, 0x00)),
        );
    }
    section(ui, Some(&tr("path_pattern.pattern")));
    ui.label(
        egui::RichText::new(if pattern_id.is_some() {
            tr("path_pattern.linked")
        } else {
            tr("path_pattern.embedded")
        })
        .small()
        .color(crate::theme::Tokens::text_dim()),
    );
    ui.horizontal_wrapped(|ui| {
        if let Some(pid) = pattern_id {
            if ui
                .add(crate::ui::btn_icons::Ib::new("path_pattern.select_pattern"))
                .rich_tip(crate::ui::tips::keyed("path_pattern.select_pattern"))
                .clicked()
            {
                app.select(vec![pid]);
            }
            if ui
                .add(crate::ui::btn_icons::Ib::new("path_pattern.swap"))
                .rich_tip(crate::ui::tips::keyed("path_pattern.swap"))
                .clicked()
            {
                app.swap_path_pattern(id);
            }
            if ui
                .add(crate::ui::btn_icons::Ib::new("path_pattern.unlink"))
                .rich_tip(crate::ui::tips::keyed("path_pattern.unlink"))
                .clicked()
            {
                app.embed_path_pattern(id);
            }
        }
        let clip = app.clipboard.as_ref().is_some_and(|c| !c.shapes.is_empty());
        if ui
            .add_enabled(clip, crate::ui::btn_icons::Ib::new("path_pattern.paste"))
            .rich_tip(crate::ui::tips::keyed("path_pattern.paste"))
            .rich_disabled_tip(crate::ui::tips::keyed("path_pattern.paste"))
            .clicked()
        {
            app.paste_path_pattern(id);
        }
        if ui
            .add(crate::ui::btn_icons::Ib::new("path_pattern.remove"))
            .rich_tip(crate::ui::tips::keyed("path_pattern.remove"))
            .clicked()
        {
            app.remove_path_pattern(id);
        }
    });
    ui.label(
        egui::RichText::new(tr("path_pattern.break_hint"))
            .small()
            .color(crate::theme::Tokens::text_dim()),
    );
    crate::ui::docker_form::end_page(ui);
}
