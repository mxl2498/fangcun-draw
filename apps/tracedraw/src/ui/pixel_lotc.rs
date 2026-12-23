//! The image editing mode's files, actions and the settings of its newer
//! tools (Bitmaps > Edit Inside): the File menu (New Bitmap, Open, Place
//! as Layer, Save with Layers, Export Image, Actions, Batch), the boxes
//! those open, the Actions window, the Transform and Crop tools' property
//! bar, the text layers' curve and warp, and fill layers in the Layers
//! panel. See docs/behavior/edit-inside-picture.md.

use crate::app::App;
use crate::i18n::{tr, trf};
use crate::pixel_files::ExportOpts;
use crate::pixel_quad::{CropRatio, QuadMode};
use crate::ui::menus::{check, item, sep};
use crate::ui::btn_icons::{Ib, IconUi};
use crate::ui::tips::RichTip;
use egui::{Context, Ui};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

/// The extensions a picture opens from in the image editor.
const OPEN_EXT: [&str; 10] = ["png", "jpg", "jpeg", "webp", "tif", "tiff", "bmp", "gif", "psd", "psb"];

// ---------------------------------------------------------------------
// File menu
// ---------------------------------------------------------------------

/// The image File menu's own rows (Finish and Cancel follow them).
pub fn file_menu(app: &mut App, ui: &mut Ui) {
    if item(ui, "pixel.file.new", "", true) {
        open_new_bitmap(app);
    }
    if item(ui, "pixel.file.open", "", true) {
        app.open_image_in_editor_dialog();
    }
    if item(ui, "pixel.file.place", "", app.pixel_edit.is_some()) {
        app.pixel_place_layer_dialog();
    }
    sep(ui);
    if item(ui, "pixel.file.save_layers", "", app.pixel_edit.is_some()) {
        app.pixel_save_layers_dialog();
    }
    if item(ui, "pixel.file.export", "", app.pixel_edit.is_some()) {
        let opts = app.settings.pixel_export.clone();
        app.dialog = crate::ui::dialogs::Dialog::PixelFiles(Box::new(FilesDialog::Export(opts)));
    }
    sep(ui);
    let open = actions_open(ui.ctx());
    if check(ui, "pixel.file.actions", "", open) {
        set_actions_open(ui.ctx(), !open);
    }
    if item(ui, "pixel.file.batch", "", !crate::files::WEB) {
        app.dialog = crate::ui::dialogs::Dialog::PixelFiles(Box::new(FilesDialog::Batch(BatchState::new(
            app.settings.pixel_export.clone(),
        ))));
    }
    sep(ui);
}

/// File > New Bitmap Image's box.
pub fn open_new_bitmap(app: &mut App) {
    app.dialog = crate::ui::dialogs::Dialog::PixelFiles(Box::new(FilesDialog::NewBitmap(NewBitmap::default())));
}

// ---------------------------------------------------------------------
// The boxes
// ---------------------------------------------------------------------

/// A new picture's size and background.
#[derive(Debug, Clone, PartialEq)]
pub struct NewBitmap {
    pub w: u32,
    pub h: u32,
    pub dpi: f32,
    /// 0 white, 1 clear, 2 the colour.
    pub background: u8,
    pub color: [u8; 4],
}

impl Default for NewBitmap {
    fn default() -> Self {
        NewBitmap {
            w: 1920,
            h: 1080,
            dpi: 96.0,
            background: 0,
            color: [255, 255, 255, 255],
        }
    }
}

/// Sizes offered in the New Bitmap box: name key, width, height, dpi.
const PRESETS: [(&str, u32, u32, f32); 7] = [
    ("pixel.new.hd", 1920, 1080, 96.0),
    ("pixel.new.uhd", 3840, 2160, 96.0),
    ("pixel.new.square", 1080, 1080, 96.0),
    ("pixel.new.story", 1080, 1920, 96.0),
    ("pixel.new.a4", 2480, 3508, 300.0),
    ("pixel.new.letter", 2550, 3300, 300.0),
    ("pixel.new.small", 800, 600, 96.0),
];

/// The files and folder a Batch box gathers (filled in by the file
/// dialogs, which may answer on a later frame).
#[derive(Debug, Clone)]
pub struct BatchState {
    pub files: Rc<RefCell<Vec<PathBuf>>>,
    pub dir: Rc<RefCell<Option<PathBuf>>>,
    pub action: usize,
    pub opts: ExportOpts,
    pub suffix: String,
    pub report: Option<String>,
}

impl PartialEq for BatchState {
    fn eq(&self, o: &Self) -> bool {
        *self.files.borrow() == *o.files.borrow()
            && *self.dir.borrow() == *o.dir.borrow()
            && self.action == o.action
            && self.opts == o.opts
    }
}

impl BatchState {
    pub fn new(opts: ExportOpts) -> Self {
        BatchState {
            files: Rc::new(RefCell::new(Vec::new())),
            dir: Rc::new(RefCell::new(None)),
            action: 0,
            opts,
            suffix: String::new(),
            report: None,
        }
    }
}

