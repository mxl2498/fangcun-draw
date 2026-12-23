//! Window > Panels > Fill Gallery (#4508): fills kept for later work,
//! gradients, patterns, textures and procedural fills as much as plain
//! colours. A click gives the selected objects the fill, a right click
//! gives it to their outlines. The gallery is kept with the settings, so
//! every drawing opened later has it.

use crate::app::App;
use crate::i18n::{tr, trf};
use crate::ui::tips::RichTip;
use egui::{Rect, Sense, Ui};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use tracedraw_core::{Command, Fill, Shape, ShapeKind, Stroke};

/// A fill kept in the gallery, with its name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GalleryFill {
    pub name: String,
    pub fill: Fill,
}

/// The name a fill takes when it is added: its kind and its place.
pub fn fill_name(fill: &Fill, n: usize) -> String {
    let kind = match fill {
        Fill::None => "docker.fill_none",
        Fill::Solid(_) => "docker.fill_uniform",
        Fill::Fountain(_) => "docker.fill_fountain",
        Fill::Pattern(_) => "docker.fill_pattern",
        Fill::Texture(_) => "docker.fill_texture",
        Fill::Mesh(_) => "docker.fill_mesh",
        Fill::Procedural(_) => "docker.fill_procedural",
    };
    format!("{} {n}", tr(kind))
}

impl App {
    /// Keep the fill of the selected object in the gallery (#4508). False
    /// when nothing with a fill is selected, or the fill is kept already.
    pub fn add_fill_to_gallery(&mut self) -> bool {
        let Some(fill) = self
            .selected_shapes()
            .into_iter()
            .map(|s| s.fill.clone())
            .find(|f| !matches!(f, Fill::None))
        else {
            return false;
        };
        if self.settings.fill_gallery.iter().any(|g| g.fill == fill) {
            return false;
        }
        let n = self.settings.fill_gallery.len() + 1;
        self.settings.fill_gallery.push(GalleryFill {
            name: fill_name(&fill, n),
            fill,
        });
        true
    }

    /// The selected objects' outlines take `fill` (#4508): a plain
    /// colour as the outline's colour, any other fill painting it; an
    /// object with no outline gets a hairline one. One undo step.
    pub fn apply_outline_fill(&mut self, fill: &Fill) {
        let color = crate::app::fill_preview_color(fill)
            .map(|c| tracedraw_core::Color::rgb8(c.r(), c.g(), c.b()))
            .unwrap_or(tracedraw_core::Color::BLACK);
        let mut cmds = Vec::new();
        for s in self.selected_shapes() {
            let mut stroke = s.stroke.clone().unwrap_or_else(|| Stroke::hairline(color));
            match fill {
                Fill::Solid(c) => {
                    stroke.color = *c;
                    stroke.fill = None;
                }
                other => {
                    stroke.color = color;
                    stroke.fill = Some(Box::new(other.clone()));
                }
            }
            if Some(&stroke) != s.stroke.as_ref() {
                cmds.push(Command::SetStroke {
                    shapes: vec![s.id],
                    stroke: Some(stroke),
                });
            }
        }
        if cmds.is_empty() {
            return;
        }
        if let Err(e) = self.engine.run_batch("Outline", &cmds) {
            self.status = e.to_string();
        }
    }
}

/// Side of a swatch, interface points.
const SWATCH: f32 = 40.0;

/// The panel.
pub fn fill_gallery(app: &mut App, ui: &mut Ui) {
    let picked_id = egui::Id::new("fill_gallery_picked");
    let mut picked = ui.data(|d| d.get_temp::<usize>(picked_id));
    let has_fill = app
        .selected_shapes()
        .iter()
        .any(|s| !matches!(s.fill, Fill::None));
    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(has_fill, crate::ui::btn_icons::Ib::new("fill_gallery.add"))
            .rich_tip(crate::ui::tips::keyed("fill_gallery.add"))
            .clicked()
            && app.add_fill_to_gallery()
        {
            picked = Some(app.settings.fill_gallery.len() - 1);
        }
        let can_remove = picked.is_some_and(|i| i < app.settings.fill_gallery.len());
        if ui
            .add_enabled(can_remove, crate::ui::btn_icons::Ib::new("fill_gallery.remove"))
            .rich_tip(crate::ui::tips::keyed("fill_gallery.remove"))
            .clicked()
        {
            if let Some(i) = picked.take() {
                if i < app.settings.fill_gallery.len() {
                    app.settings.fill_gallery.remove(i);
                }
            }
        }
    });
    if app.settings.fill_gallery.is_empty() {
        ui.label(egui::RichText::new(tr("fill_gallery.empty")).color(crate::theme::Tokens::text_dim()));
        ui.data_mut(|d| {
            d.remove::<usize>(picked_id);
        });
        return;
    }
    // The picked fill's name, to rename it.
    if let Some(g) = picked.and_then(|i| app.settings.fill_gallery.get_mut(i)) {
        ui.add(egui::TextEdit::singleline(&mut g.name).desired_width(f32::INFINITY))
            .rich_tip(tr("fill_gallery.name_tip"));
    }
    let doc = app.doc().clone();
    let gallery = app.settings.fill_gallery.clone();
    let mut clicked: Option<(usize, bool)> = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
        for (i, g) in gallery.iter().enumerate() {
            let (r, resp) = ui.allocate_exact_size(egui::vec2(SWATCH, SWATCH), Sense::click());
            paint_swatch(ui, r, &doc, &g.fill);
            let stroke = if picked == Some(i) {
                egui::Stroke::new(2.0, crate::theme::Tokens::ACCENT)
            } else {
                egui::Stroke::new(1.0, crate::theme::Tokens::control_border())
            };
            ui.painter()
                .rect_stroke(r, 0.0, stroke, egui::StrokeKind::Inside);
            let resp = resp.rich_tip_with(|| {
                format!("{}\n{}", g.name, tr("fill_gallery.swatch_tip"))
            });
            if resp.clicked() {
                clicked = Some((i, false));
            } else if resp.secondary_clicked() {
                clicked = Some((i, true));
            }
        }
    });
    if let Some((i, outline)) = clicked {
        picked = Some(i);
        if let Some(g) = gallery.get(i) {
            if app.selection.is_empty() {
                app.status = tr("fill_gallery.select_first");
            } else if outline {
                app.apply_outline_fill(&g.fill);
            } else {
                app.apply_fill(g.fill.clone());
            }
        }
    }
    ui.label(
        egui::RichText::new(trf(
            "fill_gallery.count",
            &[("n", &gallery.len().to_string())],
        ))
        .size(11.0)
        .color(crate::theme::Tokens::text_dim()),
    );
    ui.data_mut(|d| match picked {
        Some(i) => {
            d.insert_temp(picked_id, i);
        }
        None => {
            d.remove::<usize>(picked_id);
        }
    });
}

