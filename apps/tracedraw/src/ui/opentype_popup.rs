//! The OpenType button beside the characters selected while editing a
//! text (#5127, Options > Text): a small button under the selection opens
//! a list of the OpenType features and stylistic sets the font has, the
//! same ones as the Character section of Text Properties, each applied to
//! the selected characters with a click. Off by default.

use crate::app::App;
use crate::i18n::{tr, trf};
use crate::ui::tips::RichTip;
use egui::{Pos2, Rect, Ui};

/// Where the button sits: under the right end of the selection's last
/// line, kept inside the canvas. `None` while no characters are selected
/// in a text being edited, or the option is off.
pub fn anchor(app: &App, canvas: Rect) -> Option<Pos2> {
    if !app.settings.opentype_near_selection || app.table_edit.is_some() {
        return None;
    }
    if !app.text_edit.as_ref().is_some_and(|te| te.has_selection()) {
        return None;
    }
    let (_, _, quads) = app.text_caret_geometry()?;
    let points: Vec<Pos2> = quads
        .iter()
        .flatten()
        .map(|p| app.view.to_screen(*p))
        .collect();
    let bottom = points.iter().map(|p| p.y).fold(f32::MIN, f32::max);
    let right = points.iter().map(|p| p.x).fold(f32::MIN, f32::max);
    if !bottom.is_finite() || !right.is_finite() {
        return None;
    }
    let p = egui::pos2(right - 24.0, bottom + 6.0);
    Some(egui::pos2(
        p.x.clamp(canvas.min.x + 4.0, (canvas.max.x - 40.0).max(canvas.min.x + 4.0)),
        p.y.clamp(canvas.min.y + 4.0, (canvas.max.y - 28.0).max(canvas.min.y + 4.0)),
    ))
}

/// The button and, once clicked, its list. The button's place is kept in
/// `opentype_button_rect` for the tests.
pub fn canvas_button(app: &mut App, ui: &mut Ui, canvas: Rect) {
    let Some(at) = anchor(app, canvas) else {
        app.opentype_button_rect = None;
        return;
    };
    let span = app
        .text_edit
        .as_ref()
        .and_then(|te| app.doc().find_shape(te.shape))
        .and_then(|s| app.shown_span(s));
    let Some(span) = span else {
        app.opentype_button_rect = None;
        return;
    };
    let has = crate::ui::text_docker::font_features(ui.ctx(), &span);
    let sample = if app.settings.opentype_previews {
        selected_sample(app)
    } else {
        String::new()
    };
    let mut toggle: Option<(String, bool)> = None;
    let mut rect = None;
    egui::Area::new(egui::Id::new("opentype_canvas_button"))
        .order(egui::Order::Foreground)
        .fixed_pos(at)
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style())
                .inner_margin(egui::Margin::same(2))
                .show(ui, |ui| {
                    let b = ui
                        .add(egui::Button::new(egui::RichText::new("fi").size(12.0)))
                        .rich_tip(crate::ui::tips::keyed("text.opentype_button"));
                    rect = Some(b.rect);
                    egui::Popup::menu(&b)
                        .id(egui::Id::new("opentype_canvas_menu"))
                        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                        .show(|ui| {
                            ui.set_min_width(200.0);
                            let mut any = false;
                            for (tag, key) in crate::ui::text_docker::FEATURE_BUTTONS {
                                if !has.iter().any(|f| f == tag) {
                                    continue;
                                }
                                any = true;
                                let on = span.feature_on(tag);
                                let row = ui.horizontal(|ui| {
                                    let r = ui
                                        .selectable_label(on, tr(key))
                                        .rich_tip(crate::ui::tips::keyed(key));
                                    preview(ui, &span, &sample, tag);
                                    r
                                });
                                if row.inner.clicked() {
                                    toggle = Some((tag.to_string(), !on));
                                }
                            }
                            let sets = crate::ui::text_docker::stylistic_sets(&has);
                            if !sets.is_empty() {
                                ui.separator();
                                for (tag, n) in sets {
                                    let on = span.feature_on(&tag);
                                    let name =
                                        trf("docker.stylistic_set", &[("n", &n.to_string())]);
                                    let row = ui.horizontal(|ui| {
                                        let r = ui.selectable_label(on, name);
                                        preview(ui, &span, &sample, &tag);
                                        r
                                    });
                                    if row.inner.clicked() {
                                        toggle = Some((tag, !on));
                                    }
                                }
                                any = true;
                            }
                            if !any {
                                ui.weak(tr("text.opentype_none"));
                            }
                        });
                });
        });
    app.opentype_button_rect = rect;
    if let Some((tag, on)) = toggle {
        crate::ui::text_docker::set_feature_on_selection(app, &tag, on);
    }
}

/// The selected characters to show in the previews (#5525, #5553): at
/// most twelve, line ends left out.
pub(crate) fn selected_sample(app: &App) -> String {
    let Some(te) = app.text_edit.as_ref() else {
        return String::new();
    };
    let Some(tracedraw_core::document::ShapeKind::Text { spans, .. }) =
        app.doc().find_shape(te.shape).map(|s| &s.kind)
    else {
        return String::new();
    };
    let (a, b) = te.selection();
    spans
        .iter()
        .flat_map(|s| s.text.chars())
        .skip(a)
        .take(b.saturating_sub(a))
        .filter(|c| !c.is_control())
        .take(12)
        .collect()
}