/// The boxes of the image File menu.
#[derive(Debug, Clone, PartialEq)]
pub enum FilesDialog {
    NewBitmap(NewBitmap),
    Export(ExportOpts),
    Batch(BatchState),
}

/// The settings of an export (format, quality, see-through, scale).
fn export_rows(ui: &mut Ui, o: &mut ExportOpts) {
    egui::Grid::new("pixel_export_grid").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
        ui.label(tr("pixel.export.format"));
        egui::ComboBox::from_id_salt("pixel_export_format")
            .selected_text(tr(&format!("pixel.export.f_{}", o.format)))
            .show_ui(ui, |ui| {
                for f in crate::pixel_files::EXPORT_FORMATS {
                    ui.selectable_value(&mut o.format, f.to_string(), tr(&format!("pixel.export.f_{f}")));
                }
            });
        ui.end_row();
        if matches!(o.format.as_str(), "jpg" | "webp") {
            ui.label(tr("pixel.export.quality"));
            ui.add(egui::Slider::new(&mut o.quality, 1..=100));
            ui.end_row();
        }
        if o.format == "webp" {
            ui.label("");
            ui.checkbox(&mut o.lossless, tr("pixel.export.lossless"));
            ui.end_row();
        }
        if !o.keeps_alpha() {
            ui.label(tr("pixel.export.matte"));
            ui.color_edit_button_srgb(&mut o.matte).rich_tip(tr("pixel.export.matte_tip"));
            ui.end_row();
        }
        ui.label(tr("pixel.export.scale"));
        ui.add(egui::DragValue::new(&mut o.scale).range(1.0..=1000.0).speed(1.0).suffix(" %"));
        ui.end_row();
    });
}

/// Draw the box `st`; `close` when it is done.
pub fn dialog(app: &mut App, ctx: &Context, st: &mut FilesDialog, close: &mut bool) {
    match st {
        FilesDialog::NewBitmap(nb) => {
            crate::ui::dialogs::window(ctx, tr("pixel.new.title")).show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (key, w, h, dpi) in PRESETS {
                        if ui.selectable_label(nb.w == w && nb.h == h, tr(key)).clicked() {
                            nb.w = w;
                            nb.h = h;
                            nb.dpi = dpi;
                        }
                    }
                });
                ui.separator();
                egui::Grid::new("pixel_new_grid").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                    ui.label(tr("pixel.new.width"));
                    ui.add(egui::DragValue::new(&mut nb.w).range(1..=30000).suffix(" px"));
                    ui.end_row();
                    ui.label(tr("pixel.new.height"));
                    ui.add(egui::DragValue::new(&mut nb.h).range(1..=30000).suffix(" px"));
                    ui.end_row();
                    ui.label(tr("pixel.new.resolution"));
                    ui.add(egui::DragValue::new(&mut nb.dpi).range(10.0..=2400.0).suffix(" dpi"));
                    ui.end_row();
                    ui.label(tr("pixel.new.background"));
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut nb.background, 0, tr("pixel.new.white"));
                        ui.radio_value(&mut nb.background, 1, tr("pixel.new.clear"));
                        ui.radio_value(&mut nb.background, 2, tr("pixel.new.color"));
                        if nb.background == 2 {
                            let mut c = egui::Color32::from_rgba_unmultiplied(nb.color[0], nb.color[1], nb.color[2], 255);
                            if ui.color_edit_button_srgba(&mut c).changed() {
                                nb.color = c.to_srgba_unmultiplied();
                            }
                        }
                    });
                    ui.end_row();
                });
                let mm = |px: u32| px as f32 / nb.dpi.max(1.0) * 25.4;
                ui.label(
                    egui::RichText::new(trf(
                        "pixel.new.print_size",
                        &[("w", &format!("{:.1}", mm(nb.w))), ("h", &format!("{:.1}", mm(nb.h)))],
                    ))
                    .color(crate::theme::Tokens::text_dim()),
                );
                if crate::ui::dialogs::ok_cancel(ui, close) {
                    let bg = match nb.background {
                        0 => [255, 255, 255, 255],
                        1 => [0, 0, 0, 0],
                        _ => nb.color,
                    };
                    let (w, h, dpi) = (nb.w, nb.h, nb.dpi as f64);
                    *close = true;
                    app.new_bitmap_document(w, h, dpi, bg);
                }
            });
        }
        FilesDialog::Export(o) => {
            crate::ui::dialogs::window(ctx, tr("pixel.export.title")).show(ctx, |ui| {
                export_rows(ui, o);
                if let Some(pe) = app.pixel_edit.as_ref() {
                    let (w, h) = pe.pi.img.dimensions();
                    let s = o.scale / 100.0;
                    ui.label(
                        egui::RichText::new(format!(
                            "{} \u{d7} {} px",
                            ((w as f32 * s).round() as u32).max(1),
                            ((h as f32 * s).round() as u32).max(1)
                        ))
                        .color(crate::theme::Tokens::text_dim()),
                    );
                }
                if crate::ui::dialogs::ok_cancel(ui, close) {
                    *close = true;
                    app.settings.pixel_export = o.clone();
                    app.settings.save();
                    app.pixel_export_dialog(o.clone());
                }
            });
        }
        FilesDialog::Batch(b) => batch_dialog(app, ctx, b, close),
    }
}

