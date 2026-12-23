//! The Palette Generator panel (#4564): a base colour and a harmony rule
//! give a palette of 3 to 10 colours; colours can be locked and the rest
//! generated again (Generate, or Space over the panel); the whole palette
//! or one colour can be moved in hue, saturation and lightness; the
//! palette goes onto the selection, into the document palette, into the
//! Palettes list, into colour styles, to a file or to the clipboard as
//! hex; saved palettes form a gallery with names, tags and collections.
//! The work is in `palette_gen.rs`.

use crate::app::App;
use crate::i18n::tr;
use crate::palette_gen::{chart_color, filtered, from_hsl, to_hsl, Rule, SwatchLabel, MAX_COLORS, MIN_COLORS};
use crate::ui::field::NumField;
use crate::ui::btn_icons::{IconUi, Ib};
use crate::ui::docker_form::{row, section};
use crate::ui::tips::{keyed, RichTip};
use egui::{Color32, Sense, Stroke, Ui, Vec2};
use tracedraw_core::Color;

/// The colour models a palette can be handed to the drawing in.
const MODELS: [&str; 5] = ["RGB", "CMYK", "HSB", "HSL", "Lab"];

fn c32(c: Color) -> Color32 {
    let [r, g, b] = c.to_rgb8();
    Color32::from_rgb(r, g, b)
}

/// A strip of swatches, `h` high, filling the width.
fn strip(ui: &mut Ui, colors: &[Color], h: f32) -> egui::Response {
    let w = crate::ui::docker_form::fit_w(ui, f32::INFINITY);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    let n = colors.len().max(1) as f32;
    for (i, c) in colors.iter().enumerate() {
        let x0 = rect.left() + rect.width() * i as f32 / n;
        let x1 = rect.left() + rect.width() * (i + 1) as f32 / n;
        let r = egui::Rect::from_min_max(egui::pos2(x0, rect.top()), egui::pos2(x1, rect.bottom()));
        ui.painter().rect_filled(r, 0.0, c32(*c));
    }
    ui.painter().rect_stroke(
        rect,
        2.0,
        Stroke::new(1.0, crate::theme::Tokens::control_border()),
        egui::StrokeKind::Inside,
    );
    resp
}

/// What a swatch's right-click menu asked of the drawing (#5585).
enum SwatchAct {
    Fill(Color),
    Outline(Color),
}

/// The key of a swatch's lock: its picture shows whether it is locked.
fn lock_key(locked: bool) -> &'static str {
    if locked {
        "palgen.lock"
    } else {
        "palgen.unlock"
    }
}

/// Whether a lock with the name `text` fits a swatch `cell` wide; when
/// it does not, the lock shows its picture alone and its name in the tip
/// (#5709), so a narrow panel never wraps the name a letter a line.
fn lock_label_fits(cell: f32, text_w: f32, side: f32, pad: f32) -> bool {
    cell >= side + text_w + 3.0 * pad
}

/// A swatch's lock: picture and name when there is room, else the
/// picture alone (the locked and unlocked pictures differ).
fn lock_toggle(ui: &mut Ui, lock: &mut bool, cell: f32) {
    let key = lock_key(*lock);
    let name = tr(key);
    let text_w = ui
        .painter()
        .layout_no_wrap(name.clone(), egui::TextStyle::Button.resolve(ui.style()), Color32::WHITE)
        .size()
        .x;
    let side = crate::ui::btn_icons::icon_side(ui);
    let pad = ui.spacing().button_padding.x;
    let wide = lock_label_fits(cell, text_w, side, pad);
    let resp = crate::ui::btn_icons::with_icons_only(!wide, || {
        ui.add(Ib::selectable(*lock, key))
    });
    if resp.clicked() {
        *lock = !*lock;
    }
    let resp = resp.rich_tip(keyed(key));
    // Reached with Tab: the name shows as it does under the pointer.
    if resp.has_focus() && !wide {
        resp.show_tooltip_text(name);
    }
}