/// The fill drawn in `r`: a square filled with it, rendered once and
/// kept (by the fill) while the panel shows it.
fn paint_swatch(ui: &Ui, r: Rect, doc: &tracedraw_core::Document, fill: &Fill) {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    serde_json::to_string(fill).unwrap_or_default().hash(&mut h);
    let key = h.finish();
    let cache_id = egui::Id::new("fill_gallery_textures");
    let ctx = ui.ctx().clone();
    let mut cache: HashMap<u64, Option<egui::TextureHandle>> =
        ctx.data(|d| d.get_temp(cache_id)).unwrap_or_default();
    let tex = cache
        .entry(key)
        .or_insert_with(|| {
            let mut s = Shape::new(
                tracedraw_core::ShapeId(u64::MAX - 1),
                ShapeKind::Rect {
                    rect: tracedraw_core::Rect::new(0.0, 0.0, 20.0, 20.0),
                    radius: 0.0,
                    corners: None,
                },
            );
            s.fill = fill.clone();
            s.stroke = None;
            let px = (SWATCH * ctx.pixels_per_point()).round() as u32;
            crate::object_thumbs::render(doc, &s, px).map(|(rgba, w, h)| {
                let image = egui::ColorImage::from_rgba_premultiplied([w as usize, h as usize], &rgba);
                ctx.load_texture(format!("fill_gallery_{key}"), image, egui::TextureOptions::LINEAR)
            })
        })
        .clone();
    ctx.data_mut(|d| d.insert_temp(cache_id, cache));
    let p = ui.painter();
    p.rect_filled(r, 0.0, egui::Color32::WHITE);
    match tex {
        Some(t) => {
            p.image(
                t.id(),
                r,
                Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
        }
        None => crate::ui::status::draw_swatch(p, r, crate::app::fill_preview_color(fill)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::Color;

    /// #4508: the selected object's fill goes into the gallery once; a
    /// click on it fills another object, a right click paints its
    /// outline; the panel draws.
    #[test]
    fn gallery_keeps_fills_and_gives_them_back() {
        let mut app = App::headless();
        let rect = |app: &mut App, x: f64| {
            app.new_shape(ShapeKind::Rect {
                rect: tracedraw_core::Rect::new(x, 0.0, x + 10.0, 10.0),
                radius: 0.0,
                corners: None,
            })
            .expect("a layer")
        };
        let a = rect(&mut app, 0.0);
        let b = rect(&mut app, 20.0);
        let grad = Fill::Fountain(tracedraw_core::style::Fountain::two(
            tracedraw_core::style::FountainKind::Linear,
            Color::rgb8(255, 0, 0),
            Color::rgb8(0, 0, 255),
            0.0,
        ));
        app.select(vec![a]);
        app.apply_fill(grad.clone());
        assert!(app.add_fill_to_gallery());
        assert!(!app.add_fill_to_gallery(), "kept once");
        assert_eq!(app.settings.fill_gallery.len(), 1);
        assert_eq!(app.settings.fill_gallery[0].fill, grad);
        app.select(vec![b]);
        app.apply_fill(app.settings.fill_gallery[0].fill.clone());
        assert_eq!(app.doc().find_shape(b).unwrap().fill, grad);
        app.apply_outline_fill(&grad);
        let st = app.doc().find_shape(b).unwrap().stroke.clone().expect("an outline");
        assert_eq!(st.fill.as_deref(), Some(&grad));
        app.apply_outline_fill(&Fill::Solid(Color::rgb8(0, 128, 0)));
        let st = app.doc().find_shape(b).unwrap().stroke.clone().unwrap();
        assert_eq!(st.color, Color::rgb8(0, 128, 0));
        assert!(st.fill.is_none());
        let ctx = crate::theme::ui_context();
        for _ in 0..2 {
            let mut out = ctx.run_ui(Default::default(), |ui| fill_gallery(&mut app, ui));
            out.textures_delta.clear();
        }
    }
}