fn batch_dialog(app: &mut App, ctx: &Context, b: &mut BatchState, close: &mut bool) {
    crate::ui::dialogs::window(ctx, tr("pixel.batch.title")).show(ctx, |ui| {
        ui.set_min_width(380.0);
        let n = b.files.borrow().len();
        ui.horizontal(|ui| {
            ui.label(trf("pixel.batch.files", &[("n", &n.to_string())]));
            if ui.ibutton("pixel.batch.add").clicked() {
                let list = b.files.clone();
                crate::files::Dialog::new()
                    .add_filter(tr("file.images"), &OPEN_EXT)
                    .pick_files(app, move |_, paths| list.borrow_mut().extend(paths));
            }
            if ui.add_enabled(n > 0, Ib::new("pixel.batch.clear")).clicked() {
                b.files.borrow_mut().clear();
            }
        });
        egui::ScrollArea::vertical().max_height(110.0).show(ui, |ui| {
            for f in b.files.borrow().iter() {
                let name = f.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                ui.label(egui::RichText::new(name).small());
            }
        });
        ui.separator();
        let actions = &app.settings.pixel_actions;
        ui.horizontal(|ui| {
            ui.label(tr("pixel.batch.action"));
            let shown = actions.get(b.action).map(|a| a.name.clone()).unwrap_or_else(|| tr("pixel.batch.no_action"));
            egui::ComboBox::from_id_salt("pixel_batch_action").selected_text(shown).show_ui(ui, |ui| {
                ui.selectable_value(&mut b.action, usize::MAX, tr("pixel.batch.no_action"));
                for (i, a) in actions.iter().enumerate() {
                    ui.selectable_value(&mut b.action, i, a.name.clone());
                }
            });
        });
        ui.horizontal(|ui| {
            ui.label(tr("pixel.batch.folder"));
            let dir = b.dir.borrow().clone();
            ui.label(
                egui::RichText::new(dir.map(|d| d.display().to_string()).unwrap_or_else(|| tr("pixel.batch.no_folder")))
                    .color(crate::theme::Tokens::text_dim()),
            );
            if ui.ibutton("pixel.batch.choose").clicked() {
                let slot = b.dir.clone();
                crate::files::Dialog::new().choose(app, 2, move |_, p| {
                    if p.is_some() {
                        *slot.borrow_mut() = p;
                    }
                });
            }
        });
        ui.horizontal(|ui| {
            ui.label(tr("pixel.batch.suffix"));
            ui.add(egui::TextEdit::singleline(&mut b.suffix).desired_width(90.0));
        });
        export_rows(ui, &mut b.opts);
        if let Some(r) = &b.report {
            ui.label(egui::RichText::new(r).color(crate::theme::Tokens::text_dim()));
        }
        let dir = b.dir.borrow().clone();
        let ready = n > 0 && dir.is_some();
        ui.horizontal(|ui| {
            if ui.add_enabled(ready, Ib::new("pixel.batch.run")).clicked() {
                let steps = app.settings.pixel_actions.get(b.action).map(|a| a.steps.clone()).unwrap_or_default();
                let files = b.files.borrow().clone();
                if let Some(dir) = dir {
                    let rep = crate::pixel_actions::run_batch(&files, &steps, &b.opts, &dir, &b.suffix);
                    let mut text = trf("pixel.batch.done", &[("n", &rep.written.len().to_string())]);
                    for (f, e) in rep.failed.iter().take(5) {
                        text.push_str(&format!(
                            "\n{}: {e}",
                            f.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
                        ));
                    }
                    app.status = text.lines().next().unwrap_or_default().to_string();
                    b.report = Some(text);
                    app.settings.pixel_export = b.opts.clone();
                    app.settings.save();
                }
            }
            if ui.button(tr("dialog.close")).clicked() {
                *close = true;
            }
        });
    });
}

// ---------------------------------------------------------------------
// Actions window
// ---------------------------------------------------------------------

fn actions_id() -> egui::Id {
    egui::Id::new("pixel_actions_window")
}

/// The Actions window shows.
pub fn actions_open(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(actions_id())).unwrap_or(false)
}

pub fn set_actions_open(ctx: &Context, on: bool) {
    ctx.data_mut(|d| d.insert_temp(actions_id(), on));
}

