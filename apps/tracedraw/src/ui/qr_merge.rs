use super::dialogs::{window, Dialog};
use crate::{
    app::App,
    files,
    i18n::tr,
    qr_merge::{self, Layout},
};
use egui::{Context, Slider, Ui};
use std::{path::Path, sync::Arc};

#[derive(Default, Clone)]
pub struct State {
    layout: Layout,
    texts: [String; 2],
    failed: [bool; 3],
    targets: [Option<egui::Rect>; 3],
    preview: Option<egui::TextureHandle>,
    dirty: bool,
    error: bool,
}
impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QrMerge").finish_non_exhaustive()
    }
}
impl PartialEq for State {
    fn eq(&self, other: &Self) -> bool {
        self.layout == other.layout && self.texts == other.texts && self.failed == other.failed
    }
}

impl State {
    pub fn target(&self, pos: egui::Pos2) -> Option<usize> {
        self.targets
            .iter()
            .position(|r| r.is_some_and(|rect| rect.contains(pos)))
    }
    pub fn load(&mut self, index: usize, path: &Path) {
        let img = files::read(path)
            .ok()
            .and_then(|bytes| files::decode_picture_within(&bytes, 64 * 1024 * 1024).ok())
            .filter(|img| img.width().saturating_mul(img.height()) <= 16 * 1024 * 1024);
        if index == 2 {
            self.layout.photo = img.map(|p| Arc::new(p.into_rgba8()));
            self.failed[index] = self.layout.photo.is_none();
        } else {
            self.texts[index] = img.and_then(qr_merge::decode).unwrap_or_default();
            self.failed[index] = self.texts[index].is_empty();
        }
        self.dirty = true;
    }
    fn input(&mut self, ui: &mut Ui, idx: usize, key: &str, app: &mut App) {
        let button = ui.button(tr(key)).on_hover_text(tr("qr_merge.scan"));
        self.targets[idx] = Some(button.rect.intersect(ui.clip_rect()));
        if button.clicked() {
            files::Dialog::new()
                .add_filter(
                    tr("menu.bitmaps"),
                    &["png", "jpg", "jpeg", "webp", "bmp", "gif", "tif", "tiff"],
                )
                .pick_file(app, move |app, path| {
                    if let Dialog::QrMerge(st) = &mut app.dialog {
                        st.load(idx, &path);
                    }
                });
        }
        if self.failed[idx] {
            ui.colored_label(
                ui.visuals().error_fg_color,
                tr(if idx == 2 {
                    "qr_merge.error"
                } else {
                    "qr.validate_not_found"
                }),
            );
        }
        if idx < 2 && !self.texts[idx].is_empty() {
            ui.add(egui::Label::new(self.texts[idx].as_str()).truncate())
                .on_hover_text(self.texts[idx].as_str());
        }
    }
}

fn choices(ui: &mut Ui, value: &mut bool, a: &str, b: &str) {
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(value, false, tr(a))
            .on_hover_text(tr(a));
        ui.selectable_value(value, true, tr(b)).on_hover_text(tr(b));
    });
}
fn controls(ui: &mut Ui, l: &mut Layout) {
    let mut power = l.power;
    if ui
        .add(
            Slider::new(&mut power, 6..=12)
                .text(tr("fxp.size"))
                .custom_formatter(|p, _| format!("{} px", 1u32 << (p as u32).clamp(6, 12))),
        )
        .on_hover_text(tr("fxp.size"))
        .changed()
    {
        l.resize(power);
    }
    ui.horizontal_wrapped(|ui| {
        ui.label(tr("perspective.top"));
        ui.selectable_value(&mut l.top, 0, tr("qr_merge.ali"))
            .on_hover_text(tr("qr_merge.ali"));
        ui.selectable_value(&mut l.top, 1, tr("qr_merge.wx"))
            .on_hover_text(tr("qr_merge.wx"));
    });
    ui.add(
        Slider::new(&mut l.margin, 0.0..=4.0)
            .step_by(0.5)
            .text(tr("qr.margin")),
    )
    .on_hover_text(tr("qr.margin"));
    choices(ui, &mut l.center, "fxp.corner", "snap.center");
    if l.center {
        ui.add(
            Slider::new(&mut l.scale, 25..=65)
                .suffix("%")
                .text(tr("fxp.scale")),
        )
        .on_hover_text(tr("fxp.scale"));
        ui.add(
            Slider::new(&mut l.border, 0..=12)
                .suffix(" px")
                .text(tr("qr.frame_border")),
        )
        .on_hover_text(tr("qr.frame_border"));
        ui.add(
            Slider::new(&mut l.radius, 0..=20)
                .suffix(" px")
                .text(tr("fxp.radius")),
        )
        .on_hover_text(tr("fxp.radius"));
    } else {
        let half = 1 << (l.power - 1);
        ui.add(Slider::new(&mut l.x, 0..=half).text("X").suffix(" px"))
            .on_hover_text(tr("fxp.horizontal"));
        ui.add(Slider::new(&mut l.y, 0..=half).text("Y").suffix(" px"))
            .on_hover_text(tr("fxp.vertical"));
        ui.add(
            Slider::new(&mut l.rotation, 0..=360)
                .step_by(90.0)
                .suffix("°")
                .text(tr("fxp.rotation")),
        )
        .on_hover_text(tr("fxp.rotation"));
        choices(ui, &mut l.vertical, "fxp.horizontal", "fxp.vertical");
        choices(ui, &mut l.outside, "qr_merge.out", "qr_merge.in");
        ui.add(
            Slider::new(&mut l.clear, 0..=100)
                .step_by(10.0)
                .suffix("%")
                .text(tr("docker.clear")),
        )
        .on_hover_text(tr("docker.clear"));
    }
    ui.separator();
    ui.checkbox(&mut l.background, tr("docker.background"))
        .on_hover_text(tr("docker.background"));
    if !l.background {
        return;
    }
    ui.checkbox(&mut l.custom, tr("toolbar.custom"))
        .on_hover_text(tr("toolbar.custom"));
    if l.custom {
        ui.add(
            Slider::new(&mut l.zoom, 50..=200)
                .suffix("%")
                .text(tr("fxp.scale")),
        )
        .on_hover_text(tr("fxp.scale"));
        ui.add(
            Slider::new(&mut l.opacity, 0..=100)
                .suffix("%")
                .text(tr("fxp.opacity")),
        )
        .on_hover_text(tr("fxp.opacity"));
    } else {
        ui.add(
            Slider::new(&mut l.sides, 0..=100)
                .suffix("%")
                .text(tr("fxp.horizontal")),
        )
        .on_hover_text(tr("fxp.horizontal"));
        ui.add(
            Slider::new(&mut l.above, 0..=100)
                .suffix("%")
                .text(tr("palette.edge_top")),
        )
        .on_hover_text(tr("palette.edge_top"));
        ui.add(
            Slider::new(&mut l.below, 0..=100)
                .suffix("%")
                .text(tr("palette.edge_bottom")),
        )
        .on_hover_text(tr("palette.edge_bottom"));
        ui.horizontal(|ui| {
            ui.color_edit_button_srgb(&mut l.left)
                .on_hover_text(tr("palette.edge_left"));
            ui.color_edit_button_srgb(&mut l.right)
                .on_hover_text(tr("palette.edge_right"));
            ui.checkbox(&mut l.gradient, tr("docker.fill_fountain"))
                .on_hover_text(tr("docker.fill_fountain"));
        });
        ui.horizontal(|ui| {
            ui.color_edit_button_srgb(&mut l.ink)
                .on_hover_text(tr("qr.frame_text"));
            ui.add(
                egui::TextEdit::singleline(&mut l.caption)
                    .char_limit(100)
                    .hint_text(tr("qr.frame_text")),
            )
            .on_hover_text(tr("qr.frame_text"));
        });
        ui.add(
            Slider::new(&mut l.font_size, 12..=48)
                .suffix(" px")
                .text(tr("toolbar.font_size")),
        )
        .on_hover_text(tr("toolbar.font_size"));
        ui.add(
            Slider::new(&mut l.rounding, 0..=50)
                .suffix(" px")
                .text(tr("fxp.radius")),
        )
        .on_hover_text(tr("fxp.radius"));
    }
}

