//! The clip frame bar: with one clip frame selected (Pick tool), a bar
//! at the top left of the drawing window with Edit, Select Contents,
//! Extract Contents, the contents lock and Fit Contents (centre, fit,
//! fill, stretch); while the contents are edited, Finish. See
//! docs/behavior/clip-frame.md, The clip frame bar.

use crate::app::App;
use crate::i18n::tr;
use crate::theme::Tokens;
use crate::ui::tips::RichTip;
use egui::{Color32, Context, RichText};
use tracedraw_core::ShapeKind;

const GREEN: Color32 = Color32::from_rgb(0x1E, 0x9E, 0x3C);

/// How the contents are fitted to the frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FitContents {
    /// The contents' centre on the frame's centre; no scaling.
    Center,
    /// Scaled alike in both directions to fit inside the frame, centred.
    FitProportionally,
    /// Scaled alike to cover the frame, centred.
    FillProportionally,
    /// Scaled in each direction to the frame's box.
    Stretch,
}

impl FitContents {
    pub const ALL: [FitContents; 4] = [
        FitContents::Center,
        FitContents::FitProportionally,
        FitContents::FillProportionally,
        FitContents::Stretch,
    ];

    pub fn key(self) -> &'static str {
        match self {
            FitContents::Center => "clip.fit_center",
            FitContents::FitProportionally => "clip.fit_proportional",
            FitContents::FillProportionally => "clip.fill_proportional",
            FitContents::Stretch => "clip.stretch",
        }
    }
}

/// The one clip frame selected, when the bar applies.
fn selected_clip(app: &App) -> Option<tracedraw_core::ShapeId> {
    // Asked each frame: a large selection is not one clip frame, and
    // copying its objects to find that out took a good part of a frame.
    if app.selection.len() != 1 {
        return None;
    }
    let shapes = app.selected_shapes();
    match shapes.as_slice() {
        [s] if matches!(s.kind, ShapeKind::ClipFrame { .. }) => Some(s.id),
        _ => None,
    }
}

/// The clip frames selected, when the selection is two or more of them
/// and nothing else (up to 500, so a large selection costs little).
fn selected_clips(app: &App) -> Vec<tracedraw_core::ShapeId> {
    if app.selection.len() < 2 || app.selection.len() > 500 {
        return Vec::new();
    }
    let shapes = app.selected_shapes();
    if shapes
        .iter()
        .all(|s| matches!(s.kind, ShapeKind::ClipFrame { .. }))
    {
        shapes.iter().map(|s| s.id).collect()
    } else {
        Vec::new()
    }
}

pub fn show(app: &mut App, ctx: &Context) {
    let editing = app.clip_frame_edit.is_some();
    let clip = selected_clip(app);
    // Several clip frames picked: Fit Contents fits each (#6414).
    let several = if editing || clip.is_some() {
        Vec::new()
    } else {
        selected_clips(app)
    };
    if !editing
        && (clip.is_none() && several.is_empty() || app.tool != crate::tools::Tool::Pick)
    {
        return;
    }
    let at = app.canvas_rect.min + egui::vec2(14.0, 14.0);
    // As wide as the drawing window lets it: in a narrow window its
    // buttons go on to another row instead of running over the panels
    // beside the drawing (#6295).
    let room = (app.canvas_rect.max.x - at.x - 14.0 - 2.0 * 10.0).max(80.0);
    egui::Area::new(egui::Id::new("clip_frame_bar"))
        .fixed_pos(at)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(Tokens::panel())
                .stroke(egui::Stroke::new(1.0, Tokens::border()))
                .inner_margin(egui::Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.set_max_width(room);
                    ui.horizontal_wrapped(|ui| {
                        if editing {
                            finish_button(app, ui);
                            if app.symbol_edit_index().is_some() {
                                ui.separator();
                                cancel_symbol_button(app, ui);
                            }
                            // A clip frame inside the contents being
                            // edited has its buttons too (#4864).
                            if clip.is_none() || app.tool != crate::tools::Tool::Pick {
                                return;
                            }
                            ui.separator();
                        }
                        if !several.is_empty() {
                            fit_menu(app, ui, &several);
                            return;
                        }
                        let Some(clip) = clip else {
                            return;
                        };
                        let button = |ui: &mut egui::Ui, key: &str| {
                            ui.add(
                                crate::ui::btn_icons::Ib::with_text(key, RichText::new(tr(key)).color(Tokens::text()))
                                    .frame(false),
                            )
                            .rich_tip(tr(&format!("{key}_tip")))
                            .clicked()
                        };
                        if button(ui, "clip.edit") {
                            app.edit_clip_frame();
                            return;
                        }
                        ui.separator();
                        if button(ui, "clip.select_contents") {
                            app.select_clip_contents(clip);
                        }
                        if button(ui, "clip.extract") {
                            app.extract_keeping_frame(clip);
                            app.select(vec![clip]);
                        }
                        let locked = app.clip_frame_locked(clip);
                        if ui
                            .add(
                                crate::ui::btn_icons::Ib::with_text(
                                    "clip.lock",
                                    RichText::new(tr("clip.lock")).color(Tokens::text()),
                                )
                                .selected(locked)
                                .frame(locked),
                            )
                            .rich_tip(tr("clip.lock_tip"))
                            .clicked()
                        {
                            app.toggle_clip_frame_lock();
                        }
                        ui.separator();
                        fit_menu(app, ui, &[clip]);
                    });
                });
        });
}