/// The Actions window (while the image editing mode is open): the
/// recorded actions, recording, playing, renaming and deleting them.
pub fn actions_window(app: &mut App, ctx: &Context) {
    if !actions_open(ctx) || app.pixel_edit.is_none() {
        return;
    }
    let sel_id = egui::Id::new("pixel_actions_picked");
    let mut picked: usize = ctx.data(|d| d.get_temp(sel_id)).unwrap_or(0);
    let mut open = true;
    egui::Window::new(tr("pixel.actions.title"))
        .id(actions_id().with("win"))
        .open(&mut open)
        .resizable(true)
        .default_width(260.0)
        .show(ctx, |ui| {
            let recording = crate::pixel_actions::is_recording();
            ui.horizontal(|ui| {
                if recording {
                    if ui
                        .button(egui::RichText::new(format!("\u{25a0} {}", tr("pixel.actions.stop"))).color(egui::Color32::from_rgb(0xD8, 0x30, 0x30)))
                        .rich_tip(tr("pixel.actions.stop_tip"))
                        .clicked()
                    {
                        if let Some(steps) = crate::pixel_actions::stop_recording() {
                            if !steps.is_empty() {
                                let n = app.settings.pixel_actions.len() + 1;
                                app.settings.pixel_actions.push(crate::pixel_actions::PixelAction {
                                    name: trf("pixel.actions.name_n", &[("n", &n.to_string())]),
                                    steps,
                                });
                                picked = app.settings.pixel_actions.len() - 1;
                                app.settings.save();
                            }
                        }
                    }
                    ui.label(trf("pixel.actions.recording", &[("n", &crate::pixel_actions::recorded_len().to_string())]));
                } else if ui
                    .ibutton("pixel.actions.record")
                    .rich_tip(tr("pixel.actions.record_tip"))
                    .clicked()
                {
                    crate::pixel_actions::start_recording();
                }
            });
            ui.separator();
            let n = app.settings.pixel_actions.len();
            if n == 0 {
                ui.label(egui::RichText::new(tr("pixel.actions.none")).color(crate::theme::Tokens::text_dim()));
            }
            picked = picked.min(n.saturating_sub(1));
            egui::ScrollArea::vertical().max_height(160.0).show(ui, |ui| {
                for (i, a) in app.settings.pixel_actions.iter().enumerate() {
                    if ui.selectable_label(i == picked, &a.name).clicked() {
                        picked = i;
                    }
                }
            });
            if n > 0 {
                let mut changed = false;
                let mut delete = false;
                let mut play = false;
                if let Some(a) = app.settings.pixel_actions.get_mut(picked) {
                    ui.horizontal(|ui| {
                        ui.label(tr("pixel.actions.rename"));
                        changed |= ui.text_edit_singleline(&mut a.name).lost_focus();
                    });
                    ui.label(egui::RichText::new(tr("pixel.actions.steps")).strong());
                    let mut remove = None;
                    for (k, s) in a.steps.iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.label(format!("{}. {}", k + 1, s.label()));
                            if ui.small_button("\u{d7}").rich_tip(tr("pixel.actions.remove_step")).clicked() {
                                remove = Some(k);
                            }
                        });
                    }
                    if let Some(k) = remove {
                        a.steps.remove(k);
                        changed = true;
                    }
                    ui.horizontal(|ui| {
                        play = ui
                            .add_enabled(!recording && !a.steps.is_empty(), egui::Button::new(format!("\u{25b6} {}", tr("pixel.actions.play"))))
                            .rich_tip(tr("pixel.actions.play_tip"))
                            .clicked();
                        delete = ui.ibutton("pixel.actions.delete").clicked();
                    });
                }
                if play {
                    let steps = app.settings.pixel_actions[picked].steps.clone();
                    app.pixel_play_steps(&steps);
                }
                if delete {
                    app.settings.pixel_actions.remove(picked);
                    changed = true;
                }
                if changed {
                    app.settings.save();
                }
            }
        });
    if !open {
        set_actions_open(ctx, false);
    }
    ctx.data_mut(|d| d.insert_temp(sel_id, picked));
}

// ---------------------------------------------------------------------
// Property bar: Transform and Crop
// ---------------------------------------------------------------------

/// The Transform and Crop tools' settings and their Apply and Cancel.
pub fn quad_options(ui: &mut Ui, pe: &mut crate::pixel_edit_app::PixelEdit) {
    let crop = pe.tool == crate::pixel_edit::PixelTool::Crop;
    if crop {
        let (w, h) = pe.pi.img.dimensions();
        let before = pe.quad_opts.ratio;
        egui::ComboBox::from_id_salt("pixel_crop_ratio")
            .selected_text(pe.quad_opts.ratio.label())
            .show_ui(ui, |ui| {
                for r in CropRatio::OFFERED {
                    ui.selectable_value(&mut pe.quad_opts.ratio, r, r.label());
                }
            })
            .response
            .rich_tip(tr("pixel.crop.ratio_tip"));
        if pe.quad_opts.ratio != before {
            if let (Some(a), Some(q)) = (pe.quad_opts.ratio.aspect(w, h), pe.quad.as_mut()) {
                q.quad = crate::pixel_quad::snap_box(crate::pixel_quad::fit_aspect(q.quad, a));
            }
        }
        ui.checkbox(&mut pe.quad_opts.crop_perspective, tr("pixel.crop.perspective"))
            .rich_tip(tr("pixel.crop.perspective_tip"));
        if let Some(q) = pe.quad.as_ref() {
            let (cw, ch) = crate::pixel_quad::crop_size(&q.quad);
            ui.label(format!("{cw} \u{d7} {ch} px"));
        }
    } else {
        for m in QuadMode::ALL {
            if ui
                .selectable_label(pe.quad_opts.mode == m, tr(m.key()))
                .rich_tip(tr(&format!("{}_tip", m.key())))
                .clicked()
            {
                pe.quad_opts.mode = m;
            }
        }
    }
    ui.separator();
    let pending = pe.quad.is_some();
    if ui
        .add_enabled(pending, egui::Button::new(format!("\u{2714} {}", tr("pixel.xf.apply"))))
        .rich_tip(tr("pixel.xf.apply_tip"))
        .clicked()
    {
        pe.apply_quad();
    }
    if ui
        .add_enabled(pending, Ib::new("pixel.xf.cancel"))
        .rich_tip(tr("pixel.xf.cancel_tip"))
        .clicked()
    {
        pe.cancel_quad();
    }
    ui.label(
        egui::RichText::new(tr(if crop { "pixel.crop.keys" } else { "pixel.xf.keys" }))
            .small()
            .color(crate::theme::Tokens::text_dim()),
    );
}