/// Insert Swatches on Page's layout (#5711): one row or a grid, the
/// swatches' size and the space between them in millimetres, and what
/// each carries under it.
fn chart_settings(ui: &mut Ui, c: &mut crate::palette_gen::SwatchChart) {
    row(ui, &tr("palgen.chart_columns"), |ui| {
        let mut n = c.columns as f64;
        if ui
            .add(NumField::new(&mut n).range(0.0..=crate::palette_gen::MAX_COLORS as f64).max_decimals(0))
            .rich_tip(keyed("palgen.chart_columns"))
            .changed()
        {
            c.columns = n as usize;
        }
    });
    for (key, v) in [
        ("palgen.chart_width", &mut c.width),
        ("palgen.chart_height", &mut c.height),
        ("palgen.chart_gap", &mut c.gap),
    ] {
        row(ui, &tr(key), |ui| {
            let lo = if key == "palgen.chart_gap" { 0.0 } else { 1.0 };
            ui.add(NumField::new(v).range(lo..=1000.0).suffix(" mm").unit_mm(1.0).max_decimals(2))
                .rich_tip(keyed(key));
        });
    }
    row(ui, &tr("palgen.chart_label"), |ui| {
        crate::ui::keynav::ComboBox::from_id_salt("palgen_chart_label")
            .selected_text(tr(c.label.key()))
            .width(crate::ui::docker_form::fit_w(ui, 140.0))
            .show_ui(ui, |ui| {
                for l in SwatchLabel::ALL {
                    if ui.selectable_label(c.label == l, tr(l.key())).clicked() {
                        c.label = l;
                    }
                }
            })
            .response
            .rich_tip(keyed("palgen.chart_label"));
    });
}

/// The expanded list of codes (#5585): a toggle per value, then each
/// colour with the values chosen.
fn details(ui: &mut Ui, g: &mut crate::palette_gen::Generator) {
    use crate::palette_gen::Detail;
    let title = |d: Detail| if d.name().contains('.') { tr(d.name()) } else { d.name().to_string() };
    ui.horizontal_wrapped(|ui| {
        for d in Detail::ALL {
            let on = g.details.contains(&d);
            if ui.selectable_label(on, title(d)).rich_tip(keyed("palgen.detail_pick")).clicked() {
                if on {
                    g.details.retain(|x| *x != d);
                } else {
                    // Kept in the list's own order.
                    g.details.push(d);
                    g.details.sort_by_key(|x| Detail::ALL.iter().position(|y| y == x));
                }
            }
        }
    });
    if g.details.is_empty() {
        return;
    }
    egui::ScrollArea::horizontal().id_salt("palgen_details_rows").show(ui, |ui| {
        egui::Grid::new("palgen_details_grid").striped(true).spacing([10.0, 3.0]).show(ui, |ui| {
            ui.label("");
            for d in &g.details {
                ui.label(egui::RichText::new(title(*d)).small().strong());
            }
            ui.end_row();
            for c in &g.colors {
                let (rect, _) = ui.allocate_exact_size(Vec2::new(16.0, 16.0), Sense::hover());
                ui.painter().rect_filled(rect, 2.0, c32(*c));
                for d in &g.details {
                    let v = d.value(*c);
                    let text = egui::RichText::new(&v).small().monospace();
                    let _r = if *d == Detail::Gamut && v == "!" {
                        ui.label(text.color(ui.visuals().error_fg_color))
                            .on_hover_text(tr("palgen.out_of_gamut"))
                    } else {
                        ui.label(text)
                    };
                }
                ui.end_row();
            }
        });
    });
    if ui.add(Ib::new("palgen.copy_details")).rich_tip(keyed("palgen.copy_details")).clicked() {
        ui.ctx().copy_text(g.details_table(&|k| if k.contains('.') { tr(k) } else { k.to_string() }));
    }
}

