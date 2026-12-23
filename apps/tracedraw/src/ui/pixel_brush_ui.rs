//! The brush extras of the image editing mode's property bar (saved and
//! artistic brushes, the pen's pressure and the stabilizer, painting in
//! symmetry) and the Colour Range box. See `pixel_brush.rs` and
//! docs/behavior/edit-inside-picture.md.

use crate::app::App;
use crate::i18n::tr;
use crate::pixel_brush::{BrushPreset, BrushTip, ColorRange, Symmetry};
use crate::pixel_edit::{BrushOpts, PixelTool, SelectMode};
use crate::theme::Tokens;
use crate::ui::btn_icons::IconUi;
use crate::ui::tips::RichTip;
use egui::RichText;

/// The brush extras for brush tool `t`; true when the saved brushes
/// changed (to be written to the settings).
pub fn brush_bar(ui: &mut egui::Ui, t: PixelTool, o: &mut BrushOpts, saved: &mut Vec<BrushPreset>) -> bool {
    let mut changed = false;
    if t != PixelTool::Smudge {
        changed |= presets_menu(ui, o, saved);
        egui::ComboBox::from_id_salt("pixel_brush_tip")
            .selected_text(tr(o.tip.key()))
            .show_ui(ui, |ui| {
                for k in BrushTip::ALL {
                    ui.selectable_value(&mut o.tip, k, tr(k.key()))
                        .rich_tip(tr(&format!("{}_tip", k.key())));
                }
            })
            .response
            .rich_tip(tr("pixel.opt.tip_kind_tip"));
    }
    ui.imenu_button("pixel.opt.pen", |ui| {
        ui.set_min_width(240.0);
        ui.label(RichText::new(tr("pixel.opt.pressure")).strong());
        if t != PixelTool::Smudge {
            ui.checkbox(&mut o.pressure_size, tr("pixel.opt.pressure_size"));
        }
        ui.checkbox(&mut o.pressure_opacity, tr("pixel.opt.pressure_opacity"));
        if t != PixelTool::Smudge {
            ui.checkbox(&mut o.pressure_flow, tr("pixel.opt.pressure_flow"));
        }
        ui.label(
            RichText::new(tr("pixel.opt.pressure_hint"))
                .small()
                .color(Tokens::text_dim()),
        );
        ui.separator();
        ui.add(
            egui::Slider::new(&mut o.stabilize, 0.0..=100.0)
                .suffix(" pt")
                .text(tr("pixel.opt.stabilize")),
        )
        .rich_tip(tr("pixel.opt.stabilize_tip"));
    });
    if t != PixelTool::Smudge {
        symmetry_menu(ui, o);
    }
    changed
}

fn symmetry_menu(ui: &mut egui::Ui, o: &mut BrushOpts) {
    ui.imenu_button("pixel.opt.symmetry", |ui| {
        ui.set_min_width(240.0);
        for s in Symmetry::ALL {
            ui.radio_value(&mut o.symmetry, s, tr(s.key()));
        }
        ui.separator();
        ui.add_enabled(
            o.symmetry.is_radial(),
            egui::Slider::new(&mut o.sym_count, 2..=32).text(tr("pixel.sym.count")),
        );
        let mut cx = (o.sym_center.0 * 100.0).round();
        let mut cy = (o.sym_center.1 * 100.0).round();
        let on = o.symmetry != Symmetry::Off;
        if ui
            .add_enabled(on, egui::Slider::new(&mut cx, 0.0..=100.0).suffix(" %").text(tr("pixel.sym.center_x")))
            .changed()
        {
            o.sym_center.0 = cx / 100.0;
        }
        if ui
            .add_enabled(on, egui::Slider::new(&mut cy, 0.0..=100.0).suffix(" %").text(tr("pixel.sym.center_y")))
            .changed()
        {
            o.sym_center.1 = cy / 100.0;
        }
        if ui.add_enabled_ui(on, |ui| ui.ibutton("pixel.sym.recenter")).inner.clicked() {
            o.sym_center = (0.5, 0.5);
        }
    });
}

/// The brushes menu: the ones that come with the program, the saved
/// ones (each can be deleted) and saving the brush as it is.
fn presets_menu(ui: &mut egui::Ui, o: &mut BrushOpts, saved: &mut Vec<BrushPreset>) -> bool {
    let mut changed = false;
    let name_id = egui::Id::new("pixel_brush_preset_name");
    ui.imenu_button("pixel.opt.brushes", |ui| {
        ui.set_min_width(220.0);
        for (key, p) in crate::pixel_brush::built_in() {
            if ui.button(tr(key)).clicked() {
                p.apply(o);
                ui.close();
            }
        }
        if !saved.is_empty() {
            ui.separator();
            let mut gone = None;
            for (i, p) in saved.iter().enumerate() {
                ui.horizontal(|ui| {
                    if ui.button(&p.name).clicked() {
                        p.apply(o);
                        ui.close();
                    }
                    if ui.ibutton("pixel.preset.delete").clicked() {
                        gone = Some(i);
                    }
                });
            }
            if let Some(i) = gone {
                saved.remove(i);
                changed = true;
            }
        }
        ui.separator();
        let mut name: String = ui.data(|d| d.get_temp(name_id)).unwrap_or_default();
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut name)
                    .hint_text(tr("pixel.preset.name"))
                    .desired_width(120.0),
            );
            let ok = !name.trim().is_empty();
            if ui.add_enabled_ui(ok, |ui| ui.ibutton("pixel.preset.save")).inner.clicked() {
                let n = name.trim().to_string();
                saved.retain(|p| p.name != n);
                saved.push(BrushPreset::from_opts(&n, o));
                name.clear();
                changed = true;
            }
        });
        ui.data_mut(|d| d.insert_temp(name_id, name));
    });
    changed
}