// ---------------------------------------------------------------------
// Text layers: curve and warp
// ---------------------------------------------------------------------

/// A text layer's curve and warp on the Text tool's property bar.
pub fn text_shape_options(ui: &mut Ui, t: &mut crate::pixel_text::PixelText) {
    use crate::pixel_text::TextWarp;
    use tracedraw_core::CurvePreset;
    ui.separator();
    egui::ComboBox::from_id_salt("pixel_text_curve")
        .selected_text(tr(crate::text_curve::preset_key(t.curve)))
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut t.curve, None, tr(crate::text_curve::preset_key(None)));
            for k in CurvePreset::ALL {
                ui.selectable_value(&mut t.curve, Some(k), tr(crate::text_curve::preset_key(Some(k))));
            }
        })
        .response
        .rich_tip(tr("pixel.text.curve_tip"));
    egui::ComboBox::from_id_salt("pixel_text_warp")
        .selected_text(tr(t.warp.key()))
        .show_ui(ui, |ui| {
            for w in TextWarp::ALL {
                ui.selectable_value(&mut t.warp, w, tr(w.key()));
            }
        })
        .response
        .rich_tip(tr("pixel.text.warp_tip"));
    if t.warp != TextWarp::None {
        ui.add(egui::DragValue::new(&mut t.bend).range(-100.0..=100.0).speed(1.0).suffix(" %"))
            .rich_tip(tr("pixel.text.bend_tip"));
    }
}

// ---------------------------------------------------------------------
// Fill layers
// ---------------------------------------------------------------------

/// The Layers panel's fill layers: a button for a new one, and the
/// settings of the one in use.
pub fn fill_section(ui: &mut Ui, pe: &mut crate::pixel_edit_app::PixelEdit) {
    use crate::pixel_fill::{FillKind, FillLayer, Pattern};
    let mut new_kind = None;
    ui.imenu_button("pixel.fill.new", |ui| {
        for k in FillKind::ALL {
            if ui.button(tr(k.key())).clicked() {
                new_kind = Some(k);
                ui.close();
            }
        }
    })
    .response
    .rich_tip(tr("pixel.fill.new_tip"));
    if let Some(kind) = new_kind {
        let mut f = FillLayer {
            kind,
            ..FillLayer::default()
        };
        if kind != FillKind::Solid {
            f.color = [0, 0, 0, 255];
            f.color2 = [255, 255, 255, 255];
        } else {
            f.color = pe.opts.color;
        }
        let name = format!("{} {}", tr("pixel.fill.layer"), pe.pi.layers.len() + 1);
        pe.apply_all(true, |pi| {
            let (w, h) = pi.img.dimensions();
            pi.add_layer(name);
            let i = pi.active;
            pi.layers.get_mut(i)?.fill = Some(f);
            pi.img = f.render(w, h);
            Some([0, 0, w, h])
        });
    }
    let i = pe.pi.active;
    let Some(had) = pe.pi.layers.get(i).and_then(|l| l.fill) else {
        return;
    };
    let mut f = had;
    egui::Frame::new()
        .inner_margin(egui::Margin { left: 4, right: 0, top: 4, bottom: 4 })
        .show(ui, |ui| {
            ui.label(egui::RichText::new(tr("pixel.fill.settings")).strong());
            ui.horizontal(|ui| {
                for k in FillKind::ALL {
                    ui.radio_value(&mut f.kind, k, tr(k.key()));
                }
            });
            let col = |ui: &mut Ui, c: &mut [u8; 4], key: &str| {
                ui.horizontal(|ui| {
                    ui.label(tr(key));
                    let mut v = egui::Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3]);
                    if egui::color_picker::color_edit_button_srgba(ui, &mut v, egui::color_picker::Alpha::OnlyBlend).changed() {
                        *c = v.to_srgba_unmultiplied();
                    }
                });
            };
            match f.kind {
                FillKind::Solid => col(ui, &mut f.color, "pixel.opt.color"),
                FillKind::Gradient => {
                    col(ui, &mut f.color, "pixel.fill.from");
                    col(ui, &mut f.color2, "pixel.fill.to");
                    ui.add(egui::Slider::new(&mut f.angle, -180.0..=180.0).suffix("\u{b0}").text(tr("pixel.style.angle")));
                    ui.checkbox(&mut f.radial, tr("pixel.fill.radial"));
                    ui.add(egui::Slider::new(&mut f.scale, 0.1..=2.0).text(tr("pixel.fill.length")));
                }
                FillKind::Pattern => {
                    egui::ComboBox::from_id_salt("pixel_fill_pattern")
                        .selected_text(tr(f.pattern.key()))
                        .show_ui(ui, |ui| {
                            for p in Pattern::ALL {
                                ui.selectable_value(&mut f.pattern, p, tr(p.key()));
                            }
                        });
                    col(ui, &mut f.color, "pixel.fill.from");
                    col(ui, &mut f.color2, "pixel.fill.to");
                    ui.add(egui::Slider::new(&mut f.scale, 0.25..=16.0).text(tr("pixel.fill.cell")));
                    ui.add(egui::Slider::new(&mut f.angle, -180.0..=180.0).suffix("\u{b0}").text(tr("pixel.style.angle")));
                }
            }
        });
    let held = ui.input(|inp| inp.pointer.any_down());
    if f != had {
        if !pe.style_drag {
            pe.remember();
        }
        if let Some(l) = pe.pi.layers.get_mut(i) {
            l.fill = Some(f);
        }
        pe.render_fill_layer(i);
        pe.changed = true;
        pe.style_drag = held;
    }
}