pub fn palette_generator(app: &mut App, ui: &mut Ui) {
    crate::ui::docker_form::begin_page(ui);
    crate::ui::docker_form::fit_sliders(ui);
    let mut g = std::mem::take(&mut app.palette_gen);
    let mut import = false;

    section(ui, Some(&tr("palgen.rules")));
    row(ui, &tr("palgen.base"), |ui| {
        if crate::ui::color_picker::color_button(ui, &mut g.base) {
            g.regenerate();
            g.base_text.clear();
        }
        // The base by its code, typed or pasted (#5585).
        let shown = if g.base_text.is_empty() { g.base.to_hex().to_uppercase() } else { g.base_text.clone() };
        let mut text = shown.clone();
        let r = ui
            .add(egui::TextEdit::singleline(&mut text).desired_width(crate::ui::docker_form::fit_w(ui, 72.0)))
            .rich_tip(keyed("palgen.base_code"));
        if text != shown {
            g.base_text = text.clone();
        }
        if r.lost_focus() && !g.base_text.is_empty() {
            let typed = g.base_text.clone();
            if !g.set_base_from_text(&typed) {
                app.status = tr("palgen.base_code_bad");
            }
            g.base_text.clear();
        }
        // The base from the selected object's colour (#5585).
        let picked = app.selected_fill_color();
        if ui
            .add_enabled(picked.is_some(), Ib::new("palgen.base_from_selection"))
            .rich_tip(keyed("palgen.base_from_selection"))
            .rich_disabled_tip(keyed("palgen.base_from_selection"))
            .clicked()
        {
            if let Some(c) = picked {
                g.base = c;
                g.regenerate();
                g.base_text.clear();
            }
        }
    });
    row(ui, &tr("palgen.rule"), |ui| {
        crate::ui::keynav::ComboBox::from_id_salt("palgen_rule")
            .selected_text(tr(g.rule.key()))
            .width(crate::ui::docker_form::fit_w(ui, 170.0))
            .show_ui(ui, |ui| {
                for r in Rule::ALL {
                    if ui
                        .selectable_label(g.rule == r, tr(r.key()))
                        .rich_tip(keyed(r.key()))
                        .clicked()
                    {
                        g.rule = r;
                        g.regenerate();
                    }
                }
            })
            .response
            .rich_tip(keyed("palgen.rule"));
    });
    row(ui, &tr("palgen.count"), |ui| {
        let mut n = g.count as u32;
        if ui
            .add(egui::Slider::new(&mut n, MIN_COLORS as u32..=MAX_COLORS as u32))
            .rich_tip(keyed("palgen.count"))
            .changed()
        {
            g.count = n as usize;
            g.regenerate();
        }
    });

    // The palette: a swatch per colour, a lock under each; a click picks
    // the colour for its own sliders.
    section(ui, Some(&tr("palgen.palette")));
    let mut swatch_act: Option<SwatchAct> = None;
    let w = crate::ui::docker_form::fit_w(ui, f32::INFINITY);
    let n = g.colors.len().max(1);
    let cell = ((w - 2.0 * (n as f32 - 1.0)) / n as f32).max(14.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for i in 0..g.colors.len() {
            ui.vertical(|ui| {
                ui.set_width(cell);
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(cell, 40.0), Sense::click());
                ui.painter().rect_filled(rect, 3.0, c32(g.colors[i]));
                let edge = if i == g.current {
                    Stroke::new(2.0, ui.visuals().selection.stroke.color)
                } else {
                    Stroke::new(1.0, crate::theme::Tokens::control_border())
                };
                ui.painter().rect_stroke(rect, 3.0, edge, egui::StrokeKind::Inside);
                let code = g.code.code(g.colors[i]);
                let resp = resp.rich_tip(format!("{code}\n{}", tr("palgen.swatch_desc")));
                if resp.clicked() {
                    g.current = i;
                }
                // A right click: what can be done with this colour (#5585).
                resp.context_menu(|ui| {
                    let c = g.colors[i];
                    if ui.ibutton("palgen.apply_fill").clicked() {
                        swatch_act = Some(SwatchAct::Fill(c));
                        ui.close();
                    }
                    if ui.ibutton("palgen.apply_outline").clicked() {
                        swatch_act = Some(SwatchAct::Outline(c));
                        ui.close();
                    }
                    ui.separator();
                    for (key, f) in [
                        ("palgen.copy_hex", crate::palette_gen::CodeFormat::Hex),
                        ("palgen.copy_rgb", crate::palette_gen::CodeFormat::Rgb),
                        ("palgen.copy_cmyk", crate::palette_gen::CodeFormat::Cmyk),
                    ] {
                        if ui.ibutton(key).clicked() {
                            ui.ctx().copy_text(f.code(c));
                            ui.close();
                        }
                    }
                    if ui.ibutton("palgen.copy_all").clicked() {
                        let all: Vec<String> = crate::palette_gen::Detail::ALL.iter().map(|d| d.value(c)).collect();
                        ui.ctx().copy_text(all.join("\t"));
                        ui.close();
                    }
                    ui.separator();
                    if ui.ibutton("palgen.set_base").clicked() {
                        g.base = c;
                        g.base_text.clear();
                        g.regenerate();
                        ui.close();
                    }
                    if let Some(lock) = g.locked.get_mut(i) {
                        if ui.ibutton(lock_key(!*lock)).clicked() {
                            *lock = !*lock;
                            ui.close();
                        }
                    }
                });
                // The code in the form chosen, when it fits (#5585).
                let font = egui::FontId::proportional(9.5);
                let wide = ui.fonts_mut(|f| f.layout_no_wrap(code.clone(), font.clone(), Color32::WHITE).size().x);
                if wide <= cell {
                    ui.label(egui::RichText::new(&code).font(font).color(crate::theme::Tokens::text_dim()));
                }
                if let Some(lock) = g.locked.get_mut(i) {
                    lock_toggle(ui, lock, cell);
                }
            });
        }
    });
    row(ui, &tr("palgen.code"), |ui| {
        crate::ui::keynav::ComboBox::from_id_salt("palgen_code")
            .selected_text(g.code.name())
            .width(crate::ui::docker_form::fit_w(ui, 90.0))
            .show_ui(ui, |ui| {
                for f in crate::palette_gen::CodeFormat::ALL {
                    ui.selectable_value(&mut g.code, f, f.name());
                }
            })
            .response
            .rich_tip(keyed("palgen.code"));
        if ui.add(Ib::new("palgen.copy_codes")).rich_tip(keyed("palgen.copy_codes")).clicked() {
            ui.ctx().copy_text(g.code_list());
        }
    });
    // Every code of every colour at once (#5585): the values chosen, a
    // row per colour, and a copy for spreadsheets.
    egui::CollapsingHeader::new(tr("palgen.details"))
        .id_salt("palgen_details")
        .show(ui, |ui| details(ui, &mut g))
        .header_response
        .rich_tip(crate::ui::tips::pair("palgen.details", "palgen.details_desc"));
    let hovered = ui.ui_contains_pointer();
    let space = hovered
        && !ui.ctx().egui_wants_keyboard_input()
        && ui.input(|i| i.key_pressed(egui::Key::Space));
    if crate::ui::docker_form::wide_button(ui, "palgen.generate", true, &keyed("palgen.generate")) || space {
        g.shuffle();
    }
    // Back and Forward through the generated palettes (#5585).
    ui.horizontal(|ui| {
        if ui
            .add_enabled(g.can_step(-1), Ib::new("palgen.back"))
            .rich_tip(keyed("palgen.back"))
            .rich_disabled_tip(keyed("palgen.back"))
            .clicked()
        {
            g.step(-1);
        }
        if ui
            .add_enabled(g.can_step(1), Ib::new("palgen.forward"))
            .rich_tip(keyed("palgen.forward"))
            .rich_disabled_tip(keyed("palgen.forward"))
            .clicked()
        {
            g.step(1);
        }
    });
    match swatch_act {
        Some(SwatchAct::Fill(c)) => app.palette_fill(c),
        Some(SwatchAct::Outline(c)) => app.apply_outline_color(Some(c)),
        None => {}
    }

    // One colour alone.
    if let Some(c) = g.colors.get(g.current).copied() {
        section(ui, Some(&tr("palgen.this_color")));
        // What the sliders last set here, while it still gives this
        // colour (#5710).
        let kept_id = ui.id().with("palgen_this_hsl");
        let kept: Option<(usize, (f64, f64, f64))> = ui.data(|d| d.get_temp(kept_id));
        let kept = kept.filter(|k| k.0 == g.current).map(|k| k.1);
        let (mut h, mut s, mut l) = crate::palette_gen::hsl_for_sliders(c, kept);
        s *= 100.0;
        l *= 100.0;
        let mut changed = false;
        row(ui, &tr("palgen.hue"), |ui| {
            changed |= ui
                .add(egui::Slider::new(&mut h, 0.0..=359.9).suffix("°"))
                .rich_tip(keyed("palgen.hue"))
                .changed();
        });
        row(ui, &tr("palgen.saturation"), |ui| {
            changed |= ui
                .add(egui::Slider::new(&mut s, 0.0..=100.0).suffix(" %"))
                .rich_tip(keyed("palgen.saturation"))
                .changed();
        });
        row(ui, &tr("palgen.lightness"), |ui| {
            changed |= ui
                .add(egui::Slider::new(&mut l, 0.0..=100.0).suffix(" %"))
                .rich_tip(keyed("palgen.lightness"))
                .changed();
        });
        row(ui, &tr("palgen.color"), |ui| {
            let mut c2 = c;
            if crate::ui::color_picker::color_button(ui, &mut c2) {
                g.colors[g.current] = c2;
            }
        });
        if changed {
            g.colors[g.current] = from_hsl(h, s / 100.0, l / 100.0);
            let now = (g.current, (h, s / 100.0, l / 100.0));
            ui.data_mut(|d| d.insert_temp(kept_id, now));
        }
    }

    // The whole palette together: the slider gives the change from where
    // the drag started, so the harmony stays.
    section(ui, Some(&tr("palgen.whole")));
    let id = ui.id().with("palgen_whole");
    let mut shift: [f64; 3] = ui.data(|d| d.get_temp(id)).unwrap_or([0.0; 3]);
    let old = shift;
    for (k, (key, range, unit)) in [
        ("palgen.hue_shift", 180.0, "°"),
        ("palgen.saturation_shift", 100.0, " %"),
        ("palgen.lightness_shift", 100.0, " %"),
    ]
    .into_iter()
    .enumerate()
    {
        row(ui, &tr(key), |ui| {
            ui.add(egui::Slider::new(&mut shift[k], -range..=range).suffix(unit))
                .rich_tip(keyed(key));
        });
    }
    // Counted from the colours the drag began with, so the slider back
    // at zero gives them again (#5710).
    let base_id = id.with("from");
    if shift != old {
        let from: crate::palette_gen::Baseline = ui
            .data(|d| d.get_temp(base_id))
            .unwrap_or_else(|| g.baseline());
        g.adjust_all_from(&from, shift[0], shift[1] / 100.0, shift[2] / 100.0);
        ui.data_mut(|d| d.insert_temp(base_id, from));
    }
    if !ui.input(|i| i.pointer.any_down()) {
        shift = [0.0; 3];
        ui.data_mut(|d| d.remove::<crate::palette_gen::Baseline>(base_id));
    }
    ui.data_mut(|d| d.insert_temp(id, shift));

    // Into the drawing.
    section(ui, Some(&tr("palgen.use")));
    row(ui, &tr("palgen.model"), |ui| {
        crate::ui::keynav::ComboBox::from_id_salt("palgen_model")
            .selected_text(g.model)
            .width(crate::ui::docker_form::fit_w(ui, 120.0))
            .show_ui(ui, |ui| {
                for m in MODELS {
                    if ui.selectable_label(g.model == m, m).clicked() {
                        g.model = m;
                    }
                }
            })
            .response
            .rich_tip(keyed("palgen.model"));
    });
    let out = g.output();
    let any = !app.selection.is_empty();
    if crate::ui::docker_form::wide_button(ui, "palgen.apply_selection", any, &keyed("palgen.apply_selection")) {
        app.apply_generated_palette(&out, g.current);
    }
    ui.horizontal_wrapped(|ui| {
        if ui.add(Ib::new("palgen.to_document")).rich_tip(keyed("palgen.to_document")).clicked() {
            app.palette_to_document(&out);
        }
        // #5711: the palette as a printable chart on the page.
        if ui
            .add(Ib::new("palgen.insert_swatches"))
            .rich_tip(keyed("palgen.insert_swatches"))
            .clicked()
        {
            let colors: Vec<Color> = g.colors.iter().map(|c| chart_color(*c, g.model)).collect();
            app.insert_palette_swatches(&colors, &g.chart);
        }
        if ui.add(Ib::new("palgen.add_palette")).rich_tip(keyed("palgen.add_palette")).clicked() {
            let name = if g.name.trim().is_empty() { tr("palgen.default_name") } else { g.name.trim().to_string() };
            app.palette_as_user_palette(&name, &out);
        }
        if ui.add(Ib::new("palgen.as_styles")).rich_tip(keyed("palgen.as_styles")).clicked() {
            app.palette_as_color_styles(&g.name, &out);
        }
        if ui.add(Ib::new("palgen.export")).rich_tip(keyed("palgen.export")).clicked() {
            app.export_generated_palette(&g.name, &out);
        }
        if ui.add(Ib::new("palgen.import")).rich_tip(keyed("palgen.import")).clicked() {
            import = true;
        }
        if ui.add(Ib::new("palgen.copy_hex")).rich_tip(keyed("palgen.copy_hex")).clicked() {
            ui.ctx().copy_text(g.hex_list());
        }
    });
    egui::CollapsingHeader::new(tr("palgen.chart"))
        .id_salt("palgen_chart")
        .show(ui, |ui| chart_settings(ui, &mut g.chart))
        .header_response
        .rich_tip(crate::ui::tips::pair("palgen.chart", "palgen.chart_desc"));
    row(ui, &tr("palgen.hex"), |ui| {
        ui.add(
            egui::TextEdit::singleline(&mut g.hex_text)
                .hint_text("#264653 #2a9d8f …")
                .desired_width(crate::ui::docker_form::fit_w(ui, 150.0)),
        )
        .rich_tip(keyed("palgen.hex"));
        let ok = !g.hex_text.trim().is_empty();
        if ui
            .add_enabled(ok, Ib::new("palgen.load_hex"))
            .rich_tip(keyed("palgen.load_hex"))
            .rich_disabled_tip(keyed("palgen.load_hex"))
            .clicked()
        {
            let text = g.hex_text.clone();
            if !g.load_hex(&text) {
                app.status = tr("status.palette_no_hex");
            }
        }
    });

    // The gallery.
    section(ui, Some(&tr("palgen.gallery")));
    row(ui, &tr("palgen.name"), |ui| {
        ui.add(egui::TextEdit::singleline(&mut g.name).desired_width(crate::ui::docker_form::fit_w(ui, 150.0)))
            .rich_tip(keyed("palgen.name"));
    });
    row(ui, &tr("palgen.tags"), |ui| {
        ui.add(egui::TextEdit::singleline(&mut g.tags).desired_width(crate::ui::docker_form::fit_w(ui, 150.0)))
            .rich_tip(keyed("palgen.tags"));
    });
    row(ui, &tr("palgen.collection"), |ui| {
        ui.add(
            egui::TextEdit::singleline(&mut g.collection).desired_width(crate::ui::docker_form::fit_w(ui, 150.0)),
        )
        .rich_tip(keyed("palgen.collection"));
    });
    if crate::ui::docker_form::wide_button(ui, "palgen.save", true, &keyed("palgen.save")) {
        app.save_generated_palette(&g);
    }
    if app.settings.saved_palettes.is_empty() {
        ui.label(
            egui::RichText::new(tr("palgen.gallery_empty"))
                .small()
                .color(crate::theme::Tokens::text_dim()),
        );
    } else {
        row(ui, &tr("palgen.filter"), |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut g.filter)
                    .desired_width(crate::ui::docker_form::fit_w(ui, 150.0)),
            )
            .rich_tip(keyed("palgen.filter"));
        });
        let shown: Vec<(usize, crate::palette_gen::SavedPalette)> = filtered(&app.settings.saved_palettes, &g.filter)
            .into_iter()
            .map(|(i, p)| (i, p.clone()))
            .collect();
        let mut gone = None;
        for (i, p) in shown {
            ui.add_space(4.0);
            let mut title = p.name.clone();
            if !p.collection.is_empty() {
                title = format!("{title} · {}", p.collection);
            }
            ui.label(egui::RichText::new(title).strong());
            if !p.tags.is_empty() {
                ui.label(
                    egui::RichText::new(p.tags.join(", "))
                        .small()
                        .color(crate::theme::Tokens::text_dim()),
                );
            }
            if strip(ui, &p.colors, 18.0).rich_tip(keyed("palgen.load")).clicked() {
                g.load(&p.colors);
                g.name = p.name.clone();
                g.tags = p.tags.join(", ");
                g.collection = p.collection.clone();
            }
            ui.horizontal(|ui| {
                if ui.add(Ib::new("palgen.load")).rich_tip(keyed("palgen.load")).clicked() {
                    g.load(&p.colors);
                    g.name = p.name.clone();
                    g.tags = p.tags.join(", ");
                    g.collection = p.collection.clone();
                }
                if ui
                    .add_enabled(any, Ib::new("palgen.apply"))
                    .rich_tip(keyed("palgen.apply"))
                    .rich_disabled_tip(keyed("palgen.apply"))
                    .clicked()
                {
                    app.apply_palette_to_selection(&p.colors);
                }
                if ui.add(Ib::new("palgen.delete")).rich_tip(keyed("palgen.delete")).clicked() {
                    gone = Some(i);
                }
            });
        }
        if let Some(i) = gone {
            if i < app.settings.saved_palettes.len() {
                app.settings.saved_palettes.remove(i);
            }
        }
    }
    app.palette_gen = g;
    if import {
        app.import_palette_file();
    }
    crate::ui::docker_form::end_page(ui);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lock_name_shows_only_when_it_fits() {
        // Eight swatches in a narrow panel: the picture alone.
        assert!(!lock_label_fits(30.0, 26.0, 14.0, 4.0));
        // A wide panel: picture and name on one line.
        assert!(lock_label_fits(80.0, 26.0, 14.0, 4.0));
    }

    #[test]
    fn locked_and_unlocked_locks_have_their_own_picture() {
        assert_ne!(lock_key(true), lock_key(false));
        assert!(crate::ui::btn_icons::has(lock_key(true)));
        assert!(crate::ui::btn_icons::has(lock_key(false)));
    }
}