pub fn dialog(app: &mut App, ctx: &Context, st: &mut State, close: &mut bool) {
    window(ctx, tr("menu.object.merge_qr")).show(ctx, |ui| {
        ui.set_width(620.0);
        st.targets = [None; 3];
        ui.columns(2, |cols| {
            let ui = &mut cols[0];
            egui::ScrollArea::vertical()
                .max_height(485.0)
                .show(ui, |ui| {
                    st.input(ui, 0, "qr_merge.ali", app);
                    st.input(ui, 1, "qr_merge.wx", app);
                    ui.separator();
                    let before = st.layout.clone();
                    controls(ui, &mut st.layout);
                    st.dirty |= before != st.layout;
                    if st.layout.background && st.layout.custom {
                        st.input(ui, 2, "menu.bitmaps", app);
                    }
                });
            let ui = &mut cols[1];
            ui.heading(tr("dialog.preview"));
            if st.dirty {
                st.dirty = false;
                st.preview = None;
                st.error = false;
                if st.texts.iter().all(|s| !s.is_empty())
                    && !(st.layout.background && st.layout.custom && st.layout.photo.is_none())
                {
                    if let Some(image) = st.layout.render(&st.texts, &app.text_font) {
                        let scaled = if image.width().max(image.height()) > 768 {
                            image::DynamicImage::ImageRgba8(image)
                                .thumbnail(768, 768)
                                .into_rgba8()
                        } else {
                            image
                        };
                        let data = egui::ColorImage::from_rgba_unmultiplied(
                            [scaled.width() as usize, scaled.height() as usize],
                            scaled.as_raw(),
                        );
                        st.preview =
                            Some(ctx.load_texture("qr_merge", data, egui::TextureOptions::NEAREST));
                    } else {
                        st.error = true;
                    }
                }
            }
            if let Some(texture) = &st.preview {
                let size = texture.size_vec2();
                ui.image((
                    texture.id(),
                    size * (ui.available_width() / size.x).min(330.0 / size.y),
                ));
            }
            ui.label(tr("qr_merge.scan"));
            if ui
                .add_enabled(
                    st.preview.is_some(),
                    egui::Button::new(format!("{} PNG", tr("dialog.save"))),
                )
                .on_hover_text(tr("qr_merge.scan"))
                .clicked()
            {
                if let Some(bytes) = st
                    .layout
                    .render(&st.texts, &app.text_font)
                    .and_then(|img| qr_merge::png(&img))
                {
                    files::Dialog::new()
                        .add_filter("PNG", &["png"])
                        .set_file_name("merged_qr.png")
                        .save_bytes(app, bytes);
                } else {
                    st.error = true;
                }
            }
            if st.error {
                ui.colored_label(ui.visuals().error_fg_color, tr("qr_merge.error"));
            }
            if ui
                .button(tr("dialog.close"))
                .on_hover_text(tr("dialog.close"))
                .clicked()
            {
                *close = true;
            }
        });
    });
}