// ---------------------------------------------------------------------
// The App side
// ---------------------------------------------------------------------

impl App {
    /// File > New Bitmap Image: a new drawing whose page is a picture `w`
    /// by `h` at `dpi` filled with `bg`, opened in the image editor.
    pub fn new_bitmap_document(&mut self, w: u32, h: u32, dpi: f64, bg: [u8; 4]) -> bool {
        let img = image::RgbaImage::from_pixel(w.max(1), h.max(1), image::Rgba(bg));
        let name = self.next_untitled_name();
        self.open_picture_document(img, name, dpi)
    }

    /// A new drawing of one page the size of `img` at `dpi`, holding it,
    /// opened in the image editor.
    fn open_picture_document(&mut self, img: image::RgbaImage, name: String, dpi: f64) -> bool {
        let dpi = if dpi.is_finite() && dpi >= 1.0 { dpi } else { 96.0 };
        let (w, h) = img.dimensions();
        let mut doc = self.settings.new_document.build(name.clone());
        if let Some(p) = doc.pages.first_mut() {
            p.size = tracedraw_core::geometry::Size::new(w as f64 * 25.4 / dpi, h as f64 * 25.4 / dpi);
        }
        self.open_document(doc, None);
        let Some(id) = self.place_image_at(img, Some(name), Some((dpi, dpi))) else {
            return false;
        };
        self.edit_bitmap_inside(id)
    }

    /// File > Open in the image editor: a picture chosen.
    pub fn open_image_in_editor_dialog(&mut self) {
        crate::files::Dialog::new()
            .add_filter(tr("file.images"), &OPEN_EXT)
            .pick_file(self, |app, p| {
                app.open_image_in_editor(&p);
            });
    }

    /// The picture at `path` in a drawing of its own, opened in the image
    /// editor with its layers when it has them (a layered .psd or .tif).
    pub fn open_image_in_editor(&mut self, path: &std::path::Path) -> bool {
        let bytes = match crate::files::read(path) {
            Ok(b) => b,
            Err(e) => {
                self.status = trf("status.could_not_read", &[("p", &path.display().to_string()), ("e", &e.to_string())]);
                return false;
            }
        };
        let Some(pi) = crate::pixel_files::open_layered(&bytes) else {
            self.status = trf("status.could_not_read", &[("p", &path.display().to_string()), ("e", &tr("pixel.batch.unreadable"))]);
            return false;
        };
        let dpi = crate::image_dpi::resolution(&bytes).map(|d| d.0).unwrap_or(96.0);
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let layered = pi.layers.len() > 1;
        if !self.open_picture_document(pi.composite(), name, dpi) {
            return false;
        }
        if layered {
            if let Some(pe) = self.pixel_edit.as_mut() {
                if pe.pi.img.dimensions() == pi.img.dimensions() {
                    pe.pi = pi;
                    pe.changed = true;
                    pe.view.borrow_mut().full = true;
                    pe.bump();
                }
            }
        }
        true
    }

    /// File > Place as Layer: a picture chosen put on a new layer over
    /// the one in use, in the middle (made smaller when it is larger than
    /// the picture).
    pub fn pixel_place_layer_dialog(&mut self) {
        crate::files::Dialog::new()
            .add_filter(tr("file.images"), &OPEN_EXT)
            .pick_file(self, |app, p| {
                let read = crate::files::read(&p).ok().and_then(|b| crate::pixel_files::open_layered(&b));
                let Some(src) = read else {
                    app.status = trf("status.could_not_read", &[("p", &p.display().to_string()), ("e", &tr("pixel.batch.unreadable"))]);
                    return;
                };
                let name = p.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                app.pixel_place_layer(src.composite(), name);
            });
    }