/// The Fit Contents button and its list, fitting each of `clips`.
fn fit_menu(app: &mut App, ui: &mut egui::Ui, clips: &[tracedraw_core::ShapeId]) {
    let resp = ui.add(
        crate::ui::btn_icons::Ib::with_text(
            "clip.fit_contents",
            RichText::new(format!("{} \u{23F7}", tr("clip.fit_contents"))).color(Tokens::text()),
        )
        .frame(false),
    );
    egui::Popup::menu(&resp)
        .id(egui::Id::new("clip_fit_menu"))
        .style(crate::ui::menus::menu_popup_style)
        .show(|ui| {
            crate::ui::menus::body(ui, |ui| {
                for mode in FitContents::ALL {
                    if crate::ui::menus::item(ui, mode.key(), "", true) {
                        app.fit_clips_contents(clips, mode);
                    }
                }
            })
        });
}

/// The Finish button with its green tick, as the symmetry bar has it.
fn finish_button(app: &mut App, ui: &mut egui::Ui) {
    // Inside a frame inside another, how many levels Finish goes back
    // out of in all (#4864).
    let depth = app.clip_edit_outer.len();
    let label = if depth > 0 {
        format!("      {} ({})", tr("clip.finish"), depth + 1)
    } else {
        format!("      {}", tr("clip.finish"))
    };
    let finish = ui
        .add(
            egui::Button::new(RichText::new(label).color(Tokens::text()))
            .frame(false),
        )
        .rich_tip(tr(if app.symbol_edit_index().is_some() {
            "menu.object.symbol_finish"
        } else {
            "menu.object.clip_frame_finish"
        }));
    let r = finish.rect;
    ui.painter().text(
        egui::pos2(r.left() + 2.0, r.center().y),
        egui::Align2::LEFT_CENTER,
        "\u{2714}",
        egui::FontId::proportional(16.0),
        GREEN,
    );
    if finish.clicked() {
        app.finish_clip_frame_edit();
    }
}

/// Cancel beside Finish on the bar while a symbol is edited on its
/// clean sheet.
fn cancel_symbol_button(app: &mut App, ui: &mut egui::Ui) {
    if ui
        .add(
            crate::ui::btn_icons::Ib::with_text(
                "docker.cancel_symbol_edit",
                RichText::new(tr("docker.cancel_symbol_edit")).color(Tokens::text()),
            )
            .frame(false),
        )
        .rich_tip(tr("docker.cancel_symbol_edit_tip"))
        .clicked()
    {
        app.cancel_symbol_edit();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracedraw_core::geometry::Rect;
    use tracedraw_core::{Color, Command, Fill, Shape};

    /// #6295: in a narrow drawing window (a phone held upright) the clip
    /// frame bar stays inside it, its buttons on more rows, instead of
    /// running over the panels beside the drawing; in a wide one it is
    /// one row, as before.
    #[test]
    fn the_clip_frame_bar_stays_inside_a_narrow_drawing_window() {
        let ctx = crate::theme::ui_context();
        App::setup_context(&ctx);
        let mut app = App::headless();
        let layer = app.active_layer().unwrap();
        let add = |app: &mut App, r: Rect| {
            let id = app.engine.new_shape_id();
            let mut s = Shape::new(id, ShapeKind::Rect { rect: r, radius: 0.0, corners: None });
            s.fill = Fill::Solid(Color::rgb8(200, 0, 0));
            app.run(Command::AddShape { layer, shape: s });
            id
        };
        let frame = add(&mut app, Rect::new(0.0, 0.0, 40.0, 40.0));
        let inside = add(&mut app, Rect::new(5.0, 5.0, 20.0, 20.0));
        app.place_inside(vec![inside], frame);
        let clip = app
            .doc()
            .all_layers()
            .flat_map(|l| &l.shapes)
            .find(|s| matches!(s.kind, ShapeKind::ClipFrame { .. }))
            .map(|s| s.id)
            .expect("a clip frame");
        app.select(vec![clip]);
        app.tool = crate::tools::Tool::Pick;
        let bar = |app: &mut App, canvas: egui::Rect| {
            app.canvas_rect = canvas;
            let mut rect = None;
            for _ in 0..3 {
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 900.0))),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| show(app, ui.ctx()));
                out.textures_delta.clear();
                rect = ctx.memory(|m| m.area_rect(egui::Id::new("clip_frame_bar")));
            }
            rect.expect("the bar shows")
        };
        let narrow = egui::Rect::from_min_size(egui::pos2(100.0, 50.0), egui::vec2(300.0, 700.0));
        let r = bar(&mut app, narrow);
        assert!(r.max.x <= narrow.max.x, "{r:?} past {narrow:?}");
        let wide = egui::Rect::from_min_size(egui::pos2(100.0, 50.0), egui::vec2(1200.0, 700.0));
        let w = bar(&mut app, wide);
        assert!(w.height() < r.height(), "one row when there is room: {w:?} {r:?}");
    }
}