/// The span the previews are drawn from, with feature `tag` on, for
/// `sample` (#5525).
pub(crate) fn preview_span(
    span: &tracedraw_core::TextSpan,
    sample: &str,
    tag: &str,
) -> tracedraw_core::TextSpan {
    let mut s = span.clone();
    s.text = sample.to_string();
    s.set_feature(tag, Some(true));
    s
}

/// The selected characters drawn with feature `tag` beside its row
/// (Options > Text: "Show each OpenType choice on the selected
/// characters", #5525, #5553). Nothing without a sample.
fn preview(ui: &mut Ui, span: &tracedraw_core::TextSpan, sample: &str, tag: &str) {
    if sample.is_empty() {
        return;
    }
    let s = preview_span(span, sample, tag);
    let ppp = ui.ctx().pixels_per_point();
    let em = 18.0 * ppp;
    let key = egui::Id::new((
        "opentype_preview",
        s.font_family.clone(),
        s.bold,
        s.italic,
        s.text.clone(),
        s.features.clone(),
    ));
    let tex = ui.data(|d| d.get_temp::<Option<egui::TextureHandle>>(key));
    let tex = match tex {
        Some(t) => t,
        None => {
            let t = crate::ui::font_list::render_span(&s, em).map(|(img, _)| {
                ui.ctx()
                    .load_texture(format!("opentype_preview:{tag}"), img, egui::TextureOptions::LINEAR)
            });
            ui.data_mut(|d| d.insert_temp(key, t.clone()));
            t
        }
    };
    if let Some(t) = tex {
        let size = t.size_vec2() / ppp;
        let size = if size.x > 160.0 {
            size * (160.0 / size.x)
        } else {
            size
        };
        ui.add(egui::Image::new((t.id(), size)).tint(crate::theme::Tokens::text()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::document::ShapeKind;

    #[test]
    fn the_button_shows_under_selected_characters_when_asked() {
        let mut app = App::headless();
        let mut line = tracedraw_core::geometry::BezPath::new();
        line.move_to((10.0, 50.0));
        line.line_to((90.0, 50.0));
        let path = app
            .new_shape(ShapeKind::Path {
                path: line,
                closed: false,
            })
            .expect("path");
        app.selection.clear();
        app.begin_fit_text_to_path();
        app.fit_text_to_picked_path(path, None);
        app.insert_text("office");
        let canvas = Rect::from_min_size(egui::pos2(-5000.0, -5000.0), egui::vec2(10000.0, 10000.0));
        // No characters selected: no button.
        app.settings.opentype_near_selection = true;
        assert!(anchor(&app, canvas).is_none());
        app.text_select_all();
        assert!(anchor(&app, canvas).is_some());
        // Off (the default): none.
        app.settings.opentype_near_selection = false;
        assert!(anchor(&app, canvas).is_none());
        assert!(!crate::settings::Settings::default().opentype_near_selection);
        // Drawn: the button is placed, and a feature set from it lands on
        // the selected characters.
        app.settings.opentype_near_selection = true;
        let ctx = crate::theme::ui_context();
        let mut out = ctx.run_ui(Default::default(), |ui| canvas_button(&mut app, ui, canvas));
        out.textures_delta.clear();
        assert!(app.opentype_button_rect.is_some());
        crate::ui::text_docker::set_feature_on_selection(&mut app, "smcp", true);
        let te = app.text_edit.clone().expect("editing");
        let s = app.doc().find_shape(te.shape).cloned().expect("text");
        let sp = app.shown_span(&s).expect("span");
        assert!(sp.feature_on("smcp"));
        crate::ui::text_docker::set_feature_on_selection(&mut app, "onum", true);
        crate::ui::text_docker::set_feature_on_selection(&mut app, "lnum", true);
        let s = app.doc().find_shape(te.shape).cloned().expect("text");
        let sp = app.shown_span(&s).expect("span");
        assert!(sp.feature_on("lnum") && !sp.feature_on("onum"));
    }

    /// #5525 #5553: with the option on, each row shows the selected
    /// characters drawn with its feature; the sample is the selection.
    #[test]
    fn rows_show_the_selected_characters_with_their_feature() {
        let mut app = App::headless();
        app.start_text(tracedraw_core::geometry::Point::new(10.0, 20.0), None);
        app.text_insert("office hours");
        assert_eq!(selected_sample(&app), "");
        app.text_select_all();
        assert_eq!(selected_sample(&app), "office hours");
        let te = app.text_edit.clone().expect("editing");
        let s = app.doc().find_shape(te.shape).cloned().expect("text");
        let sp = app.shown_span(&s).expect("span");
        let p = preview_span(&sp, "office", "ss02");
        assert_eq!(p.text, "office");
        assert!(p.feature_on("ss02"));
        assert!(!crate::settings::Settings::default().opentype_previews);
        // Drawn with the option on: no panic, the button is placed.
        app.settings.opentype_near_selection = true;
        app.settings.opentype_previews = true;
        let canvas = Rect::from_min_size(egui::pos2(-5000.0, -5000.0), egui::vec2(10000.0, 10000.0));
        let ctx = crate::theme::ui_context();
        let mut out = ctx.run_ui(Default::default(), |ui| canvas_button(&mut app, ui, canvas));
        out.textures_delta.clear();
        assert!(app.opentype_button_rect.is_some());
    }
}