    /// `img` on a new layer named `name` over the one in use, in the
    /// middle, made smaller to fit when it is larger; one undo step.
    pub fn pixel_place_layer(&mut self, img: image::RgbaImage, name: String) -> bool {
        let Some(pe) = self.pixel_edit.as_mut() else {
            return false;
        };
        let (w, h) = pe.pi.img.dimensions();
        let (iw, ih) = img.dimensions();
        let s = (w as f32 / iw.max(1) as f32).min(h as f32 / ih.max(1) as f32).min(1.0);
        let img = if s < 1.0 {
            image::imageops::resize(
                &img,
                ((iw as f32 * s).round() as u32).max(1),
                ((ih as f32 * s).round() as u32).max(1),
                image::imageops::FilterType::Lanczos3,
            )
        } else {
            img
        };
        let mut layer = image::RgbaImage::new(w, h);
        let (x, y) = ((w as i64 - img.width() as i64) / 2, (h as i64 - img.height() as i64) / 2);
        image::imageops::overlay(&mut layer, &img, x, y);
        pe.apply_all(true, |pi| {
            pi.insert_layer(name, layer);
            Some([0, 0, w, h])
        })
    }

    /// The picture's resolution, dots per inch, as placed on the page.
    pub fn pixel_dpi(&self) -> f64 {
        self.pixel_edit
            .as_ref()
            .map(|pe| pe.size_px.0 as f64 / (pe.rect.width() / 25.4).max(1e-6))
            .filter(|d| d.is_finite() && *d > 0.0)
            .unwrap_or(96.0)
    }