/// Open the Colour Range box, starting from the brush colour.
pub fn open_color_range(app: &mut App) {
    if let Some(pe) = app.pixel_edit.as_mut() {
        if pe.color_range.is_none() {
            pe.color_range = Some(ColorRange::new(pe.opts.color, pe.pi.sel.clone()));
        }
    }
}

/// The Colour Range box while it is open: clicks on the picture pick the
/// colours, the selection shows as it will be, OK keeps it and Cancel
/// puts the one before back.
pub fn color_range_box(app: &mut App, ctx: &egui::Context) {
    let Some(pe) = app.pixel_edit.as_mut() else {
        return;
    };
    let Some(mut cr) = pe.color_range.take() else {
        return;
    };
    let mut ok = false;
    let mut cancel = false;
    egui::Window::new(tr("pixel.sel.color_range"))
        .id(egui::Id::new("pixel_color_range"))
        .collapsible(false)
        .resizable(false)
        .show(ctx, |ui| {
            ui.label(
                RichText::new(tr("pixel.range.hint"))
                    .small()
                    .color(Tokens::text_dim()),
            );
            ui.horizontal_wrapped(|ui| {
                ui.label(tr("pixel.range.colors"));
                for c in &cr.colors {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
                    ui.painter().rect_filled(r, 2.0, egui::Color32::from_rgb(c[0], c[1], c[2]));
                    ui.painter().rect_stroke(
                        r,
                        2.0,
                        egui::Stroke::new(1.0, Tokens::text_dim()),
                        egui::StrokeKind::Inside,
                    );
                }
            });
            if ui
                .add(egui::Slider::new(&mut cr.fuzz, 0.0..=200.0).text(tr("pixel.range.fuzz")))
                .changed()
            {
                cr.dirty = true;
            }
            ui.horizontal(|ui| {
                for m in [SelectMode::Replace, SelectMode::Add, SelectMode::Subtract] {
                    if ui.radio_value(&mut cr.mode, m, tr(m.key())).changed() {
                        cr.dirty = true;
                    }
                }
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.button(tr("dialog.ok")).clicked() {
                    ok = true;
                }
                if ui.button(tr("dialog.cancel")).clicked() {
                    cancel = true;
                }
            });
            if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                ok = true;
            }
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                cancel = true;
            }
        });
    if cancel {
        pe.pi.sel = cr.before.take();
        pe.view.borrow_mut().sel_changed = true;
        pe.bump();
        return;
    }
    if cr.dirty || ok {
        cr.dirty = false;
        let seen = pe.pi.composite();
        let m = crate::pixel_brush::color_range_mask(&seen, &cr.colors, cr.fuzz);
        let sel = crate::pixel_edit::combine(cr.before.as_ref(), m, cr.mode);
        if ok {
            // One undo step from the selection before.
            pe.pi.sel = cr.before.take();
            pe.set_selection(sel);
            return;
        }
        pe.pi.sel = sel;
        pe.view.borrow_mut().sel_changed = true;
        pe.bump();
    }
    pe.color_range = Some(cr);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_brush_extra_has_a_name_in_english() {
        let mut keys: Vec<String> = BrushTip::ALL.iter().map(|t| t.key().to_string()).collect();
        keys.extend(BrushTip::ALL.iter().map(|t| format!("{}_tip", t.key())));
        keys.extend(Symmetry::ALL.iter().map(|s| s.key().to_string()));
        keys.extend(crate::pixel_brush::built_in().iter().map(|(k, _)| k.to_string()));
        for k in [
            "pixel.opt.pen",
            "pixel.opt.pressure",
            "pixel.opt.pressure_size",
            "pixel.opt.pressure_opacity",
            "pixel.opt.pressure_flow",
            "pixel.opt.pressure_hint",
            "pixel.opt.stabilize",
            "pixel.opt.stabilize_tip",
            "pixel.opt.symmetry",
            "pixel.opt.brushes",
            "pixel.opt.tip_kind_tip",
            "pixel.sym.count",
            "pixel.sym.center_x",
            "pixel.sym.center_y",
            "pixel.sym.recenter",
            "pixel.preset.delete",
            "pixel.preset.name",
            "pixel.preset.save",
            "pixel.sel.color_range",
            "pixel.range.hint",
            "pixel.range.colors",
            "pixel.range.fuzz",
        ] {
            keys.push(k.to_string());
        }
        for k in keys {
            assert_ne!(tr(&k), k, "{k}");
        }
    }
}