    /// A name for files of the picture being edited.
    fn pixel_file_name(&self) -> String {
        self.pixel_edit
            .as_ref()
            .and_then(|pe| self.doc().find_shape(pe.shape))
            .and_then(|s| s.name.clone())
            .map(|n| n.rsplit_once('.').map(|(a, _)| a.to_string()).unwrap_or(n))
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| tr("pixel.file.default_name"))
    }

    /// File > Save with Layers: a .psd (or .tif) of the picture with its
    /// layers.
    pub fn pixel_save_layers_dialog(&mut self) {
        let name = format!("{}.psd", self.pixel_file_name());
        crate::files::Dialog::new()
            .add_filter("Layered picture (*.psd)", &["psd"])
            .add_filter(tr("pixel.file.layered_tiff"), &["tif", "tiff"])
            .set_file_name(name)
            .save_file(self, |app, path| {
                let Some(pe) = app.pixel_edit.as_ref() else {
                    return;
                };
                let dpi = app.pixel_dpi();
                let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
                let bytes = if ext == "tif" || ext == "tiff" {
                    crate::pixel_files::write_layered_tiff(&pe.pi, dpi)
                } else {
                    Ok(crate::pixel_files::write_psd(&pe.pi, dpi))
                };
                match bytes.and_then(|b| crate::files::write(&path, b).map_err(|e| e.to_string())) {
                    Ok(()) => app.status = trf("pixel.file.saved", &[("p", &path.display().to_string())]),
                    Err(e) => app.status = e,
                }
            });
    }

    /// The picture as seen, encoded with `o`.
    pub fn pixel_export_bytes(&self, o: &ExportOpts) -> Result<Vec<u8>, String> {
        let pe = self.pixel_edit.as_ref().ok_or("no picture")?;
        crate::pixel_files::export(&pe.pi.composite(), o, self.pixel_dpi())
    }

    /// File > Export Image: where to save it, then the file written.
    pub fn pixel_export_dialog(&mut self, o: ExportOpts) {
        let bytes = match self.pixel_export_bytes(&o) {
            Ok(b) => b,
            Err(e) => {
                self.status = e;
                return;
            }
        };
        let name = format!("{}.{}", self.pixel_file_name(), o.format);
        crate::files::Dialog::new()
            .add_filter(tr(&format!("pixel.export.f_{}", o.format)), &[o.format.as_str()])
            .set_file_name(name)
            .save_bytes(self, bytes);
    }

    /// An action's steps run on the picture being edited, one undo step.
    pub fn pixel_play_steps(&mut self, steps: &[crate::pixel_actions::Step]) -> bool {
        let Some(pe) = self.pixel_edit.as_mut() else {
            return false;
        };
        let size = pe.pi.img.dimensions();
        let ok = pe.apply_all(true, |pi| crate::pixel_actions::run_all(pi, steps));
        if ok && pe.pi.img.dimensions() != size {
            let (w, h) = pe.pi.img.dimensions();
            let area = pe.ws_area;
            pe.ws.fit(area, w, h, false);
        }
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_bitmap_opens_in_the_image_editor_at_its_size() {
        let mut app = App::headless();
        assert!(app.new_bitmap_document(300, 200, 150.0, [0, 0, 0, 0]));
        let pe = app.pixel_edit.as_ref().expect("in the editor");
        assert_eq!(pe.pi.img.dimensions(), (300, 200));
        assert_eq!(pe.pi.img.get_pixel(5, 5)[3], 0);
        assert!((app.pixel_dpi() - 150.0).abs() < 0.5, "{}", app.pixel_dpi());
        let page = app.doc().pages[0].size;
        assert!((page.width - 300.0 / 150.0 * 25.4).abs() < 0.01);
    }

    #[test]
    fn a_layered_file_opens_with_its_layers_and_a_picture_is_placed_as_a_layer() {
        let dir = std::env::temp_dir().join(format!("td_open_layers_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut pi = crate::pixel_edit::PixelImage::new(image::RgbaImage::from_pixel(20, 10, image::Rgba([0, 0, 255, 255])));
        pi.insert_layer("Top", image::RgbaImage::from_pixel(20, 10, image::Rgba([255, 0, 0, 128])));
        let path = dir.join("two.psd");
        std::fs::write(&path, crate::pixel_files::write_psd(&pi, 72.0)).unwrap();
        let mut app = App::headless();
        assert!(app.open_image_in_editor(&path));
        let pe = app.pixel_edit.as_ref().unwrap();
        assert_eq!(pe.pi.layers.len(), 2);
        assert_eq!(pe.pi.layers[1].name, "Top");
        // A big picture placed is made to fit, on a layer of its own.
        assert!(app.pixel_place_layer(image::RgbaImage::from_pixel(40, 40, image::Rgba([0, 255, 0, 255])), "Green".into()));
        let pe = app.pixel_edit.as_ref().unwrap();
        assert_eq!(pe.pi.layers.len(), 3);
        assert_eq!(pe.pi.img.get_pixel(10, 5).0, [0, 255, 0, 255]);
        assert_eq!(pe.pi.img.get_pixel(1, 5)[3], 0, "10 wide, centred");
        // Exported as seen.
        let png = app.pixel_export_bytes(&ExportOpts::default()).unwrap();
        assert_eq!(image::load_from_memory(&png).unwrap().width(), 20);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn transform_and_crop_tools_apply_as_one_step() {
        let mut app = App::headless();
        assert!(app.new_bitmap_document(40, 20, 96.0, [0, 0, 255, 255]));
        let pe = app.pixel_edit.as_mut().unwrap();
        pe.tool = crate::pixel_edit::PixelTool::Crop;
        pe.start_quad(true);
        pe.quad.as_mut().unwrap().quad = crate::pixel_quad::box_corners([5, 5, 25, 15]);
        pe.apply_quad();
        assert_eq!(pe.pi.img.dimensions(), (20, 10));
        assert!(pe.history.can_undo());
        pe.undo();
        assert_eq!(pe.pi.img.dimensions(), (40, 20));
        // Transform: the layer's pixels scaled into half the box.
        pe.tool = crate::pixel_edit::PixelTool::Transform;
        pe.start_quad(false);
        pe.quad.as_mut().unwrap().quad = crate::pixel_quad::box_corners([0, 0, 20, 10]);
        pe.refresh_quad();
        assert!(pe.preview.is_some());
        pe.apply_quad();
        assert!(pe.preview.is_none());
        assert_eq!(pe.pi.img.get_pixel(5, 5).0, [0, 0, 255, 255]);
        assert_eq!(pe.pi.img.get_pixel(30, 15)[3], 0);
        // Another tool taken leaves a crop box off.
        pe.tool = crate::pixel_edit::PixelTool::Crop;
        pe.start_quad(true);
        pe.tool = crate::pixel_edit::PixelTool::Brush;
        pe.leave_quad_for_other_tool();
        assert!(pe.quad.is_none());
    }

    #[test]
    fn a_fill_layer_follows_its_settings_and_actions_play_on_the_picture() {
        let mut app = App::headless();
        assert!(app.new_bitmap_document(10, 10, 96.0, [255, 255, 255, 255]));
        let pe = app.pixel_edit.as_mut().unwrap();
        let f = crate::pixel_fill::FillLayer {
            color: [255, 0, 0, 255],
            ..Default::default()
        };
        pe.apply_all(true, |pi| {
            pi.add_layer("Fill".to_string());
            let i = pi.active;
            pi.layers[i].fill = Some(f);
            pi.img = f.render(10, 10);
            Some([0, 0, 10, 10])
        });
        let i = pe.pi.active;
        pe.pi.layers[i].fill = Some(crate::pixel_fill::FillLayer {
            color: [0, 255, 0, 255],
            ..f
        });
        pe.render_fill_layer(i);
        assert_eq!(pe.pi.img.get_pixel(3, 3).0, [0, 255, 0, 255]);
        // Cropped, it is drawn again at the new size.
        pe.start_quad(true);
        pe.quad.as_mut().unwrap().quad = crate::pixel_quad::box_corners([0, 0, 5, 5]);
        pe.apply_quad();
        assert_eq!(pe.pi.img.dimensions(), (5, 5));
        let steps = vec![crate::pixel_actions::Step::Cmd("TurnRight".into())];
        app.settings.pixel_actions.push(crate::pixel_actions::PixelAction {
            name: "Turn".into(),
            steps: steps.clone(),
        });
        assert!(app.pixel_play_steps(&steps));
    }
}
